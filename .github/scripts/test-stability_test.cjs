const assert = require('node:assert/strict');
const { test } = require('node:test');
const { stabilityErrors } = require('./test-stability.cjs');

test('test_時間の規約_仮想時計の効く範囲だけ待てる', () => {
  // Given
  const rust = [
    '#[tokio::test(start_paused = true)]', 'async fn test_a() { tokio::time::sleep(d).await; }',
    '#[tokio::test]', 'async fn test_b() { tokio::time::sleep(d).await; }',
    '#[tokio::test(start_paused = true)]', 'async fn test_c() { std::thread::sleep(d); }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', rust.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['4', '6']);
  assert.equal(stabilityErrors('clients/macos/Tests/Unit/A.swift', 'try await Task.sleep(for: d)').length, 1);
});

test('test_HTTPの規約_テスト補助でもHTTP1を拒む', () => {
  // Given
  const call = 'HttpClient::plaintext()';
  // When
  const errors = stabilityErrors('server/src/test_support/client.rs', call);
  // Then
  assert.equal(errors.length, 1);
  assert.equal(stabilityErrors('clients/cli/src/daemon.rs', call).length, 0);
});

test('test_時間の規約_補助関数の待機と期限までの待機を検出する', () => {
  // Given
  const source = [
    '#[tokio::test(start_paused = true)]', 'async fn test_a() { sleep_until(d).await; }',
    'async fn helper() { tokio::time::sleep(d).await; }',
    '#[tokio::test]', 'async fn test_b() { tokio::time::sleep_until(d).await; }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['3', '5']);
  assert.equal(stabilityErrors('server/src/test_helpers.rs', source[2]).length, 1);
});

test('test_時間の規約_Swiftのコメントや文字列を除いて行番号を保つ', () => {
  // Given
  const source = [
    '// Task.sleep(for: d)', '/* outer /* sleep(1) */ usleep(1) */',
    'let s = #"say "sleep(1)""#', 'Task.sleep(for: d) // usleep(1)',
  ].join('\n');
  // When
  const errors = stabilityErrors('clients/macos/Tests/Unit/A.swift', source);
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['4']);
});

test('test_HTTPの規約_受け入れテスト補助と統合テスト補助も検出する', () => {
  // Given
  for (const file of ['client_api_acceptance', 'integration_test_support', 'workflow/test_support']) {
    // When
    const errors = stabilityErrors('server/src/' + file + '.rs', 'HttpClient::plaintext()');
    // Then
    assert.equal(errors.length, 1);
  }
});

test('test_時間の規約_改行を挟む補助関数の呼び出しを仮想時計と区別する', () => {
  // Given
  const source = [
    '#[tokio::test(', '  start_paused = true', ')]', 'async fn test_a() { time::sleep(d).await; }',
    'impl Gateway for Fake {', '  async fn wait() { tokio::time::sleep', '    (d).await; }', '}',
    'async fn helper() { time::sleep(d).await; time::pause(); }',
  ];
  // When
  const errors = stabilityErrors('server/src/test_helpers.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['6', '9']);
});

test('test_時間の規約_仮想時計からだけ呼ぶ補助関数を許す', () => {
  // Given
  const path = 'server/src/a_test.rs';
  const source = 'async fn helper() { time::sleep(d).await; }\nasync fn nested() { helper().await; }\n'
    + '#[tokio::test(start_paused = true)] async fn test_停止() { nested().await; }';
  // When
  const mixed = source + '\n#[tokio::test] async fn test_b() { nested().await; }';
  // Then
  assert.deepEqual(stabilityErrors(path, source), []);
  assert.equal(stabilityErrors(path, mixed).length, 1);
});

test('test_時間の規約_Swift文字列の補間で実行される待機だけを検出する', () => {
  // Given
  const source = [
    '"\\(String(describing: try? await Task.sleep(for: d)))"',
    '#"\\#(sleep(1))"#', '"\\\\(sleep(1))"', '"\\(label("sleep(1)"))"',
  ].join('\n');
  // When
  const errors = stabilityErrors('clients/macos/Tests/Unit/A.swift', source);
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['1', '2']);
});

test('test_時間の規約_cfg付きの補助関数は呼び出し時の時計で判定する', () => {
  // Given
  const path = 'server/src/a_test.rs';
  const helper = '#[cfg(test)]\nasync fn helper() { tokio::time::sleep(d).await; }';
  const paused = '#[tokio::test(start_paused = true)] async fn first() { helper().await; }';
  const manual = '#[tokio::test] async fn second() { tokio::time::pause(); helper().await; }';
  const real = '#[tokio::test] async fn third() { helper().await; }';
  // When
  const virtualOnly = stabilityErrors(path, [paused, helper, manual].join('\n'));
  const mixed = stabilityErrors(path, [paused, helper, manual, real].join('\n'));
  // Then
  assert.deepEqual(virtualOnly, []);
  assert.deepEqual(mixed.map(error => error.split(':')[1]), ['3']);
});

test('test_時間の規約_正規表現内の文字を無視して後続の待機を検出する', () => {
  // Given
  const source = [
    'let rendered = "\\(String(describing: #/sleep(1)/#))"',
    'let pattern = #/"/#',
    'try await Task.sleep(for: d)',
  ].join('\n');
  // When
  const errors = stabilityErrors('clients/macos/Tests/Unit/A.swift', source);
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['3']);
});

test('test_時間の規約_再開後と条件付き停止後の補助呼び出しで実時間待機を検出する', () => {
  // Given
  const helper = 'async fn helper() { tokio::time::sleep(d).await; }';
  for (const caller of [
    '#[tokio::test(start_paused = true)] async fn a() { tokio::time::resume(); helper().await; }',
    '#[tokio::test] async fn a() { if enabled { time::pause(); } helper().await; }',
  ]) {
    // When
    const errors = stabilityErrors('server/src/a_test.rs', [helper, caller].join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), ['1']);
  }
});

test('test_時間の規約_補助関数を代入した変数からの呼び出しも判定する', () => {
  // Given
  const path = 'server/src/a_test.rs';
  const source = 'async fn helper() { time::sleep(d).await; }\n'
    + '#[tokio::test(start_paused = true)] async fn a() { helper().await; }\n';
  for (const binding of ['let run = helper;', 'let mut run = helper;', 'let helper = other; let run = self::helper;']) {
    const caller = source + '#[tokio::test] async fn b() { ' + binding;
    // When
    const real = stabilityErrors(path, caller + ' run().await; }');
    const paused = stabilityErrors(path, caller + ' time::pause(); run().await; }');
    // Then
    assert.deepEqual(real.map(error => error.split(':')[1]), ['1'], binding);
    assert.deepEqual(paused, [], binding);
  }
});

test('test_時間の規約_文字列とコメントの括弧やローカル関数の後も外側の待機を検出する', () => {
  // Given
  for (const statement of ['let s = "}";', '/* } */', '// }', 'fn local() {}']) {
    const source = ['#[test]', 'fn a() {', statement, 'std::thread::sleep(d);', '}'];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), ['4'], statement);
  }
});

test('test_時間の規約_無条件のブロックで止めた時計は外でも停止している', () => {
  // Given
  const source = [
    '#[tokio::test] async fn a() {',
    '  { tokio::time::pause(); }',
    '  tokio::time::sleep(d).await;',
    '  helper().await;',
    '}',
    'async fn helper() { time::sleep(d).await; }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors, []);
});

test('test_時間の規約_同名の変数があってもモジュールの関数と再束縛を区別する', () => {
  // Given
  const source = 'async fn helper() { time::sleep(d).await; }\n'
    + '#[tokio::test(start_paused = true)] async fn a() { helper().await; }\n'
    + '#[tokio::test] async fn b() { ';
  const path = 'server/src/a_test.rs';
  // When
  const direct = stabilityErrors(path, source + 'let helper = other; self::helper().await; }');
  const shadow = stabilityErrors(path, source + 'let run = helper; let run = || {}; run(); }');
  // Then
  assert.deepEqual(direct.map(error => error.split(':')[1]), ['1']);
  assert.deepEqual(shadow, []);
});

test('test_時間の規約_条件式のブロックや短絡評価で停止を確定しない', () => {
  // Given
  for (const branch of [
    'if { false } { tokio::time::pause(); }',
    'if true {} else if { tokio::time::pause(); false } {}',
    'while { false } { tokio::time::pause(); }',
    'let _ = false && 0 == { tokio::time::pause(); 0 };',
    'let _ = true || 0 != { tokio::time::pause(); 0 };',
    'let _ = false && 0 <= { tokio::time::pause(); 0 };',
    'let _ = true || 0 >= { tokio::time::pause(); 0 };',
    'if !{ true } { tokio::time::pause(); }',
    'if false && 0 == { 0 } { tokio::time::pause(); }',
    'if false && 0 == { tokio::time::pause(); 0 } {}',
    'let mut flag = false; if false && (flag = { time::pause(); true }) == () {}',
    'let mut flag = false; if true || (flag = { time::pause(); true }) == () {}',
  ]) {
    const source = ['#[tokio::test] async fn t() {', branch, 'time::sleep(d).await;', '}'];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), ['3'], branch);
  }
});

test('test_時間の規約_初期化式は元の束縛を使い同名のクロージャーは補助関数を隠す', () => {
  // Given
  const source = 'async fn helper() { time::sleep(d).await; }\n'
    + '#[tokio::test(start_paused = true)] async fn a() { helper().await; }\n'
    + '#[tokio::test] async fn b() { ';
  for (const [body, expected] of [
    ['let run = helper; let run = run().await;', ['1']],
    ['let helper = { helper }; helper().await;', ['1']],
    ['if let helper = Some(()) { let _ = helper; }; helper().await;', ['1']],
    ['if let helper = Some(|| {}) { helper(); }', []],
    ['let run = helper; let run = (run); run().await;', ['1']],
    ['let helper = other; let helper = || {}; helper();', []],
  ]) {
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source + body + ' }');
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), expected, body);
  }
});

test('test_時間の規約_条件式自体で止めた時計は分岐後も停止している', () => {
  // Given
  for (const statement of [
    'if { tokio::time::pause(); false } {}',
    'while { tokio::time::pause(); false } {}',
    'if let Some(()) = { tokio::time::pause(); None::<()> } {}',
    'if let Some(()) = { tokio::time::pause(); Some(()) } {}',
  ]) {
    const source = ['#[tokio::test] async fn t() {', statement, 'time::sleep(d).await;', '}'];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors, [], statement);
  }
});

test('test_時間の規約_文字とraw文字列の比較後に別のブロックで時計を止められる', () => {
  // Given
  for (const condition of ["c == 'a'", 's == r"x"', 's == br#"x"#']) {
    const source = [
      '#[tokio::test] async fn t() {', 'if ' + condition + ' {}',
      'let v = { time::pause(); 1 };', 'time::sleep(d).await;', '}',
    ];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors, [], condition);
  }
});

test('test_時間の規約_同名のローカル変数があっても親モジュールの待機を検出する', () => {
  // Given
  const source = [
    'async fn helper() { time::sleep(d).await; }',
    'mod tests {',
    '#[tokio::test(start_paused = true)] async fn a() { super::helper().await; }',
    '#[tokio::test] async fn b() { let helper = || {}; super::helper().await; }',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['1']);
});

test('test_時間の規約_else_ifの条件で止めた時計は本体だけに引き継ぐ', () => {
  // Given
  const source = [
    '#[tokio::test] async fn t() {',
    '  if enabled {} else if { time::pause(); true } {',
    '    time::sleep(d).await;',
    '  }',
    '  time::sleep(d).await;',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['5']);
});

test('test_時間の規約_親の関数を変数から呼んでも子の同名関数の時計を変えない', () => {
  // Given
  const source = [
    'async fn helper() { time::sleep(d).await; }',
    'mod child {',
    '  async fn helper() { time::sleep(d).await; }',
    '  #[tokio::test(start_paused = true)] async fn a() { helper().await; }',
    '  #[tokio::test] async fn b() { let run = super::helper; run().await; }',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['1']);
});

test('test_時間の規約_別のモジュールの親関数を直接呼んでも同名関数の時計を変えない', () => {
  // Given
  const source = [
    'mod first {',
    '  async fn helper() { time::sleep(d).await; }',
    '  #[tokio::test(start_paused = true)] async fn a() { helper().await; }',
    '}',
    'mod second {',
    '  async fn helper() {}',
    '  mod child {',
    '    #[tokio::test] async fn b() { let helper = || {}; super::helper().await; }',
    '  }',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors, []);
});

test('test_時間の規約_関数内のモジュールを抜けても外側の時計を検査する', () => {
  // Given
  const source = [
    '#[tokio::test] async fn a() {',
    '  mod inner {}',
    '}',
    '#[tokio::test(start_paused = true)] async fn b() {',
    '  mod local { pub async fn helper() { time::sleep(d).await; } }',
    '  local::helper().await;',
    '  time::resume();',
    '  time::sleep(d).await;',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['8']);
});

test('test_時間の規約_親から取り込んだ関数を呼ぶ全テストの時計を調べる', () => {
  // Given
  for (const item of ['*', 'helper']) {
    const helper = 'async fn helper() { time::sleep(d).await; }';
    const child = 'mod child { use super::' + item + '; ';
    const paused = '#[tokio::test(start_paused = true)] async fn a() { helper().await; }';
    const real = '#[tokio::test] async fn b() { helper().await; }';
    // When
    const virtual = stabilityErrors('server/src/a_test.rs', [helper, child, paused, '}'].join('\n'));
    const mixed = stabilityErrors('server/src/a_test.rs', [helper, paused, child, real, '}'].join('\n'));
    // Then
    assert.deepEqual(virtual, [], item);
    assert.deepEqual(mixed.map(error => error.split(':')[1]), ['1'], item);
  }
});

test('test_時間の規約_修飾された補助関数を定義したモジュールに結び付ける', () => {
  // Given
  for (const path of ['child::helper', 'crate::child::helper', 'super::super::child::helper']) {
    const nested = path !== 'child::helper';
    const helper = 'mod child { pub async fn helper() { time::sleep(d).await; } }';
    const source = [
      helper,
      nested ? 'mod a { mod b {' : '',
      '#[tokio::test(start_paused = true)] async fn p() { ' + path + '().await; }',
      nested ? '}}' : '',
    ].join('\n');
    // When
    const virtual = stabilityErrors('server/src/a_test.rs', source);
    const mixed = stabilityErrors('server/src/a_test.rs', source
      + '\n#[tokio::test] async fn r() { let run = child::helper; run().await; }');
    // Then
    assert.deepEqual(virtual, [], path);
    assert.deepEqual(mixed.map(error => error.split(':')[1]), ['1'], path);
  }
});

test('test_時間の規約_短絡評価の右辺が必要な経路だけ時計の停止を引き継ぐ', () => {
  // Given
  const pause = '(flag = { time::pause(); true }) == ()';
  for (const [condition, expected] of [
    ['enabled && ' + pause, ['4']],
    ['(enabled && ' + pause + ')', ['4']],
    ['enabled || ' + pause, ['3', '4']],
    ['(false && true) == (' + pause + ')', []],
  ]) {
    const source = [
      '#[tokio::test] async fn t() { let mut flag = false;',
      'if ' + condition + ' {',
      '  time::sleep(d).await;',
      '} time::sleep(d).await;',
      '}',
    ];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), expected, condition);
  }
});

test('test_時間の規約_同じ補助関数へのモジュール内外の呼び出しを合わせて判定する', () => {
  // Given
  const source = [
    'mod helpers {',
    '  pub(super) async fn wait() { tokio::time::sleep(d).await; }',
    '  #[tokio::test(start_paused = true)] async fn p() { wait().await; }',
    '}',
    '#[tokio::test] async fn r() { helpers::wait().await; }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['2']);
});

test('test_時間の規約_関数内の取り込みはブロック全体で有効でローカル変数が優先する', () => {
  // Given
  for (const item of ['helper', '*', 'helper as run']) {
    const name = item === 'helper as run' ? 'run' : 'helper';
    const source = [
      'async fn helper() { time::sleep(d).await; }',
      'mod child {',
      '  #[tokio::test(start_paused = true)] async fn a() { use super::' + item + '; ' + name + '().await; }',
      '  #[tokio::test] async fn b() { let ' + name + ' = || {}; use super::' + item + '; ' + name + '(); }',
    ];
    // When
    const virtual = stabilityErrors('server/src/a_test.rs', [...source, '}'].join('\n'));
    const mixed = stabilityErrors('server/src/a_test.rs', [...source,
      '  #[tokio::test] async fn c() { ' + name + '().await; use super::' + item + '; }',
      '}'].join('\n'));
    // Then
    assert.deepEqual(virtual, [], item);
    assert.deepEqual(mixed.map(error => error.split(':')[1]), ['1'], item);
  }
});

test('test_時間の規約_名前付きモジュールの取り込みと別名から実時間の呼び出しをたどる', () => {
  // Given
  for (const [path, name] of [
    ['support::wait', 'wait'], ['self::support::wait', 'wait'], ['support::*', 'wait'],
    ['support::wait as run', 'run'],
  ]) {
    const source = [
      'mod support { pub async fn wait() { time::sleep(d).await; } }',
      'use ' + path + ';',
      '#[tokio::test(start_paused = true)] async fn a() { support::wait().await; }',
      '#[tokio::test] async fn b() { ' + name + '().await; }',
    ];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]), ['1'], path);
  }
});

test('test_時間の規約_再エクスポートした補助関数への呼び出しを集計する', () => {
  // Given
  const source = [
    'async fn helper() { time::sleep(d).await; }',
    'mod middle { pub(super) use super::helper;',
    '  #[tokio::test(start_paused = true)] async fn a() { helper().await; }',
    '  mod inner { use super::helper;',
    '    #[tokio::test] async fn b() { helper().await; }',
    '  }',
    '}',
  ];
  const mixed = source.join('\n');
  const paused = mixed.replace('#[tokio::test]', '#[tokio::test(start_paused = true)]');
  // When
  const errors = stabilityErrors('server/src/a_test.rs', mixed);
  const virtual = stabilityErrors('server/src/a_test.rs', paused);
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['1']);
  assert.deepEqual(virtual, []);
});

test('test_時間の規約_別名や修飾があっても時計操作と待機を認識する', () => {
  // Given
  const source = [
    'use tokio as runtime; use std as system;',
    '#[tokio::test] async fn t() {',
    '  runtime::time::sleep(d).await;',
    '  runtime::time::pause(); runtime::time::sleep_until(d).await;',
    '  system::thread::sleep(d);',
    '}',
    '#[actix_web::test] async fn a() { actix_rt::time::sleep(d).await; }',
    '#[test] fn b() { crate::time::sleep(d); }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['3', '5', '7', '8']);
});

test('test_時間の規約_短絡で停止を飛ばせる経路では次のオペランドや本体の待機を検出する', () => {
  // Given
  const pause = '{ time::pause(); true }';
  const wait = '{ time::sleep(d).await; true }';
  for (const condition of [
    '(enabled || ' + pause + ') && ' + wait,
    'enabled && ' + pause + ' || ' + wait,
    '!(false && ' + pause + ')',
    '!!(enabled || ' + pause + ')',
    'v.iter().any(|x| { time::pause(); true })',
    'v.unwrap_or_else(|| { time::pause(); true })',
  ]) {
    const source = ['#[tokio::test] async fn t() {', 'if ' + condition + ' {',
      '  time::sleep(d).await;', '}', 'time::sleep(d).await;', '}'];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors.map(error => error.split(':')[1]),
      condition.includes(wait) ? ['2', '3', '5'] : ['3', '5'], condition);
  }
});

test('test_時間の規約_関数の戻り値から引数の短絡評価の結果を決めない', () => {
  // Given
  const source = [
    'fn invert(value: bool) -> bool { !value }',
    '#[tokio::test] async fn a() {',
    '  if invert(!(enabled || { time::pause(); true })) {',
    '    time::sleep(d).await;',
    '  }',
    '}',
    '#[tokio::test] async fn b() {',
    '  if invert(enabled || { time::pause(); true }) ||',
    '    { time::sleep(d).await; false } {}',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['4', '9']);
});

test('test_時間の規約_ブロックで明示的に取り込んだ関数を同名の別関数と区別する', () => {
  // Given
  for (const parent of ['fn noop() {} use self::{noop as helper};', 'use external::helper;']) {
    const source = [
      parent,
      'mod child {',
      '  async fn helper() { time::sleep(d).await; }',
      '  #[tokio::test(start_paused = true)] async fn a() { helper().await; }',
      '  #[tokio::test] async fn b() { use super::helper; helper(); }',
      '}',
    ];
    // When
    const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
    // Then
    assert.deepEqual(errors, [], parent);
  }
});

test('test_時間の規約_Tokio以外の同名関数は時計を停止も再開もしない', () => {
  // Given
  const source = [
    'mod fixture { pub mod time { pub fn pause() {} pub fn resume() {} } }',
    '#[tokio::test] async fn a() { fixture::time::pause();',
    '  tokio::time::sleep(d).await; }',
    '#[tokio::test(start_paused = true)] async fn b() { fixture::time::resume();',
    '  tokio::time::sleep(d).await; }',
    '#[tokio::test] async fn c() { use fixture::time; time::pause();',
    '  tokio::time::sleep(d).await; }',
    '#[tokio::test] async fn d() { use tokio as runtime; runtime::time::pause();',
    '  tokio::time::sleep(d).await; }',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['3', '7']);
});

test('test_時間の規約_波括弧で取り込んだ別名から実時間の呼び出しをたどる', () => {
  // Given
  const source = [
    'async fn helper() { time::sleep(d).await; }',
    '#[tokio::test(start_paused = true)] async fn a() { helper().await; }',
    'mod child { use super::{helper as run};',
    '  #[tokio::test] async fn b() { run().await; }',
    '}',
  ];
  // When
  const errors = stabilityErrors('server/src/a_test.rs', source.join('\\n'));
  // Then
  assert.deepEqual(errors.map(error => error.split(':')[1]), ['1']);
});
