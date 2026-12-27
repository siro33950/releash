const { execFileSync, spawnSync } = require('node:child_process');
const { dirname, join, basename } = require('node:path');
const { readFileSync, existsSync, readdirSync } = require('node:fs');
const { Worker, isMainThread } = require('node:worker_threads');

function rustModules(root, kind) {
  const modules = new Map();
  const visiting = new Set();
  function visit(path, binary, prefix, directory) {
    if (visiting.has(path) || !existsSync(path)) return;
    const entries = modules.get(path) ?? [];
    if (entries.some(entry => entry.binary === binary && entry.prefix === prefix)) return;
    entries.push({ binary, prefix });
    modules.set(path, entries);
    visiting.add(path);
    const code = readFileSync(path, 'utf8');
    for (const [, attrs, name] of code.matchAll(/^((?:[ \t]*#\[[^\n]+\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;/gm)) {
      const explicit = attrs.match(/#\[path\s*=\s*"([^"]+)"/)?.[1];
      const child = join(directory, name);
      const file = explicit ? join(dirname(path), explicit)
        : existsSync(child + '.rs') ? child + '.rs' : join(child, 'mod.rs');
      visit(file, binary, prefix + name + '::', explicit ? dirname(file) : child);
    }
    visiting.delete(path);
  }
  const directory = join(root, kind);
  if (kind === 'src') {
    const binary = root === 'server' ? 'releashd' : 'releash';
    visit(join(directory, 'lib.rs'), binary, '', directory);
    const entry = root === 'server' ? 'bin/backend.rs' : 'main.rs';
    visit(join(directory, entry), binary, '', dirname(join(directory, entry)));
  } else {
    if (kind === 'tests') {
      for (const file of readdirSync(directory).filter(f => f.endsWith('.rs'))) {
        visit(join(directory, file), basename(file, '.rs'), '', directory);
      }
    }
    for (const section of readFileSync(join(root, 'Cargo.toml'), 'utf8').split('[[test]]').slice(1)) {
      const file = section.match(/^path = "([^"]+)"/m)?.[1];
      if (file?.startsWith(kind + '/')) {
        visit(join(root, file), section.match(/^name = "([^"]+)"/m)[1], '', join(root, dirname(file)));
      }
    }
  }
  return modules;
}

function changedTests(source, patch, swift, rust) {
  const ranges = [...patch.matchAll(/^@@ .*? \+(\d+)(?:,(\d+))? @@/gm)]
    .map(([, start, count]) => [Number(start), Number(start) + Number(count ?? 1)]);
  const lines = source.split('\n');
  const scopes = [];
  let attribute;
  const names = [];
  for (const [index, line] of lines.entries()) {
    const type = swift ? line.match(/^(\s*)(?:(?:@\w+|final|private)\s+)*(?:class|extension)\s+(\w+)/)
      : line.match(/^(\s*)(?:pub(?:\(\w+\))?\s+)?mod\s+(\w+)\s*\{/);
    if (type && !line.trimEnd().endsWith('}')) scopes.push({ indent: type[1], name: type[2] });
    if (scopes.length && line.startsWith(scopes.at(-1).indent + '}')) scopes.pop();
    if (/^\s*#\[(?:tokio::)?test\b/.test(line)) attribute = index;
    const declaration = swift ? line.match(/^(\s*)(?:@MainActor\s+)?func (test[^(]*)\(/)
      : line.match(/^(\s*)(?:pub(?:\(\w+\))?\s+)?(?:async\s+)?fn ([^\s(]+)\s*\(/);
    if (!declaration || (!swift && attribute === undefined)) continue;
    const [, indent, name] = declaration;
    const first = (attribute ?? index) + 1;
    attribute = undefined;
    let end = index;
    if (!line.endsWith('}')) {
      while (end < lines.length && !lines[end].startsWith(indent + '}')) end++;
    }
    if (ranges.some(([a, b]) => a === b ? a >= first && a < end + 1 : a <= end + 1 && b > first)) {
      if (swift) names.push(scopes.at(-1)?.name + '/' + name);
      else {
        const full = [...scopes.map(scope => scope.name), name].join('::');
        if (!rust) names.push(full);
        else for (const { binary, prefix } of rust) {
          names.push('(binary(=' + binary + ') & test(=' + prefix + full + '))');
        }
      }
    }
  }
  return names;
}

function select(base, platform) {
  const git = (...args) => execFileSync('git', ['diff', ...args], { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 });
  const groups = new Map();
  const modules = new Map();
  for (const path of git('--name-only', '-z', '--diff-filter=ACMR', base, 'HEAD').split('\0')) {
    const mac = path.startsWith('clients/macos/');
    const cliMac = /^clients\/cli\/(tests|behavior)\//.test(path);
    if (mac !== (platform === 'macos') && !cliMac) continue;
    if (/^\.github\/scripts\/.*_test\.(py|cjs)$|^clients\/macos\/FileViewer\/.*\.test\.js$/.test(path)) {
      groups.set(path, [path]);
      continue;
    }
    const match = path.match(/^(server|clients\/cli|clients\/macos)\/(src|tests|behavior|Tests\/Unit|Tests\/Integration|UITests)\/.*\.(rs|swift)$/);
    if (!match) continue;
    const key = match[1] + '/' + match[2];
    if (!mac && !modules.has(key)) modules.set(key, rustModules(match[1], match[2]));
    const rust = modules.get(key)?.get(path);
    const names = changedTests(readFileSync(path, 'utf8'), git('-U0', base, 'HEAD', '--', path), mac, rust);
    if (!mac && names.length && !rust) throw new Error('テストのモジュールが見つかりません: ' + path);
    if (names.length) groups.set(key, [...groups.get(key) ?? [], ...names]);
  }
  return groups;
}

function run(groups) {
  function execute(command, args, cwd) {
    const result = spawnSync(command, args, { cwd, stdio: 'inherit' });
    if (result.status !== 0) {
      console.log('::warning::負荷をかけた反復で失敗しました。実行ログを確認してください。');
      process.exitCode = 1;
    }
  }
  if ([...groups.keys()].some(key => key.includes('/Tests/') || key.endsWith('.js'))) {
    execute('./nx', ['run', 'macos:prepare']);
  }
  if (groups.has('clients/cli/behavior')) execute('./nx', ['run-many', '-t', 'build', '-p', 'server', 'cli']);
  const load = new Worker(__filename);
  try {
    for (let iteration = 1; iteration <= 2; iteration++) {
      for (const [key, names] of groups) {
        console.log('反復', iteration, key, names);
        if (key.endsWith('.py')) execute('python3', names);
        else if (key.endsWith('.js') || key.endsWith('.cjs')) execute('node', ['--test', ...names]);
        else if (key.endsWith('/UITests')) {
          execute('./nx', ['run', 'macos:e2e', '--host', ...names.map(name => '--test=ReleashUITests/' + name)]);
        } else if (key.startsWith('clients/macos/')) {
          const kind = key.split('/').at(-1);
          execute('node', ['../../.github/scripts/macos-tests.cjs', kind.toLowerCase(), 'Debug',
            ...names.map(name => '-only-testing:Releash' + kind + 'Tests/' + name)], 'clients/macos');
        } else {
          const targets = key.endsWith('/src') ? ['--lib', '--bins']
            : key.endsWith('/behavior') ? ['--features', 'behavior-test', '--test', 'behavior_*'] : ['--test', '*'];
          for (let start = 0; start < names.length; start += 200) {
            execute('cargo', ['nextest', 'run', '--locked', '-p', key.startsWith('server/') ? 'releashd' : 'releash',
              ...targets, '--no-fail-fast', '--retries', '0', '--no-tests', 'pass', '-E',
              names.slice(start, start + 200).join(' | ')]);
          }
        }
      }
    }
  } finally {
    load.terminate();
  }
}

if (!isMainThread) {
  for (;;) Math.sqrt(Math.random());
} else if (require.main === module) {
  run(select(process.env.BASE_SHA, process.argv[2]));
}
module.exports = { changedTests, rustModules };
