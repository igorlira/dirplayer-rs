import assert from 'node:assert/strict';
import test from 'node:test';
import { registerVmCallbacks, onFlashMemberLoaded } from './index.js';

test('Flash callback preserves the originating movie base across the JS ABI', () => {
  let received;
  registerVmCallbacks({ onFlashMemberLoaded: (...args) => { received = args; } });
  const bytes = new Uint8Array([70, 87, 83]);
  const base = 'https://archive.example/games/nested/';
  const expected = [3, 2, 7, bytes, 720, 480, false, -1, base];
  onFlashMemberLoaded(...expected);
  assert.deepEqual(received, expected);
  assert.equal(received[3], bytes);
  assert.equal(new URL('music.mp3', received[8]).href,
    'https://archive.example/games/nested/music.mp3');
  assert.equal(new URL('https://cdn.example/music.mp3', received[8]).href,
    'https://cdn.example/music.mp3');
});
