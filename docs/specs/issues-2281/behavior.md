## B-001: 作成でメタ情報を書く

GIVEN lifecycle が open の Session がある
WHEN Session が、CLI の作成で、文字列の値、真偽値の値、整数の値を持つ 3 つのキーをメタ情報に書いて Thread を立てる
THEN Thread が立つ
AND その Thread の詳細の JSON は、書いた 3 つのキーと値を、書いたときの型で含む

## B-002: メタ情報を書かずに作成する

GIVEN lifecycle が open の Session がある
WHEN Session が、CLI の作成で、メタ情報を書かずに Thread を立てる
THEN Thread が立つ
AND その Thread の詳細の JSON は、組が 0 個のメタ情報を含む

## B-003: 追記でメタ情報を上書きし、キーを足す

GIVEN メタ情報にキー A とキー B を持つ open の Thread がある
WHEN Session が、CLI の追記で、キー A に別の値を、Thread に無いキー C に値を書く
THEN Comment が追記される
AND その Thread の詳細の JSON で、キー A の値は追記で書いた値である
AND キー B の値は追記の前と同じである
AND キー C の値は追記で書いた値である

## B-004: 書けない値を含む作成の拒否

GIVEN lifecycle が open の Session がある
WHEN Session が、CLI の作成で、値が入れ子のオブジェクト、配列、小数、null、範囲に収まらない整数のどれかであるキーをメタ情報に書く
THEN 作成は拒否され、CLI は失敗する
AND 一覧に、その作成による Thread は出ない

## B-005: 書けない値を含む追記の拒否

GIVEN メタ情報にキー A を持つ open の Thread がある
WHEN Session が、CLI の追記で、キー A に別の値を書き、同時に、値が入れ子のオブジェクト、配列、小数、null、範囲に収まらない整数のどれかであるキーを書く
THEN 追記は拒否され、CLI は失敗する
AND その Thread の詳細の JSON で、Comment の数は追記の前と同じである
AND キー A の値は追記の前と同じである

## B-006: 一覧をキーと値で絞り込む

GIVEN 同じ worktree に、キー A の値が X の Thread、キー A の値が Y の Thread、キー A を持たない Thread がある
WHEN 読む側が、CLI の一覧を、キー A の値が X という指定で絞り込む
THEN 一覧の JSON は、キー A の値が X の Thread だけを含む

## B-007: 型が違う値は一致しない

GIVEN 同じ worktree に、キー A の値が整数の 3 の Thread と、キー A の値が文字列の `"3"` の Thread がある
WHEN 読む側が、CLI の一覧を、キー A の値が整数の 3 という指定で絞り込む
THEN 一覧の JSON は、キー A の値が整数の 3 の Thread だけを含む

## B-008: 複数のキーで絞り込む

GIVEN 同じ worktree に、キー A の値が X でキー B の値が P の Thread と、キー A の値が X でキー B の値が Q の Thread がある
WHEN 読む側が、CLI の一覧を、キー A の値が X、キー B の値が P という指定で絞り込む
THEN 一覧の JSON は、キー A の値が X でキー B の値が P の Thread だけを含む

## B-009: メタ情報と今ある絞り込みを組み合わせる

GIVEN 同じ worktree に、キー A の値が X の open の Thread、キー A の値が X の resolved の Thread、キー A の値が Y の open の Thread がある
WHEN 読む側が、CLI の一覧を、状態が open、キー A の値が X という指定で絞り込む
THEN 一覧の JSON は、キー A の値が X の open の Thread だけを含む

## B-010: 上書きした後は今の値で絞り込まれる

GIVEN キー A の値を X にして立て、追記でキー A の値を Y にした Thread がある
WHEN 読む側が、CLI の一覧を、キー A の値が X という指定で絞り込む
THEN 一覧の JSON は、その Thread を含まない
WHEN 読む側が、CLI の一覧を、キー A の値が Y という指定で絞り込む
THEN 一覧の JSON は、その Thread を含む

## B-011: 一覧の JSON が各 Thread のメタ情報を含む

GIVEN 同じ worktree に、メタ情報を持つ Thread と、メタ情報を書かずに立てた Thread がある
WHEN 読む側が、CLI の一覧を JSON で読む
THEN メタ情報を持つ Thread の要素は、今のキーと値を、書いたときの型で含む
AND メタ情報を書かずに立てた Thread の要素は、組が 0 個のメタ情報を含む

## B-012: 履歴から、誰がいつどの値にしたかを読む

GIVEN ある Session がキー A の値を X にして立て、別の Session が追記でキー A の値を Y にした Thread がある
WHEN 読む側が、CLI の履歴を JSON で読む
THEN 作成の記録は、書き手、時刻、キー A の値が X のメタ情報を含む
AND Comment の追記の記録は、書き手、時刻、キー A の値が Y のメタ情報を含む

## B-013: 変更の前に記録された Thread を読む

GIVEN この変更の前に記録された Thread がある
WHEN 読む側が、CLI の一覧と詳細を JSON で読む
THEN 一覧と詳細は、その Thread を返す
AND その Thread の JSON は、組が 0 個のメタ情報を含む
AND メタ情報のほかの内容は、変更前の JSON と同じである

## B-014: メタ情報の絞り込みを指定しない一覧

GIVEN 同じ worktree に、メタ情報を持つ Thread と、この変更の前に記録された Thread がある
WHEN 読む側が、メタ情報の絞り込みを指定せずに CLI の一覧を読む
THEN 一覧は、両方の Thread を返す

## B-015: 上限を超えるメタ情報を書く作成の拒否

GIVEN lifecycle が open の Session がある
WHEN Session が、CLI の作成で、キーと文字列の値のバイト数の合計が 65,536 bytes を超えるメタ情報を書く
THEN 作成は拒否され、CLI は失敗する
AND 一覧に、その作成による Thread は出ない

## B-016: 上限を超えるメタ情報を書く追記の拒否

GIVEN メタ情報にキー A を持つ open の Thread がある
WHEN Session が、CLI の追記で、キー A に別の値を書き、同時に、キーと文字列の値のバイト数の合計が 65,536 bytes を超えるようにほかのキーを書く
THEN 追記は拒否され、CLI は失敗する
AND その Thread の詳細の JSON で、Comment の数は追記の前と同じである
AND キー A の値は追記の前と同じである

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003, B-010 |
| R-003 | B-001, B-007 |
| R-004 | B-004, B-005 |
| R-005 | B-006, B-007, B-008 |
| R-006 | B-009 |
| R-007 | B-001, B-002, B-011 |
| R-008 | B-012 |
| R-009 | B-013, B-014 |
| R-010 | B-015, B-016 |
