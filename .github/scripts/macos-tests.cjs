const { execFileSync, spawnSync } = require('node:child_process');
const { mkdirSync, writeFileSync } = require('node:fs');
const { randomUUID } = require('node:crypto');

function cases(results) {
  const tests = new Map();
  function visit(node, bundle) {
    if (node.nodeType === 'Unit test bundle') bundle = node.name;
    if (node.nodeType === 'Test Case') {
      const messages = (node.children ?? []).filter(child => child.nodeType === 'Failure Message');
      tests.set(bundle + '/' + node.nodeIdentifier, {
        result: node.result, failure: messages.map(child => child.name).join('\n') || node.result,
      });
    }
    for (const child of node.children ?? []) visit(child, bundle);
  }
  for (const root of results.testNodes) visit(root);
  return tests;
}

function retryFailures(first, retry) {
  const failed = [...first].filter(([, value]) => value.result === 'Failed');
  if (!failed.length) return { passed: false, flaky: [] };
  const { status, tests } = retry(failed.map(([name]) => '-only-testing:' + name.replace(/\(\)$/, '')));
  return retryResult(failed, tests, status);
}

function retryResult(failed, tests, status) {
  const flaky = failed.filter(([name]) => tests.get(name)?.result === 'Passed')
    .map(([test, value]) => ({ test, failure: value.failure }));
  return { passed: status === 0 && flaky.length === failed.length, flaky };
}

async function fileViewerTests(execute) {
  const first = await execute();
  const failed = [...first].filter(([, value]) => value.result === 'Failed');
  if (!failed.length) return { passed: [...first.values()].some(test => test.result === 'Passed'), flaky: [] };
  const second = new Map();
  for (const [id, { file, name }] of failed) {
    const retry = await execute(file, name);
    if (![...retry.values()].some(test => test.result === 'Failed') && retry.has(id)) {
      second.set(id, retry.get(id));
    }
  }
  return retryResult(failed, second, 0);
}

async function runViewer(file, name) {
  const { run } = require('node:test');
  const options = file ? { files: [file], testNamePatterns: [new RegExp('^' + RegExp.escape(name) + '$')] } : {};
  return viewerResults(run(options));
}

async function viewerResults(events) {
  const { basename } = require('node:path');
  const tests = new Map();
  for await (const { type, data } of events) {
    if (type === 'test:stderr') process.stderr.write(data.message);
    if (type !== 'test:fail' && type !== 'test:pass') continue;
    if (!data.entryFile) {
      if (type === 'test:fail') throw data.details.error;
      continue;
    }
    if (data.skip || data.todo) continue;
    const id = 'FileViewer/' + basename(data.file) + '/' + data.name;
    const failure = data.details.error?.stack ?? '';
    const result = type === 'test:fail' ? 'Failed' : 'Passed';
    console.log(result, id, failure);
    tests.set(id, { file: data.file, name: data.name, result, failure });
  }
  return tests;
}

function run(kind, configuration, filters) {
  const directory = '.build/Tests-' + kind;
  const helpers = directory + '/Helpers';
  mkdirSync(helpers, { recursive: true });
  if (process.env.RELEASH_TEST_RETRY) writeFileSync(directory + '/flaky.json', '[]');
  for (const name of ['releash', 'releashd']) {
    execFileSync('xcrun', ['clang', '-x', 'c', '-', '-o', helpers + '/' + name],
      { input: 'int main(void) { return 1; }' });
  }
  const scheme = kind === 'unit' ? 'ReleashUnitTests' : 'ReleashIntegrationTests';
  const args = ['-project', 'Releash.xcodeproj', '-scheme', scheme, '-configuration', configuration,
    '-destination', 'platform=macOS', '-derivedDataPath', directory,
    '-clonedSourcePackagesDirPath', '.build/SourcePackages', '-disableAutomaticPackageResolution',
    '-skipPackagePluginValidation', 'RELEASH_HELPERS_DIR=' + helpers];
  if (kind === 'integration') args.push('-test-timeouts-enabled', 'YES', '-default-test-execution-time-allowance', '60');
  function execute(action, selected) {
    const path = directory + '/Logs/Test/' + randomUUID() + '.xcresult';
    mkdirSync(directory + '/Logs/Test', { recursive: true });
    const { status, error } = spawnSync('xcodebuild', [...args, ...selected, '-resultBundlePath', path, action], { stdio: 'inherit' });
    if (error) throw error;
    return { status, path };
  }
  function read(path) {
    return cases(JSON.parse(execFileSync('xcrun', ['xcresulttool', 'get', 'test-results', 'tests',
      '--path', path, '--compact'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })));
  }
  const first = execute('test', filters);
  if (first.status === 0) return 0;
  if (first.status !== 65 || !process.env.RELEASH_TEST_RETRY) return 1;
  const result = retryFailures(read(first.path), selected => {
    const second = execute('test-without-building', selected);
    return { status: second.status, tests: read(second.path) };
  });
  writeFileSync(directory + '/flaky.json', JSON.stringify(result.flaky));
  return result.passed ? 0 : 1;
}

if (require.main === module) {
  if (process.argv[2] === 'file-viewer') {
    fileViewerTests(runViewer).then(({ passed, flaky }) => {
      mkdirSync('../.build/Tests-unit', { recursive: true });
      writeFileSync('../.build/Tests-unit/viewer-flaky.json', JSON.stringify(flaky));
      process.exitCode = passed ? 0 : 1;
    });
  } else process.exitCode = run(process.argv[2], process.argv[3], process.argv.slice(4));
}
module.exports = { cases, retryFailures, fileViewerTests, viewerResults };
