const { rustCode } = require('./rust-code.cjs');

function swiftCode(source) {
  const code = source.split('');
  let index = 0;
  function mask(length) {
    const end = Math.min(index + length, source.length);
    while (index < end) {
      if (code[index] !== '\n') code[index] = ' ';
      index++;
    }
  }
  function literal(hashes, quote) {
    const end = quote + hashes;
    const escape = '\\' + hashes;
    mask(end.length);
    while (index < source.length) {
      if (source.startsWith(end, index)) return mask(end.length);
      if (source.startsWith(escape + '(', index)) {
        mask(escape.length + 1);
        expression(1);
      } else mask(source.startsWith(escape, index) ? escape.length + 1 : 1);
    }
  }
  function expression(depth) {
    const depthOfInterpolation = depth > 0;
    const tokens = /\/\/[^\n]*|\/\*|(#*)("""|")|(#+)\/|[()]/g;
    while (index < source.length) {
      tokens.lastIndex = index;
      const token = tokens.exec(source);
      if (!token) {
        index = source.length;
        return;
      }
      index = token.index;
      if (token[0] === '/*') {
        mask(2);
        let comments = 1;
        while (comments && index < source.length) {
          if (source.startsWith('/*', index)) { comments++; mask(2); }
          else if (source.startsWith('*/', index)) { comments--; mask(2); }
          else mask(1);
        }
      } else if (token[2]) literal(token[1], token[2]);
      else if (token[3]) literal(token[3], '/');
      else if (token[0].startsWith('//')) mask(token[0].length);
      else {
        index++;
        if (token[0] === '(') depth++;
        else if (depth && --depth === 0 && depthOfInterpolation) return;
      }
    }
  }
  expression(0);
  return code.join('');
}

const TEST_ATTRIBUTE = /#\s*\[\s*(?:(?:tokio|actix_web)::)?test(?:\s*\([^\]]*\))?\s*\]/;

function mergeClock(left, right) {
  if (!left || left === right) return right;
  return left === 'real' || right === 'real' ? 'real' : 'inherited';
}

function conditionClocks(group, clock) {
  const yes = mergeClock(group.yes, group.operand?.yes ?? clock);
  const no = mergeClock(group.no, group.operand?.no ?? clock);
  return group.negated ? { yes: no, no: yes } : { yes, no };
}

function operandClock(condition, token, source, index, clock) {
  if (!condition) return clock;
  const groups = condition.groups;
  const group = groups.at(-1);
  if (token === '(') {
    let previous = index - 1;
    let negated = false;
    while (previous >= condition.start) {
      if (source[previous] === '!') negated = !negated;
      else if (!/\s/.test(source[previous])) break;
      previous--;
    }
    const call = previous >= condition.start && /[\p{L}\p{N}_)\]>]/u.test(source[previous]);
    groups.push({ negated, call });
    return clock;
  }
  if (token === ')') {
    if (groups.length === 1) return clock;
    groups.pop();
    const result = conditionClocks(group, clock);
    if (!group.call && /^\s*(?:\)|&&|\|\||\{)/.test(source.slice(index + 1))) groups.at(-1).operand = result;
    return mergeClock(result.yes, result.no);
  }
  const operand = group.operand ?? { yes: clock, no: clock };
  group.operand = undefined;
  if (token === '&&') {
    group.no = mergeClock(group.no, operand.no);
    return operand.yes;
  }
  group.yes = mergeClock(group.yes, operand.yes);
  const next = mergeClock(group.no, operand.no);
  group.no = undefined;
  return next;
}

function recordImport(imports, local, target) {
  const paths = imports.get(local) ?? [];
  paths.push(target);
  imports.set(local, paths);
}

function importedPaths(imports, name) {
  const local = name.split('::').at(-1);
  const glob = name.slice(0, -local.length) + '*';
  return imports.get(name) ?? imports.get(glob)?.map(path => path.replace('*', local)) ?? [];
}

function rustCallers(calls, definitions, imports) {
  const callers = new Map();
  function definition(name, seen) {
    if (definitions.has(name)) return name;
    if (seen.has(name)) return;
    seen.add(name);
    for (const path of importedPaths(imports, name)) {
      const target = definition(path, seen);
      if (target) return target;
    }
  }
  function resolveReference({ name, scope }) {
    for (; scope; scope = scope.parent) {
      for (const path of importedPaths(scope.imports, name)) {
        const target = definition(path, new Set());
        if (target) return target;
      }
      if (scope.imports.has(name)) return;
    }
    return definition(name, new Set());
  }
  for (const { reference, owner, clock } of calls) {
    const target = resolveReference(reference);
    if (!target) continue;
    const entries = callers.get(target) ?? [];
    entries.push({ owner, clock });
    callers.set(target, entries);
  }
  return callers;
}

function rustWaitLines(source) {
  const lines = new Set();
  const functions = [];
  const calls = [];
  const tokens = /#\s*\[[^\]]*\]|\bfn\s+([\p{L}\p{N}_]+)|\b(?:else\s+if|if|while)\b|&&|\|\||[{};()]|\blet\s+(?:mut\s+)?([\p{L}\p{N}_]+)\s*=(?!=)|(?<![:\w])sleep(?:_until)?\s*(?=\((?!\s*&))|((?:[\p{L}\p{N}_]+\s*::\s*)+)?([\p{L}\p{N}_]+)\s*(?=\()|\bmod\s+([\p{L}\p{N}_]+)\s*\{|\buse\s+((?:[\p{L}\p{N}_]+\s*::\s*)*)(\{[^{};]*\}|\*|[\p{L}\p{N}_]+(?:\s+as\s+[\p{L}\p{N}_]+)?)\s*;/gu;
  let current;
  let clock;
  const parents = [];
  let blocks = [];
  let aliases = new Map();
  const modules = [];
  const scopes = [];
  const imports = new Map();
  function functionPath(qualified, name) {
    const path = [...modules];
    for (const part of qualified?.split(/\s*::\s*/) ?? []) {
      if (part === 'super') path.pop();
      else if (part === 'crate') path.length = 0;
      else if (part && part !== 'self') path.push(part);
    }
    return [...path, name].join('::');
  }
  function resolve(qualified, name) {
    if (!qualified && aliases.has(name)) return aliases.get(name);
    return { name: functionPath(qualified, name), scope: qualified ? undefined : blocks.at(-1) };
  }
  function tokioTime(qualified) {
    const path = qualified?.replace(/\s/g, '');
    const parts = path?.match(/^(?:([\p{L}\p{N}_]+)::)?time::$/u);
    if (!parts) return false;
    const local = functionPath(null, parts[1] ?? 'time');
    const expected = functionPath(null, parts[1] ? 'tokio' : 'tokio::time');
    for (let scope = blocks.at(-1); scope; scope = scope.parent) {
      if (scope.imports.has(local)) return scope.imports.get(local).includes(expected);
    }
    return imports.get(local)?.includes(expected) ?? (!parts[1] || parts[1] === 'tokio');
  }
  let test = false;
  let startPaused = false;
  for (const match of source.matchAll(tokens)) {
    const token = match[0];
    if (token.startsWith('#')) {
      if (TEST_ATTRIBUTE.test(token)) {
        test = true;
        startPaused = /\bstart_paused\s*=\s*true\b/.test(token);
      }
    } else if (match[1]) {
      parents.push({ current, clock, blocks, aliases });
      current = { name: functionPath(null, match[1]), test, waits: [] };
      functions.push(current);
      clock = startPaused ? 'paused' : 'inherited';
      blocks = [];
      aliases = new Map();
      test = startPaused = false;
    } else if (match[7]) {
      const scope = current ? blocks.at(-1)?.imports : imports;
      if (!scope) continue;
      for (const item of match[7].replace(/[{}]/g, '').split(',')) {
        const [name, alias] = item.trim().split(/\s+as\s+/);
        if (name) recordImport(scope, functionPath(null, alias ?? name), functionPath(match[6], name));
      }
    } else if (!current || match[5]) {
      if (token.endsWith('{')) {
        scopes.push({ depth: modules.length, current, clock, blocks, aliases });
        if (match[5]) modules.push(match[5]);
        current = undefined;
      } else if (token === '}' && scopes.length) {
        const scope = scopes.pop();
        modules.length = scope.depth;
        ({ current, clock, blocks, aliases } = scope);
      }
    } else if (['&&', '||', '(', ')'].includes(token)) {
      clock = operandClock(blocks.at(-1)?.condition, token, source, match.index, clock);
    } else if (/^(?:if|while|else)\b/.test(token) && !match[4]) {
      if (blocks.length) {
        blocks.at(-1).condition = {
          start: match.index + token.length, groups: [{}],
          outerClock: token.startsWith('else') ? clock : undefined,
        };
      }
    } else if (token === '{') {
      const parent = blocks.at(-1);
      const condition = parent?.condition;
      let previous = match.index - 1;
      while (previous >= 0 && /\s/.test(source[previous])) previous--;
      const preceding = source[previous];
      const assignment = preceding === '=' && !/[=!<>]/.test(source[previous - 1]);
      const body = condition && condition.groups.length === 1 && previous >= condition.start && !/[=!<>|&+\-*/%^(,]/.test(preceding);
      const closure = condition && preceding === '|' && (source[previous - 1] !== '|'
        || /(?:[(,=]|\bmove)\s*\|\|$/.test(source.slice(condition.start, previous + 1)));
      const standalone = condition ? !body && !closure : /[;{}]/.test(preceding) || assignment;
      let restoreClock = clock;
      if (body) {
        const result = conditionClocks(condition.groups[0], clock);
        restoreClock = condition.outerClock ?? mergeClock(result.yes, result.no);
        clock = result.yes;
      }
      blocks.push({ clock: restoreClock, aliases, standalone, imports: new Map(), parent });
      aliases = new Map(aliases);
      if (body) {
        if (condition.binding) aliases.set(condition.binding, null);
        parent.condition = undefined;
      }
    } else if (token === '}') {
      const outer = blocks.pop();
      if (!blocks.length) {
        ({ current, clock, blocks, aliases } = parents.pop());
      } else {
        if (!outer.standalone && clock !== 'real') clock = outer.clock;
        aliases = outer.aliases;
      }
    } else if (match[2]) {
      const block = blocks.at(-1);
      if (block?.condition) block.condition.binding = match[2];
      else if (block) block.binding = { name: match[2], start: match.index + token.length };
    } else if (token === ';') {
      const block = blocks.at(-1);
      if (!block?.binding) continue;
      const { name, start } = block.binding;
      block.binding = undefined;
      let value = source.slice(start, match.index).trim();
      while ((value.startsWith('(') && value.endsWith(')'))
        || (value.startsWith('{') && value.endsWith('}'))) {
        value = value.slice(1, -1).trim();
      }
      const target = value.match(/^((?:[\p{L}\p{N}_]+\s*::\s*)+)?([\p{L}\p{N}_]+)$/u);
      aliases.set(name, target ? resolve(target[1], target[2]) : null);
    } else if ((match[4] === 'pause' || match[4] === 'resume') && tokioTime(match[3])) {
      clock = match[4] === 'pause' ? 'paused' : 'real';
    } else if (match[4] && !/\b(?:thread\s*::\s*sleep|time\s*::\s*sleep(?:_until)?)\s*$/.test(token)) {
      const reference = resolve(match[3], match[4]);
      if (reference) calls.push({ reference, owner: current, clock });
    } else {
      const line = source.slice(0, match.index).split('\n').length;
      if (/\bthread\s*::\s*sleep\s*$/.test(token) || clock === 'real') lines.add(line);
      else if (clock === 'inherited') current.waits.push(line);
    }
  }
  const definitions = new Set(functions.map(fn => fn.name));
  const callers = rustCallers(calls, definitions, imports);
  const virtual = new Set();
  let size;
  do {
    size = virtual.size;
    for (const fn of functions) {
      const calls = callers.get(fn.name);
      if (!fn.test && calls?.every(call => call.clock === 'paused'
        || (call.clock === 'inherited' && virtual.has(call.owner)))) virtual.add(fn);
    }
  } while (virtual.size !== size);
  for (const fn of functions) {
    if (!virtual.has(fn)) for (const line of fn.waits) lines.add(line);
  }
  return lines;
}

function stabilityErrors(path, source) {
  const errors = [];
  const rustUnit = /\/src\/.*(?:_test|test_helpers)\.rs$/.test(path);
  const rustTest = rustUnit || /\/src\/.*(?:_acceptance|test_support)\.rs$/.test(path) || /\/(?:tests|behavior|test_support)\/.*\.rs$/.test(path);
  const swift = path.startsWith('clients/macos/Tests/Unit/');
  const js = /(?:\.test\.js|_test\.cjs)$/.test(path);
  const python = path.endsWith('_test.py');
  if (!rustTest && !swift && !js && !python) return errors;
  if (rustTest) {
    source = rustCode(source);
    for (const match of source.matchAll(/\bHttpClient\s*::\s*plaintext\s*\(/g)) {
      errors.push(path + ':' + source.slice(0, match.index).split('\n').length
        + ': テストの HTTP client は HTTP/2 を使ってください');
    }
  }
  if (swift) source = swiftCode(source);
  const waitsInRust = rustUnit && rustWaitLines(source);
  for (const [index, line] of source.split('\n').entries()) {
    const location = path + ':' + (index + 1);
    const waits = rustUnit && waitsInRust.has(index + 1)
      || swift && /\b(?:sleep|usleep|asyncAfter)\s*\(/.test(line)
      || js && /\bsetTimeout\s*\(/.test(line)
      || python && /\bsleep\s*\(/.test(line);
    if (waits) errors.push(location + ': 単体テストで実時間の経過を待たないでください');
  }
  return errors;
}

module.exports = { stabilityErrors, TEST_ATTRIBUTE };
