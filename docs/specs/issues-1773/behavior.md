## B-001: Command の `PATH`

GIVEN Command の Node を持つ workflow 定義がある
AND サーバのプロセスの `PATH` が空でない
WHEN サーバが、その Node の Command を起動する
THEN Command が受け取る `PATH` は、`{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値である

## B-002: Command が実行する `releash`

GIVEN サーバのプロセスの `PATH` に、`{data_dir}/bin` とは別のディレクトリの `releash` がある
WHEN Command が `releash` を実行する
THEN `{data_dir}/bin` の `releash` が実行される

## B-003: Session と Command で同じ `releash`

GIVEN Session の Node と Command の Node を持つ workflow 定義がある
WHEN 同じサーバが起動した Session と Command が、それぞれ `releash` を実行する
THEN Session と Command で、同じファイルが実行される

## B-004: 開発ビルドの Command が実行する `releash-dev`

GIVEN 開発ビルドのサーバが動いている
AND サーバのプロセスの `PATH` に `releash-dev` が無い
WHEN そのサーバが起動した Command が `releash-dev` を実行する
THEN その開発ビルドの CLI が実行される

## B-005: `env` に `PATH` を宣言した Command

GIVEN `env` に `PATH` を宣言した Command の Node を持つ workflow 定義がある
AND サーバのプロセスの `PATH` が空でない
AND `env` の `PATH` から解決した値は、サーバのプロセスの `PATH` と異なる
WHEN サーバが、その Node の Command を起動する
THEN Command は起動する
AND Command が受け取る `PATH` は、`{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値である

## B-006: Session の provider TUI が受け取る環境変数

GIVEN base branch を解決できる worktree がある
AND サーバのプロセスの `PATH` が空でない
WHEN サーバが、その worktree で Session の provider TUI を起動する
THEN provider TUI が受け取る `PATH` は、`{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値である
AND provider TUI は、`RELEASH_DATA_DIR` で data dir を受け取る
AND provider TUI は、`RELEASH_SESSION_ID` で Session の ID を受け取る
AND provider TUI は、`RELEASH_BASE_BRANCH` で worktree の base branch を受け取る
AND provider TUI は、`RELEASH_PTY_ID` で terminal の ID を受け取る
AND provider TUI は、hook 用の `RELEASH_PROVIDER_LIFECYCLE_*` を、変更の前と同じ名前と値で受け取る
AND サーバは、provider TUI の環境変数に `RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH` を足さない

## B-007: Terminal パネルの shell が受け取る環境変数

GIVEN worktree がある
AND サーバのプロセスの `PATH` が空でない
WHEN サーバが、その worktree で Terminal パネルの shell を起動する
THEN shell が起動時に受け取る `PATH` は、`{data_dir}/bin`、`:`、サーバのプロセスの `PATH` の順に並べた値である
AND shell は、`RELEASH_DATA_DIR` で data dir を受け取る
AND shell は、`RELEASH_PTY_ID` で terminal の ID を受け取る
AND サーバは、shell の環境変数に `RELEASH_SESSION_ID`、`RELEASH_BASE_BRANCH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、`RELEASH_WORKTREE_PATH`、`RELEASH_PROVIDER_LIFECYCLE_*` を足さない

## B-008: Command が受け取る `PATH` 以外の環境変数

GIVEN `env` に `PATH` 以外の名前を宣言した Command の Node を持つ workflow 定義がある
WHEN サーバが、その Node の Command を起動する
THEN Command は、`env` に宣言した名前で、解決した値を受け取る
AND Command は、`RELEASH_DATA_DIR` で data dir を受け取る
AND Command は、`RELEASH_WORKFLOW_EXECUTION_ID` で WorkflowExecution の ID を受け取る
AND Command は、`RELEASH_NODE_EXECUTION_ID` で NodeExecution の ID を受け取る
AND Command は、`RELEASH_WORKTREE_PATH` で Node を実行する worktree のパスを受け取る
AND Command は、サーバのプロセスの環境変数のうち、`PATH` と上の名前を除くものを、サーバのプロセスと同じ値で受け取る
AND サーバは、Command の環境変数に `RELEASH_SESSION_ID`、`RELEASH_BASE_BRANCH`、`RELEASH_PTY_ID`、`RELEASH_PROVIDER_LIFECYCLE_*` を足さない

## B-009: `docs/guide/cli.md` の説明

GIVEN 変更後の `docs/guide/cli.md` がある
WHEN 読み手が、「インストール」の節と「Releash が子プロセスに注入する環境変数」の表を読む
THEN Command Node の `PATH` の説明は、`{data_dir}/bin` を先頭に足すと書いている
AND `{data_dir}/bin` の `releash` が優先される子プロセスの説明は、Command Node を含んでいる
AND Command Node の `PATH` が Session や Terminal パネルの shell と異なるという記述は無い
AND 3 種の子プロセスの `RELEASH_DATA_DIR` の説明は、どれも data dir と書いている

## B-010: `docs/glossary/WORKFLOW.md` の説明

GIVEN 変更後の `docs/glossary/WORKFLOW.md` がある
WHEN 読み手が、Command の `env` の説明を読む
THEN `env` に `PATH` を宣言しても、その値は Command に渡らず、Command は Releash が組み立てた `PATH` を受け取ると書いている

## B-011: サーバの `PATH` が空のときの Command の `PATH`

GIVEN Command の Node を持つ workflow 定義がある
AND サーバのプロセスの `PATH` が無いか空である
WHEN サーバが、その Node の Command を起動する
THEN Command が受け取る `PATH` は、`{data_dir}/bin` だけである

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-011 |
| R-002 | B-002, B-003 |
| R-003 | B-004 |
| R-004 | B-005 |
| R-005 | B-006, B-007 |
| R-006 | B-008 |
| R-007 | B-009 |
| R-008 | B-010 |
