# テスト 規約

## 種類

種類は、何をモックに差し替えるかと、どう操作するかで決める。サーバ、CLI、macOS のどれにも同じ定義を使う。
置き場所は種類ごとに分け、置き場所から種類が決まるようにする。
Nx の `test` target は単体と統合を実行する。振る舞いは、macOS は `e2e` target、CLI は `test-behavior` target で実行する。

| 種類 | 確かめ方 |
|---|---|
| 単体 | 対象の依存をモックに差し替えて確かめる |
| 統合 | テスト対象のプロセスの中はモックにせず、プロセスの外だけをモックに差し替えて確かめる |
| 振る舞い | 全部を実際に起動し、ユーザと同じ操作で確かめる。macOS は XCUITest、CLI はコマンドの実行で操作する |

プロセスの中と外は次のように分ける。

| 区分 | 対象 |
|---|---|
| 中（統合でもモックにしない） | SQLite、ファイル、tempdir 上の git リポジトリ、PTY と tmux |
| 外（統合ではモックにする） | 別のプロセス（サーバから見た `releash`、CLI から見た `releashd`、macOS から見た `releashd` と同梱の `releash`）、GitHub API、provider CLI |

別のプロセスを起動するテストのうち、ユーザと同じ操作をしないものは、統合にも振る舞いにも置かない。

## 書かないテスト

- 削除済み機能が存在しないことを確かめるテスト
- 定数の値を確かめるテスト
- 単体テストで証明できることを確かめる統合テスト
- 統合テストで証明できることを確かめる振る舞いテスト
- 下位の層の単体テストで証明できることを確かめる上位の層の単体テスト
- 同じ入力区分を確かめる2本目以降の単体テスト（区分の境界値を確かめるものは除く）
- 主要パターン以外の振る舞いテスト
- パフォーマンステスト

## 配置と実行

| 種類 | 置き場所 | 実行 | CI |
|---|---|---|---|
| 単体（サーバ） | `server/src/` の `<impl>_test.rs` | `cargo test --lib --bins -p releashd`、`cargo test --doc -p releashd` | PR 層の `test` target |
| 単体（CLI） | `clients/cli/src/` の `<impl>_test.rs` | `cargo test --lib --bins -p releash`、`cargo test --doc -p releash` | PR 層の `test` target |
| 統合（サーバ） | `server/tests/` | `cargo test --test '*' -p releashd` | PR 層の `test` target |
| 統合（CLI） | `clients/cli/tests/` | `cargo test --test '*' -p releash` | PR 層の `test` target |
| 単体（macOS） | `clients/macos/Tests/Unit/` | `./nx run macos:test-unit` | PR 層 |
| 統合（macOS） | `clients/macos/Tests/Integration/` | `./nx run macos:test-integration` | PR 層 |
| 単体（配布スクリプト） | `.github/scripts/` の `<impl>_test.cjs`、`<impl>_test.py` | `./nx run workspace:test` | PR 層の `test` target |
| 振る舞い（CLI） | `clients/cli/behavior/` | `./nx run cli:test-behavior` | PR 層 |
| 振る舞い（macOS） | `clients/macos/UITests/` | `./nx run macos:e2e` | Nightly の公開関門。失敗したテストは 1 回再試行し、失敗が残れば Issue を作成または追記して公開を停止 |

macOS の統合テストは、サーバとの通信を `TestHTTPClient` に、同梱の `releash` の呼び出しをモックに差し替え、アプリの中は本物を使う。
単体テストと統合テストは、ウィンドウを画面に出さない。View は表示しないウィンドウに載せ、アクセシビリティの情報から状態を読み、操作する。
実カーソルの移動や OS への入力イベントの投稿でユーザの操作を模した確認は、振る舞いテスト（XCUITest）だけで行う。単体テストと統合テストでは行わない。
共通のテスト補助は `clients/macos/Tests/Shared/` に置く。
FileViewer の JavaScript 単体テストは `macos:test-unit` に含める。

手動で実行するテストはコミットしない。

テストが起動するバイナリは、そのテストを実行する target の `dependsOn` で先にビルドする。
CLI の振る舞いテストは `server:build` と `cli:build` に依存する。
個別のテストを直接実行する場合も、対応する build target を先に実行する。
テストから cargo は呼ばない。

Rust の単体テストは、実装と同じディレクトリに `<impl>_test.rs` を置き、`<impl>.rs` の末尾で `#[path]` を指定して取り込む。ファイル名は `<impl>_test.rs`、テストモジュール名は `<impl>_tests` とする。

例: `terminal_surface_registry.rs` と同じディレクトリの `terminal_surface_registry_test.rs` を取り込む。

```rust
#[cfg(test)]
#[path = "terminal_surface_registry_test.rs"]
mod terminal_surface_registry_tests;
```

## 命名規則

- テスト関数: `test_{業務機能}_{条件と期待結果}`。業務機能は日本語で書き、テスト失敗時に意図が伝わる名前にする（例: `test_ブランチ作成_空文字エラー`、`test_差分Hunk計算_変更行のみがhunkになる`）
- テストモジュール: `{implementation_name}_tests`

## レイヤー別の必須／柔軟

| レイヤー | テスト | 理由 |
|---|---|---|
| `domain/` | **必須** | ビジネスロジックの中核 |
| `usecase/` | **必須** | 業務手順の正しさを担保 |
| `adaptor/gateway/` | **必須** | 外部システムとの境界、モデル変換の検証 |
| `adaptor/controller/api/` | 柔軟 | Connect 依存で書きにくい場合は省略可 |
| `adaptor/presenter/` | 柔軟 | 表示整形のみ、必要に応じて |
| `infrastructure/` | 柔軟 | 外部世界の都合をそのまま扱う層。判断も変換も持たないため、統合テストで検証 |
| `common/` | 柔軟 | 横断的関心事の包み |

「柔軟」のレイヤーも、テストを書ける範囲では書く。書きにくいから書かない判断は許容するが、書きやすくする工夫（インターフェース抽出等）も検討する。

## テスト構造

Given / When / Then をコメントで区切り、前提・操作・検証を分ける。

## モック方針

- **domain の trait（Repository、ドメインサービス）と usecase の trait（QueryService、購読の配信の口）**: `mockall` でモック生成可、または手書きの fake 実装
- **git2**: 実 git リポジトリを `tempdir` 上に作り、統合テストとして書く
- **外部 HTTP API**: 偽サーバを立てる
- **別のプロセス（`releashd`、`releash`）**: 統合テストでは偽物に差し替える。本物どうしを組み合わせて確かめるのは振る舞いテストだけにする
- **PTY と tmux**: 単体テストでは呼ばず、Terminal Surface の byte I/O、AgentSession lifecycle を個別に単体テストする。本物は統合テストで動かす
- **Provider CLI**: 単体テストでも統合テストでも fixture に差し替える。Provider lifecycle signal は単体テストで確かめる。Provider conversation を Releash の Message model へ変換するテストは作らない

## テストヘルパー

ドメインごとに `test_helpers.rs` をテストファイルと同じディレクトリに置ける。

## CI

CI と同じコマンドをローカルでも使う。詳細はプロジェクト root の `AGENTS.md` を参照。
