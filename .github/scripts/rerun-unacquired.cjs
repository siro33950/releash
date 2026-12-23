const { execFileSync } = require('node:child_process');

function onlyUnacquired(api, repo, runId) {
  const failed = api(`repos/${repo}/actions/runs/${runId}/jobs?per_page=100`).jobs
    .filter(job => !['success', 'skipped'].includes(job.conclusion) && !job.name.endsWith('-required'));
  return failed.length > 0 && failed.every(job => api(`repos/${repo}/check-runs/${job.id}/annotations`)
    .some(({ message }) => message.includes('was not acquired by Runner')));
}

async function main(
  run = (...args) => execFileSync(args[0], args.slice(1), { encoding: 'utf8' }).trim(),
  sleep = () => new Promise(resolve => setTimeout(resolve, 60000)),
) {
  const api = path => JSON.parse(run('gh', 'api', path));
  const { GITHUB_REPOSITORY: repo, RUN_ID: runId } = process.env;
  const get = () => api(`repos/${repo}/actions/runs/${runId}`);
  const deadline = Date.now() + 5 * 60 * 60 * 1000;
  let current = get();
  while (current.conclusion !== 'success' && onlyUnacquired(api, repo, runId)) {
    // PR の古い run を再実行すると、同じ concurrency group の新しい run を止めてしまう
    if (current.event === 'pull_request') {
      const branch = encodeURIComponent(current.head_branch);
      const runs = api(`repos/${repo}/actions/workflows/${current.workflow_id}/runs?event=pull_request&branch=${branch}&per_page=1`).workflow_runs;
      if (runs[0]?.id !== current.id) return;
    }
    if (Date.now() >= deadline) throw new Error(`No runner was acquired for run ${runId}`);
    const attempt = current.run_attempt;
    run('gh', 'run', 'rerun', String(runId), '--failed', '--repo', repo);
    do {
      await sleep();
      current = get();
    } while (current.run_attempt === attempt || current.status !== 'completed');
  }
}

module.exports = { onlyUnacquired, main };
if (require.main === module) main().catch(error => { console.error(error); process.exitCode = 1; });
