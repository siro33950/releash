# Context

- 入力文書は [#2023「proto の既存の lint 違反 284 件を buf.yaml の ignore_only で外している」](https://github.com/siro33950/releash/issues/2023) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2023` から、入力文書を #2023 と判断した。
- proto の lint は buf の STANDARD の規則で検査する。規則の定義は [buf の lint 規則](https://buf.build/docs/lint/rules) にある。buf の版は `mise.toml:5` が 1.47.2 に固定している。
- CI の lint は `./nx run workspace:lint` で、その中で `buf lint` を呼ぶ（`project.json:8`、`.github/workflows/ci.yml:98-107`）。
- この文書の「7 規則」は、`buf.yaml` が今ファイルごとに外している ENUM_VALUE_PREFIX、ENUM_VALUE_UPPER_SNAKE_CASE、RPC_RESPONSE_STANDARD_NAME、RPC_REQUEST_RESPONSE_UNIQUE、ENUM_ZERO_VALUE_SUFFIX、RPC_REQUEST_STANDARD_NAME、PACKAGE_DIRECTORY_MATCH を指す。
- この文書の「protocol」は、CLI とサーバがそれぞれ持つ通信の形式の番号を指す。`releash status` が表示する。
- この文書の「互換判定」は、CLI が自分の protocol とサーバの protocol を比べる判定を指す。今の仕様は `docs/guide/cli.md:458-464` にある。
- この文書の「変更前」は protocol が 1 の版を、「変更後」はこの開発の変更を含む版を指す。
- 変更前の版と変更後の版のあいだでも、`GetServerInfo` と `StopDaemon` の呼び出しは通じる。この開発は、package の名前 `releash.client.v1` と、この 2 つの RPC の名前、要求と応答の項目の番号と型を変えない。互換判定とサーバの停止がこの 2 つの RPC を使い、R-005 から R-009 がそれに依るためである。

# Outcome

対象者は、proto を変える開発者と Session、および Releash を更新する利用者である。

今は、`buf.yaml` が 7 規則を `proto/` のファイルごとに外している。
そのため、既存のファイルに規則に反する要素を新しく足しても、CI の lint は成功する。
`proto/` には、外している規則の違反が 284 件ある。

変更後は、STANDARD のすべての規則が `proto/` の全体に効く。
既存の違反は無くなり、どのファイルに規則に反する要素を足しても、CI の lint が失敗する。

違反を直すと、21 個の enum の値の番号と、7 個の RPC の応答の形が変わり、通信の形式が変わる。
変更後は protocol が 2 になり、変更前の版と変更後の版をつなぐと、互換判定が互換なしと判定する。
利用者は、サーバの再起動かクライアントの更新の案内を受ける。値を読み違えたまま動き続けることはない。

# Current Behavior

2026-12-26 に、`feat/issues/2023` の `51dec8416` で確かめた。

## lint の設定と違反

- `buf.yaml` は STANDARD を使い、7 規則を `ignore_only` でファイルごとに外している（`buf.yaml:4-22`）。外す対象は、6 規則が `proto/client.proto`、PACKAGE_DIRECTORY_MATCH が `proto/client.proto` と `proto/client_options.proto` である。
- リポジトリ直下で `buf lint` を実行すると、出力は無く、終了コードは 0 だった。
- `ignore_only` を除いた設定を `--config` で渡して実行すると、終了コードは 100 で、違反は 284 件だった。

```sh
buf lint --config '{"version":"v2","modules":[{"path":"proto"}],"lint":{"use":["STANDARD"]}}' --error-format json
```

| 規則 | 件数 |
|---|---|
| ENUM_VALUE_PREFIX | 66 |
| ENUM_VALUE_UPPER_SNAKE_CASE | 66 |
| RPC_RESPONSE_STANDARD_NAME | 66 |
| RPC_REQUEST_RESPONSE_UNIQUE | 59 |
| ENUM_ZERO_VALUE_SUFFIX | 24 |
| PACKAGE_DIRECTORY_MATCH | 2 |
| RPC_REQUEST_STANDARD_NAME | 1 |

- 既存のファイルに違反する要素を足して lint が成功することは、実行して確かめていない。上の 2 つの実行から、外している規則とファイルの組の違反を `buf lint` が報告しないことは確かめた。

## 違反の中身

- enum の違反 156 件は、すべて message の中に置いた 24 個の `enum Value` にある。値の名前は小文字で、enum の名前の接頭辞を持たず、0 番に実際の値を置いている（例：`proto/client.proto:250-257` の `ReviewThreadStateDto` は `open = 0`、`resolved = 1`）。
- トップレベルの 16 個の enum に違反は無い（例：`proto/client.proto:2293-2299`）。
- RPC は `ClientService`（`proto/client.proto:2006-2083`）と `GitService`（`proto/client.proto:2087-2099`）に合わせて 73 個ある。50 個が応答の型に `Unit` を使う。
- RPC_RESPONSE_STANDARD_NAME の 66 件は、応答の型が `Unit` の 50 件と、ほかの型の 16 件である。
- RPC_REQUEST_RESPONSE_UNIQUE の 59 件は、複数の RPC が同じ型を使うもので、`Unit` が 51 件、`ReviewThreadDto` が 3 件、`SessionSelection` が 3 件、`ResultBool` が 2 件である。
- RPC_REQUEST_STANDARD_NAME の 1 件は、要求の型に `Unit` を使う `GetServerInfo` である（`proto/client.proto:2082`）。
- PACKAGE_DIRECTORY_MATCH の 2 件は、package が `releash.client.v1` の 2 つのファイルを `proto/` の直下に置いていることによる（`proto/client.proto:2`、`proto/client_options.proto:2`）。

## 互換判定

- CLI とサーバは、protocol を package 名 `releash.client.v1` の末尾の数字から読む（`clients/cli/src/descriptor.rs:27-36`、`server/src/infrastructure/client_protocol/descriptor.rs:27-36`）。今はどちらも 1 である。
- CLI は、`GetServerInfo` の応答の protocol と自分の protocol を比べ、等しければ互換あり、自分が大きければサーバが古い、自分が小さければクライアントが古いと判定する（`clients/cli/src/compatibility.rs:27-33`）。
- workflow・review のコマンドは、互換ありでなければ `failed_precondition` で失敗し、サーバが古ければ `releash server restart` を、クライアントが古ければクライアントの更新を案内する（`clients/cli/src/client.rs:22-44`、`clients/cli/src/client.rs:95-103`、`docs/guide/cli.md:462`）。
- `releash status` は、client と server の protocol、判定の結果（`compatible`、`server_older`、`client_older`）、案内を出す。互換なしでも終了コードは 0 である（`clients/cli/src/server.rs:32`、`clients/cli/src/server.rs:52-64`、`docs/guide/cli.md:58-60`）。
- `releash server restart` は、`GetServerInfo` と `StopDaemon` を呼んで稼働中のサーバを止め、CLI と同梱のサーバを起動する（`clients/cli/src/daemon.rs:150-171`、`docs/guide/cli.md:82-84`）。
- アプリは、同梱の CLI の `status --json` を読む。判定が `compatible` でなければ、画面は「サーバに接続できません」と、互換性が無いことと CLI の案内を表示する。画面の操作は「再試行」だけである（`clients/macos/Sources/CLI.swift:82-87`、`clients/macos/Sources/ReleashApp.swift:51-58`）。
- `GetServerInfo` の応答 `ServerInfo` が使う enum は、トップレベルの `ServingStatus` と `CliInstallationStatus` だけで、どちらも違反していない（`proto/client.proto:2101-2111`、`proto/client.proto:2666-2673`、`proto/client.proto:2782-2793`）。
- protocol は 1 から変わったことが無い。互換なしの判定が実際に出た記録は、確かめていない。

## 新旧がつながる場面

- アプリはサーバを自動では再起動しない。フッターは、release が古いサーバに「再起動で更新できます」と手動の「サーバを再起動」を出す（`clients/macos/Sources/FooterView.swift:38-44`、`clients/macos/Sources/FooterView.swift:60-64`）。
- Releash が起動する terminal の中の `releash` と `/usr/local/bin/releash` は、サーバの実行ファイルの隣にある CLI を指す（`docs/guide/cli.md:9`、`docs/guide/cli.md:15`）。

## 出力と表示と保存

- CLI の `--json` は、enum の値を、値ごとの `json_enum_name` と message の `json_wrapper` から組み立てる。proto の値の名前と番号は JSON に出ない（`clients/cli/src/json.rs:17-60`、`proto/client.proto:250-257`）。
- 画面は、状態の色と表示に、proto から生成した Swift の enum の case 名を使う（`clients/macos/Sources/StatusMenu.swift:63`、`clients/macos/Sources/RootListView.swift:301-310`、`clients/macos/Sources/NodeInspector.swift:22`）。
- `server/src` と `clients/cli/src` を `encode_to_vec`、`Message::decode`、`::decode(` で検索した。テストを除く一致のうち、proto の型を bytes にするのは、通信の型どうしの変換（`server/src/adaptor/presenter/connect_wire.rs:8-15`）、発見ファイルの JSON への変換（`server/src/infrastructure/local_api/discovery_record.rs:22-24`）、descriptor の読み込みだった。event store に proto の bytes を保存する箇所は無かった。

## breaking の検査

- `buf.yaml` の breaking は WIRE_JSON を使う（`buf.yaml:23-25`）。
- `buf config ls-breaking-rules --configured-only` の出力で、WIRE_JSON が `ENUM_VALUE_SAME_NAME` と `RPC_SAME_RESPONSE_TYPE` を含むことを確かめた。enum の値の名前と RPC の応答の型を変える PR は、`buf skip breaking` ラベルが無いと `workspace:lint` が失敗する（`project.json:9`、`.github/workflows/ci.yml:107`）。

# Scope / Non-goals

## Scope

- `proto/` の 7 規則の違反 284 件を、すべて直すこと。#2023 は、直すか規則を外すかを未決としていた。この開発で、7 規則のすべてを直すと決めた。
- `buf.yaml` から、規則を外す指定を除くこと。
- protocol を 2 に上げ、変更前の版と変更後の版を互換判定が互換なしと判定すること。
- proto の変更に合わせた、サーバ、CLI、Swift.app の変更。
- proto の置き場所、proto の型の名前、protocol に触れる文書（`AGENTS.md`、`docs/architecture/CONTROLLER.md`、`docs/architecture/PRESENTER.md`、`docs/guide/cli.md`）の記述。

## Non-goals

- 「サーバに接続できません」の画面に、サーバを再起動する操作を足すこと。互換なしのときの再起動は、利用者が terminal で `releash server restart` を実行する。

# Requirements

- R-001: `buf.yaml` の lint は STANDARD の規則を使う。規則を外す指定（`ignore`、`ignore_only`、`except`）と、規則を緩める指定を持たない。
- R-002: `proto/` の全体に対する `buf lint` は、違反 0 件で成功する。
- R-003: `proto/` のどのファイルに STANDARD の規則に反する要素を足しても、`./nx run workspace:lint` が失敗する。
- R-004: 変更後の CLI とサーバの protocol は 2 である。`releash status` は、client と server の protocol に 2 を表示する。
- R-005: 変更後の CLI が変更前のサーバにつなぐと、互換判定はサーバが古いと判定する。workflow・review のコマンドは、`failed_precondition`、終了コード 1 で失敗し、`releash server restart` を案内する。`releash status` は、判定に `server_older` を出し、同じ案内を表示して、終了コード 0 で終わる。
- R-006: 変更後の CLI の `releash server restart` は、稼働中の変更前のサーバを止め、変更後のサーバを起動する。
- R-007: 変更前の CLI が変更後のサーバにつなぐと、互換判定はクライアントが古いと判定する。workflow・review のコマンドは、`failed_precondition`、終了コード 1 で失敗し、クライアントの更新を案内する。`releash status` は、判定に `client_older` を出し、同じ案内を表示して、終了コード 0 で終わる。
- R-008: 変更後のアプリが稼働中の変更前のサーバを見つけると、画面は「サーバに接続できません」と、互換性が無いことと `releash server restart` の案内を表示する。画面は、そのサーバの状態を表示しない。
- R-009: R-008 の画面が出ているときに、利用者が `releash server restart` を実行して「再試行」を押すと、画面は変更後のサーバにつながる。
- R-010（互換性）: 変更後の CLI と変更後のサーバをつないだときの CLI の出力（`--json` の形と値、文言、終了コード）は、変更前の CLI と変更前のサーバをつないだときと同じである。`releash status` が表示する protocol は R-004 に従う。
- R-011（互換性）: 変更後のアプリと変更後のサーバをつないだときの画面の表示と操作は、変更前のアプリと変更前のサーバをつないだときと同じである。
- R-012（互換性）: 変更後のサーバは、変更前のサーバが保存したデータを、変更前と同じ内容で読む。

# Assumptions

- 互換なしの案内を受けた利用者は、terminal で `releash server restart` を実行できる。

# Invariants

- この変更の前後で、CLI の出力（`--json` の形と値、文言、終了コード）、画面の表示と操作、保存済みのデータの読み方は変わらない。範囲は、同じ版の CLI・アプリ・サーバをつないだときの全部のコマンドと画面である。変わるのは、`releash status` が表示する protocol が 2 になることと、変更前の版と変更後の版をつないだときに互換なしの案内が出ることの 2 点である。理由は、#2023 の目的が lint の規則を効かせることで、利用者の workflow が読む CLI の出力と画面を変える要求が無いためである。

# Risks

なし
