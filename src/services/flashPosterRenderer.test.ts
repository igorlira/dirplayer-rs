import { renderFlashPoster, resetFlashPosters } from './flashPosterRenderer';
import * as bridge from './ruffleBridgeClient';

jest.mock('./ruffleBridgeClient', () => ({
  isBridgeRequired: jest.fn(() => false), waitForBridge: jest.fn(),
  bridgeCreatePlayer: jest.fn(), bridgeFindElement: jest.fn(),
  bridgeCallMethod: jest.fn(), bridgeDestroyPlayer: jest.fn(() => Promise.resolve()),
  bridgeCapturePixels: jest.fn(), bridgeGetProp: jest.fn(),
}));

const swf = () => new Uint8Array([70, 87, 83, 7, 8, 0, 0, 0]);
let created: any[];
let loadRuffle: jest.Mock;
let hungLoad: boolean;
let lastDrawn: any;

async function ticks(count = 40): Promise<void> {
  for (let i = 0; i < count; i++) {
    for (let j = 0; j < 12; j++) await Promise.resolve();
    jest.advanceTimersByTime(20);
  }
}

beforeEach(() => {
  jest.useFakeTimers('modern');
  (bridge.isBridgeRequired as jest.Mock).mockReturnValue(false);
  (bridge.bridgeDestroyPlayer as jest.Mock).mockResolvedValue(undefined);
  created = [];
  hungLoad = false;
  jest.spyOn(window, 'requestAnimationFrame').mockImplementation(callback =>
    setTimeout(() => callback(performance.now()), 16) as unknown as number);
  jest.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(() => ({
    drawImage: (canvas: any) => { lastDrawn = canvas; },
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      data: new Uint8ClampedArray(w * h * 4).fill(lastDrawn?.posterFrame || 0),
    }),
  } as any));
  loadRuffle = jest.fn(async () => ({ createPlayer: () => {
    const player: any = document.createElement('div');
    const canvas: any = document.createElement('canvas');
    canvas.width = 2; canvas.height = 2; canvas.posterFrame = 1;
    player.attachShadow({ mode: 'open' }).appendChild(canvas);
    player.metadata = { frameRate: 30 };
    player.ruffle = () => ({ load: jest.fn(() => hungLoad ? new Promise(() => {}) : Promise.resolve()) });
    player.GetVariable = jest.fn((key: string) => key.endsWith('_totalframes') ? 3 : canvas.posterFrame);
    player.GotoFrame = jest.fn((frame: number) => { canvas.posterFrame = frame; });
    player.play = jest.fn(); player.pause = jest.fn();
    created.push(player);
    return player;
  } }));
});

afterEach(() => {
  resetFlashPosters();
  jest.clearAllTimers(); jest.useRealTimers(); jest.restoreAllMocks();
  jest.clearAllMocks();
});

test('serializes poster seeks and reuses matching SWF bytes', async () => {
  const first = renderFlashPoster(swf(), 2, 2, 1, loadRuffle, 'https://example.test/game/');
  const second = renderFlashPoster(swf(), 2, 2, 2, loadRuffle, 'https://example.test/game/');
  await ticks();
  expect((await first)[0]).toBe(1); expect((await second)[0]).toBe(2);
  expect(created).toHaveLength(1);
  expect(created[0].GotoFrame.mock.calls.map((call: any[]) => call[0])).toEqual([1, 2]);
  expect(created[0].pause).toHaveBeenCalledTimes(2);
});

test('copies incoming WASM bytes before queuing and returns independent pixels', async () => {
  const input = swf();
  const first = renderFlashPoster(input, 2, 2, 1, loadRuffle);
  input.fill(0);
  await ticks();
  const pixels = await first; pixels[0] = 99;
  const second = renderFlashPoster(swf(), 2, 2, 1, loadRuffle);
  await ticks();
  expect((await second)[0]).toBe(1);
  expect(created).toHaveLength(1);
});

test('movie reset rejects queued work and removes offscreen players', async () => {
  const pending = renderFlashPoster(swf(), 2, 2, 1, loadRuffle);
  const rejected = pending.catch((error: Error) => error.message);
  resetFlashPosters();
  await ticks();
  expect(await rejected).toContain('reset');
  expect(created).toHaveLength(0);
  const next = renderFlashPoster(swf(), 2, 2, 2, loadRuffle);
  await ticks(); expect((await next)[0]).toBe(2);
  resetFlashPosters(); expect(created[0].isConnected).toBe(false);
});

test('the containing SWF URL participates in player reuse', async () => {
  const first = renderFlashPoster(swf(), 2, 2, 1, loadRuffle, 'https://one.test/');
  await ticks(); await first;
  const second = renderFlashPoster(swf(), 2, 2, 1, loadRuffle, 'https://two.test/');
  await ticks(); await second;
  expect(created).toHaveLength(2);
});

test('bounds offscreen player retention', async () => {
  for (let i = 0; i < 5; i++) {
    const request = renderFlashPoster(swf(), 2, 2, 1, loadRuffle, `https://example.test/${i}/`);
    await ticks(); await request;
  }
  expect(created[0].isConnected).toBe(false);
  expect(created.slice(1).every(player => player.isConnected)).toBe(true);
});

test('a hung player load fails within the capture timeout', async () => {
  hungLoad = true;
  let outcome = 'pending';
  const request = renderFlashPoster(swf(), 2, 2, 1, loadRuffle).then(
    () => { outcome = 'resolved'; }, (error: Error) => { outcome = error.message; });
  await ticks(520);
  expect(outcome).toContain('timed out');
  await request;
  expect(created[0].isConnected).toBe(false);
});

test('rejects invalid or oversized dimensions before creating a player', async () => {
  for (const width of [0, -1, NaN, Infinity, 100000]) {
    const request = renderFlashPoster(swf(), width, 2, 1, loadRuffle);
    const outcome = request.catch((error: Error) => error.message);
    await ticks(); expect(await outcome).toContain('dimensions');
  }
  expect(created).toHaveLength(0);
});

test('captures through the extension bridge with the same source and frame', async () => {
  const runtime = await loadRuffle();
  const player = runtime.createPlayer();
  (bridge.isBridgeRequired as jest.Mock).mockReturnValue(true);
  (bridge.waitForBridge as jest.Mock).mockResolvedValue(true);
  (bridge.bridgeCreatePlayer as jest.Mock).mockResolvedValue('poster-bridge');
  (bridge.bridgeFindElement as jest.Mock).mockReturnValue(player);
  (bridge.bridgeCallMethod as jest.Mock).mockImplementation((_id: string, method: string, args: unknown[]) =>
    method === 'load' ? Promise.resolve() : Promise.resolve(player[method](...args)));
  (bridge.bridgeGetProp as jest.Mock).mockResolvedValue(player.metadata);
  (bridge.bridgeCapturePixels as jest.Mock).mockImplementation(() =>
    Promise.resolve(new Uint8Array(16).fill(player.shadowRoot.querySelector('canvas').posterFrame)));
  const request = renderFlashPoster(swf(), 2, 2, 3, loadRuffle, 'https://archive.test/casts/');
  await ticks(); expect((await request)[0]).toBe(3);
  expect(bridge.bridgeCapturePixels).toHaveBeenCalledWith('poster-bridge', 2, 2, expect.any(AbortSignal));
  const load = (bridge.bridgeCallMethod as jest.Mock).mock.calls.find(call => call[1] === 'load');
  expect(load[2][0].base).toBe('https://archive.test/casts/');
  expect(load[2][0].allowScriptAccess).toBe(false);
  resetFlashPosters();
  expect(bridge.bridgeDestroyPlayer).toHaveBeenCalledWith('poster-bridge', expect.any(AbortSignal));
});

test('a new movie does not wait for an old stalled load', async () => {
  hungLoad = true;
  const old = renderFlashPoster(swf(), 2, 2, 1, loadRuffle).catch((error: Error) => error.message);
  await ticks(2);
  resetFlashPosters();
  hungLoad = false;
  const fresh = renderFlashPoster(swf(), 2, 2, 2, loadRuffle);
  await ticks(); expect((await fresh)[0]).toBe(2);
  await ticks(520); expect(await old).toContain('timed out');
  expect(created[0].isConnected).toBe(false);
});

test('out-of-range poster requests share the clamped final-frame cache', async () => {
  const first = renderFlashPoster(swf(), 2, 2, 99, loadRuffle);
  await ticks(); expect((await first)[0]).toBe(3);
  const second = renderFlashPoster(swf(), 2, 2, 100, loadRuffle);
  await ticks(); expect((await second)[0]).toBe(3);
  expect(created[0].GotoFrame).toHaveBeenCalledTimes(1);
});

test('a reset during bridge capture cannot return the old movie pixels', async () => {
  const runtime = await loadRuffle(); const player = runtime.createPlayer();
  (bridge.isBridgeRequired as jest.Mock).mockReturnValue(true);
  (bridge.waitForBridge as jest.Mock).mockResolvedValue(true);
  (bridge.bridgeCreatePlayer as jest.Mock).mockResolvedValue('pending-capture');
  (bridge.bridgeFindElement as jest.Mock).mockReturnValue(player);
  (bridge.bridgeCallMethod as jest.Mock).mockImplementation((_id: string, method: string, args: unknown[]) =>
    method === 'load' ? Promise.resolve() : Promise.resolve(player[method](...args)));
  (bridge.bridgeGetProp as jest.Mock).mockResolvedValue(player.metadata);
  let finishCapture!: (pixels: Uint8Array) => void;
  (bridge.bridgeCapturePixels as jest.Mock).mockImplementation(() => new Promise(resolve => { finishCapture = resolve; }));
  const request = renderFlashPoster(swf(), 2, 2, 1, loadRuffle).then(
    () => 'returned old pixels', (error: Error) => error.message);
  await ticks(); expect(bridge.bridgeCapturePixels).toHaveBeenCalled();
  resetFlashPosters(); finishCapture(new Uint8Array(16));
  await ticks(); expect(await request).toContain('reset');
  expect(player.isConnected).toBe(false);
});
