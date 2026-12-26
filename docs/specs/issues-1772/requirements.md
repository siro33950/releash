# Context

- 入力文書は [#1772「[01] Command Node の、使われていない session_id の分岐を削除する」](https://github.com/siro33950/releash/issues/1772) である。
- #1772 は、マイルストーン [「07. 子プロセスの環境の組み立てを一本化する」](https://github.com/siro33950/releash/milestone/95) の 1 件目である。マイルストーンの本文は、#1772 を、残りの 2 件（#1773、#1846）と独立した作業としている。
- この文書の「Command」は、workflow 定義の Command の Node が起動する子プロセスを指す。Node の種類は `docs/glossary/DOMAIN.md` の「Command」にある。
- この文書の「Command の起動内容」は、サーバが Command を起動するときに、起動する処理へ渡す値の組を指す。
- この文書の「Session の ID」は、Releash が Session に付ける ID を指す。Releash は、Session の子プロセスに、この ID を環境変数 `RELEASH_SESSION_ID` で渡す。

# Outcome

対象者は、Releash のサーバのコードを読む開発者である。

今のコードには、Command に `RELEASH_SESSION_ID` を足す分岐と、Session に属する Command があると説明するコメントがある。
しかし、Command の起動内容に Session の ID を入れる経路は無く、この分岐は実行されない。
コードを読む開発者は、Command に `RELEASH_SESSION_ID` が渡ることがあると誤解する。

変更後は、Command の起動内容が Session の ID を持たず、`RELEASH_SESSION_ID` を足す分岐とその説明がコードから無くなる。
Command に渡る環境変数は、変更の前と同じである。

# Current Behavior

2026-12-26 に、main の 2c2fe42a0 のコードと文書を読んで確かめた。
#1772 の「現状」が挙げる 5 点は、どれも次の箇所で確かめられた。

- サーバは、Command の環境変数を次の順に組み立てる。まず workflow 定義の `env` を解決した値を並べ、その後に `RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` を足す（`server/src/adaptor/gateway/workflow/workflow_host.rs:18-33`）。
- Command の起動内容が Session の ID を持つときに限り、サーバは最後に `RELEASH_SESSION_ID` を足す（`workflow_host.rs:34-36`）。
- Command の起動内容は、Session の ID を、値が無いこともある項目として持つ（`server/src/domain/workflow/value_objects/node_launch.rs:155-156`）。
- テスト以外で Command の起動内容を作る箇所は 1 つで、Session の ID には値を入れない（`server/src/usecase/workflow/execution_progress/node_start.rs:95-102`）。
- テストで Command の起動内容を作る箇所は 4 つで、どれも Session の ID に値を入れない（`server/src/adaptor/gateway/workflow/workflow_host_test.rs:18`、`server/src/usecase/workflow/execution_progress/command_test_support.rs:27`、`server/tests/internal/usecase_workflow_execution_progress.rs:3722`、`6587`）。
- Command の起動内容を作る箇所は、次のコマンドで数えた。出力は、上の 5 か所と、定義の 1 か所（`node_launch.rs:146`）だった。

```sh
grep -rn "CommandLaunch {" server clients --include="*.rs"
```

- Command の起動内容が持つ Session の ID を読む箇所は、`workflow_host.rs:34` だけである。`server/src`、`server/tests`、`clients` の `*.rs` を `launch\.session_id` で検索して確かめた。
- コメントは、Session に属する Command があるように説明している。`workflow_host.rs:17` は「Session に属する Command では、最後に `RELEASH_SESSION_ID` を足す」と書き、`node_launch.rs:155` は「Command を実行する Session の ID。Session に属さない Command では None」と書いている。
- サーバは、組み立てた環境変数を、サーバのプロセスの環境変数に重ねて Command に渡す。サーバのプロセスの環境変数は消さない（`server/src/adaptor/gateway/workflow/node_process.rs:81-85`、`server/src/infrastructure/process/command_runner.rs:128-133`）。名前が重なる変数は、組み立てた値が残る。Rust の標準ライブラリの文書は、`Command::envs` で明示した変数が、親プロセスから継承した変数に優先すると定めている。
- workflow 定義の `env` は、`RELEASH_` で始まる名前を宣言できない（`server/src/domain/workflow/value_objects/definition.rs:72-74`、`docs/glossary/WORKFLOW.md:287`）。
- `docs/guide/cli.md` の「Releash が子プロセスに注入する環境変数」の表は、Command Node に `RELEASH_SESSION_ID` を渡さないと書いている（`docs/guide/cli.md:481`）。
- `workflows/examples/full-cycle-development.yml` の Command のうち、`resolve_open_threads`（495 行、498 行）、`scan_open_threads`（743 行）、`check_full_review_threads`（1004 行）は、`$RELEASH_SESSION_ID` を `releash review` の `--session-id` に渡している。

# Scope / Non-goals

## Scope

- Command の起動内容が持つ Session の ID。
- Command の環境変数に `RELEASH_SESSION_ID` を足す分岐。
- 上の 2 つを説明するコメント。

## Non-goals

- `workflows/examples/full-cycle-development.yml` の Command 3 か所（`resolve_open_threads`、`scan_open_threads`、`check_full_review_threads`）は直さない。#1772 は、`releash review resolve` の `--session-id` が必須で、直すには CLI の仕様を決める必要があることを理由に、この 3 か所を対象から外している。

# Requirements

- R-004: Command に渡る環境変数は、変更の前と同じである。Command は、workflow 定義の `env` に宣言した名前で、解決した値を受け取る。Command は、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` で、サーバが足す値を受け取る。Command は、サーバのプロセスの環境変数のうち、これらの名前と重ならないものを、サーバのプロセスと同じ値で受け取る。サーバは、Command の環境変数に `RELEASH_SESSION_ID` を足さない。

# Assumptions

なし

# Invariants

- Command に渡る環境変数は変えない。範囲は、Command が受け取る変数の名前と値である。#1772 が、使われていないコードの削除だけを目的とし、Command に渡る環境変数を変えないと定めているためである。

# Risks

なし
