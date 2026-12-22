jest.mock('vm-rust', () => ({}));
jest.mock('./flashPosterRenderer', () => ({ renderFlashPoster: jest.fn(), resetFlashPosters: jest.fn() }));

import { initFlashBridge, destroyAllFlashInstances } from './flashPlayerManager';
import { renderFlashPoster, resetFlashPosters } from './flashPosterRenderer';

beforeEach(() => {
  (renderFlashPoster as jest.Mock).mockResolvedValue(new Uint8Array([1, 2, 3, 4]));
  initFlashBridge();
});

afterEach(() => {
  delete (window as any).__dirplayerFlashConfig;
  jest.clearAllMocks();
});

test('the actual global shim honors the host disableFlash flag', async () => {
  (window as any).__dirplayerFlashConfig = { disableFlash: true };
  await expect((window as any).dirplayer_ruffleRenderMemberImage(new Uint8Array([70, 87, 83]), 1, 1, 1))
    .rejects.toThrow('disabled by the host');
  expect(renderFlashPoster).not.toHaveBeenCalled();
});

test('the actual global shim forwards capture dimensions, frame and source', async () => {
  const data = new Uint8Array([70, 87, 83]);
  await (window as any).dirplayer_ruffleRenderMemberImage(data, 20, 30, 2, 'https://archive.test/casts/');
  expect(renderFlashPoster).toHaveBeenCalledWith(data, 20, 30, 2, expect.any(Function), 'https://archive.test/casts/');
});

test('destroying Flash instances clears poster players too', () => {
  destroyAllFlashInstances();
  expect(resetFlashPosters).toHaveBeenCalledTimes(1);
});
