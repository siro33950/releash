const { createHash } = require('node:crypto');

async function report({ github, context, core, tests, platform, evidence = '' }) {
  if (context.eventName !== 'push') {
    for (const { test, failure } of tests) core.warning(`再試行で通った不安定なテスト: ${test}\n${failure}`);
    return;
  }
  const runUrl = `${context.serverUrl}/${context.repo.owner}/${context.repo.repo}/actions/runs/${context.runId}`;
  const issues = await github.paginate(github.rest.issues.listForRepo, {
    ...context.repo, state: 'open', creator: 'github-actions[bot]', per_page: 100,
  });
  for (const { test, failure } of tests) {
    const marker = `<!-- ${platform.toLowerCase()}-flaky:${createHash('sha256').update(test).digest('hex')} -->`;
    const body = `${marker}\nCI の ${platform} テストで 1 回目に失敗し、再試行で通りました。\n\n`
      + `対象: \`${test}\`\ncommit: ${context.sha}\n[実行ログ](${runUrl})\n\n`
      + `失敗内容:\n\n\`\`\`text\n${failure.slice(0, 8000)}\n\`\`\`\n\n${evidence}\n`;
    const existing = issues.find(issue => !issue.pull_request && issue.body?.includes(marker));
    if (existing) {
      await github.rest.issues.createComment({ ...context.repo, issue_number: existing.number, body });
      core.info(`Updated flaky test issue #${existing.number}`);
    } else {
      const { data } = await github.rest.issues.create({
        ...context.repo, title: `[Flaky] ${test}`.slice(0, 256), body,
      });
      issues.push({ number: data.number, body });
      core.info(`Created flaky test issue #${data.number}`);
    }
  }
}

module.exports = { report };
