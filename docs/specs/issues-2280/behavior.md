## B-001: 100 件を超える Issue を最後まで表示して選ぶ

GIVEN open の Issue が 100 件を超える Repository がある
AND 利用者が Worktree 作成の画面で作成元に GitHub Issue を選んでいる
AND 検索欄は空で、絞り込みは選ばれていない
WHEN 利用者が「次へ」で最終ページまで進む
THEN ページごとに最大 100 件の open の Issue が表示され、最終ページでは「次へ」を押せない
AND 利用者は、作成日時が最も古い Issue を選択できる

## B-002: 100 件を超える Notion のタスクを最後まで表示して選ぶ

GIVEN Notion のデータベースに、検索と絞り込みに合うタスクが 100 件を超えてある
AND 利用者が Worktree 作成の画面で作成元に Notion task を選んでいる
WHEN 利用者が「次へ」で最終ページまで進む
THEN ページごとに検索と絞り込みに合うタスクが最大 100 件表示され、最終ページでは「次へ」を押せない
AND 利用者は、一覧の最後のタスクを選択できる

## B-003: Issue のページを切り替えても選択が残る

GIVEN 作成元が GitHub Issue の一覧に Issue が表示されており、続きがある
AND 利用者が、表示された Issue の 1 つを選択している
WHEN 利用者が「次へ」を押し、次のページを読み込んでいる
THEN 表示済みの Issue は、一覧に表示されたままである
AND 選択は付いたままである
WHEN 次のページが届く
THEN 一覧には次のページの行だけが表示される
WHEN 利用者が「前へ」を押して元のページに戻る
THEN 選択した行にはチェックが付いている

## B-004: タスクのページを切り替えても選択が残る

GIVEN 作成元が Notion task の一覧にタスクが表示されており、続きがある
AND 利用者が、表示されたタスクの 1 つを選択している
WHEN 利用者が「次へ」を押し、次のページを読み込んでいる
THEN 表示済みのタスクは、一覧に表示されたままである
AND 選択は付いたままである
WHEN 次のページが届く
THEN 一覧には次のページの行だけが表示される
WHEN 利用者が「前へ」を押して元のページに戻る
THEN 選択した行にはチェックが付いている

## B-005: 一覧に出るのは open の Issue で、新しい順に並ぶ

GIVEN Repository に、open の Issue と closed の Issue がある
WHEN 利用者が作成元に GitHub Issue を選ぶ
THEN 一覧に、open の Issue が作成日時の新しい順に並ぶ
AND closed の Issue は一覧に出ない

## B-006: 表示していなかった Issue がタイトルの検索で見つかる

GIVEN open の Issue が 100 件を超える Repository がある
AND 作成日時が最も古い open の Issue は、一覧に表示されていない
WHEN 利用者が、GitHub の検索でその Issue のタイトルに一致する語を検索欄に入力する
THEN その Issue が一覧に出る
AND 一覧の Issue は、作成日時の新しい順に並ぶ

## B-007: 表示していなかった Issue が Label の絞り込みで見つかる

GIVEN open の Issue が 100 件を超える Repository がある
AND ある Label が付いた open の Issue のうち、一覧に表示されていないものがある
WHEN 利用者が Label の絞り込みでその Label を選ぶ
THEN その Label が付いた open の Issue が、表示されていなかったものも含めて一覧に出る
AND その Label が付いていない Issue は一覧に出ない

## B-008: 表示していなかった Issue が Milestone の絞り込みで見つかる

GIVEN open の Issue が 100 件を超える Repository がある
AND ある Milestone に属する open の Issue のうち、一覧に表示されていないものがある
WHEN 利用者が Milestone の絞り込みでその Milestone を選ぶ
THEN その Milestone に属する open の Issue が、表示されていなかったものも含めて一覧に出る
AND その Milestone に属さない Issue は一覧に出ない

## B-009: 検索と絞り込みを併せると、すべてに合う Issue が出る

GIVEN GitHub の検索でタイトルがある語に一致する open の Issue が複数あり、その一部にだけ、ある Label が付いている
WHEN 利用者が、検索欄にその語を入力し、Label の絞り込みでその Label を選ぶ
THEN GitHub の検索でタイトルがその語に一致し、その Label が付いた Issue が一覧に出る
AND その Label が付いていない Issue は一覧に出ない

## B-010: `#番号` の入力で、その番号の Issue が見つかる

GIVEN open の Issue が 100 件を超える Repository がある
AND 作成日時が最も古い open の Issue は、一覧に表示されていない
WHEN 利用者が、検索欄に `#` とその Issue の番号を入力する
THEN 一覧に、その Issue だけが出る

## B-011: 番号だけの入力で、その番号の Issue が見つかる

GIVEN open の Issue が 100 件を超える Repository がある
AND 作成日時が最も古い open の Issue は、一覧に表示されていない
WHEN 利用者が、検索欄にその Issue の番号だけを入力する
THEN 一覧に、その Issue だけが出る
AND タイトルにその数字を含むだけの Issue は一覧に出ない

## B-012: 入力した番号の open の Issue が無いと、一覧は空になる

GIVEN ある番号の Issue が closed である
WHEN 利用者が、検索欄にその番号を入力する
THEN 一覧は空になる
AND 読み取りの失敗は表示されない

## B-013: 入力した番号の Issue が絞り込みに合わないと、一覧は空になる

GIVEN ある番号の open の Issue に、ある Label が付いていない
WHEN 利用者が、Label の絞り込みでその Label を選び、検索欄にその番号を入力する
THEN 一覧は空になる

## B-014: 表示済みの Issue に付いていない Label と Milestone が選択肢に出る

GIVEN Repository に、一覧に表示済みのどの Issue にも付いていない Label と、表示済みのどの Issue も属さない open の Milestone がある
WHEN 利用者が作成元に GitHub Issue を選ぶ
THEN Label の選択肢に、Repository の Label がすべて出る
AND Milestone の選択肢に、Repository の open の Milestone がすべて出る

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002 |
| R-003 | B-003, B-004 |
| R-004 | B-005, B-006 |
| R-005 | B-006 |
| R-006 | B-007, B-008, B-009, B-013 |
| R-007 | B-010, B-011, B-012, B-013 |
| R-008 | B-014 |
