const assert = require('node:assert/strict');
const { test } = require('node:test');
const { main } = require('./rerun-unacquired.cjs');

const unacquired = 'The job was not acquired by Runner of type hosted even after multiple attempts';

async function reruns({ results, event = 'push', latest = 7 }) {
  const previous = { ...process.env };
  Object.assign(process.env, { GITHUB_REPOSITORY: 'owner/repo', RUN_ID: '7' });
  let attempt = 1;
  const run = (...args) => {
    if (args[1] === 'run') {
      assert.deepEqual(args, ['gh', 'run', 'rerun', '7', '--failed', '--repo', 'owner/repo']);
      attempt += 1;
      return '';
    }
    const path = args.at(-1);
    const messages = results[attempt - 1];
    if (path.includes('/jobs?')) return JSON.stringify({ jobs: [
      { id: 0, name: 'plan', conclusion: 'success' },
      ...messages.map((_, id) => ({ id, name: `check ${id}`, conclusion: 'cancelled' })),
      { id: 99, name: 'macos-required', conclusion: 'failure' },
    ] });
    if (path.includes('/annotations')) return JSON.stringify([{ message: messages[Number(path.split('/').at(-2))] }]);
    if (path.includes('/workflows/')) return JSON.stringify({ workflow_runs: [{ id: latest }] });
    return JSON.stringify({
      id: 7, workflow_id: 1, event, head_branch: 'fix/a', run_attempt: attempt,
      status: 'completed', conclusion: messages.length ? 'failure' : 'success',
    });
  };
  try {
    await main(run, async () => {});
    return attempt - 1;
  } finally {
    process.env = previous;
  }
}

for (const [name, input, expected] of [
  ['割り当て失敗だけなら成功するまで再実行する', { results: [[unacquired, unacquired], [unacquired], []] }, 2],
  ['検証の失敗が混ざれば再実行しない', { results: [[unacquired, 'Process completed with exit code 1.']] }, 0],
  ['再実行後に検証が失敗すれば止める', { results: [[unacquired], ['Process completed with exit code 1.']] }, 1],
  ['PRに新しい実行があれば再実行しない', { results: [[unacquired]], event: 'pull_request', latest: 8 }, 0],
  ['PRの最新の実行は再実行する', { results: [[unacquired], []], event: 'pull_request' }, 1],
]) {
  test(`test_runner割り当て失敗_${name}`, async () => {
    // Given / When
    const count = await reruns(input);
    // Then
    assert.equal(count, expected);
  });
}
