import { createFlashInstance, destroyFlashInstance, initFlashBridge } from './flashPlayerManager';

jest.mock('vm-rust', () => ({}));

const win = window as any;
beforeAll(() => initFlashBridge());
afterEach(() => {
  for (const key of Array.from(win.dirplayer_flashInstances.keys()) as string[]) {
    destroyFlashInstance(Number(key));
  }
  jest.useRealTimers();
  jest.restoreAllMocks();
});

test.each([359, -1.25, '00359'])('ready direct calls preserve %p without string coercion', value => {
  const set = jest.fn((_path: string, _value: unknown) => true);
  const player = Object.assign(document.createElement('div'), { SetVariable: set });
  win.dirplayer_flashInstances.set('1', { ready: true, rufflePlayer: player, bridgeId: null, container: document.createElement('div'), animFrameId: null });
  expect(win.dirplayer_ruffleSetVariable(1, '_level0.score', value)).toBe(true);
  expect(set).toHaveBeenCalledWith('_root.score', value);
  expect(typeof set.mock.calls[0][1]).toBe(typeof value);
});

test('writes queued before instance creation retain their order and scalar types', async () => {
  jest.useFakeTimers();
  jest.spyOn(console, 'log').mockImplementation(() => {});
  jest.spyOn(console, 'warn').mockImplementation(() => {});
  const set = jest.fn((_path: string, _value: unknown) => true);
  const player = Object.assign(document.createElement('div'), {
    SetVariable: set,
    ruffle: () => ({ load: async () => {} }),
  });
  win.dirplayer_RufflePlayer = { newest: () => ({ createPlayer: () => player }) };
  win.dirplayer_ruffleSetVariable(2, '_level0.score', 359);
  win.dirplayer_ruffleSetVariable(2, '_level0.code', '00359');
  const created = createFlashInstance(2, 1, 1, new Uint8Array([70, 87, 83, 7, 8, 0, 0, 0]), 1, 1);
  for (let step = 0; step < 6; step++) {
    await Promise.resolve(); await Promise.resolve();
    jest.advanceTimersByTime(1000);
  }
  await created;
  expect(set.mock.calls).toEqual([['_root.score', 359], ['_root.code', '00359']]);
});

test.each([359, -1.25, '00359'])('extension sync transport preserves %p in the host request', value => {
  const received: unknown[][] = [];
  const listener = (event: Event) => {
    const request = (event as CustomEvent).detail;
    if (request.method !== 'setVariableSync') return;
    received.push(request.args);
    document.getElementById('__dirplayer_ruffle_sync_channel')!.textContent = JSON.stringify({ syncId: request.syncId, result: true });
  };
  window.addEventListener('dirplayer-ruffle-bridge-request', listener);
  try {
    win.dirplayer_flashInstances.set('3', {ready: true, bridgeId: 'player-1', rufflePlayer: document.createElement('div'), container: document.createElement('div'), animFrameId: null});
    expect(win.dirplayer_ruffleSetVariable(3, '_level0.score', value)).toBe(true);
    expect(received).toEqual([['_root.score', value]]);
    expect(typeof received[0][1]).toBe(typeof value);
  } finally {
    window.removeEventListener('dirplayer-ruffle-bridge-request', listener);
  }
});
