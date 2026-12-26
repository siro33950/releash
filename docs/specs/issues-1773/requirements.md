# Context

- 入力文書は [#1773「[02] 子プロセスの環境変数の組み立てを 1 か所にまとめる」](https://github.com/siro33950/releash/issues/1773) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/1773` から、入力文書を #1773 と判断した。
- #1773 は、マイルストーン [「07. 子プロセスの環境の組み立てを一本化する」](https://github.com/siro33950/releash/milestone/95) の 2 件目である。1 件目の [#1772](https://github.com/siro33950/releash/issues/1772) は完了している。3 件目の [#1846](https://github.com/siro33950/releash/issues/1846) は、#1773 の後に着手する。
- マイルストーンの本文は、workflow 定義の `env` と Releash が渡す変数の名前がぶつかった場合に、Releash の値を使うと決めている。`RELEASH_` で始まる名前は定義の読み込み時にエラーになるので、ぶつかりうる名前は `PATH` である。
- この文書の「サーバ」は、Releash の daemon を指す。
- この文書の「子プロセス」は、サーバが起動する次の 3 種を指す。Session の provider TUI、Terminal パネルの shell、workflow 定義の Command の Node が起動する Command である。
- この文書の「data dir」は、サーバが起動時に解決した保存先を指す。解決の順序は `docs/guide/cli.md` の「data dir」にある。
- この文書の「`{data_dir}/bin`」は、data dir の直下の `bin` を指す。サーバは、ここに CLI を実行する wrapper を置く。
- この文書の「開発ビルド」は、debug でビルドしたサーバと CLI を指す。開発ビルドの CLI の名前は `releash-dev` である。

# Outcome

対象者は、workflow を書く開発者と、Releash のサーバのコードを読む開発者である。

今は、サーバが Command の `PATH` に `{data_dir}/bin` を足さない。
同じ workflow の中で、Session が呼ぶ `releash` と Command が呼ぶ `releash` が、別のファイルに解決されうる。
`env` に `PATH` を宣言していない開発ビルドの Command は、サーバのプロセスの `PATH` に `releash-dev` が無ければ `releash-dev` を解決できず、`releash` と書くと、インストール済みの本番の `releash` を実行しうる。
workflow を書く開発者は、Command から呼んだ CLI がどのサーバに接続するかを、定義から読み取れない。

サーバのコードでは、子プロセスの環境変数を組み立てる処理が 3 か所に分かれている。
実行されない分岐と、同じ値を重ねて設定する処理も残っている。
コードを読む開発者は、子プロセスの種類ごとに別の箇所を読まないと、渡る変数を把握できない。

変更後は、Command の `PATH` の先頭に `{data_dir}/bin` が入り、Command が呼ぶ `releash` は Session が呼ぶ `releash` と同じファイルになる。
開発ビルドの Command は、`releash-dev` でその開発ビルドの CLI を実行できる。
サーバは、3 種の子プロセスの環境変数を 1 か所で組み立てる。
`PATH` を除き、子プロセスが受け取る環境変数は変更の前と同じである。

# Current Behavior

2026-12-26 に、`feat/issues/1773` の 51dec8416 のコードと文書を読んで確かめた。コマンドは実行していない。

## サーバの起動

- サーバは、起動時に login shell の `PATH` の取得を試みる。取得できた場合は、その値を自分のプロセスの `PATH` に設定する。取得できなかった場合は、自分のプロセスの `PATH` を変えない（`server/src/lib.rs:36-44`）。
- サーバは、起動時に解決した data dir を、自分のプロセスの `RELEASH_DATA_DIR` に設定する（`server/src/lib.rs:35`、`server/src/lib.rs:45`）。
- サーバは、起動時に `{data_dir}/bin` へ wrapper を書く。本番のビルドでは `releash`、開発ビルドでは `releash-dev` と `releash` を書く（`server/src/adaptor/controller/daemon.rs:167-177`、`server/src/infrastructure/platform/path_aliases.rs:14-20`、`path_aliases.rs:74-84`）。
- wrapper は、`RELEASH_DATA_DIR` が空のときだけ data dir を設定し、サーバの実行ファイルの隣にある `releash` を実行する（`path_aliases.rs:58`、`path_aliases.rs:208-215`）。

## 環境変数を組み立てる場所

組み立てる場所は 3 つある。

- Session の provider TUI と Terminal パネルの shell は、terminal を起動する共通の処理を通る。この処理は、サーバのプロセスの `PATH` が空でなければ、`PATH` を `{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値にする。サーバのプロセスの `PATH` が無いか空であれば、`PATH` を `{data_dir}/bin` だけにする（`server/src/adaptor/gateway/terminal_surface/runtime_gateway_impl.rs:828-840`、`path_aliases.rs:122-125`、`path_aliases.rs:143-148`）。wrapper を用意できなければ、terminal の起動は失敗する（`runtime_gateway_impl.rs:834-839`）。
- Session の provider TUI は、上に加えて、Session の起動を準備する処理が組み立てた変数を受け取る。`RELEASH_SESSION_ID`、`RELEASH_DATA_DIR`、`RELEASH_BASE_BRANCH`（解決できた場合）、`RELEASH_PROVIDER_LIFECYCLE_HEALTH_FILE` と、hook 用の `RELEASH_PROVIDER_LIFECYCLE_*` である（`server/src/adaptor/gateway/agent_session/provider_agent_launch_gateway.rs:91-120`、`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:102-118`）。
- Command は、workflow 定義の `env` を解決した値の後に、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` を足した変数を受け取る（`server/src/adaptor/gateway/workflow/workflow_host.rs:18-35`）。Command は、terminal を起動する共通の処理を通らない（`server/src/adaptor/gateway/workflow/node_process.rs:81-91`）。

terminal の起動では、Session の変数、`RELEASH_PTY_ID`、共通の処理の変数の順に設定する（`server/src/infrastructure/terminal/native_pty.rs:305-307`、`native_pty.rs:339-342`）。名前が重なる変数は、後に設定した値が残る。

## Command の `PATH`

- サーバは、組み立てた変数を、サーバのプロセスの環境変数に重ねて Command に渡す（`server/src/infrastructure/process/command_runner.rs:128-133`）。名前が重なる変数は、組み立てた値が残る。`env` に `PATH` を宣言していない Command の `PATH` は、サーバのプロセスの `PATH` と同じ値である。サーバは、Command の `PATH` に `{data_dir}/bin` を足さない。
- workflow 定義の `env` は、`PATH` という名前を宣言できる。宣言できない名前は、`RELEASH_` で始まる名前と、`[A-Za-z_][A-Za-z0-9_]*` に一致しない名前である（`server/src/domain/workflow/value_objects/definition.rs:62-75`）。`env` に `PATH` を宣言すると、解決した値がそのまま Command の `PATH` になる（`workflow_host.rs:19`、`command_runner.rs:133`）。
- `releash-dev` という名前のファイルをサーバが置く場所は、`{data_dir}/bin` だけである（`path_aliases.rs:14-20`、`path_aliases.rs:174-182`）。Settings の「Install CLI command」が設置するのは `/usr/local/bin/releash` で、開発ビルドでは設置できない（`docs/guide/cli.md:9`、`docs/guide/cli.md:13`）。このため、`env` に `PATH` を宣言していない開発ビルドの Command は、サーバのプロセスの `PATH` に `releash-dev` が無ければ、`releash-dev` を解決できない。
- `env` に `PATH` を宣言していない開発ビルドの Command が `releash` を実行すると、shell は、サーバのプロセスの `PATH` を先頭から探し、最初に見つけた `releash` を実行する。最初に見つかる `releash` が本番の CLI である環境では、本番の CLI が実行される。この挙動は、上の 3 点から導いた。実行しては確かめていない。

## `RELEASH_DATA_DIR`

- terminal を起動する共通の処理は、サーバのプロセスの `RELEASH_DATA_DIR` が無いか空のときだけ、子プロセスに `RELEASH_DATA_DIR` を足す（`path_aliases.rs:128-133`）。サーバは起動時にこの変数を設定するので、起動したサーバではこの分岐は実行されない。
- Session の起動を準備する処理は、`RELEASH_DATA_DIR` に data dir を設定する（`provider_agent_launch_gateway.rs:96-99`）。サーバのプロセスから継承する値と同じである。
- 3 種の子プロセスは、どれも `RELEASH_DATA_DIR` で data dir を受け取る。

## 文書

- `docs/guide/cli.md:15-16` は、`{data_dir}/bin` が `PATH` の先頭に入るのは Releash が起動する terminal で、Command Node の `PATH` は異なると書いている。
- `docs/guide/cli.md:479` は、Command Node の `PATH` に `{data_dir}/bin` が入らず、`releash` は `/usr/local/bin` の symlink で解決されると書いている。`docs/guide/cli.md:480` は、Command Node の `RELEASH_DATA_DIR` を「アプリのプロセスから継承した data dir」と書いている。
- `docs/glossary/WORKFLOW.md:287` は、`env` で参照した値を子 process の環境変数へ渡すと書いている。`PATH` の扱いは書いていない。

# Scope / Non-goals

## Scope

- Session の provider TUI、Terminal パネルの shell、Command の環境変数を組み立てる処理。3 か所を 1 か所にまとめる。
- Command の `PATH`。
- workflow 定義の `env` に宣言した `PATH` の扱い。
- 実行されない `RELEASH_DATA_DIR` の分岐と、`RELEASH_DATA_DIR` を重ねて設定する処理。どちらも削除する。
- `docs/guide/cli.md` の `PATH` と `RELEASH_DATA_DIR` の説明。
- `docs/glossary/WORKFLOW.md` の `env` の説明。#1773 は挙げていない。2026-12-26 に、人が Scope に入れると決めた。

## Non-goals

- `PATH` を除く環境変数について、渡す相手と値を変えること。#1773 は、これを #1846 で行うと決めている。

# Requirements

- R-001: Command が受け取る `PATH` は、サーバのプロセスの `PATH` が空でなければ、`{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値である。サーバのプロセスの `PATH` が無いか空であれば、`{data_dir}/bin` だけである。
- R-002: Command の中で `releash` を実行すると、`{data_dir}/bin` の `releash` が実行される。同じサーバが起動した Session の中で `releash` を実行したときと、同じファイルである。サーバのプロセスの `PATH` に別の `releash` があっても、結果は変わらない。
- R-003: 開発ビルドのサーバが起動した Command の中で `releash-dev` を実行すると、その開発ビルドの CLI が実行される。
- R-004: workflow 定義の Command の `env` に `PATH` を宣言しても、Command が受け取る `PATH` は R-001 の値である。`env` の `PATH` から解決した値は、Command に渡らない。その Command は起動する。
- R-005: Session の provider TUI と Terminal パネルの shell が受け取る環境変数は、名前も値も、変更の前と同じである。
- R-006: Command が受け取る環境変数は、`PATH` を除き、名前も値も、変更の前と同じである。
- R-007: `docs/guide/cli.md` の `PATH` と `RELEASH_DATA_DIR` の説明は、R-001 から R-006 の動作と合っている。
- R-008: `docs/glossary/WORKFLOW.md` の `env` の説明は、R-004 の動作と合っている。

# Assumptions

- workflow 定義の `env` で `PATH` を渡している workflow は、変更後に Command の動作が変わる。#1773 がこれを受け入れている。

# Invariants

- `PATH` を除き、子プロセスが受け取る環境変数は変えない。範囲は、Session の provider TUI、Terminal パネルの shell、Command が受け取る変数の名前と値である。`RELEASH_DATA_DIR` の値も含む。渡す変数を揃える変更は #1846 で行うと、#1773 が決めているためである。

# Risks

なし
