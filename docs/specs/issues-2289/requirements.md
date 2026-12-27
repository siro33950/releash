# Context

- 入力文書は [#2289「必要なテストをそろえ、意味のあるテストだけを速く安定して動かす（サーバはピラミッド、クライアントはトロフィー）」](https://github.com/siro33950/releash/issues/2289) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2289` から、入力文書を #2289 と判断した。
- #2289 は、受け入れ基準 14 件を 1 つの開発の中で進めると定めている。進める順は、規約、CI の無駄の除去と再試行、仕分けと削減、残ったテストの改善と lint、足りないテストの追加、PR での反復である。
- #2289 が原因の特定を求める不安定なテストの記録は、[#2024](https://github.com/siro33950/releash/issues/2024)、[#2171](https://github.com/siro33950/releash/issues/2171)、[#2172](https://github.com/siro33950/releash/issues/2172)、[#2174](https://github.com/siro33950/releash/issues/2174)、[#2272](https://github.com/siro33950/releash/issues/2272)、[#2287](https://github.com/siro33950/releash/issues/2287)、[#2288](https://github.com/siro33950/releash/issues/2288) の 7 件である。
- テストの種類、置き場所、書かないテストの今の規約は `docs/architecture/TEST.md` にある。テストの実行コマンドと CI の説明は `AGENTS.md` にある。
- この文書の「単体テスト」「統合テスト」「振る舞いテスト」は、`docs/architecture/TEST.md` の「種類」の定義に従う。
- この文書の「クライアント」は、macOS のアプリと CLI を指す。
- この文書の「不安定なテスト」は、同じコードで、落ちる実行と通る実行があるテストを指す。
- この文書の「必須チェック」は、PR と main への push の CI の `server-required`、`cli-required`、`quality-required`、`macos-required` を指す。
- この文書の「PR」は、この開発の変更を main に入れる pull request を指す。
- この開発の workflow は、commit、push、PR の作成をしない。PR は、workflow が終わった後に、人の指示で作る。R-007、R-008、R-009、R-014 が求める PR への記載と、R-014 の変更後の job の時間の計測は、PR を作るときに行う。
- 消すに分けたテスト 36 本は、利用者の指示を受けて消した。消したテストの名前、file、理由は、Thread にある。

# Outcome

対象者は、Releash のテストを書き、CI の結果を読む開発者である。

今は、次の 5 つの問題がある。

- テストをどの種類にどれだけ置くかの方針が、文書に無い。開発者は、新しいテストをどの種類で書くかを、規約から決められない。
- 壊れても誰も困らないテストと、単体テストで証明できることを確かめる統合テストが残っている。全体の数は分かっていない。
- workflow の開始、承認、再試行を画面から通す振る舞いテストが無い。画面の操作の一部は、単体テストにしか出てこない。
- macOS の統合テストの job は、1 本が落ちると、落ちていないテストまで再実行して長くなる。macOS の単体テストと統合テストの job は、サーバか CLI が変わると、テストが使わない Rust のバイナリをビルドする。
- 時間、待ち、順序の決まりが無く、不安定なテストが繰り返し出ている。サーバと CLI は、不安定なテストが 1 回落ちるだけで CI が失敗し、リリースが止まる。

変更後は、次の状態になる。

- `docs/architecture/TEST.md` が、配分の方針と、不安定にならない書き方の規約を定める。開発者は、テストの種類と書き方を `TEST.md` から決められる。
- 既存のテストは全部仕分けられ、残ったテストは `TEST.md` に沿っている。
- 機能と操作ごとに、確かめているテストが分かる。workflow の開始、承認、再試行は、振る舞いテストが画面から確かめる。
- 規約に反する書き方は、lint が検出する。
- macOS の統合テストの job は、落ちたテストだけを再実行する。macOS の単体テストと統合テストの job は、Rust のバイナリをビルドしない。
- 不安定なテストが出ても、再試行で通れば CI は成功し、リリースは止まらない。そのテストは ISSUE に残り、開発者は ISSUE から原因を追える。

# Current Behavior

2026-12-26 に、`feat/issues/2289` の d29c9b65e のコードと文書を読み、main の CI の記録を `gh` で取得して確かめた。実行したテストは、「macOS のテストと Rust のバイナリ」に書いた macOS の単体テストと統合テストだけである。

## テストの配分

- テストの本数は次のとおりである。Rust は `#[test]` と `#[tokio::test]` の行を、Swift は `func test` の行を、置き場所ごとに `grep` で数えた。

| | 単体 | 統合 | 振る舞い |
|---|---|---|---|
| サーバ | 2,499（`server/src/`） | 1,374（`server/tests/`） | なし |
| macOS | 225（`clients/macos/Tests/Unit/`） | 295（`clients/macos/Tests/Integration/`） | 26（`clients/macos/UITests/`） |
| CLI | 18（`clients/cli/src/`） | 50（`clients/cli/tests/`） | 4（`clients/cli/behavior/`） |

- サーバの統合テストのうち 1,222 本は `server/tests/internal/` にある。同じ数え方で数えた。
- このほかに、配布スクリプトのテストのファイルが `.github/scripts/` に 10 個、FileViewer の JavaScript のテストのファイルが `clients/macos/FileViewer/` に 2 個ある。`ls .github/scripts/*_test.*` と `ls clients/macos/FileViewer/*.test.js` の出力の行を数えた。

## 規約

- `docs/architecture/TEST.md` は、種類、書かないテスト、配置と実行、命名規則、レイヤー別の必須と柔軟、テスト構造、モック方針、テストヘルパー、CI の 9 節を持つ（`docs/architecture/TEST.md:3-110`）。
- 全 110 行を読んだ。サーバとクライアントの配分の方針と、時間、待ち、届く順序、テスト間の分離、再試行の規約は無い。

## 意義の薄いテスト

- 名前に「旧」「従来」「移行」「既存の」のどれかを含む Rust のテストは 125 本ある。`server/` と `clients/cli/` の `fn test_` の名前を `grep` で数えた。
- #2289 は、意義の薄いテストの例を 3 つ挙げている。定義ファイルに特定の文字列があることだけを確かめるテスト、同じ名前のエラーコードへの変換を 16 種すべてで確かめるテスト、偽物に引数が渡ったことだけを確かめるテストである。この開発では、該当するテストを特定していない。

## 足りないテスト

- 画面には、workflow を開始する操作（`clients/macos/Sources/PaneOpenMenu.swift:52-58`）、Node を承認する操作（`clients/macos/Sources/RootListView.swift:372-381`）、Node を再試行する操作（`clients/macos/Sources/NodePane.swift:75`、`clients/macos/Sources/NodeInspector.swift:28`）がある。
- 振る舞いテストは、workflow をサーバへの呼び出しで直接始めている（`clients/macos/UITests/WorkbenchTests.swift:43-46`、`clients/macos/UITests/WorkbenchTests.swift:484-487`、`clients/macos/UITests/WorkbenchTests.swift:541-544`）。`clients/macos/UITests/` の 26 本の名前を読んだ。画面から workflow を開始、承認、再試行するテストは無い。
- #2289 は、macOS の 7 つの操作（リポジトリの追加、サイドバーのグループの保存、worktree の削除、Thread を Session へ送る操作、terminal の停止、サーバの停止、外部エディタの設定）が単体テストにしか出てこないと書いている。この開発では、worktree の削除、Thread を Session へ送る操作、サーバの停止、外部エディタの設定の 4 つについて、要求の名前を `clients/macos/Tests/Integration/` で検索し、一致が 0 件であることを確かめた。残りの 3 つは確かめていない。
- サーバの行カバレッジの数値（全体で約 88%）は、#2289 の記述である。この開発では測っていない。

## 実行時間

- main の CI の run 51883050689 では、`macos-checks / test-integration` の job が 2026-12-26T02:25:21Z に始まり 02:49:18Z に終わった。run 51888211544 では 03:33:29Z に始まり 03:54:40Z に終わった。
- CI は、macOS の統合テストに `-retry-tests-on-failure -test-iterations 2 -test-repetition-relaunch-enabled YES` を渡す（`.github/workflows/ci.yml:174`）。
- run 51883050689 の `macos-checks / test-integration` のログでは、1 本が期限を超え、1 本が失敗した。ログには `Restarting after unexpected exit, crash, or test timeout` の行があり、`Test Case ... started` の行は 630 行あった。統合テストは 295 本なので、落ちていないテストも再実行されている。
- 設定画面のアイコンを確かめる処理は、画面の画像を、参照のアイコンの全部と 11 通りの大きさ（10 から 20）の組み合わせと、一致するまで照合する（`clients/macos/Tests/Integration/SettingsAcceptanceTests.swift:553-571`）。#2288 は、この処理を使うテストが 1 分の期限を超えた記録である。
- サーバと CLI の `test-unit` は、`cargo test --lib --bins` の後に `cargo test --doc` を実行する（`server/project.json:41-48`、`clients/cli/project.json:40-47`）。`server/src/` と `clients/cli/src/` の doc コメントをコードブロックの開始の記号で検索し、一致は 0 件だった。手で書いたコードに doc テストは無い。
- サーバの統合テストは、`cargo test --test '*'` で実行する（`server/project.json:57-62`）。`server/tests/` の直下には `.rs` のファイルが 20 個ある。`ls server/tests/*.rs` の出力の行を数えた。
- job の時間の内訳（バイナリのビルドが約 4 分半、doc テストのビルドがサーバで約 85 秒など）は、#2289 の記述である。この開発では確かめていない。

## macOS のテストと Rust のバイナリ

- macOS のアプリは、`releashd` と `releash` のバイナリを同梱する（`clients/macos/project.yml:67-81`）。macOS の単体テストと統合テストは、このアプリを host にして動く（`clients/macos/project.yml:105-130`）。
- `macos:test-unit` と `macos:test-integration` は `prepare` に依存し、`prepare` は、バイナリをビルドする `helpers` に依存する（`clients/macos/project.json:184-186`、`clients/macos/project.json:238-244`）。CI は、サーバか CLI のファイルが変わるとバイナリをビルドし直す（`.github/workflows/ci.yml:147-157`）。
- テストの host になったアプリは、起動の処理の前で戻り、同梱の `releash` を探さない（`clients/macos/Sources/WorkspaceWindows.swift:32-44`、`clients/macos/Sources/AppModel.swift:138-146`）。
- `clients/macos/Tests/` で CLI を作る箇所は全部、偽のパスと差し替えの処理を渡している。`CLI(` と `Process()` を `grep` で検索した。偽のパスは `/bundled/releash` が 7 か所、`/test/releash` が 6 か所で、`Process()` の一致は 0 件だった。
- `Contents/Helpers` を参照するテストは 1 本である。`testBundledHelpersAreSeparateFromAppExecutable` は、アプリの中に `releash` と `releashd` があり、実行できることを確かめる（`clients/macos/Tests/Integration/CLITests.swift:14-29`）。
- バイナリを用意せずに、この worktree で `ReleashUnitTests` の `build-for-testing` を実行した。ビルドは、2 つのバイナリをアプリへコピーする手順で失敗した。error は次の 2 行だけだった。

```text
error: The file “releash” couldn’t be opened because there is no such file. (in target 'Releash' from project 'Releash')
error: The file “releashd” couldn’t be opened because there is no such file. (in target 'Releash' from project 'Releash')
```

- バイナリの場所に、何もしない実行ファイルを 2 つ置いて、`ReleashUnitTests` と `ReleashIntegrationTests` の `test` を実行した。置いたのは、1 を返して終わるだけの C のプログラムに ad-hoc の署名を付けたものである。単体テストも統合テストも全部通った。出力は次のとおりである。

```text
Executed 224 tests, with 0 failures (0 unexpected) in 26.152 (26.212) seconds
Executed 295 tests, with 0 failures (0 unexpected) in 164.906 (165.012) seconds
```

- 同じ実行で、`testBundledHelpersAreSeparateFromAppExecutable` も通った。
- 実行された単体テストは 224 本で、「テストの配分」の表の 225 本より 1 本少ない。差の理由は調べていない。
- 置くファイルが、署名の無いスクリプトのときと、ad-hoc の署名を付けたスクリプトのときは、アプリの署名が `code object is not signed at all` で失敗し、テストは始まらなかった。
- この実行は、手元の Xcode 27.3 と開発用の署名で行った。CI の署名の設定（`.github/workflows/ci.yml:176-180`）では実行していない。

## 不安定さ

- #2289 は、#2171 と #2272 を、待った条件と別の値を 1 回だけ読むテストの記録としている。この開発では、そのテストのコードを読んでいない。#2172 と #2287 の本文にある失敗の内容は、`XCTAssertTrue failed` だけである。
- macOS のテストが条件を待つ補助 `eventually` は、5 秒待っても条件が満たされないと、説明を付けずに `XCTAssertTrue` で失敗する（`clients/macos/Tests/Shared/TestSupport.swift:496-504`）。失敗の記録に、待った条件と最後の状態は出ない。
- #2024 は、サーバの統合テスト 3 種類が、届く順序、5 秒の期限、client 側の期限を決め打ちしていると書いている。この開発では、そのコードを読んでいない。
- サーバの単体テストのうち、仮想時計を使わずに実時間の `sleep` を呼ぶファイルは 6 個ある。`server/src/` の `_test.rs` のファイルを `sleep(` で検索し、仮想時計の指定（`start_paused`、`time::pause`）を含まないファイルの一致を読んだ。`server/src/adaptor/controller/client/agent_session/provider_tui_test.rs:12`、`server/src/adaptor/gateway/terminal_surface/runtime_gateway_impl_test.rs:486`、`server/src/usecase/state_subscription_test.rs:437`、`server/src/usecase/agent_session/agent_session_launch_test.rs:994`、`server/src/usecase/repository_state/worktree_test.rs:146`、`server/src/usecase/repository_state/service_test.rs:647` である。
- `HttpClient::plaintext()` は、サーバのテストに 15 か所ある。`server/` と `clients/` の `.rs` のファイルを `grep -rn 'HttpClient::plaintext()'` で検索した。`server/tests/` の 14 か所は、`source_control_acceptance.rs:122`、`source_control_acceptance.rs:126`、`workflow_identity_acceptance.rs:85`、`session_tab_acceptance.rs:220`、`settings_acceptance.rs:121`、`daemon_smoke.rs:258`、`client_api/mod.rs:164` と、`internal/adaptor_controller_api_client.rs` の 50、256、316、383、670、923、1086 行目である。残りの 1 か所は `server/src/test_support/agent_tui_fixture.rs:400` である。同じ検索で、CLI の製品のコードにも 1 か所見つかった（`clients/cli/src/daemon.rs:39`）。

## 再試行と ISSUE 化

- 再試行があるのは、macOS の統合テストだけである（`.github/workflows/ci.yml:174`）。
- macOS の統合テストで、1 回目に失敗して再試行で通ったテストがあると、PR では警告が出る。main への push では、テストごとに ISSUE が作られるか、同じテストの開いている ISSUE に追記される（`.github/workflows/ci.yml:182-211`、`.github/scripts/macos-flaky-tests.cjs:44-70`）。
- サーバと CLI の job は、`./nx run` を 1 回実行する（`.github/workflows/ci-checks.yml:66-72`）。再試行は無く、テストが 1 本落ちると job が失敗する。
- Nightly は、対象の commit に成功した main への push の CI が無いと失敗する（`.github/scripts/nightly-changes.cjs:35-39`）。

## lint

- テストを対象にする lint は 3 つある。`.ast-grep/rules/macos-test-user-input-simulation.yml`、`.ast-grep/rules/unit-test-external-resources.yml`、`.github/scripts/test-placement.mjs` である。どれも `workspace:lint` が実行する（`project.json:4-16`）。
- 時間、待ち、順序の書き方を検出する lint は無い。

# Scope / Non-goals

## Scope

- `docs/architecture/TEST.md` の方針と規約。
- `AGENTS.md` の、テストの実行コマンド、target の表、CI の再試行と ISSUE 化、E2E の説明。
- リポジトリにある既存のテストの全部の仕分けと、その結果の反映（残す、まとめる、別の種類へ移す、消す）。
- 残ったテストを規約に合わせる直しと、その原因が製品のコードにあるときの製品のコードの直し。
- 足りないテストの追加。
- テストの書き方を検査する lint。
- サーバ、CLI、macOS のテストの実行と再試行に関わる Nx の target と CI の定義。
- 不安定なテストを ISSUE に残す仕組み。

## Non-goals

- カバレッジの数値を目標にすること。#2289 が、カバレッジは抜けを探す手掛かりに使い、数値を目標にしないと決めた。

# Requirements

- R-001: `docs/architecture/TEST.md` は、テストの配分の方針を定める。サーバはテストピラミッドとし、規則と手順は単体テストで確かめ、統合テストは SQLite、git、PTY などの本物とつないで初めて分かることに絞る。クライアントはテストトロフィーとし、画面や CLI の入口から通す統合テストを中心にして、単体テストは入口から通すと組み合わせが多くなる規則に絞る。振る舞いテストは、機能ごとに動作を確かめる最小限とし、細かい条件、失敗時の表示、見た目は統合テストか単体テストで確かめる。
- R-002: `docs/architecture/TEST.md` は、時間、待ち、順序、テスト間の分離、再試行の規約を定める。時間の規約は、単体テストが実時間を使わないことと、統合テストの期限を停止の検出だけに使うことである。待ちの規約は、確かめる状態そのものを待ち、同じ時点の値で確かめることと、時間切れのときに待った条件と最後の状態を出すことである。順序の規約は、保証のない順序を前提にしないことである。分離の規約は、テストの間で状態を共有しないことである。再試行の規約は、CI が失敗したテストを 1 回だけ再試行し、再試行で通ったテストを記録に残すことである。
- R-003: `docs/architecture/TEST.md` の、種類ごとの実行コマンドと CI の扱い、「書かないテスト」、レイヤー別の必須と柔軟は、R-001 の方針に沿った内容である。
- R-004: `docs/architecture/TEST.md` と `AGENTS.md` に書かれたテストの実行コマンド、target、再試行、ISSUE 化、CI の扱いは、変更後の実際の動作と一致する。`AGENTS.md` は規約を複製せず、`docs/architecture/TEST.md` を参照する。
- R-005: リポジトリにある既存のテストは全部、「壊れたら利用者か開発者が困るか」と「ほかのテストでは見つからないか」の 2 つの基準で、残す、まとめる、別の種類へ移す、消すのどれかに分けられ、その結果がコードに反映されている。
- R-006: 残ったテストは、`docs/architecture/TEST.md` の「書かないテスト」に当たらず、R-002 の規約に沿っている。
- R-007: PR に、消したテストの一覧と、テストごとの消した理由がある。
- R-008: #2024、#2171、#2172、#2174、#2272、#2287、#2288 が記録するテストは、不安定になる原因が PR に書かれ、原因が直っているか、不要なテストとして消えている。原因が製品のコードにあるものは、製品のコードが直っている。
- R-009: PR に、機能と操作の一覧と、それぞれを確かめているテストの種類の対応表がある。対応表は、macOS のリポジトリの追加、サイドバーのグループの保存、worktree の削除、Thread を Session へ送る操作、terminal の停止、サーバの停止、外部エディタの設定を含む。確かめているテストが無かった操作には、足したテストか、足さない理由が書かれている。足したテストは、サーバでは単体テスト、クライアントでは入口から通す統合テストである。
- R-010: macOS の振る舞いテストは、次の 3 つを確かめる。画面の操作で workflow を開始すると、その workflow の実行が画面に出る。承認を要求して止まっている Node を画面の操作で承認すると、その Node が完了する。Retry できる Node を画面の操作で Retry すると、その Node の新しい attempt が始まる。
- R-011: lint は、R-002 の規約に反する書き方を含むテストを検出して失敗する。lint が検出する書き方は、`docs/architecture/TEST.md` に書かれている。検出する書き方は、少なくとも、単体テストで実時間が経つのを待つ書き方と、応答を読まなくなることがある HTTP/1.1 の client をテストで使う書き方を含む。
- R-012: R-011 の lint に、既存のテストを検出の対象から外す指定は無い。
- R-013: macOS の統合テストの CI で 1 本のテストが落ちたとき、CI が再実行するのは、そのテストだけである。再試行で通ったテストがあると、PR では警告が出て、main への push では ISSUE に残る。
- R-014: PR に、macOS の統合テストの job の時間を、変更の前後で比べた結果がある。
- R-015: サーバと CLI の単体テストの実行は、doc テストのためのビルドをしない。
- R-016: サーバと CLI のテストの実行は、複数のテストの実行ファイルを並列に動かす。
- R-017: テストが待つ条件が期限までに満たされないとき、失敗の記録に、待った条件と最後の状態が出る。対象は、サーバ、CLI、macOS のテストである。
- R-018: サーバと CLI の CI は、失敗したテストを 1 回だけ再試行する。失敗したテストが全部再試行で通ると、その job は成功する。その必須チェックが要求するほかのチェックも全部成功していれば、必須チェックは成功する。
- R-019: サーバと CLI の CI で、1 回目に失敗して再試行で通ったテストがあると、PR では警告が出る。main への push では、テストごとに ISSUE が作られるか、同じテストの開いている ISSUE に追記される。ISSUE には、テストの名前、commit、実行ログへのリンク、1 回目の失敗の内容が載る。
- R-020: サーバ、CLI、macOS の CI で、再試行でも落ちたテストがあると、その job と必須チェックは失敗する。
- R-021: PR の CI は、その PR が足したテストと変えたテストを、負荷をかけた状態で繰り返し実行する。落ちた回があると、PR に警告が出る。この実行の結果で、必須チェックは失敗しない。
- R-022: macOS の単体テストと統合テストの実行は、`releashd` と `releash` をビルドしない。アプリのビルド（`macos:build`）と macOS の振る舞いテスト（`macos:e2e`）が使うアプリは、`releashd` と `releash` を同梱する。

# Assumptions

- 規約と lint があっても、不安定なテストは出うる。このため、再試行と ISSUE 化を残す。#2289 がこの前提を置いた。

# Invariants

- テストを消すのは、消すテストの一覧と理由を人に示し、合意を得た後だけである。範囲は、既存のテストの削除の全部である。#2289 が決めた。
- 不安定なテストを、期限を延ばすだけで直さない。範囲は、残ったテストを規約に合わせる直しの全部である。#2289 が決めた。
- 足すテストは、「壊れたら利用者か開発者が困るか」で選ぶ。範囲は、足りないテストの追加の全部である。#2289 が決めた。

# Risks

- macOS の統合テストで、期限を超えたテストがあるときに、そのテストだけを再実行できるかは確かめていない。今の CI のログでは、期限の超過の後にテストのプロセスが起動し直され、落ちていないテストも再実行されている。できないと、R-013 を満たせない。
- R-021 の、繰り返す回数と、負荷のかけ方は決まっていない。決まらないと、R-021 を満たしたかを判定できない。
- 本物のバイナリなしで macOS のテストが通ることは、手元の署名の設定でだけ確かめた。CI の署名の設定で同じ結果にならないと、R-022 を満たせない。
