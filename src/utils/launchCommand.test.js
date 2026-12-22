import { applyLaunchCommand, parseLaunchCommand } from './launchCommand';

test('separates the three phases and preserves repeated post-start commands', () => {
  const parsed = parseLaunchCommand(
    'demo.dcr --doAfter "setLabel(\'ready\')" --do "seed()" --doBefore "early()" --DOAFTER "finish()" --go 4'
  );
  expect(parsed).toMatchObject({
    movieUrl: 'demo.dcr',
    startupDoBefore: 'early()',
    startupDo: 'seed()',
    startupDoAfter: 'setLabel("ready")\nfinish()',
    startupGo: 4,
    ignored: [],
  });
});

test('missing post-start code leaves subsequent options intact', () => {
  expect(parseLaunchCommand('--doAfter --go 7 demo.dcr')).toMatchObject({
    movieUrl: 'demo.dcr', startupGo: 7, startupDoAfter: '',
  });
  expect(parseLaunchCommand('demo.dcr --doAfter').startupDoAfter).toBe('');
  expect(parseLaunchCommand('--doAfter "-- comment"').startupDoAfter).toBe('-- comment');
});

test('the bridge forwards post-start Lingo and clears it on the next empty launch', () => {
  const seen = [];
  const api = { set_startup_do_after: code => seen.push(code) };
  applyLaunchCommand('--doAfter "initHost()"', api);
  applyLaunchCommand('another.dcr', api);
  expect(seen).toEqual(['initHost()', '']);
  expect(applyLaunchCommand('old.dcr --doAfter "initHost()"', {})).toBe('old.dcr');
});
