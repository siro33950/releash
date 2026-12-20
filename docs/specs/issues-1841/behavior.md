## B-001: 同じ誤りを持つ YAML と Lua の定義

GIVEN 別の Sequence の子へ遷移する定義を、YAML と Lua で書いてある
AND Lua の定義に、Lua の書き方の誤りは無く、`name` はファイル名と同じである
WHEN 利用者が、2 つの定義を診断する
THEN Lua の定義に出る Diagnostic は、YAML の定義に出る Diagnostic と、件数、`code`、`stage`、`message` が同じである

## B-002: どの Sequence の子でもない Node へ遷移する Lua の定義

GIVEN Sequence の子の `rules` が、どの Sequence の子でもない Node へ遷移する Lua の定義がある
AND その定義に、Lua の書き方の誤りは無く、`name` はファイル名と同じである
AND 同じ内容の YAML の定義は、診断で Diagnostic が出ない
WHEN 利用者が、Lua の定義を診断する
THEN Diagnostic が出ない

## B-003: Contract を付けていない input の field を参照する Lua の定義

GIVEN Contract を付けていない input の field を、子の `inputs` に渡す Lua の定義がある
AND その定義に、Lua の書き方の誤りは無く、`name` はファイル名と同じである
AND 同じ内容の YAML の定義は、診断で Diagnostic が出ない
WHEN 利用者が、Lua の定義を診断する
THEN Diagnostic が出ない

## B-004: 中身が同じ、名前を付けない Contract を 2 回作る Lua の定義

GIVEN 中身が同じ、名前を付けない Contract を 2 回作り、Fanout の `items` の要素と子の input に使う Lua の定義がある
AND その定義に、Lua の書き方の誤りは無く、`name` はファイル名と同じである
AND 1 つの Contract を `items` の要素と子の input の両方から参照する、同じ内容の YAML の定義は、診断で Diagnostic が出ない
WHEN 利用者が、その定義を診断する
THEN Diagnostic が出ない

## B-005: builder に未知の項目を渡した Lua の定義

GIVEN builder に未知の項目を渡した Lua の定義がある
WHEN 利用者が、その定義を診断する
THEN `WFS002` の Error の Diagnostic が出る

## B-006: Lua で参照した、存在しない facet

GIVEN 存在しない facet を Session の `facets` に書いた定義を、YAML と Lua で書いてある
WHEN 利用者が、2 つの定義を診断する
THEN どちらの定義にも `FAC002` の Error の Diagnostic が出る
AND Lua の定義に `WFR900` の Diagnostic は出ない

## B-007: 中身が同じ、名前を付けない Contract の数

GIVEN 中身が同じ、名前を付けない Contract を 2 回作り、2 つの Node の `artifact` に使う Lua の定義がある
WHEN 利用者が、その workflow 定義の詳細を開く
THEN 2 つの Node の `artifact` は、同じ 1 つの Contract を指す

## B-008: 同じ `name` を付けた Lua の Node

GIVEN 2 つの Command に同じ `name` を付け、1 つの Sequence の子として並べた Lua の定義がある
WHEN 利用者が、その定義を診断する
THEN 名前の重複の Diagnostic が出ない

## B-009: 定義の内容の誤りを複数持つ Lua の定義

GIVEN `main` の子の Command `first` が、別の Sequence `group` の子 `inner_b` へ遷移する Lua の定義がある
AND `first` の `command` は空である
AND その定義に、ほかの誤りは無い
WHEN 利用者が、その定義を診断する
THEN Diagnostic は 4 件である
AND 1 件は、`group` についての `WFC006` である
AND 2 件は、`group` と `inner_b` についての `WFC001` である
AND 1 件は、`first` についての `WFS006` である
AND それぞれの Diagnostic の位置は、その Diagnostic が指す Node を作る builder を書いた Lua の行を指す

## B-010: YAML の Fanout に書いた `artifact`

GIVEN Fanout に `artifact` を書いた Node と、Sequence に `artifact` を書いた Node を持つ YAML の定義がある
WHEN 利用者が、その定義を診断する
THEN どちらの Node にも、`code` が `WFS008`、`stage` が `parse_shape` の Error の Diagnostic が出る
AND Fanout の Node の Diagnostic の `message` は、Fanout が Artifact を宣言できないことを述べる

## B-011: Lua の `r.fanout{}` と `r.sequence{}` に渡した `artifact`

GIVEN `r.fanout{}` に `artifact` を渡した Lua の定義と、`r.sequence{}` に `artifact` を渡した Lua の定義がある
WHEN 利用者が、2 つの定義を診断する
THEN どちらの定義にも、`WFS002` の Error の Diagnostic が出る

## B-012: 補完ファイルが示す内容

WHEN Releash が補完ファイルを作る
THEN 補完ファイルが builder ごとに示す項目の名前は、Lua の読み込みがその builder で受け付ける項目の名前と一致する
AND 補完ファイルが省略できないと示す項目は、Lua の読み込みが省略を Error にする項目と一致する
AND 補完ファイルが項目ごとに示す値の形は、Lua の読み込みがその項目で受け付ける値の形と一致する
AND 補完ファイルは、`r.fanout{}` と `r.sequence{}` に `artifact` を持たない

## B-013: 補完ファイルと Lua の読み込みの食い違い

GIVEN 補完ファイルが示す内容と、Lua の読み込みが受け付けるものが食い違う変更がある
WHEN 開発者が、リポジトリのテストを実行する
THEN 補完ファイルと Lua の読み込みの一致を検査するテストが、その食い違いを理由に失敗する

## B-014: builtin の一覧

WHEN 利用者が、workflow を起動するために、定義の選択肢を開く
THEN 選択肢に出る builtin は、`development`、`simple`、`bugfix`、`review`、`review-fix` の 5 本だけである

## B-015: `development` の工程

GIVEN 利用者が、依頼文を付けて `development` を起動した
WHEN 実行木が進む
THEN 依頼の内容を分析する工程が動く
AND 調査、設計、実装、検証、レビューのうち、分析が要ると判断した工程が、分析の工程より後に動く
AND 分析が要らないと判断した工程は動かない

## B-016: `simple` の工程

GIVEN 利用者が、小規模な変更の依頼文を付けて `simple` を起動した
WHEN 実行木が進む
THEN 変更を実装する工程が動く
AND 実装の結果を検証する工程が、実装の工程より後に動く
AND 実行木が完了した時点で、worktree のコードに、依頼した変更が入っている
AND 検証の工程は、その変更を検証した結果を出す

## B-017: `bugfix` の工程

GIVEN 利用者が、不具合の報告を依頼文に付けて `bugfix` を起動した
WHEN 実行木が進む
THEN 不具合を再現して原因を調べる工程が動く
AND 回帰テストを作る工程が、修正の工程より先に動く
AND 作られた回帰テストは、修正の工程が動く前のコードで実行すると、報告された不具合で失敗する
AND 作られた回帰テストは、修正の工程が終わった後のコードで実行すると、成功する
AND 修正を検証する工程が、修正の工程より後に動く

## B-018: `review` の工程

GIVEN 利用者が `review` を起動した
WHEN 実行木が進む
THEN 複数の観点のレビューが、並んで動く
AND 指摘を 1 つにまとめる工程が、レビューより後に動く
AND 実行木が始まってから完了するまでの間、worktree のコードは変わらない

## B-019: `review-fix` の工程

GIVEN レビューの指摘がある worktree で、利用者が `review-fix` を起動した
AND 指摘のうち 1 件以上が、対応すると決まる
WHEN 実行木が進む
THEN 指摘を確認し、指摘ごとの対応方針を決める工程が動く
AND 対応すると決めた指摘を修正する工程が動く
AND 修正を再び検証する工程が、修正の工程より後に動く
AND 実行木が完了した時点で、対応すると決めた指摘は、worktree のコードで修正されている
AND 再び検証する工程は、その修正を検証した結果を出す

## B-020: builtin の 5 本の診断

WHEN 利用者が、builtin の 5 本を診断する
THEN Error の Diagnostic が 0 件である

## B-021: builtin の Lua の定義と YAML の定義の食い違い

GIVEN リポジトリは、builtin の 5 本のそれぞれについて、Lua の定義と YAML の定義を持つ
AND そのうち 1 本の Lua の定義を書き換えた変更がある
AND その変更は、リポジトリの builtin の YAML の定義を変えていない
AND 書き換えた Lua の定義を変換した結果は、リポジトリの YAML の定義と違う
WHEN 開発者が、リポジトリのテストを実行する
THEN Lua の定義と YAML の定義の一致を検査するテストが、その食い違いを理由に失敗する

## B-022: `docs/glossary/WORKFLOW.md` の「Lua」の節

WHEN 読者が、`docs/glossary/WORKFLOW.md` の「Lua」の節を読む
THEN その節は、Lua が YAML と同じ定義を生成すると述べている
AND その節は、Lua の定義だけに出る Diagnostic を、Lua の書き方の誤りと、`name` とファイル名の不一致に限ると述べている
AND その節に、Lua だけが行う検査の説明は、この 2 つのほかに無い

## B-023: 利用者ガイドの YAML と Lua の違いの説明

WHEN 読者が、`docs/guide/workflow/` の文書を読む
THEN YAML と Lua で Diagnostic が違うという説明は、`name` とファイル名の不一致のほかに無い
AND Lua の定義の内容の誤りは全件が報告されると述べている

## B-024: 利用者ガイドの補完ファイルを作る時機

WHEN 読者が、`docs/guide/workflow/common.md` の「Lua 補完ファイル」の節を読む
THEN その節は、補完ファイルを作る時機を、サーバの起動時だけと述べている

## B-025: 同じ `name` を付けた Lua の Node の詳細

GIVEN 2 つの Command に同じ `name` を付け、1 つの Sequence の子として並べた Lua の定義がある
WHEN 利用者が、その workflow 定義の詳細を開く
THEN 詳細は、2 つの Command を別の Node として持つ
AND 2 つの Command に表示される名前は、互いに違う

## B-026: builtin の 5 本の Lua の定義と YAML の定義

WHEN 開発者が、リポジトリの builtin の定義を見る
THEN `development`、`simple`、`bugfix`、`review`、`review-fix` のそれぞれに、Lua の定義と YAML の定義がある

## B-027: Lua の読み込みが受け付ける項目を変えた版の補完ファイル

GIVEN Lua の読み込みが、ある builder で受け付ける項目を 1 つ増やした版の Releash がある
WHEN その版の Releash が、補完ファイルを作る
THEN 補完ファイルは、その builder に、増やした項目を示す

## B-028: 同じ内容の YAML と Lua の定義の実行

GIVEN Command の Node だけで、同じ Sequence、辺、input の配線、Contract を、YAML と Lua で書いてある
AND どちらの定義も、診断で Diagnostic が出ない
WHEN 利用者が、同じ依頼文で 2 つの定義を起動する
THEN 2 つの実行木は、同じ名前の Node を、同じ順で実行する
AND 同じ名前の Node が出す Artifact は、Command の実行にかかった時間（`duration`）を除いて、2 つの実行木で同じである

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-003, B-004 |
| R-003 | B-006 |
| R-004 | B-004, B-007 |
| R-005 | B-008, B-025 |
| R-006 | B-009 |
| R-007 | B-010 |
| R-008 | B-011 |
| R-009 | B-012, B-027 |
| R-010 | B-013 |
| R-011 | B-014 |
| R-012 | B-015 |
| R-013 | B-016 |
| R-014 | B-017 |
| R-015 | B-018 |
| R-016 | B-019 |
| R-017 | B-020 |
| R-018 | B-021, B-026 |
| R-019 | B-022 |
| R-020 | B-023 |
| R-021 | B-024 |
| R-022 | B-028 |
| R-023 | B-005 |
