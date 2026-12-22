/** Rasterize Flash member thumbnails without disturbing any on-stage sprite. */
import {
  isBridgeRequired, waitForBridge, bridgeCreatePlayer, bridgeFindElement,
  bridgeCallMethod, bridgeDestroyPlayer, bridgeCapturePixels, bridgeGetProp,
} from './ruffleBridgeClient';

type PosterPlayer = {
  data: Uint8Array;
  width: number;
  height: number;
  sourceBaseUrl: string;
  player: any;
  bridgeId: string | null;
  container: HTMLDivElement;
  frames: Map<number, Uint8Array>;
};

const players: PosterPlayer[] = [];
let serial: Promise<unknown> = Promise.resolve();
let generation = 0;
const MAX_PLAYERS = 4;
const MAX_FRAME_BYTES = 32 * 1024 * 1024;
const OPERATION_TIMEOUT_MS = 10000;

async function bounded<T>(operation: PromiseLike<T> | T, label: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      Promise.resolve(operation),
      new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => reject(new Error(`Flash poster ${label} timed out`)), OPERATION_TIMEOUT_MS);
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

// A timer alone only unblocks the caller. Abort the underlying request too,
// including when a movie reset interrupts the wait for the extension host.
const pendingBridgeCalls = new Set<AbortController>();

async function bridgeOperation<T>(label: string, start: (signal: AbortSignal) => Promise<T>): Promise<T> {
  const controller = new AbortController();
  pendingBridgeCalls.add(controller);
  try {
    return await bounded(start(controller.signal), label);
  } finally {
    pendingBridgeCalls.delete(controller);
    controller.abort();
  }
}

function releaseBridgePlayer(id: string): void {
  void bridgeOperation('player destruction', signal => bridgeDestroyPlayer(id, signal)).catch(() => undefined);
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function destroy(record: PosterPlayer): void {
  if (record.bridgeId) releaseBridgePlayer(record.bridgeId);
  record.player.remove();
  record.container.remove();
  record.frames.clear();
}

export function resetFlashPosters(): void {
  generation++;
  pendingBridgeCalls.forEach(controller => controller.abort());
  serial = Promise.resolve();
  players.splice(0).forEach(destroy);
}

async function exec(record: PosterPlayer, method: string, args: unknown[] = []): Promise<any> {
  const id = record.bridgeId;
  return id
    ? bridgeOperation(method, signal => bridgeCallMethod(id, method, args, signal))
    : bounded(record.player[method](...args), method);
}

function nextPaint(): Promise<void> {
  // Bound this wait even in a background tab where RAF may be suspended.
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => reject(new Error('Flash poster paint timed out')), 10000);
    requestAnimationFrame(() => { clearTimeout(timeout); resolve(); });
  });
}

async function create(data: Uint8Array, width: number, height: number,
  loadRuffle: () => Promise<any>, sourceBaseUrl: string): Promise<PosterPlayer> {
  const container = document.createElement('div');
  Object.assign(container.style, { position: 'absolute', left: '-9999px', top: '-9999px',
    width: `${width}px`, height: `${height}px`, overflow: 'hidden' });
  document.body.appendChild(container);
  let bridgeId: string | null = null;
  let player: any;
  try {
    if (isBridgeRequired()) {
      if (!(await bridgeOperation('bridge initialization', signal => waitForBridge(5000, signal)))) throw new Error('Ruffle bridge is unavailable');
      bridgeId = await bridgeOperation('player creation', bridgeCreatePlayer);
      player = bridgeFindElement(bridgeId);
      if (!player) throw new Error('Ruffle poster element is unavailable');
    } else {
      player = (await bounded(loadRuffle(), 'runtime initialization')).createPlayer();
    }
    player.style.width = `${width}px`;
    player.style.height = `${height}px`;
    container.appendChild(player);
    const record: PosterPlayer = { data, width, height, sourceBaseUrl, player, bridgeId, container, frames: new Map() };
    let offset = -1;
    for (let i = 0; i + 3 < data.length; i++) {
      if ((data[i] === 70 || data[i] === 67 || data[i] === 90) && data[i + 1] === 87 && data[i + 2] === 83) {
        offset = i; break;
      }
    }
    if (offset < 0) throw new Error('Flash member contains no SWF');
    const config = { data: data.slice(offset), base: sourceBaseUrl, autoplay: 'on', volume: 0,
      allowScriptAccess: false, openUrlMode: 'deny', wmode: 'transparent',
      preferredRenderer: 'canvas', splashScreen: false, unmuteOverlay: 'hidden', logLevel: 'error' };
    if (bridgeId) await exec(record, 'load', [config]);
    else await bounded(player.ruffle().load(config), 'load');
    // load() resolves before the first player tick. GotoFrame is ineffective
    // during Ruffle's preroll, so wait for an initialized root timeline.
    const deadline = Date.now() + 10000;
    while (true) {
      const current = Number(await exec(record, 'GetVariable', ['_root._currentframe']));
      if (Number.isFinite(current) && current >= 1) break;
      if (Date.now() > deadline) throw new Error('Flash poster timeline did not initialize');
      await nextPaint();
    }
    return record;
  } catch (error) {
    if (bridgeId) releaseBridgePlayer(bridgeId);
    player?.remove(); container.remove();
    throw error;
  }
}

async function render(data: Uint8Array, width: number, height: number, frame: number,
  loadRuffle: () => Promise<any>, expectedGeneration: number, sourceBaseUrl: string): Promise<Uint8Array> {
  const checkGeneration = () => {
    if (expectedGeneration !== generation) throw new Error('Flash poster request cancelled by movie reset');
  };
  checkGeneration();
  // Bound a single snapshot as well as the cache. Reject invalid dimensions
  // before assigning canvas sizes or multiplying into an allocation.
  if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height)
    || width < 1 || height < 1 || width > 65535 || height > 65535
    || width * height * 4 > MAX_FRAME_BYTES) {
    throw new Error('Flash poster dimensions are invalid or exceed the 32 MiB snapshot limit');
  }
  if (!Number.isSafeInteger(frame) || frame < 1) throw new Error('Flash poster frame must be a positive integer');
  let index = players.findIndex(p => p.width === width && p.height === height && p.sourceBaseUrl === sourceBaseUrl && sameBytes(p.data, data));
  let record: PosterPlayer;
  if (index < 0) {
    record = await create(data, width, height, loadRuffle, sourceBaseUrl);
    if (expectedGeneration !== generation) { destroy(record); checkGeneration(); }
    players.push(record);
    if (players.length > MAX_PLAYERS) destroy(players.shift()!);
  } else {
    record = players.splice(index, 1)[0];
    players.push(record);
  }
  try {
    const count = Number(await exec(record, 'GetVariable', ['_root._totalframes']));
    checkGeneration();
    if (!Number.isSafeInteger(count) || count < 1) throw new Error('Flash poster frame count is unavailable');
    const target = Math.min(frame, count);
    const cached = record.frames.get(target);
    if (cached) return new Uint8Array(cached);
    // Stop the root timeline at the chosen frame, but run the player long
    // enough to paint its new display list. Live sprite playheads are separate.
    await exec(record, 'GotoFrame', [target, true]);
    await exec(record, 'play');
    // GotoFrame changes _currentframe immediately, but Ruffle's player marks
    // the canvas dirty only when its Flash clock runs a frame. Two browser
    // RAFs can span less than one SWF frame, leaving the previous poster in
    // the canvas. Wait a full source-frame interval and its following paint.
    const id = record.bridgeId;
    const metadata = id
      ? await bridgeOperation('metadata', signal => bridgeGetProp(id, 'metadata', signal)) as { frameRate?: number } | null
      : record.player.metadata;
    const frameRate = Number(metadata?.frameRate);
    if (!Number.isFinite(frameRate) || frameRate < 0) throw new Error('Flash poster frame rate is unavailable');
    const frameInterval = frameRate > 0 ? 1000 / frameRate : 0;
    if (frameInterval > 10000) throw new Error('Flash poster frame interval exceeds the capture timeout');
    const earliestPaint = performance.now() + frameInterval;
    do { await nextPaint(); } while (performance.now() < earliestPaint);
    await nextPaint();
    checkGeneration();
    const actual = Number(await exec(record, 'GetVariable', ['_root._currentframe']));
    if (actual !== target) throw new Error(`Flash poster sought frame ${target}, got ${actual}`);
    let pixels: Uint8Array;
    if (id) {
      pixels = await bridgeOperation('pixel capture', signal => bridgeCapturePixels(id, width, height, signal));
    } else {
      const canvas = record.player.shadowRoot?.querySelector('canvas') || record.player.querySelector('canvas');
      if (!canvas || !canvas.width || !canvas.height) throw new Error('Flash poster canvas is unavailable');
      const scratch = document.createElement('canvas');
      scratch.width = width; scratch.height = height;
      const context = scratch.getContext('2d', { willReadFrequently: true });
      if (!context) throw new Error('Flash poster Canvas2D is unavailable');
      context.drawImage(canvas, 0, 0, width, height);
      pixels = new Uint8Array(context.getImageData(0, 0, width, height).data);
    }
    checkGeneration();
    if (pixels.length !== width * height * 4) throw new Error('Flash poster pixel count is invalid');
    // Bounded frame cache. Repeated duplicates of a cast member reuse the
    // same raster, while Lingo receives independent Bitmap snapshots.
    record.frames.set(target, pixels);
    let bytes = 0;
    players.forEach(p => p.frames.forEach(image => { bytes += image.byteLength; }));
    for (const old of players) {
      for (const [key, image] of Array.from(old.frames.entries())) {
        if (bytes <= MAX_FRAME_BYTES) break;
        old.frames.delete(key); bytes -= image.byteLength;
      }
    }
    return new Uint8Array(pixels);
  } finally {
    if (expectedGeneration === generation) {
      try { await exec(record, 'pause'); }
      catch {
        // An unreachable player must not retain a running offscreen timeline
        // or replace the original capture error with a cleanup failure.
        const index = players.indexOf(record);
        if (index >= 0) players.splice(index, 1);
        destroy(record);
      }
    }
    checkGeneration();
  }
}

export function renderFlashPoster(data: Uint8Array, width: number, height: number, frame: number,
  loadRuffle: () => Promise<any>, sourceBaseUrl = document.baseURI): Promise<Uint8Array> {
  // Copy immediately: WASM memory may grow while a previous request awaits a
  // browser paint. Serialize seeks so two callers never capture each other's frame.
  const copy = new Uint8Array(data);
  const currentGeneration = generation;
  const result = serial.catch(() => undefined).then(() => render(copy, width, height, frame, loadRuffle, currentGeneration, sourceBaseUrl));
  serial = result;
  return result;
}
