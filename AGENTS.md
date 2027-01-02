# Releash

Releash は、ソフトウェア開発のための **programmable agentic workflow workbench**。

プロダクトの中心は workflow である。開発者が agentic workflow を定義し、実行し、観測し、承認し、却下し、再指示し、その判断に必要な作業状態を同じ場所で扱えることを目指す。

Releash は、特定の作業単位や特定の道具を主語にしない。コード、差分、terminal、テスト出力、review comment、agent session、workflow run、approval、実行履歴などを、workflow が扱う artifact として統合する。

## プロダクト方針

- Releash は programmable agentic workflow の workbench であり、小さな IDE クローンではない。
- 第一級の状態は workflow state である。
- human checkpoint を第一級に扱う。観測、承認、却下、指示修正、再開を自然にできるようにする。
- artifact は workflow の入力・出力・判断材料であり、プロダクトの主語ではない。
- remote / mobile を扱う場合は、workflow 判断点への監督・介入を中心にする。
- 実装は、実際の workflow action が軽くなる・信頼できるようになる薄い縦切りを優先する。

## 正本の所在

規約と語彙の詳細はこのファイルに複製しない。次を正とする。記述が食い違う場合は正本側に従う。

| 対象 | 正本 |
|---|---|
| Rust レイヤー規約（domain / usecase / gateway / infrastructure / controller / test） | `docs/architecture/` |
| ドメイン横断のユビキタス言語、状態所有、使用禁止語 | `docs/glossary/DOMAIN.md` |
| workflow 定義構文（YAML / Lua / Diagnostic） | `docs/guide/workflow/`（field の一覧は `reference/workflow-language.md`、規則は `guides/`） |
| workflow 定義の言語の設計原則と判断の記録 | `docs/design/WORKFLOW_LANGUAGE.md` |
| spec | `docs/specs/<name>/{requirements,behavior,design}.md` |

変更内容に応じて、着手前に次を確認する。

- Rust を変更する場合は、対象レイヤーの規約と `docs/architecture/TEST.md` を読む。
- テストを書く・変える場合は、`docs/architecture/TEST.md` を読む。
- ドメインの型・規則・状態所有を変更する場合は、`docs/glossary/DOMAIN.md` を読む。
- workflow 定義構文を変更する場合は、`docs/design/WORKFLOW_LANGUAGE.md`、`docs/guide/workflow/` と対象 spec を読む。
- 振る舞いを変更する場合は、対象 spec の requirements / behavior / design を確認する。

## アーキテクチャ原則

### サーバがロジックを所有する

- **全てのアプリケーションロジックはサーバ（daemon）に置く。** 例外は、アプリ自身の更新設定（自動更新、nightly の受け入れ）だけである。この設定はクライアントが所有し、サーバに置かない。
- client は Swift.app（`clients/macos/`）と CLI（`clients/cli/`）である。
- client に許すのは、表示とレイアウト制御、ユーザー入力の受付とフォーム状態管理、サーバの呼び出しと購読（接続、受け取り、つなぎ直し）、受け取ったデータの表示用フォーマット（日付表示形式の変換等）だけ。
- サーバとの通信（呼び出し、購読、受け取り、つなぎ直し）は Swift.app が Connect で直接行う。サーバの発見、互換判定、起動は同梱した CLI を呼んで行う。
- サーバに置くのは、ビジネスロジック全般、データ変換・加工・計算、バリデーション、外部リソースアクセス（ファイル、Git、ネットワーク等）。
- 新しい振る舞いはサーバの usecase / query service の背後に実装し、client からは proto で定義した呼び出しと購読で使う。
- workflow、session、artifact、terminal、review、persistence のロジックを client に追加しない。
- 依頼された振る舞いの実装・修正に必要な既存ロジックはサーバへ移す。依頼に直接関係しない既存ロジックは、所在と問題を報告し、移設は別途合意する。

### 通信の原則

- サーバは状態を配信し、client は購読する。client からサーバへの単発の呼び出しは、状態を変える操作と、client の入力に対する計算だけ。
- client とサーバの間の期限・再試行の値は proto の service option に置き、両側がそこから読む。同じやり取りの両側が同じ期限で動くためである。client の中だけの待ちなど、片側だけの待ちは対象外。

### 状態の所有者を明確にする

- workflow runtime、workflow artifact、agent session state、review comment、terminal state、persistence の所有者を明確にする。
- full-retention 設計を避ける。summary、page、id-based operation、delta で足りる場合に、session body、artifact、stream、workflow state 全体を clone / store / recompute / resend しない。
- read model は、Connect の ClientService と将来の client が同じ backend-owned state を読める形にする。
- client の state は UI に必要な状態の mirror に留め、domain behavior の source of truth にしない。

## 技術スタック

- **クライアント**: SwiftUI（macOS 15 以上）+ Connect Swift。terminal は SwiftTerm、ファイルと差分の表示は WKWebView 上の `@pierre/diffs`
- **バックエンド**: Rust + tokio
- **永続化**: SQLite（rusqlite bundled）
- **workflow 定義の評価**: mlua (Lua 5.4)
- **観測**: OpenTelemetry (OTLP)
- **ビルド**: Cargo + Xcode（XcodeGen）+ Nx

## 構成で押さえる点

リポジトリ直下は package を持たない Cargo workspace である。member はサーバ `server/` と CLI `clients/cli/`。Cargo.lock と target を共有し、版は `[workspace.package]` から継承する。Swift.app は `clients/macos/` に置く。サーバのテスト用区画は `test-support` feature でのみ有効になる。

ディレクトリの内訳はコードを見る。コードからは読み取りにくい点だけ挙げる。

- **workflow 定義はリポジトリ直下の `workflows/`** に置く。`*.yml` と `prompts/{instructions,policies,knowledge}/*.md`。builtin は、このディレクトリのファイルをそのまま読む。アプリには、開発用のアプリも含めて、ビルドのたびに `Contents/Resources/workflows` として同梱し、アプリの中の daemon はそれを読む。アプリの外で動かす daemon とテストは、リポジトリの `workflows/` を読む。定義と prompts のファイルは、ファイルを足すだけで builtin になる。
- **Rust の実行ファイルは2つある**。`releashd` は daemon と内部 background worker、`releash`（`clients/cli/`）は独立 CLI。CLI は backend に依存しない。サーバと CLI は `proto/` からそれぞれ型・descriptor・Connect 定義を生成する。発見と同一性確認、protocol 互換性、サーバの起動・停止は CLI が提供し、Swift.app は同梱した CLI を呼ぶ。
- **画面・CLI・hook は Connect の ClientService を使う**。Git の操作だけは、同じ入口が受ける GitService を使う。契約は `proto/releash/client/v1/client.proto`、入口は `adaptor/controller/api/client*.rs`、処理は `adaptor/controller/client/`。
- **daemon は 127.0.0.1 のみに bind する**。`client-api.json` に port と client token を書き出す。CLI と画面はこのファイルだけを読む。

- **永続化は event store**。`domain/local_event/` と `adaptor/gateway/local_event_store/`。事実を追記し、読み側で projection を導出する。full-recompute 経路を増やさない。

## ビルド・テスト・Lint

CI と同じコマンドを使う。PR・main push の検証は `.github/workflows/ci.yml`、main の重い検証・計測は日次・手動起動の `.github/workflows/nightly.yml` を参照。

- 調査・提案のみでファイルを変更しない場合、ビルドやテストは実行しない。
- 文書のみの変更では、差分・参照先・指示の整合性を確認する。アプリケーションのビルドやテストは実行しない。
- 実装変更では、変更に関係する検証と必須チェックを行う。テスト追加の必須／柔軟は `docs/architecture/TEST.md` に従う。
- 必須チェックが成功した後は、新たな変更・失敗・未解決の懸念がない限り再実行しない。
- 実行できないチェックは理由と未検証範囲を報告し、成功扱いにしない。
- lint が失敗した場合は、今回の変更に起因する問題を対象ファイルに限定して修正する。既存の問題は別途報告する。

ツールはリポジトリ直下の `mise.toml` から導入する。
Rust は `rust-toolchain.toml`、Xcode は `clients/macos/.xcode-version`、XcodeGen と protoc plugin は `clients/macos/BuildTools` の SwiftPM に従う。

```bash
mise trust
mise install
rustup toolchain install
```

以下のコマンドはリポジトリ直下で実行する。
シェルで mise を有効にしていない場合は、先頭に `mise exec --` を付ける。
`./nx` は `nx.json` に固定した Nx を `.nx/installation` に導入して呼び出す。
Nx Cloud は使わない。

```bash
./nx run-many -t lint test build --exclude=macos
./nx run cli:test-behavior
./nx run macos:lint
./nx run macos:test
./nx run macos:build
```

PR と main push の CI は `nx show projects --affected` で変更の影響を受けるプロジェクトを判定し、検証の種類ごとに別の job から Nx を呼ぶ。
必須チェックは `server-required`、`cli-required`、`quality-required`、`macos-required` を指定する。
各集約 job は `plan` とそのグループの全チェックの成功を要求し、失敗・キャンセル・job のスキップを通さない。
変更対象外の検証も同じチェック名を作り、Linux runner で実行ステップを省略する。変更判定の失敗は各集約 job で止める。
macos は macOS runner、それ以外は Linux runner で実行する。
`CI` と `Nightly` が runner の割り当て失敗だけで落ちた場合は、`Rerun unacquired jobs` が落ちた job を最長 5 時間再実行する。検証の失敗が混ざる場合は再実行しない。
cli の `test-integration` と `test-behavior` は、macOS 限定のテストを含むため、macOS runner でも実行する。

| プロジェクト | target |
|---|---|
| server | `lint`、`test`、`build` |
| cli | `lint`、`test`、`test-behavior`、`build` |
| macos | `lint`、`generate`、`helpers`、`build`、`test`、`test-unit`、`test-integration`、`e2e`、`dev` |
| workspace | `lint`、`test`、`coverage` |

`test` は各テスト target を集約する。
server と cli の `test` は `test-unit` と `test-integration` を集約する。どちらも cargo-nextest で実行し、テストの実行ファイルを並列に動かす。doc テストは実行しない。
CLI の振る舞いテストは `cli:test-behavior` で実行し、PR と main push の CI で `cli-required` に含める。
他のプロジェクトのバイナリへの build 依存は、`cli:test-behavior` にだけ置く。
macOS の CI は `lint`、`test-unit`、`test-integration` を別々の job で実行する。
CI は、server、cli、macos のテストの job で、失敗したテストだけを 1 回再試行する。再試行で通ったテストは関門を通し、main push ではテストごとに Issue を作成または既存 Issue に追記し、PR では警告として表示する。再試行でも失敗したテストがあると、その job は失敗する。手元の実行では再試行しない。
macOS のテストが失敗した job、cancel された job、不安定なテストが出た job は、xcresult を artifact に保存する。
`macos:test` は単体と統合を集約する。各テストは必要なアプリをビルドするため、CI で `macos:build` を重ねて実行しない。
macOS の単体・統合テストは `releashd` と `releash` をビルドせず、起動しない代わりの実行ファイルをアプリに同梱する。本物を同梱するのは `macos:build` と `macos:e2e` である。
同じ Nx 実行内では macOS の単体・統合テストを直列に実行し、テストが起動するアプリどうしの競合を避ける。CI では別々の runner で並列に実行する。
Swift の lint は Xcode 付属の `swift-format lint --strict` を使い、`Sources/`、`Tests/`、`UITests/` と `BuildTools/Package.swift` を対象にする。生成コードと依存ライブラリは対象に含めない。
macOS の回帰の E2E は、次のコマンドで実行する。
手元でビルドし、Tart の VM `releash-e2e` の中で実行するため、手元の画面と入力を占有しない。
VM が無ければ、作り方を表示して失敗する。VM を `~/.tart` 以外に置く場合は `TART_HOME` を指定する。

```bash
./nx run macos:e2e
./nx run macos:e2e --test=ReleashUITests/WorkbenchTests/testServerStartsAndConnects
```

回帰の E2E は機能ごとの主たる動作だけを確かめ、リポジトリに入る XCUITest は回帰の E2E だけにする。
不具合の再発防止は単体テストか統合テストに足し、回帰の E2E は足さない。
`--test` を省略すると回帰の E2E を全部回す。複数指定には `--test` を繰り返す。
`--host` を付けると VM を使わず、この Mac の画面で実行する。画面がロックされておらず、アプリを前面に出せることが必要である。Nightly は `--host` で実行する。
本番との共存確認では、本番のアプリとサーバを起動した状態で `--verify-production` を付ける。この確認は VM を使わず、この Mac の画面で実行する。実行前の PID と起動時刻を、E2E の実行中とテスト環境の終了処理後に照合する。本番が起動していなければ失敗する。
同じ Mac の E2E は排他で実行し、後から呼んだコマンドは待つ。
Nightly は macOS の回帰の E2E を全件実行する。失敗したテストは 1 回だけ再試行し、再試行後も失敗したら Issue を作成または既存 Issue に追記し、リリースしない。
画面の機能を足す・変える PR で、手元の回帰 E2E の全件実行は必須としない。変更した機能の確認と証跡の記録は引き続き行う。

`macos:helpers` は対象 CPU 向けのバイナリを直接作り、通常の server・cli build は先行させない。
Cargo、SwiftPM、Nx の導入先 `.nx/installation`、Nightly の回帰の E2E が使う macOS の Debug 用 helper binary（server・cli・proto・workflows の hash が鍵）のキャッシュは GitHub Actions で再利用する。Nx のタスクキャッシュは runner 間で共有しない。
`workspace:lint` は buf、テスト配置、ast-grep、Qlty、cargo-deny を検査する。
意図した proto の非互換には PR の `buf skip breaking` ラベルを使い、ラベルを付けた後に次の commit を push するか、PR を閉じて開き直す。

開発用アプリは次の入口から起動する。

```bash
./nx run macos:dev
```

`macos:dev` は Debug ビルド後に `RELEASH_DATA_DIR` を外してアプリを開く。
Xcode で ⌘R する前にも、protocol と helper を生成しておく。

```bash
./nx run macos:generate
./nx run macos:helpers
```

Release 用の helper とアプリは `./nx run macos:build -c release` でビルドする。
初回は `rustup target add aarch64-apple-darwin x86_64-apple-darwin` が必要になる。
helper は configuration ごとの `.build/Helpers/` に出力し、Xcode が Copy Files で組み込んで署名する。

カバレッジは nightly で実行する。
Rust coverage に必要な component を導入してから呼ぶ。

```bash
rustup component add llvm-tools-preview
./nx run workspace:coverage
```

`workspace:coverage` は cargo-llvm-cov のカバレッジを生成する。
子プロセス強制終了時の profile 保持と負荷干渉を避ける設定は、この target 内だけに適用する。

版の正は `Cargo.toml` の `[workspace.package].version` である。
版上げは `node .github/scripts/bump-version.cjs patch`（`minor`、`major`、`X.Y.Z` も可）を使い、`Cargo.lock` と Swift 版の `MARKETING_VERSION` を同期する。
タグは git で作り、draft Release の作成、リリースノートの生成、成果物が揃った後の公開は GitHub API で行う。

## テスト方針

テストの種類、配分、配置、確かめ方と、Rust テストの命名、レイヤー別の必須／柔軟、モック方針、時間・待ち・順序・分離・再試行の規約は `docs/architecture/TEST.md` を正とする。

## コーディング規約

### Rust

- async 処理は tokio を使う。
- module ごとに専用 error type を使う。
- 層ごとの責務、依存方向、命名は `docs/architecture/` に従う。

## コミット・PR

- Conventional Commits。`type(scope): 日本語要約 (#PR番号)` の形にする。
- type は `feat` / `fix` / `docs` / `refactor` / `chore` / `perf`。
- main へ直接 push しない。PR 経由で入れる。例外は、Nightly が自動で作る版上げのコミットだけである。
- 版を上げるコミットは `release: vX.Y.Z`。
- ISSUE の本文は `.github/ISSUE_TEMPLATE/` のテンプレートで書く。作業は `task.md`、不具合は `bug.md` を使う。作業の ISSUE で実装を縛るのは、整合性や達成に関わるものだけにする。不具合の ISSUE には対応方針を書かない。

## リリース

対応プラットフォームは macOS。

1. `Nightly` は毎日（UTC 18:23 / JST 03:23）と `workflow_dispatch` で起動し、main の HEAD を対象とする。HEAD が前回の nightly の版上げコミットのままなら配らない。対象の commit に成功した main push の `CI` run がなければ、版を上げずに失敗する。
2. Nightly は、直前に公開した版の patch を 1 つ上げた `release: vX.Y.Z` のコミットを main に push し、そのコミットから配る。同じ実行を再試行しても版は変わらない。
3. PR 層の検証は main push の `CI` で済ませたものを使い、Nightly では繰り返さない。macOS の回帰 E2E と並行して、universal の helper binary（`releashd`、`releash`）と、それを同梱した署名・公証済みの universal の `Releash.app` を作る。E2E とビルドがどちらも成功してから、zip にした `Releash.app` を prerelease の Release に載せ、Sparkle の appcast（`https://siro33950.github.io/releash/appcast.xml`）を更新する。`coverage` は関門に含めない。署名・公証、Sparkle の署名、telemetry の値は 1Password から取得する。
4. nightly のタグは `v{X.Y.Z}-nightly.{YYYYMMDD}.{N}`（UTC のビルド日、日ごとに 1 から採番）。nightly の Release は直近 14 件を残す。アプリの Settings で「nightly アップデートを受け入れる」を ON にすると、nightly も Sparkle で更新できる。
5. `Stable` を `workflow_dispatch` で起動し、`nightly` に公開済み nightly のタグを指定する。その commit から `Releash.app` をビルド・署名・公証し直し、同じ版の `vX.Y.Z` を stable の latest Release として公開して、appcast を更新する。`vX.Y.Z` タグは 1Password の `releash-stable-release`（Contents / Workflows write の fine-grained PAT）で作る。`GITHUB_TOKEN` は workflow ファイルがブランチ先端と異なる commit にタグを作れないため。
6. stable を公開しても main の版は変わらず、版上げの PR も作らない。上げ幅を変えるときは、`Bump Version` を `workflow_dispatch`（patch / minor / major）で実行して版更新 PR を作る。

## セキュリティ

- 依存の advisory とライセンスは `cargo deny`（`deny.toml` の allow list）で検査する。新しいライセンスの依存を足すときは allow list への追記が要る。
- hook の token はファイルに書かず、provider の agent を起動する env だけで渡す。terminal 用は別 token を使う。
- Lua の評価環境は外部 I/O を持たず、メモリ量と命令数に上限がある。この上限を緩めない。
- Command の `run` には値を埋め込まない。値は `env` で渡し、信頼できない値を shell syntax へ直接連結しない。

## 落とし穴

- `git2` の `UnbornBranch`: `repo.head()` が `ErrorCode::UnbornBranch` を返す場合の分岐が要る。
- `git apply --cached`: パッチのベースはステージング状態にする。HEAD ベースだとコンテキストが一致しない。

## レビュー観点

Releash を変更するときは、次を確認する。

- workflow action の定義、実行、観測、承認、却下、再指示のどれかが軽くなるか。
- 新しいロジックは client ではなくサーバに置かれているか。
- 変更した state の source of truth は明確か。
- ドメインの規則（判断・計算・分類・検証・遷移）を domain が所有しているか。状態を持つ概念は集約が、持たない概念は値オブジェクトとドメインサービスが表現しているか。同じ概念が二つの場所で表現されていないか。domain の型と規則は実行経路にあるか。
- full-retention / full-recompute 経路を増やしていないか。
- 同じ backend-owned state を Connect の ClientService と将来の client surface で再利用できるか。
- artifact が workflow の判断材料として扱われているか。
- `docs/glossary/DOMAIN.md` の使用禁止語を持ち込んでいないか。
