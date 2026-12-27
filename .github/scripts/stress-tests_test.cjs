const assert = require('node:assert/strict');
const { test } = require('node:test');
const { changedTests, rustModules } = require('./stress-tests.cjs');

test('test_反復_変更されたテストを選ぶ', () => {
  // Given
  const rust = '#[test]\npub async fn a() {\n  check();\n}\n#[test]\nfn b() {}';
  const swift = 'extension Suite {\n  @MainActor func testOne() {\n    check()\n  }\n}';
  // When
  const diff = '@@ -3 +3 @@';
  // Then
  assert.deepEqual(changedTests(rust, diff, false), ['a']);
  assert.deepEqual(changedTests(swift, diff, true), ['Suite/testOne']);
  assert.deepEqual(changedTests(rust, '@@ -0,0 +1,6 @@', false), ['a', 'b']);
});

test('test_反復_補助クラスの後で冒頭の文を消したテストを選ぶ', () => {
  // Given
  const swift = 'final class Suite: XCTestCase {\n  class State {\n  }\n  func testRun() {\n  }\n}';
  // When
  const selected = changedTests(swift, '@@ -5 +4,0 @@', true);
  // Then
  assert.deepEqual(selected, ['Suite/testRun']);
});

test('test_反復_同名のテストを実行ファイルとモジュールで区別する', () => {
  // Given
  const source = 'mod one {\n  #[test]\n  fn a() {}\n}\nmod two {\n  #[test]\n  fn a() {}\n}';
  // When
  const selected = changedTests(source, '@@ -7 +7 @@', false, [{ binary: 'suite', prefix: 'root::' }]);
  // Then
  assert.deepEqual(selected, ['(binary(=suite) & test(=root::two::a))']);
});

test('test_反復_同じモジュールを取り込む全実行ファイルを選ぶ', t => {
  // Given
  const fs = require('node:fs');
  const { join } = require('node:path');
  const root = fs.mkdtempSync(join(require('node:os').tmpdir(), 'stress-'));
  t.after(() => fs.rmSync(root, { recursive: true }));
  const dir = join(root, 'tests');
  fs.mkdirSync(join(dir, 'shared'), { recursive: true });
  fs.writeFileSync(join(root, 'Cargo.toml'), '[[test]]\nname = "two"\npath = "tests/two.rs"');
  const source = '#[test]\nfn changed_case() {}\n#[cfg(any())]\n#[path = "cases.rs"]\nmod again;';
  const file = join(dir, 'shared/cases.rs');
  fs.writeFileSync(file, source);
  for (const name of ['one', 'two']) {
    fs.writeFileSync(join(dir, name + '.rs'), '#[path = "shared/cases.rs"]\nmod ' + name + '_cases;');
  }
  // When
  const selected = changedTests(source, '@@ -2 +2 @@', false, rustModules(root, 'tests').get(file));
  // Then
  assert.deepEqual(selected.sort(), ['(binary(=one) & test(=one_cases::changed_case))',
    '(binary(=two) & test(=two_cases::changed_case))']);
});
