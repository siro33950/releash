## B-001: 読み込めない実行木がある worktree の Workspace の一覧と Node の表

GIVEN worktree X に、今の版が知らない種類の事実を含む実行木 T と、読み込める実行木 U がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN Workspace の一覧は、X の行の下の実行の並びに、U の行と、T の読み込めない実行の行を出す
AND Node の表は、U の行と、T の読み込めない実行の行を出す
AND U の行は、U の今の状態を出す

## B-002: 読み込めない実行木があるときの workflow 定義の一覧

GIVEN workflow として起動した実行木のうち 1 本が、今の版が知らない種類の事実を含む
WHEN 利用者が、workflow 定義の一覧を表示する
THEN workflow 定義の一覧が表示される

## B-003: 読み込めない実行木がある worktree での workflow の開始

GIVEN worktree X に、workflow として起動した、今の版が知らない種類の事実を含む実行木がある
WHEN 利用者が、X で workflow を開始する
THEN workflow が開始される
AND X の Node の表に、開始した workflow の行が出る

## B-004: 読み込めない実行木がある worktree の Node の詳細

GIVEN worktree X に、今の版が知らない種類の事実を含む実行木 T と、読み込める実行木 U がある
WHEN 利用者が、U の Node の詳細を表示する
THEN U の Node の詳細が表示される

## B-005: 読み込めない実行木がある worktree の Archive 済みの一覧

GIVEN worktree X に、今の版が知らない種類の事実を含む実行木 T と、アーカイブ済みの読み込める実行木 V がある
WHEN 利用者が、X の Archive 済みの一覧（History）を表示する
THEN Archive 済みの一覧が表示される
AND Archive 済みの一覧に V の行が出る

## B-006: 属する worktree が分からない読み込めない実行木があるときの表示と操作

GIVEN 最初の事実が持つ所属の情報を読めない実行木 T がある
AND worktree X に、読み込める実行木 U がある
WHEN 利用者が、Workspace の一覧で X を選び、U の Node の詳細を表示し、X の Archive 済みの一覧（History）を表示し、workflow 定義の一覧を表示し、X で workflow を開始する
THEN Workspace の一覧と Node の表は、U の行を今の状態で出す
AND U の Node の詳細が表示される
AND X の Archive 済みの一覧が表示される
AND workflow 定義の一覧が表示される
AND workflow が開始される

## B-007: 属する worktree が分からない読み込めない実行木の表示

GIVEN 最初の事実が持つ所属の情報を読めない実行木 T がある
WHEN 利用者が、メニューバーのメニューを開き、Workspace の一覧を見る
THEN メニューに、T の行は出ない
AND Workspace の一覧のどの worktree の行の下にも、T の行は出ない
AND サーバのログに、T の id と、所属の情報を読めないという原因が出る

## B-008: 属する worktree が分かる読み込めない実行木はメニューバーのメニューに出ない

GIVEN worktree X に、今の版が知らない種類の事実を含む実行木 T がある
WHEN 利用者が、メニューバーのメニューを開く
THEN メニューに、T の行は出ない

## B-009: 今の版が知らない種類の事実を含む実行木の理由

GIVEN worktree X に、今の版が知らない種類の事実を含む実行木 T がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN Node の表の T の読み込めない実行の行は、T の id、読み込めないこと、今の版が知らない種類の事実があるという原因、その事実の種類の名前を出す
AND Workspace の一覧の T の読み込めない実行の行は、T の id と、読み込めないことを出す

## B-010: 中身の形が今の版と合わない事実を含む実行木の理由

GIVEN worktree X に、中身の形が今の版と合わない事実を含む実行木 T がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN Node の表の T の読み込めない実行の行は、T の id、読み込めないこと、事実の中身の形が今の版と合わないという原因、その事実の種類の名前を出す

## B-011: workflow 定義を読めない、終わっていない実行木の理由

GIVEN worktree X に、開始時に記録した workflow 定義を今の版で読めない、終わっていない実行木 T がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN Node の表の T の読み込めない実行の行は、T の id、読み込めないこと、workflow 定義を読めないという原因、復元できなかった事実である T の最初の事実の種類の名前を出す

## B-012: Node の表からの読み込めない実行木のアーカイブ

GIVEN worktree X の Node の表に、実行木 T の読み込めない実行の行が出ている
WHEN 利用者が、その行でアーカイブを選ぶ
THEN アーカイブが成功する
AND T の行が、Node の表と、Workspace の一覧の X の行の下の実行の並びから消える

## B-014: Node の表の読み込めない実行の行で選べる操作

GIVEN worktree X の Node の表に、実行木 T の読み込めない実行の行が出ている
WHEN 利用者が、その行のメニューを開く
THEN メニューで選べる操作は、アーカイブだけである

## B-016: Workspace の一覧の読み込めない実行の行の操作

GIVEN Workspace の一覧の worktree X の行の下に、実行木 T の読み込めない実行の行が出ている
WHEN 利用者が、その行を見る
THEN その行に、選べる操作は出ない

## B-017: 読み込めない実行木がある worktree の削除

GIVEN main でない worktree X に、今の版が知らない種類の事実を含む実行木 T と、読み込める実行木 U がある
WHEN 利用者が、Workspace の一覧で X の削除を選ぶ
THEN X が削除され、Workspace の一覧から X の行が消える

## B-018: 削除した worktree を作り直したときの読み込めない実行木

GIVEN main でない worktree X に、今の版が知らない種類の事実を含む実行木 T があった
AND 利用者が、Workspace の一覧で X を削除している
WHEN 利用者が、同じ場所に X を作り直し、Workspace の一覧で X を選ぶ
THEN X の Node の表に、T の読み込めない実行の行は出ない
AND Workspace の一覧の X の行の下に、T の読み込めない実行の行は出ない

## B-019: 起動時の読み込めない実行木の扱い

GIVEN 今の版が知らない種類の事実を含む、終わっていない実行木 T がある
AND 最初の事実が持つ所属の情報を読めない実行木 S がある
AND 読み込める実行木 U が worktree X にあり、U は、ある Node が成功した後、次の Node が始まる前にサーバが止まった状態である
WHEN サーバが起動する
THEN U の次の Node が始まり、X の Node の表に、その Node の行が出る
AND T は、Abort もアーカイブもされず、属する worktree の Node の表に読み込めない実行の行として出る

## B-020: 読み込めない実行木があるときのアプリデータの GC

GIVEN 今の版が知らない種類の事実を含む実行木 T が、worktree Y に属している
AND Y で、利用者がファイルに Thread を付け、terminal のタブを開いていた
AND Y が、アプリの外で削除されており、Y に実行中の Session も workflow も無い
AND Y が削除された後に、アプリデータの GC が走り終えている
WHEN 利用者が、同じ場所に Y を作り直し、Workspace の一覧で Y を選ぶ
THEN Y に、削除の前に付けた Thread は出ない
AND Y に、削除の前に開いていた terminal のタブは出ない

## B-021: worktree が削除された読み込めない実行木の GC

GIVEN 今の版が知らない種類の事実を含む実行木 T が、worktree X に属している
AND X が、アプリの外で削除されている
AND X が削除された後に、アプリデータの GC が走り終えている
WHEN 利用者が、同じ場所に X を作り直し、Workspace の一覧で X を選ぶ
THEN X の Node の表に、T の読み込めない実行の行は出ない
AND Workspace の一覧の X の行の下に、T の読み込めない実行の行は出ない

## B-022: 状態を導けない実行木の理由

GIVEN worktree X に、事実は 1 件ずつ復元できるが、その並びから状態を導けない実行木 T がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN Node の表の T の読み込めない実行の行は、T の id、読み込めないこと、実行木の状態を導けないという原因を出す
AND その行は、事実の種類の名前を出さない

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002, B-003, B-004, B-005, B-006 |
| R-002 | B-001, B-009 |
| R-003 | B-007, B-008 |
| R-004 | B-009, B-010, B-011, B-022 |
| R-005 | B-012, B-014, B-016 |
| R-006 | B-012 |
| R-007 | B-017, B-018 |
| R-008 | B-019 |
| R-009 | B-020 |
| R-010 | B-021 |
| R-011 | B-019 |
