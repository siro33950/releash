const assert = require('node:assert/strict');
const { test } = require('node:test');
const { cases, retryFailures, fileViewerTests, viewerResults } = require('./macos-tests.cjs');

function results(...runs) {
  return cases({ testNodes: [{
    nodeType: 'Unit test bundle', name: 'ReleashIntegrationTests',
    children: runs.map(([name, result, message]) => ({
      nodeType: 'Test Case', nodeIdentifier: 'Suite/' + name + '()', result,
      children: message ? [{ nodeType: 'Failure Message', name: message }] : [],
    })),
  }] });
}

test('test_不安定なテストの判定_再試行で通ったテストだけを返す', () => {
  // Given
  const first = results(['testFlaky', 'Failed', 'focus timed out'], ['testBroken', 'Failed', 'a'],
    ['testRerun', 'Passed'], ['testOnce', 'Passed']);
  // When
  const result = retryFailures(first, filters => {
    assert.deepEqual(filters, ['-only-testing:ReleashIntegrationTests/Suite/testFlaky',
      '-only-testing:ReleashIntegrationTests/Suite/testBroken']);
    return { status: 65, tests: results(['testFlaky', 'Passed'], ['testBroken', 'Failed', 'b']) };
  });
  // Then
  assert.equal(result.passed, false);
  assert.deepEqual(result.flaky, [{ test: 'ReleashIntegrationTests/Suite/testFlaky()', failure: 'focus timed out' }]);
});

test('test_再試行_全て成功したときだけ通す', () => {
  // Given
  const first = results(['testSlow', 'Failed', 'timeout']);
  // When
  const retry = tests => retryFailures(first, () => ({ status: 0, tests }));
  // Then
  assert.equal(retry(results(['testSlow', 'Passed'])).passed, true);
  assert.equal(retry(results()).passed, false);
  assert.equal(retryFailures(results(), assert.fail).passed, false);
});

test('test_ファイル表示_失敗したファイルとテスト名だけを一度再試行する', async () => {
  // Given
  const failed = { file: 'a.js', name: 'a', result: 'Failed', failure: 'mismatch' };
  const passed = { result: 'Passed' };
  const first = new Map([['A', failed], ['B', passed]]);
  // When
  const retry = async result => {
    const calls = [];
    const outcome = await fileViewerTests(async (file, name) => {
      calls.push([file, name]);
      return file ? new Map([['A', result]]) : first;
    });
    assert.deepEqual(calls, [[undefined, undefined], ['a.js', 'a']]);
    return outcome;
  };
  // Then
  assert.deepEqual(await retry(passed), { passed: true, flaky: [{ test: 'A', failure: 'mismatch' }] });
  assert.deepEqual(await retry(failed), { passed: false, flaky: [] });
});

function event(name, type = 'test:pass', fields = {}) {
  return { type, data: { file: '/a.js', entryFile: '/a.js', name, details: {}, ...fields } };
}

test('test_ファイル表示_実行したテストがあり全件成功した場合だけ再試行なしで通す', async () => {
  // Given
  for (const [events, passed] of [[[event('one')], true], [[], false], [[event('/a.js', 'test:pass', { entryFile: undefined })], false]]) {
    // When
    const result = await fileViewerTests(() => viewerResults(events));
    // Then
    assert.deepEqual(result, { passed, flaky: [] });
  }
});

test('test_ファイル表示_再試行時のスキップや別の失敗は成功にしない', async () => {
  // Given
  const first = [event('one', 'test:fail')];
  for (const retry of [[event('one', 'test:pass', { skip: true })],
    [event('one'), event('other', 'test:fail')]]) {
    // When
    const result = await fileViewerTests(file => viewerResults(file ? retry : first));
    // Then
    assert.deepEqual(result, { passed: false, flaky: [] });
  }
});

test('test_ファイル表示_読み込みと再試行の異常終了を記録して失敗する', async t => {
  // Given
  const write = t.mock.method(process.stderr, 'write', () => true);
  const failure = event('/a.js', 'test:fail', { entryFile: undefined, details: { error: new Error('exit 1') } });
  const stderr = { type: 'test:stderr', data: { message: 'import failed' } };
  // When
  const load = fileViewerTests(() => viewerResults([stderr, failure]));
  const retry = fileViewerTests(file => viewerResults(file
    ? [event('one'), failure] : [event('one', 'test:fail')]));
  // Then
  await assert.rejects(load, /exit 1/);
  await assert.rejects(retry, /exit 1/);
  assert.equal(write.mock.calls[0].arguments[0], 'import failed');
});

test('test_ファイル表示_パスと同名のテストも一度だけ再試行する', async () => {
  // Given
  const calls = [];
  const name = '/a.js';
  // When
  const result = await fileViewerTests((file, filter) => {
    calls.push([file, filter]);
    return viewerResults([event(name, file ? 'test:pass' : 'test:fail')]);
  });
  // Then
  assert.deepEqual(calls, [[undefined, undefined], [name, name]]);
  assert.equal(result.passed, true);
  assert.equal(result.flaky.length, 1);
});
