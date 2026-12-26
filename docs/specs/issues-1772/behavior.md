## B-004: Command が受け取る環境変数

GIVEN `env` を宣言した Command の Node を持つ workflow 定義がある
AND サーバのプロセスの環境変数に `RELEASH_SESSION_ID` が無い
WHEN サーバが、その Node の Command を起動する
THEN Command は、`env` に宣言した名前で、解決した値を受け取る
AND Command は、`RELEASH_WORKFLOW_EXECUTION_ID` で WorkflowExecution の ID を受け取る
AND Command は、`RELEASH_NODE_EXECUTION_ID` で NodeExecution の ID を受け取る
AND Command は、`RELEASH_WORKTREE_PATH` で Node を実行する worktree のパスを受け取る
AND Command は、サーバのプロセスの環境変数のうち、上の名前と重ならないものを、サーバのプロセスと同じ値で受け取る
AND Command の環境変数に `RELEASH_SESSION_ID` が無い

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-004 | B-004 |
