# Context

- 入力文書は [#1846「[03] 子プロセスに渡す環境変数を、値が何を表すかで揃える」](https://github.com/siro33950/releash/issues/1846) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/1846` から、入力文書を #1846 と判断した。
- #1846 は、マイルストーン [「07. 子プロセスの環境の組み立てを一本化する」](https://github.com/siro33950/releash/milestone/95) の 3 件目である。1 件目の [#1772](https://github.com/siro33950/releash/issues/1772) と 2 件目の [#1773](https://github.com/siro33950/releash/issues/1773) は完了している。
- マイルストーンの本文は、渡す変数を、値が何を表すかで決めると定めている。Releash 自体を表す `PATH` と `RELEASH_DATA_DIR` は、#1773 で 3 種の子プロセスに揃えた。
- この文書の「サーバ」は、Releash の daemon を指す。
- この文書の「子プロセス」は、サーバが起動する次の 3 種を指す。Session の provider TUI、Terminal パネルの shell、workflow 定義の Command の Node が起動する Command である。
- この文書の「workflow の Session」は、WorkflowExecution の Session の Node が起動した Session を指す。「単独 Session」は、workflow に属さない Session を指す。語の定義は `docs/glossary/DOMAIN.md` にある。
- この文書の「隔離 worktree」は、`worktree: isolated` を指定した Node のためにサーバが作る worktree を指す。定義は `docs/glossary/DOMAIN.md` の「隔離 worktree」にある。
- この文書の「base branch が決まる」は、サーバが worktree の今のブランチの base の名前を選べて、その base の参照があり、base と今のブランチに共通の祖先があることを指す。

# Outcome

対象者は、workflow を書く開発者と、Terminal パネルの shell で CLI を使う利用者である。

今は、子プロセスの種類によって、受け取る変数が違う。
worktree のパスと WorkflowExecution の ID は Command だけが受け取り、base branch は Session だけが受け取る。
workflow を書く開発者は、worktree と WorkflowExecution を参照するコマンドを、Session と Command で別の書き方にしている。
Terminal パネルの shell は worktree のパスを受け取らないので、利用者が `--session-id` を付けずに `releash review list` を実行するとエラーになる。

変更後は、3 種の子プロセスが `RELEASH_WORKTREE_PATH` を受け取る。
Session と Command は、`RELEASH_BASE_BRANCH` を同じ条件で受け取る。
workflow の Session と Command は、`RELEASH_WORKFLOW_EXECUTION_ID` を受け取る。
workflow を書く開発者は、worktree、base branch、WorkflowExecution を参照するコマンドを、Session と Command で同じ書き方にできる。
利用者は、Terminal パネルの shell で、対象を指定せずに `releash review list` を使える。

# Current Behavior

2026-12-27 に、`feat/issues/1846` の 94453a810 のコードと文書を読んで確かめた。コマンドは実行していない。

## 子プロセスが受け取る変数

| 変数 | Session の provider TUI | Terminal パネルの shell | Command |
|---|---|---|---|
| `RELEASH_WORKTREE_PATH` | サーバは足さない | サーバは足さない | 受け取る |
| `RELEASH_BASE_BRANCH` | 受け取る（base branch が決まる場合） | サーバは足さない | サーバは足さない |
| `RELEASH_WORKFLOW_EXECUTION_ID` | サーバは足さない | サーバは足さない | 受け取る |
| `RELEASH_NODE_EXECUTION_ID` | サーバは足さない | サーバは足さない | 受け取る |

- Session の provider TUI が受け取る変数は、hook 用の変数、`PATH`、`RELEASH_SESSION_ID`、`RELEASH_BASE_BRANCH`（base branch が決まる場合）、`RELEASH_PTY_ID` である（`server/src/domain/child_process_environment.rs:110-135`、`child_process_environment.rs:154-169`）。workflow の Session と単独 Session で、変数は同じである。
- Terminal パネルの shell が受け取る変数は、`PATH` と `RELEASH_PTY_ID` である（`child_process_environment.rs:140-147`）。
- Command が受け取る変数は、workflow 定義の `env` を解決した値、`PATH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` である（`child_process_environment.rs:188-210`）。`RELEASH_WORKTREE_PATH` の値は、Command を実行する worktree のパスである（`server/src/domain/workflow/value_objects/node_launch.rs:152-153`）。隔離 worktree で動く Node では、隔離 worktree のパスになる（`server/tests/internal/usecase_workflow_execution_progress_isolated_worktree.rs:21-34`）。
- 3 種の子プロセスは、サーバが足さなかった名前の変数を、サーバのプロセスの環境変数から継承する（`server/src/infrastructure/process/command_runner.rs:128-133`、`server/src/infrastructure/terminal/native_pty.rs:332-334`）。`RELEASH_DATA_DIR` は、この継承で 3 種に渡る。

## base branch

- サーバは、Session の provider TUI を起動する内容を用意するときに、Session が作業する worktree の base branch を求める（`server/src/adaptor/gateway/agent_session/provider_agent_launch_gateway.rs:93-103`）。最初の起動でも、止まっていた Session を起こすときでも、同じ処理を通る（`server/src/usecase/agent_session/agent_session_launch.rs:888-895`、`server/src/usecase/agent_session/authorized_resume.rs:177-182`）。
- サーバは、base の名前を、ブランチごとの指定、リポジトリの設定、既定ブランチの順で選ぶ（`server/src/domain/app_config/entities/repository_config.rs:43-50`）。
- base branch が決まらないのは、次のどれかの場合である。worktree を Git のリポジトリとして開けない。まだコミットが無い。HEAD がブランチを指していない。base の名前を選べない。base の参照が無い。base と今のブランチに共通の祖先が無い（`server/src/adaptor/gateway/repository/git.rs:200-227`、`server/src/adaptor/gateway/repository/git_config.rs:98-128`）。この場合、サーバは `RELEASH_BASE_BRANCH` を足さずに Session を起動する。
- base branch を求める Git の読み取りが技術的な理由で失敗すると、サーバは Session の起動を失敗にする。技術的でない理由で失敗したときは、base branch が決まらない場合と同じに扱う（`provider_agent_launch_gateway.rs:98-103`）。技術的な理由の失敗は、base branch を求める処理が受け取る失敗が `GitError::Technical` の場合である。次の 2 つが当たる。
  - Git の操作が、期限切れか取り消しで止まった（`server/src/adaptor/gateway/shared/operation_context.rs:27-31`）。
  - base の名前を選ぶための読み取りが失敗した。ブランチごとの指定とリポジトリの設定を Git の設定から読む処理と、既定ブランチを調べる処理が当たる（`server/src/adaptor/gateway/repository/git_config.rs:159-178`）。サーバは、この読み取りの失敗を、libgit2 が返したエラーも含めて、技術的な失敗に変える（`server/src/adaptor/gateway/app_config/repository_impl.rs:153-155`、`server/src/adaptor/gateway/app_config/repository_impl.rs:215-220`、`server/src/adaptor/gateway/repository/git.rs:219-225`）。
- base の名前を選ぶための読み取りのほかの箇所で libgit2 が返したエラーは、`GitError::External` になり（`server/src/adaptor/gateway/shared/error_handling.rs:9-13`）、技術的でない理由の失敗である。リポジトリを開く箇所、HEAD を読む箇所、base の参照を読む箇所、共通の祖先を求める箇所が当たる（`server/src/adaptor/gateway/repository/git.rs:200-213`、`server/src/adaptor/gateway/repository/git_config.rs:74-128`）。
- サーバは、Command を起動するときに base branch を求めない（`server/src/adaptor/gateway/workflow/workflow_host.rs:17-23`）。
- サーバが `RELEASH_BASE_BRANCH` を設定するのは、Session の provider TUI を起動する内容を作るときだけである（`child_process_environment.rs:131-133`）。サーバは、この値を、プロセスを起動するときにプロセスの環境変数に設定する（`server/src/infrastructure/terminal/native_pty.rs:332-334`）。`server/src` と `clients` を `RELEASH_BASE_BRANCH` で検索して、ほかに設定する箇所が無いことを確かめた。このため、起動した後にブランチや base の設定を変えても、サーバは起動済みのプロセスの `RELEASH_BASE_BRANCH` を変えない。

## NodeExecution の ID

- Session に届く指示文は、今回の NodeExecution の ID を埋めた `releash workflow output submit` のコマンドを含む（`server/src/domain/workflow/services/prompt_composition.rs:44-76`）。最初の呼び出しの指示文も、会話を引き継いだ呼び出しの指示文も、同じ処理で作る（`prompt_composition.rs:239-260`）。
- `lifetime: singleton` の Session は、同じ実行木の複数の NodeExecution で同じ会話を使う。サーバは Node の完了時にプロセスを止める。その後に利用者が Terminal を開くと、プロセスが起きる。次の呼び出しでプロセスが居れば、そのプロセスを使う（`docs/glossary/DOMAIN.md:125`）。

## Command の起動の失敗

- サーバは、CLI の wrapper を用意できないとき、Command を起動せず、技術的な失敗を返す（`server/src/adaptor/gateway/workflow/node_process.rs:81-85`）。サーバは、この失敗を、その NodeExecution の起動の失敗として記録する（`server/src/usecase/workflow/execution_progress/node_start.rs:247-266`）。

## `releash review list`

- `releash review list` は、`--session-id` があれば、その Session の worktree の Thread を一覧にする。`--session-id` が無ければ、`RELEASH_WORKTREE_PATH` の worktree が属する workspace の Thread を一覧にする。`--session-id` も `RELEASH_WORKTREE_PATH` も無ければ、`RELEASH_WORKTREE_PATH is required` のエラーで終わる（`clients/cli/src/commands.rs:399-410`）。
- このため、Session と Terminal パネルの shell で `--session-id` を付けずに実行すると、サーバのプロセスの環境変数に `RELEASH_WORKTREE_PATH` が無ければ、エラーになる。
- 画面は、Terminal パネルの shell を、workspace の worktree のパスを作業ディレクトリにして開く（`clients/macos/Sources/AppModel.swift:281-289`）。

## 文書

- `docs/guide/cli.md:476-486` の表は、`RELEASH_BASE_BRANCH` を Session だけ、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` を Command Node だけが受け取ると書いている。
- `docs/guide/cli.md:494-508` は、Session からは `--session-id "$RELEASH_SESSION_ID"` を付けて `review list` を使い、Command Node からは `--session-id` を省くと書いている。
- `docs/guide/cli.md:188` は、Session が NodeExecution の ID を指示文で受け取り、Command Node が `RELEASH_NODE_EXECUTION_ID` で受け取ると書いている。

# Scope / Non-goals

## Scope

- Session の provider TUI、Terminal パネルの shell、Command に渡す、`RELEASH_WORKTREE_PATH`、`RELEASH_BASE_BRANCH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID` の、渡す相手と値。
- `docs/guide/cli.md` の環境変数の表と、使い方の説明。

## Non-goals

なし

# Requirements

- R-001: Session の provider TUI、Terminal パネルの shell、Command は、`RELEASH_WORKTREE_PATH` で、サーバがその子プロセスを起動した worktree のパスを受け取る。子プロセスの中で別のディレクトリに移動しても、値は変わらない。
- R-002: 隔離 worktree で動く Node の Session と Command が受け取る `RELEASH_WORKTREE_PATH` は、その隔離 worktree のパスである。
- R-003: Terminal パネルの shell で、`--session-id` を付けずに `releash review list` を実行すると、その shell を開いた worktree の Thread の一覧が出る。
- R-004: base branch が決まる worktree で起動した Session と Command は、`RELEASH_BASE_BRANCH` で、その worktree の base branch を受け取る。Command の base branch の決め方は、変更の前の Session と同じである。
- R-005: base branch が決まらない worktree では、サーバは Session と Command に `RELEASH_BASE_BRANCH` を足さない。その Session と Command は起動する。
- R-006: Command の起動時に、base branch を求める Git の読み取りが技術的な理由で失敗すると、サーバはその Command を起動せず、その NodeExecution の起動の失敗として扱う。
- R-007: サーバは、Terminal パネルの shell に `RELEASH_BASE_BRANCH` を足さない。
- R-008: workflow の Session と Command は、`RELEASH_WORKFLOW_EXECUTION_ID` で、自分が属する WorkflowExecution の ID を受け取る。
- R-009: サーバは、単独 Session と Terminal パネルの shell に `RELEASH_WORKFLOW_EXECUTION_ID` を足さない。
- R-010: Command は、`RELEASH_NODE_EXECUTION_ID` で NodeExecution の ID を受け取る。サーバは、Session と Terminal パネルの shell に `RELEASH_NODE_EXECUTION_ID` を足さない。
- R-011: Session に届く指示文は、今回の NodeExecution の ID を埋めた提出のコマンドを含む。`lifetime: singleton` の Session の 2 回目の呼び出しで、指示文のコマンドで提出した Artifact は、2 回目の NodeExecution に付く。
- R-012: `RELEASH_SESSION_ID`、`RELEASH_PTY_ID`、hook 用の変数は、渡す相手も値も、変更の前と同じである。
- R-013: `docs/guide/cli.md` の環境変数の表と使い方の説明は、R-001 から R-012 の動作と合っている。

# Assumptions

- Session と Command が受け取る `RELEASH_BASE_BRANCH` は、起動時の値である。起動した後にブランチや base の設定を変えると、値は古くなる。#1846 は、Session と Command についてはこれを受け入れ、Terminal パネルの shell には渡さないと決めている。
- `lifetime: singleton` の Session は、プロセスが起きていれば、次の呼び出しでもそのプロセスを使う。#1846 は、これを前提に、`RELEASH_NODE_EXECUTION_ID` を Session に渡さないと決めている。

# Invariants

- `RELEASH_SESSION_ID`、`RELEASH_PTY_ID`、hook 用の変数は変えない。範囲は、渡す相手と値である。#1846 が、変えないと決めているためである。
- Session に届く指示文に埋め込んでいる NodeExecution の ID は残す。Session は、起きているプロセスを次の呼び出しでも使うことがあり、環境変数では今回の NodeExecution の ID を受け取れないためである。
- workflow 定義の `env` は Command だけが持つ。Releash が渡す変数と名前がぶつかった場合は、Releash の値を使う。マイルストーンの本文が、変えないと決めているためである。

# Risks

なし
