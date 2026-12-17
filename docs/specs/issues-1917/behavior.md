## B-001: YAML の Session の `completion` に書いた `delegate`

GIVEN `artifact` を持つ Session の `completion` に `delegate` を書いた YAML の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `completion` についての `WFS002` の Error の Diagnostic が出る

## B-002: YAML の Session 以外の Node の `completion` に書いた `delegate`

GIVEN Command の `completion` に `delegate` を書いた YAML の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `completion` についての `WFS002` の Error の Diagnostic が出る

## B-003: Lua の Session の値に書いた `delegate{...}`

GIVEN `artifact` を持つ Session の値に `delegate{...}` と書いた Lua の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `WFS010` の Error の Diagnostic が出る

## B-004: Lua の `r.session` の引数に書いた `completion = { delegate = ... }`

GIVEN `r.session` の引数に `completion = { delegate = ... }` と書いた Lua の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `completion` についての `WFS002` の Error の Diagnostic が出る

## B-005: Lua の Session の値の `delegate` と `child` の参照

GIVEN Artifact の Contract に、boolean の field `delegate` と `child` を持つ Session がある
AND その Session の値の `delegate` と `child` を、辺の条件に書いた Lua の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN Error の Diagnostic が出ない

## B-006: workflow 定義の詳細の画面

GIVEN `completion` を書いた Node を持つ workflow 定義がある
WHEN 利用者が、設定でその workflow 定義の詳細を開く
THEN どの Node にも `delegate` の行が出ない

## B-007: workflow 定義の詳細を返す API の応答

GIVEN `completion` を書いた Node を持つ workflow 定義がある
WHEN client が、その workflow 定義の詳細を API で取得する
THEN 応答のどの Node の `completion` も、`delegate` を持たない

## B-008: Lua の補完ファイル

WHEN Releash が Lua の補完ファイルを作る
THEN 補完ファイルは、Session の値の `delegate` と `child` を持たない
AND 補完ファイルは、`delegate{...}` の引数の型を持たない

## B-009: 例のタスクごとの実装

GIVEN 書き換えた `workflows/examples/full-cycle-development.yml` の実行で、詳細設計が 2 つのタスクを出している
WHEN 実行木が、タスクごとの実装へ進む
THEN 2 つのタスクの実装担当が、並んで動く

## B-010: 例の定義の検査

WHEN 利用者が、書き換えた `workflows/examples/full-cycle-development.yml` に定義の検査をかける
THEN Diagnostic が 0 件である

## B-011: 文書の delegate の説明

WHEN 読者が、`docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` の 4 つの文書を読む
THEN どの文書にも、delegate の説明が無い
AND `docs/guide/workflow/common.md` の Diagnostic の code の表に、delegate の誤りの説明が無い

## B-012: Terminal を開いたときの再開の規則

WHEN 読者が、`docs/glossary/WORKFLOW.md` を読む
THEN 利用者が Terminal を開いたときに会話の記録か作業場所が無い場合の規則が、変更前と同じ内容で載っている

## B-013: リポジトリに残る記述

リポジトリは、`docs/specs/` を除いて、workflow の delegate を指す記述を持たない。

## B-014: `delegate_result_injected` を含む過去の実行木

GIVEN 事実 `delegate_result_injected` を含む実行木が、worktree W に属している
WHEN 利用者が、W の Node の表を開く
THEN その実行木が、読み込めない実行の行として 1 行で出る
AND その行は、今の版が知らない種類の事実があることと、事実の種類の名前 `delegate_result_injected` を出す

## B-015: 例の実装担当が検証の結果を受け取る

GIVEN 書き換えた `workflows/examples/full-cycle-development.yml` の実行で、あるタスクの実装担当と検証担当が、1 回ずつ提出している
WHEN 辺が、同じタスクの実装担当へ戻る
THEN 実装担当は、前のやり取りを保った同じ会話で、検証の結果を受け取る

## B-016: 例の往復の上限

GIVEN 書き換えた `workflows/examples/full-cycle-development.yml` の実行で、あるタスクの往復が、`loop_guard` の上限の回数に達している
WHEN 辺が、同じタスクの実装担当へ戻ろうとする
THEN 実行木は、そのタスクの実装担当へ戻らない

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003, B-004 |
| R-003 | B-005 |
| R-004 | B-006, B-007 |
| R-005 | B-008 |
| R-006 | B-009, B-015, B-016 |
| R-007 | B-010 |
| R-008 | B-011 |
| R-009 | B-012 |
| R-010 | B-013 |
| R-011 | B-014 |
