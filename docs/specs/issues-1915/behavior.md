## B-001: builtin の workflow 定義の読み込み

GIVEN builtin の workflow 定義が、変更の前と同じ内容である
WHEN 利用者が、workflow 定義の一覧を開く
THEN builtin の workflow 定義のそれぞれが、Error の Diagnostic を伴わずに一覧に出る

## B-002: 名前で書いた配線と辺

GIVEN Sequence の children に Node A と Node B を持つ workflow 定義がある
AND B の `inputs` が、A の Artifact を名前で参照している
AND A の `rules` が、次の Node を名前で指している
WHEN 利用者が、その workflow を開始し、A が Artifact を提出する
THEN A の `rules` が名前で指した Node が始まる
AND B は、A の Artifact を入力として受け取る
AND Sequence の Artifact は、A と B の children エントリ名をキーに持つ

## B-003: `loop_guard` の上限

GIVEN Sequence の children エントリ C に、辺で戻る経路がある
AND C の `loop_guard` が、`max_iterations` と `on_exhausted` を持つ
WHEN C が `max_iterations` の回数だけ実行された後に、辺がもう一度 C を指す
THEN `on_exhausted` が指す Node が始まる

## B-004: `items` のある Fanout の Artifact のキー

GIVEN `items` のある Fanout F と、その 1 つだけの child C がある
WHEN すべての item の実行が、Artifact を提出する
THEN F の Artifact は、item の位置を 10 進で書いた文字列をキーに持つ
AND それぞれのキーの値は、その位置の item の実行が提出した Artifact である

## B-005: Fanout の直下の Node の表示名

GIVEN `items` のある Fanout F と、その child の Command C がある
WHEN F が実行され、利用者が Node の表を見る
THEN F の行の下に、item ごとに、`<C の名前>#<item の位置>` の行が出る

## B-006: Fanout の下の Sequence の中の Node の表示名

GIVEN `items` のある Fanout F と、その child の Sequence S がある
AND S の children が、Command の A と B である
WHEN F が実行され、どの item でも A と B が実行された後に、利用者が Node の表を見る
THEN F の行の下に、item ごとに、`<S の名前>#<item の位置>` の行が出る
AND その行の下に、`<A の名前>#<item の位置>` の行と、`<B の名前>#<item の位置>` の行が出る

## B-007: 入れ子の Fanout の下の Node の表示名

GIVEN `items` のある Fanout O と、その child の Fanout I がある
AND I が `items` を持ち、その child が Command の C である
WHEN O が実行され、O のどの item でも I が実行された後に、利用者が Node の表を見る
THEN O の行の下に、O の item ごとに、`<I の名前>#<O の item の位置>` の行が出る
AND その行の下に、I の item ごとに、`<C の名前>#<O の item の位置>#<I の item の位置>` の行が出る

## B-008: 再び実行された Fanout の下の Node の表示名

GIVEN Sequence の辺で、`items` のある Fanout F に戻る workflow 定義がある
AND F の child が、Command の C である
AND F の 1 回目の実行が完了している
WHEN 辺が F を指して F が再び実行され、利用者が Node の表を見る
THEN 2 回目の実行の下の C は、item ごとに、1 回目と同じ `<C の名前>#<item の位置>` の行として出る

## B-010: 表示名を指定した Artifact の取得

GIVEN `items` のある Fanout F と、その child の Session C がある
AND item ごとの C の実行が、互いに違う Artifact を提出している
WHEN 利用者が、`releash workflow output get` の `--node` に、ある item の位置の `<C の名前>#<item の位置>` を渡す
THEN コマンドは、その位置の item の実行が提出した Artifact を返す

## B-011: workflow 定義に付いている名前を指定した Artifact の取得

GIVEN `items` のある Fanout の下に無い Session の Node P が、Artifact を提出している
WHEN 利用者が、`releash workflow output get` の `--node` に、P の名前を渡す
THEN コマンドは、P が提出した Artifact を返す

## B-012: 同じ表示名の Node が複数あるときの Artifact の取得

GIVEN Sequence の辺で、`items` のある Fanout F に戻る workflow 定義があり、F が 2 回実行されている
AND F の child が、Artifact を提出する Session の C である
AND 同じ item の位置の C が、1 回目の実行で Artifact を提出し、その後に 2 回目の実行で別の Artifact を提出している
WHEN 利用者が、`releash workflow output get` の `--node` に、その位置の `<C の名前>#<item の位置>` を渡す
THEN コマンドは、2 回目の実行で提出された Artifact を返す

## B-013: 変更の前の版で開始した実行木

GIVEN 変更の前の版で開始した実行木 T が、worktree X にあり、アーカイブされていない
WHEN 利用者が、変更の後の版で、X の Node の表を開く
THEN T は、読み込めない実行の行として出る

## B-014: 例の workflow 定義の読み込み

GIVEN 例の workflow 定義 `workflows/examples/full-cycle-development.yml` が、変更の前と同じ内容である
WHEN 利用者が、その workflow 定義を診断する
THEN Error の Diagnostic が出ない

## B-015: 利用者が名前を付けた Session の行

GIVEN `items` のある Fanout F と、その child の Session C がある
AND 利用者が、ある item の位置の C の行に、名前を付けている
AND その C の実行が、Artifact を提出している
WHEN 利用者が、Node の表を見て、`releash workflow output get` の `--node` に、その位置の `<C の名前>#<item の位置>` を渡す
THEN その C の行は、利用者が付けた名前で出る
AND コマンドは、その C の実行が提出した Artifact を返す

## 要件IDとBehavior IDの対応表
| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-014 |
| R-002 | B-002, B-003, B-004 |
| R-003 | B-005, B-006, B-007, B-015 |
| R-004 | B-008 |
| R-006 | B-010, B-011 |
| R-007 | B-012 |
| R-008 | B-013 |
