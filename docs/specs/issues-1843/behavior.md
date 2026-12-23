## B-001: 直下の定義をファイル名で起動する

GIVEN 利用者の定義ディレクトリの直下に、誤りの無い `foo.yml` がある
WHEN 利用者が、一覧を開き、`foo` を起動する
THEN 一覧に `foo` が出る
AND `foo.yml` の定義で実行が始まる

## B-002: 直下の Lua の定義をファイル名で起動する

GIVEN 利用者の定義ディレクトリの直下に、誤りの無い `foo.lua` がある
WHEN 利用者が、一覧を開き、`foo` を起動する
THEN 一覧に `foo` が出る
AND `foo.lua` の定義で実行が始まる

## B-003: サブフォルダのファイル

GIVEN 利用者の定義ディレクトリのサブフォルダに、`parts/helper.lua` と `parts/other.yml` がある
WHEN 利用者が、一覧を開く
THEN 一覧に `helper` と `other` は出ない
AND `helper` と `other` は起動できない

## B-004: 定義に書いた `name` と `builtin`

GIVEN YAML の最上位に `name` を書いた定義と、`builtin` を書いた定義がある
AND Lua の `r.workflow{}` に `name` を渡した定義と、`builtin` を渡した定義がある
WHEN 利用者が、4 つの定義を診断する
THEN どの定義にも、`WFS002` の Error の Diagnostic が出る

## B-005: Node と Contract の `name`

GIVEN Node と Contract に `name` を書いた、ほかに誤りの無い Lua の定義がある
WHEN 利用者が、その定義を診断する
THEN Error の Diagnostic が出ない

## B-006: 名前の規則に合わないファイル名

GIVEN 利用者の定義ディレクトリの直下に、`my workflow.yml` がある
WHEN 利用者が、利用者の定義ディレクトリを診断する
THEN そのファイルに、`WFS006` の Error の Diagnostic が出る
AND その定義は起動できない

## B-007: builtin と同じ名前の定義

GIVEN 利用者の定義ディレクトリの直下に、誤りの無い `simple.yml` がある
WHEN 利用者が、`simple` の詳細を開き、`simple` を起動する
THEN 詳細は、利用者の `simple.yml` の定義を示す
AND 利用者の `simple.yml` の定義で実行が始まる
AND 詳細の「外部エディタで開く」は、利用者の `simple.yml` を開く

## B-008: builtin と同じ名前の、誤りのある定義

GIVEN 利用者の定義ディレクトリの直下に、誤りのある `simple.yml` がある
WHEN 利用者が、`simple` を起動する
THEN 起動は、利用者の `simple.yml` の誤りを示して失敗する
AND builtin の `simple` の定義で実行は始まらない

## B-009: 隠れた builtin の定義の表示

GIVEN 利用者の定義ディレクトリの直下に、`simple.yml` がある
WHEN 利用者が、一覧を開き、利用者の定義ディレクトリを診断する
THEN 一覧は、利用者の `simple` に、出所とファイルを示す
AND 一覧は、builtin の `simple` を、利用者の定義ディレクトリの定義が優先されたものとして示す
AND 診断の結果は、builtin の `simple` が、利用者の `simple.yml` に隠れたことを示す

## B-010: 同じ出所の中の重複

GIVEN 利用者の定義ディレクトリの直下に、`foo.yml` と `foo.lua` がある
WHEN 利用者が、一覧と `foo` の詳細を開き、利用者の定義ディレクトリを診断し、`foo` を起動する
THEN 一覧と詳細は、`foo` が重複していることと、2 つのファイルを示す
AND 診断の結果は、2 つのファイルのそれぞれに、`WFS006` の Error の Diagnostic を持つ
AND `foo` の実行は始まらない

## B-011: 重複した定義を外部エディタで開く

GIVEN 利用者の定義ディレクトリの直下に、`foo.yml` と `foo.lua` がある
WHEN 利用者が、`foo` を「外部エディタで開く」操作を呼ぶ
THEN 操作は、重複の誤りを示して失敗する
AND 外部エディタは、どちらのファイルも開かない

## B-012: 誤りのある定義の原因の一致

GIVEN 利用者の定義ディレクトリの直下に、存在しない facet のパスを参照する `bad.yml` がある
WHEN 利用者が、一覧と `bad` の詳細を開き、`bad` を起動し、アプリの診断と `releash workflow diagnostics --dir` を実行する
THEN 詳細、起動の失敗、2 つの診断が示す Diagnostic は、`code` と `message` が同じである
AND 一覧、詳細、起動の失敗、2 つの診断は、どれも `bad` のファイルとして、利用者の定義ディレクトリの `bad.yml` を示す

## B-013: 診断の結果の出所とファイル

GIVEN 利用者の定義ディレクトリの直下に、builtin の facet と利用者の facet を参照する、誤りの無い定義がある
WHEN 利用者が、アプリの診断を実行する
THEN 診断の結果は、対象にした定義と facet のそれぞれに、出所とファイルを示す

## B-014: `--dir` の診断の対象

GIVEN あるディレクトリの直下に、誤りの無い `mine.yml` と `simple.yml` がある
WHEN 利用者が、`releash workflow diagnostics --dir <そのディレクトリ>` を実行する
THEN 診断の結果は、`mine` と `simple` と、2 つが参照する facet を対象にする
AND 診断の結果は、builtin の `simple` が隠れたことを示す
AND 診断の結果は、builtin の `development`、`bugfix`、`review`、`review-fix` を対象にしない

## B-015: YAML と Lua から同じパスで facet を参照する

GIVEN 利用者の定義ディレクトリに、`prompts/plan.md` がある
AND `policy` に `prompts/plan.md` と書いた YAML の定義と Lua の定義がある
WHEN 利用者が、2 つの定義を診断し、それぞれを起動する
THEN どちらの定義にも、Error の Diagnostic が出ない
AND どちらの実行も、Session への指示に `prompts/plan.md` の本文を使う

## B-016: 両方にある facet のパス

GIVEN builtin に `facets/policies/coding.md` がある
AND 利用者の定義ディレクトリに、中身の違う `facets/policies/coding.md` がある
WHEN 利用者が、`policy` に `facets/policies/coding.md` を書いた builtin の workflow を起動する
THEN Session への指示は、利用者の定義ディレクトリの本文を使う

## B-017: builtin だけにある facet のパス

GIVEN builtin に `facets/policies/coding.md` があり、利用者の定義ディレクトリに同じパスのファイルは無い
AND 利用者の定義ディレクトリに、`policy` に `facets/policies/coding.md` と書いた定義がある
WHEN 利用者が、その定義を診断し、起動する
THEN Error の Diagnostic が出ない
AND Session への指示は、builtin の `facets/policies/coding.md` の本文を使う

## B-018: 欄で決まる facet の種類

GIVEN 利用者の定義ディレクトリに、`notes/style.md` がある
AND `knowledge` に `notes/style.md` と書いた、誤りの無い定義がある
WHEN 利用者が、facet の一覧を開く
THEN `notes/style.md` は、knowledge の facet として出る

## B-019: 存在しない facet のパス

GIVEN `policy` に、利用者の定義ディレクトリにも builtin にも無いパスを書いた定義がある
WHEN 利用者が、その定義を診断する
THEN `FAC002` の Error の Diagnostic が出る

## B-020: 従来の key での参照

GIVEN 利用者の定義ディレクトリに、`policies/mine.md` がある
AND 利用者の定義ディレクトリにも builtin にも、直下に `mine` という名前のファイルは無い
AND `policy` に `mine` と書いた定義がある
WHEN 利用者が、その定義を診断する
THEN `FAC002` の Error の Diagnostic が出る

## B-021: 起点の外を指す facet の指定

GIVEN `policy` に `./mine.md` と書いた定義、`../mine.md` と書いた定義、`sub/../mine.md` と書いた定義、絶対パスを書いた定義がある
WHEN 利用者が、4 つの定義を診断する
THEN どの定義にも、`FAC001` の Error の Diagnostic が出る

## B-022: Lua の `require("facets")`

GIVEN `require("facets")` を書いた Lua の定義がある
WHEN 利用者が、その定義を診断する
THEN `WFS011` の Error の Diagnostic が出る

## B-023: facet の一覧

GIVEN 利用者の定義ディレクトリに、`prompts/plan.md` と `prompts/unused.md` がある
AND 誤りの無い定義が、`policy` に `prompts/plan.md` を書いている
AND どの定義も `prompts/unused.md` を参照していない
WHEN 利用者が、facet の一覧を開く
THEN 一覧は、`prompts/plan.md` を、種類と出所とともに示す
AND 一覧に `prompts/unused.md` は出ない

## B-024: 隠れた builtin の facet の表示

GIVEN builtin と利用者の定義ディレクトリの両方に、`facets/policies/coding.md` がある
AND 隠れていない定義が、`policy` に `facets/policies/coding.md` を書いている
WHEN 利用者が、facet の一覧を開き、アプリの診断を実行する
THEN 一覧は、利用者の `facets/policies/coding.md` を、出所とともに示す
AND 一覧は、builtin の `facets/policies/coding.md` を、利用者の定義ディレクトリのファイルが優先されたものとして示す
AND 診断の結果は、builtin の `facets/policies/coding.md` が、利用者の `facets/policies/coding.md` に隠れたことを示す

## B-025: facet の詳細

GIVEN 誤りの無い定義が参照する、利用者の定義ディレクトリの facet がある
WHEN 利用者が、その facet の詳細を開く
THEN 詳細は、facet のパス、種類、出所、本文、参照元を示す
AND 詳細に「外部エディタで開く」が表示され、押すとそのファイルが開く

## B-026: 利用者の workflow の詳細

GIVEN 利用者の定義ディレクトリの直下に、誤りの無い `foo.yml` がある
WHEN 利用者が、`foo` の詳細を開く
THEN 詳細に「外部エディタで開く」が表示され、押すと `foo.yml` が開く

## B-027: builtin の詳細

GIVEN 利用者の定義ディレクトリに、builtin と同じ名前の定義も、同じパスの facet も無い
WHEN 利用者が、builtin の `simple` の詳細と、`simple` が参照する builtin の facet の詳細を開く
THEN workflow の詳細は、説明と Node を示す
AND facet の詳細は、本文を示す
AND どちらの詳細にも「外部エディタで開く」は表示されない

## B-028: リポジトリの無い Mac での builtin

GIVEN ビルドしたアプリを、リポジトリの `workflows/` が無い Mac に入れてある
WHEN 利用者が、一覧を開き、`simple` を起動する
THEN 一覧に builtin の 5 本が出る
AND `simple` の実行が始まる

## B-029: ファイルの追加だけで builtin を足す

GIVEN 開発者が、リポジトリの `workflows/` に、新しい workflow 定義のファイルと、その定義が参照する facet のファイルだけを足してある
WHEN 開発者が、アプリをビルドして起動し、一覧を開いて、その workflow を起動する
THEN 一覧に、その workflow が builtin として出る
AND その workflow の実行が始まる

## B-030: 開発用のアプリが読む builtin

GIVEN 開発者が、リポジトリの `workflows/` の builtin の facet の本文を書き換えてある
AND 利用者の定義ディレクトリに、その facet と同じパスのファイルも、その facet を参照する builtin の workflow と同じ名前の定義も無い
WHEN 開発者が、`./nx run macos:dev` でアプリを起動し、その facet の詳細を開き、その facet を参照する builtin の workflow を起動する
THEN 詳細は、書き換えた後の本文を示す
AND Session が受け取る最初の指示は、書き換えた後の本文を含む

## B-031: builtin の 5 本

GIVEN 利用者の定義ディレクトリが空である
WHEN 利用者が、一覧を開き、アプリの診断を実行する
THEN 一覧に、`development`、`simple`、`bugfix`、`review`、`review-fix` が 1 回ずつ出る
AND 5 本に、Error の Diagnostic は出ない

## B-032: builtin の Lua と YAML の一致

GIVEN 開発者が、builtin の Lua の定義の 1 つの `description` を書き換え、対応する YAML の定義を書き換えていない
AND 書き換えた後の Lua の定義と YAML の定義は、どちらも診断で Error の Diagnostic が出ない
WHEN 開発者が、リポジトリの検証を実行する
THEN 検証は、Lua の定義を変換した結果と YAML の定義を比べる検査で失敗する

## B-033: builtin の定義の書き方

WHEN 開発者が、builtin の 5 本の Lua の定義と YAML の定義を読む
THEN どの定義も、`name` と `builtin` を持たない
AND どの定義も、facet をパスで参照する

## B-034: 例の書き方

WHEN 利用者が、`workflows/examples/` の例と、`docs/guide/workflow/` の例を読む
THEN どの例も、`name` と `builtin` を持たない
AND どの例も、facet をパスで参照する

## B-035: 補完ファイルの中身

GIVEN `.releash/` が無い利用者の定義ディレクトリがある
WHEN 利用者が、サーバを起動し、作られた補完ファイルを読む
THEN 補完ファイルは、`r.session{}` の `facets` のうち、facet を 1 つ書く欄を文字列として、facet を並べて書く `knowledge` を文字列の並びとして示す
AND 補完ファイルは、`r.workflow{}` の項目に `name` と `builtin` を示さない

## B-036: 作られないファイル

GIVEN `.releash/` が無い利用者の定義ディレクトリがある
WHEN 利用者が、サーバを起動する
THEN `.releash/facets.lua` は作られない
AND `.releash/facets/` は作られない

## B-037: facet の保存と削除

WHEN 開発者が、テスト用のビルドを含めて、Releash が持つ操作を調べる
THEN facet を保存する操作と、削除する操作は無い

## B-038: 用語集の解決の規則

WHEN 利用者が、`docs/glossary/WORKFLOW.md` を読む
THEN workflow の名前がファイル名であること、直下の `.yml` と `.lua` だけが定義であること、利用者の定義ディレクトリが builtin より優先されること、同じ出所の中の重複が誤りであることが書かれている
AND facet をパスで参照すること、探す順、種類の決まり方が書かれている
AND YAML の最上位と `r.workflow{}` の `name` と `builtin`、key での facet の参照、`require("facets")`、`.releash/facets.lua` の説明は無い

## B-039: 利用者ガイドに従った書き換え

GIVEN 利用者が、`name` を持ち、facet を key で参照する YAML の定義と Lua の定義を、利用者の定義ディレクトリに置いてある
WHEN 利用者が、`docs/guide/workflow/` の書き換え方と配置の例に従って、2 つの定義を書き換え、それぞれを起動する
THEN どちらの定義も、実行が始まる

## B-040: builtin の中の重複

GIVEN 開発者が、リポジトリの `workflows/` の直下に、`dup.yml` と `dup.lua` を足してある
AND 利用者の定義ディレクトリに、`dup` という名前の定義は無い
WHEN 開発者が、`./nx run macos:dev` でアプリを起動し、一覧と `dup` の詳細を開き、アプリの診断を実行し、`dup` を起動する
THEN 一覧と詳細は、`dup` が重複していることと、2 つのファイルを示す
AND 診断の結果は、2 つのファイルのそれぞれに、`WFS006` の Error の Diagnostic を持つ
AND `dup` の実行は始まらない

## B-041: builtin に誤りを持ち込む変更

GIVEN 開発者が、リポジトリの `workflows/` の builtin の 5 本のうち 1 本で、Session の `facets` の `policy` を、別の facet のパスに書き換えてある
AND 書き換えた後のパスは、利用者の定義ディレクトリか builtin の直下を起点とする相対パスの書き方に合っている
AND 検証が使う利用者の定義ディレクトリにも builtin にも、そのパスのファイルは無い
AND 書き換えた定義に、ほかの誤りは無い
AND 検証が使う利用者の定義ディレクトリに、書き換えた builtin と同じ名前の定義は無く、検証は書き換えた builtin の定義を診断の対象にする
WHEN 開発者が、リポジトリの検証を実行する
THEN 検証は失敗する
AND 検証の結果は、その builtin の workflow と、`FAC002` の Error の Diagnostic を示す

## B-042: テストが起動する builtin

GIVEN 開発者が、リポジトリの `workflows/` の builtin の workflow の 1 つに、誤りの無い Command の Node を足し、その workflow が参照する facet の本文を、誤りの無い別の本文に書き換えてある
AND テストが使う利用者の定義ディレクトリに、その workflow と同じ名前の定義も、その facet と同じパスのファイルも無い
AND 書き換えた後の定義では、その workflow を起動するリポジトリのテストが進む道筋に、足した Command の Node と、書き換えた facet を最初の指示に使う Session がある
WHEN 開発者が、そのテストを実行する
THEN そのテストの実行に、足した Command の出力が出る
AND そのテストの実行で、Session が受け取る最初の指示は、書き換えた後の本文を含む

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003 |
| R-003 | B-004, B-005 |
| R-004 | B-006 |
| R-005 | B-007, B-008 |
| R-006 | B-009 |
| R-007 | B-010, B-011, B-040 |
| R-008 | B-012 |
| R-009 | B-009, B-013, B-024 |
| R-010 | B-014 |
| R-011 | B-015 |
| R-012 | B-016, B-017 |
| R-013 | B-018 |
| R-014 | B-019, B-020 |
| R-015 | B-021 |
| R-016 | B-022 |
| R-017 | B-023, B-024 |
| R-018 | B-025 |
| R-019 | B-025, B-026 |
| R-020 | B-027 |
| R-021 | B-028 |
| R-022 | B-029, B-030, B-041, B-042 |
| R-023 | B-031 |
| R-024 | B-032, B-033 |
| R-025 | B-034 |
| R-026 | B-035 |
| R-027 | B-036 |
| R-028 | B-037 |
| R-029 | B-038 |
| R-030 | B-039 |
