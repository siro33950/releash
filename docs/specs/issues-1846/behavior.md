## B-001: workflow の Session が受け取る worktree、base branch、WorkflowExecution

GIVEN base branch が決まる worktree がある
AND Session の Node を持ち、どの Node にも `worktree: isolated` を指定していない workflow 定義がある
WHEN サーバが、その worktree で開始した WorkflowExecution の Session を起動する
THEN Session の provider TUI は、`RELEASH_WORKTREE_PATH` でその worktree のパスを受け取る
AND Session の provider TUI は、`RELEASH_BASE_BRANCH` でその worktree の base branch を受け取る
AND Session の provider TUI は、`RELEASH_WORKFLOW_EXECUTION_ID` でその WorkflowExecution の ID を受け取る

## B-002: Command が受け取る worktree、base branch、WorkflowExecution、NodeExecution

GIVEN base branch が決まる worktree がある
AND Command の Node を持ち、どの Node にも `worktree: isolated` を指定していない workflow 定義がある
WHEN サーバが、その worktree で開始した WorkflowExecution の Command を起動する
THEN Command は、`RELEASH_WORKTREE_PATH` でその worktree のパスを受け取る
AND Command は、`RELEASH_BASE_BRANCH` でその worktree の base branch を受け取る
AND Command は、`RELEASH_WORKFLOW_EXECUTION_ID` でその WorkflowExecution の ID を受け取る
AND Command は、`RELEASH_NODE_EXECUTION_ID` でその NodeExecution の ID を受け取る

## B-003: Session と Command で同じ base branch

GIVEN base branch が決まる worktree がある
AND Session の Node と Command の Node を持ち、どの Node にも `worktree: isolated` を指定していない workflow 定義がある
WHEN サーバが、その worktree で開始した WorkflowExecution の Session と Command を起動する
THEN Session の provider TUI と Command が受け取る `RELEASH_BASE_BRANCH` は、同じ値である

## B-004: 隔離 worktree で動く Session と Command

GIVEN `worktree: isolated` を指定した Session の Node と Command の Node を持つ workflow 定義がある
WHEN サーバが、それぞれの Node の隔離 worktree を作り、Session と Command を起動する
THEN Session の provider TUI が受け取る `RELEASH_WORKTREE_PATH` は、その Session の隔離 worktree のパスである
AND Command が受け取る `RELEASH_WORKTREE_PATH` は、その Command の隔離 worktree のパスである

## B-005: Terminal パネルの shell が受け取る変数

GIVEN worktree がある
AND サーバのプロセスの環境変数に、`RELEASH_BASE_BRANCH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID` が無い
WHEN 利用者が、その worktree で Terminal パネルの shell を開く
THEN shell は、`RELEASH_WORKTREE_PATH` でその worktree のパスを受け取る
AND shell の環境変数に、`RELEASH_BASE_BRANCH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID` は無い

## B-006: 移動した後の `RELEASH_WORKTREE_PATH`

GIVEN 利用者が、worktree で Terminal パネルの shell を開いている
WHEN 利用者が、shell の中で別の worktree のディレクトリに移動する
THEN shell の `RELEASH_WORKTREE_PATH` は、shell を開いた worktree のパスのままである

## B-007: Terminal パネルの shell での `releash review list`

GIVEN Thread がある worktree がある
AND 利用者が、その worktree で Terminal パネルの shell を開いている
WHEN 利用者が、shell で `--session-id` を付けずに `releash review list` を実行する
THEN その worktree の Thread の一覧が出る

## B-008: base branch が決まらない worktree の Session と Command

GIVEN base branch が決まらない worktree がある
AND Session の Node と Command の Node を持ち、どの Node にも `worktree: isolated` を指定していない workflow 定義がある
AND サーバのプロセスの環境変数に、`RELEASH_BASE_BRANCH` が無い
WHEN サーバが、その worktree で開始した WorkflowExecution の Session と Command を起動する
THEN Session と Command は起動する
AND Session の provider TUI と Command の環境変数に、`RELEASH_BASE_BRANCH` は無い

## B-009: base branch を求める Git の読み取りが失敗したときの Command

GIVEN Command の Node を持つ workflow 定義がある
AND その Command を実行する worktree で、base branch を求める Git の読み取りが技術的な理由で失敗する
WHEN サーバが、その Node の Command を起動しようとする
THEN Command は起動しない
AND その NodeExecution は、起動の失敗になる

## B-010: 単独 Session が受け取る変数

GIVEN base branch が決まる worktree がある
AND サーバのプロセスの環境変数に、`RELEASH_WORKFLOW_EXECUTION_ID` と `RELEASH_NODE_EXECUTION_ID` が無い
WHEN 利用者が、その worktree で単独 Session を開始する
THEN Session の provider TUI は、`RELEASH_WORKTREE_PATH` でその worktree のパスを受け取る
AND Session の provider TUI は、`RELEASH_BASE_BRANCH` でその worktree の base branch を受け取る
AND Session の provider TUI の環境変数に、`RELEASH_WORKFLOW_EXECUTION_ID` と `RELEASH_NODE_EXECUTION_ID` は無い

## B-011: workflow の Session は NodeExecution の ID を環境変数で受け取らない

GIVEN Session の Node を持つ workflow 定義がある
AND サーバのプロセスの環境変数に、`RELEASH_NODE_EXECUTION_ID` が無い
WHEN サーバが、その Node の Session を起動する
THEN Session の provider TUI の環境変数に、`RELEASH_NODE_EXECUTION_ID` は無い
AND Session に届く指示文は、その NodeExecution の ID を埋めた提出のコマンドを含む

## B-012: `singleton` の Session の 2 回目の呼び出しでの提出

GIVEN `lifetime: singleton` の Session を 2 回呼ぶ workflow 定義がある
AND 1 回目の呼び出しが完了している
AND 利用者が Terminal を開いて、その Session のプロセスを起こしている
WHEN サーバが 2 回目の呼び出しの指示文を Session に届け、Session が指示文のコマンドで Artifact を提出する
THEN 提出した Artifact は、2 回目の NodeExecution に付く

## B-013: 変えない変数

GIVEN base branch が決まる worktree がある
AND サーバのプロセスの環境変数に、`RELEASH_SESSION_ID`、`RELEASH_PTY_ID`、`RELEASH_PROVIDER_LIFECYCLE_*` が無い
WHEN サーバが、その worktree で Session の provider TUI、Terminal パネルの shell、Command を起動する
THEN Session の provider TUI は、`RELEASH_SESSION_ID` で Session の ID を、`RELEASH_PTY_ID` で terminal の ID を受け取る
AND Session の provider TUI は、hook 用の `RELEASH_PROVIDER_LIFECYCLE_*` を、変更の前と同じ名前と値で受け取る
AND Terminal パネルの shell は、`RELEASH_PTY_ID` で terminal の ID を受け取る
AND Terminal パネルの shell と Command の環境変数に、`RELEASH_SESSION_ID` と `RELEASH_PROVIDER_LIFECYCLE_*` は無い
AND Command の環境変数に、`RELEASH_PTY_ID` は無い

## B-014: `docs/guide/cli.md` の説明

GIVEN 変更後の `docs/guide/cli.md` がある
WHEN 読み手が、「Releash が子プロセスに注入する環境変数」の表と「agent からの使い方」を読む
THEN 表は、`RELEASH_WORKTREE_PATH` を、Session、Terminal パネルの shell、Command Node が受け取ると書いている
AND 表は、`RELEASH_BASE_BRANCH` を、Session と Command Node が base branch の決まる場合に受け取り、Terminal パネルの shell は受け取らないと書いている
AND 表は、`RELEASH_WORKFLOW_EXECUTION_ID` を、workflow の Session と Command Node が受け取り、単独 Session と Terminal パネルの shell は受け取らないと書いている
AND 表は、`RELEASH_NODE_EXECUTION_ID` を、Command Node だけが受け取ると書いている
AND 使い方の説明は、Terminal パネルの shell で `--session-id` を省いて `releash review list` を使えると書いている

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002, B-005, B-006, B-010 |
| R-002 | B-004 |
| R-003 | B-007 |
| R-004 | B-001, B-002, B-003, B-010 |
| R-005 | B-008 |
| R-006 | B-009 |
| R-007 | B-005 |
| R-008 | B-001, B-002 |
| R-009 | B-005, B-010 |
| R-010 | B-002, B-005, B-010, B-011 |
| R-011 | B-011, B-012 |
| R-012 | B-013 |
| R-013 | B-014 |
