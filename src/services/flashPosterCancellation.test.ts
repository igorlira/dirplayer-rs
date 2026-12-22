import { renderFlashPoster, resetFlashPosters } from './flashPosterRenderer';
import * as bridge from './ruffleBridgeClient';

// Use the real event bridge without a host. A late response must be ignored
// before reading its payload, even after multiple timeouts or an early reset.
test.each(['timeout', 'reset'])('releases outstanding poster bridge calls on %s', async mode => {
  jest.useFakeTimers('modern');
  jest.spyOn(bridge, 'isBridgeRequired').mockReturnValue(true);
  const requests: number[] = [];
  const record = (ev: Event) => requests.push((ev as CustomEvent).detail.requestId);
  window.addEventListener('dirplayer-ruffle-bridge-request', record);
  try {
    for (let i = 0; i < 3; i++) {
      const request = renderFlashPoster(new Uint8Array([70, 87, 83, 7]), 1, 1, 1, jest.fn());
      const rejected = expect(request).rejects.toThrow(mode === 'timeout' ? /timed out/ : /unavailable|cancelled/);
      await Promise.resolve();
      await Promise.resolve();
      expect(requests).toHaveLength(i + 1);
      if (mode === 'reset') resetFlashPosters();
      else jest.advanceTimersByTime(10000);
      await rejected;
    }
    const readPayload = jest.fn();
    for (const requestId of requests) {
      const detail = Object.defineProperty({ requestId }, 'result', { get: readPayload });
      window.dispatchEvent(new CustomEvent('dirplayer-ruffle-bridge-response', { detail }));
    }
    expect(readPayload).not.toHaveBeenCalled();
  } finally {
    window.removeEventListener('dirplayer-ruffle-bridge-request', record);
    resetFlashPosters();
    jest.restoreAllMocks();
    jest.useRealTimers();
  }
});
