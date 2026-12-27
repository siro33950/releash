const assert = require('node:assert/strict');
const { test } = require('node:test');
const { report } = require('./flaky-tests.cjs');

for (const scenario of ['pull_request', 'new', 'existing']) {
  test(`test_不安定なテストの記録_${scenario}`, async () => {
    // Given
    const warnings = [];
    const created = [];
    const comments = [];
    const marker = '<!-- macos-flaky:';
    const github = {
      rest: {
        issues: {
          listForRepo: 'issues',
          create: async args => { created.push(args); return { data: { number: 7 } }; },
          createComment: async args => { comments.push(args); },
        },
      },
      paginate: async () => (scenario === 'existing'
        ? [{ number: 3, body: `${marker}${require('node:crypto').createHash('sha256').update('B/T/t()').digest('hex')} -->` }]
        : []),
    };
    const context = {
      eventName: scenario === 'pull_request' ? 'pull_request' : 'push', sha: 'abc', runId: 1,
      serverUrl: 'https://github.com', repo: { owner: 'o', repo: 'r' },
    };
    const core = { warning: message => warnings.push(message), info: () => {} };
    // When
    await report({ github, context, core, tests: [{ test: 'B/T/t()', failure: 'x' }], platform: 'macOS', evidence: 'https://artifact' });
    // Then
    assert.equal(warnings.length, scenario === 'pull_request' ? 1 : 0);
    assert.equal(created.length, scenario === 'new' ? 1 : 0);
    assert.equal(comments.length, scenario === 'existing' ? 1 : 0);
    if (scenario === 'new') {
      assert.equal(created[0].title, '[Flaky] B/T/t()');
      assert.match(created[0].body, /commit: abc/);
      assert.match(created[0].body, /https:\/\/artifact/);
    }
    if (scenario === 'existing') assert.equal(comments[0].issue_number, 3);
  });
}
