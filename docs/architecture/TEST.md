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

## 配分

テストは、「壊れたら利用者か開発者が困るか」と「ほかのテストでは見つからないか」で選ぶ。
どの種類で書くかは、サーバとクライアント（macOS のアプリと CLI）で分ける。

| 対象 | 方針 | 単体テストで確かめること | 統合テストで確かめること |
|---|---|---|---|
| サーバ | テストピラミッド | 規則と手順 | SQLite、git、PTY などの本物とつないで初めて分かること |
| クライアント | テストトロフィー | 入口から通すと組み合わせが多くなる規則 | 画面や CLI の入口から通した動作。テストの中心にする |

振る舞いテストは、機能ごとに動作を確かめる最小限にする。
細かい条件、失敗時の表示、見た目は、統合テストか単体テストで確かめる。

## 書かないテスト

- 壊れても利用者も開発者も困らないことを確かめるテスト（例: 偽物に引数が渡ったことだけを確かめる、定義ファイルに特定の文字列があることだけを確かめる）
- 削除済み機能が存在しないことを確かめるテスト
- 定数の値を確かめるテスト
- サーバの単体テストで証明できることを確かめる、サーバの統合テスト
- クライアントの入口から通す統合テストで証明できることを確かめる、クライアントの単体テスト（入口から通すと組み合わせが多くなる規則を確かめるものは除く）
- 統合テストで証明できることを確かめる振る舞いテスト
- 下位の層の単体テストで証明できることを確かめる上位の層の単体テスト
- 同じ入力区分を確かめる2本目以降の単体テスト（区分の境界値を確かめるものは除く）
- 主要パターン以外の振る舞いテスト
- パフォーマンステスト

## 配置と実行

| 種類 | 置き場所 | 実行 | CI |
|---|---|---|---|
| 単体（サーバ） | `server/src/` の `<impl>_test.rs` | `cargo nextest run --locked --lib --bins -p releashd` | PR 層の `test` target |
| 単体（CLI） | `clients/cli/src/` の `<impl>_test.rs` | `cargo nextest run --locked --lib --bins -p releash` | PR 層の `test` target |
| 統合（サーバ） | `server/tests/` | `cargo nextest run --locked --test '*' -p releashd` | PR 層の `test` target |
| 統合（CLI） | `clients/cli/tests/` | `cargo nextest run --locked --test '*' -p releash` | PR 層の `test` target |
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
Rust の doc テストは、どの target も実行しない。

テストが起動するバイナリは、そのテストを実行する target の `dependsOn` で先にビルドする。
CLI の振る舞いテストは `server:build` と `cli:build` に依存する。
macOS の単体テストと統合テストは `releashd` と `releash` を起動しないため、どちらもビルドしない。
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

この表はサーバの層に適用する。クライアントは層で決めず、「配分」に従う。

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

## 時間、待ち、順序、分離、再試行

同じコードで、落ちる実行と通る実行があるテストを、不安定なテストと呼ぶ。不安定なテストを書かないために、次を守る。

| 対象 | 規約 |
|---|---|
| 時間 | 単体テストは実時間を使わない。統合テストの期限は、停止の検出だけに使う |
| 待ち | 確かめる状態そのものを待ち、同じ時点の値で確かめる。時間切れのときは、待った条件と最後の状態を失敗の記録に出す |
| 順序 | 保証のない順序を前提にしない |
| 分離 | テストの間で状態を共有しない |
| 再試行 | CI は、失敗したテストを 1 回だけ再試行する。再試行で通ったテストは、PR では警告に、main への push では Issue に残る。再試行でも失敗したテストがあると、CI は失敗する |

不安定なテストは、期限を延ばすだけで直さない。
PR の CI は、その PR が足したテストと変えたテストを、負荷をかけた状態で繰り返し実行する。失敗した回があると警告を出し、必須チェックは失敗させない。

`workspace:lint` は、次の書き方を検出して失敗する。テストを検出の対象から外す指定は置かない。

| 対象 | 検出する書き方 |
|---|---|
| Rust の単体テスト | `thread::sleep` を呼ぶ。仮想時計（`start_paused = true`、`time::pause()`）を使わないテストで `sleep` を呼ぶ |
| macOS の単体テスト | `sleep`、`usleep`、`asyncAfter` を呼ぶ |
| 配布スクリプトと FileViewer の単体テスト | JavaScript で `setTimeout` を呼ぶ。Python で `sleep` を呼ぶ |
| Rust のテストとテスト補助 | `HttpClient::plaintext()` で client を作る。この client は HTTP/1.1 で接続し、応答を読まなくなることがある。テストの client は HTTP/2 で接続する |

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
