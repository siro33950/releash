## B-001: 指示を渡さずに開いた単独の Session は緑

GIVEN 利用者が、指示を渡さずに単独の Claude の Session を開いた
WHEN Session が接続し、利用者はまだ入力を送っていない
THEN 行は緑である

## B-002: 最初の指示を渡して起動した Claude の Session は、通知が届く前から青

GIVEN workflow が、最初の指示を渡して Claude の Session を起動した
WHEN Session が接続し、Claude の hook の通知は 1 件も届いていない
THEN 行は青である

## B-003: 最初の指示を渡して起動した Codex の Session は、起動直後の `idle` でも青

GIVEN workflow が、最初の指示を渡して Codex の Session を起動し、Session が接続した
WHEN Codex が、最初の応答を始める前に、会話の状態として `idle` を知らせる
THEN 行は青のままである

## B-004: 応答を始める前に Stop が届くと指示待ちの色

GIVEN workflow が、最初の指示を渡して Claude の Session を起動し、Claude の hook の通知は 1 件も届いておらず、行は青である
WHEN Stop が届く
THEN 行は黄になる

## B-005: 応答を始める前に Codex がエラーを知らせると指示待ちの色

GIVEN workflow が、最初の指示を渡して Codex の Session を起動し、Codex は `working` を知らせておらず、行は青である
WHEN Codex が会話の状態として `error` を知らせる
THEN 行は黄になる

## B-006: Claude が起動時の確認画面で待っている間は黄

GIVEN workflow が、最初の指示を渡して Claude の Session を起動し、行は青である
WHEN Claude が、フォルダの信頼の確認画面を出して、利用者の操作を待つ
THEN 行は黄になる

## B-007: Claude の確認画面が閉じると、起動した直後の色に戻る

GIVEN workflow が、最初の指示を渡して起動した Claude の Session があり、Claude がフォルダの信頼の確認画面で利用者の操作を待っていて、行は黄である
WHEN 利用者が確認に答え、確認画面が閉じる
THEN 行は青になる

## B-008: 単独の Claude の Session も、確認画面で待っている間は黄

GIVEN 利用者が、指示を渡さずに単独の Claude の Session を開き、行は緑である
WHEN Claude が、フォルダの信頼の確認画面を出して、利用者の操作を待つ
THEN 行は黄になる

## B-009: Claude の親が応答を終えても、サブエージェントが動作中なら青

GIVEN Node が完了しておらず、提出していない Claude の Session があり、活動は作業中で、行は青である
WHEN 動作中のサブエージェントが 1 つある状態で、Claude の親が応答を正常に終える
THEN 行は青のままである

## B-010: Claude の親が応答を終えても、Claude の workflow が動作中なら青

GIVEN Node が完了しておらず、提出していない Claude の Session があり、活動は作業中で、行は青である
WHEN 動作中の Claude の workflow が 1 つある状態で、Claude の親が応答を正常に終える
THEN 行は青のままである

## B-011: 単独の Claude の Session も、サブエージェントが動作中なら青

GIVEN 単独の Claude の Session があり、活動は作業中で、行は青である
WHEN 動作中のサブエージェントが 1 つある状態で、Claude の親が応答を正常に終える
THEN 行は青のままである

## B-012: 動作中のサブエージェントが無ければ指示待ちの色

GIVEN Node が完了しておらず、提出していない Claude の Session があり、活動は作業中で、行は青である
WHEN 動作中のサブエージェントも Claude の workflow も無い状態で、Claude の親が応答を正常に終える
THEN 行は黄になる

## B-013: 背景の shell だけが残っているときは指示待ちの色

GIVEN Node が完了しておらず、提出していない Claude の Session があり、活動は作業中で、行は青である
WHEN 背景の shell が 1 つ動いていて、動作中のサブエージェントも Claude の workflow も無い状態で、Claude の親が応答を正常に終える
THEN 行は黄になる

## B-014: Claude の親が API のエラーで応答を終えると、サブエージェントが動作中でも指示待ちの色

GIVEN Node が完了しておらず、提出していない Claude の Session があり、動作中のサブエージェントが 1 つあり、活動は作業中で、行は青である
WHEN Claude の親が API のエラーで応答を終える
THEN 行は黄になる

## B-015: 最後のサブエージェントが自分で終わっても、親が再開するまで青

GIVEN Node が完了しておらず、提出していない Claude の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが作業を終え、Claude が完了の通知で親の応答を始める
THEN サブエージェントが終わってから親の応答が始まるまでの間も、行は青のままである

## B-016: 再開した親の応答が終わると指示待ちの色

GIVEN Node が完了しておらず、提出していない Claude の Session があり、Claude が完了の通知で親の応答を始めていて、動作中のサブエージェントも Claude の workflow も無く、行は青である
WHEN Claude の親が応答を正常に終える
THEN 行は黄になる

## B-018: Claude のサブエージェントが許可を待つと黄

GIVEN Claude の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが、許可の要る tool 呼び出しに達して、利用者の許可を待つ
THEN 行は黄になる

## B-019: 親が応答の途中でも、Claude のサブエージェントが許可を待つと黄

GIVEN Claude の Session があり、親は応答の途中で、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが、許可の要る tool 呼び出しに達して、利用者の許可を待つ
THEN 行は黄になる

## B-020: 許可に答えて Claude のサブエージェントの作業が進むと青

GIVEN Claude の Session があり、親は応答を正常に終えていて、サブエージェントが利用者の許可を待っていて、行は黄である
WHEN 利用者が許可し、サブエージェントの作業が進む
THEN 行は青になる

## B-021: Codex の親が応答を終えても、サブエージェントが動作中なら青

GIVEN Node が完了しておらず、提出していない Codex の Session があり、動作中のサブエージェントが 1 つあり、会話の状態は `working` で、行は青である
WHEN Codex の親が応答を正常に終え、Codex が会話の状態として `done` を知らせ、Stop が届く
THEN 行は青のままである

## B-022: 応答を終えた後に Codex が `idle` を知らせても、サブエージェントが動作中なら青

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN 利用者が端末を操作し、Codex が会話の状態として `idle` を知らせる
THEN 行は青のままである

## B-023: Codex の親がエラーで応答を終えると、サブエージェントが動作中でも指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、動作中のサブエージェントが 1 つあり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態として `error` を知らせる
THEN 行は黄になる

## B-024: Codex の最後のサブエージェントが正常に終わると指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが応答を正常に終える
THEN 行は黄になる

## B-025: Codex の最後のサブエージェントがエラーで終わると指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントがエラーで応答を終える
THEN 行は黄になる

## B-026: Codex の最後のサブエージェントが中断されると指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントの応答が中断される
THEN 行は黄になる

## B-027: Codex のサブエージェントが残っている間は青のまま

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 2 つあり、行は青である
WHEN サブエージェントの 1 つが応答を正常に終える
THEN 行は青のままである

## B-028: 単独の Codex の Session は、最後のサブエージェントが終わると緑

GIVEN 単独の Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが応答を正常に終える
THEN 行は緑になる

## B-029: Codex の親が次の応答を始めて終えると、その時点で決まる

GIVEN Node が完了しておらず、提出していない Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN 利用者が入力を送り、Codex が会話の状態として `working` を知らせ、その間にサブエージェントが応答を正常に終え、その後で Codex が会話の状態として `done` を知らせる
THEN 行は、`working` の間は青であり、`done` の後は黄になる

## B-030: Codex のサブエージェントが許可を待つと黄

GIVEN Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントが、利用者の許可を待つ
THEN 行は黄になる

## B-031: 許可に答えて Codex のサブエージェントの作業が進むと青

GIVEN Codex の Session があり、親は応答を正常に終えていて、サブエージェントが利用者の許可を待っていて、行は黄である
WHEN 利用者が許可し、サブエージェントの作業が進む
THEN 行は青になる

## B-032: Codex のサブエージェントの承認の要求が自動の審査に回っている間は青のまま

GIVEN Codex の Session があり、親は応答を正常に終えていて、動作中のサブエージェントが 1 つあり、行は青である
WHEN そのサブエージェントの承認の要求が自動の審査に回り、Codex は利用者の許可を求めない
THEN 行は青のままである

## B-033: Codex のサブエージェントが許可を待っている間に Stop が届いても黄のまま

GIVEN Codex の Session があり、親は応答の途中で、動作中のサブエージェントが利用者の許可を待っていて、行は黄である
WHEN 親が応答を正常に終え、Stop が届く
THEN 行は黄のままである

## B-034: サブエージェントの無い単独の Codex の Session は、`blocked` の間に Stop が届くと緑

GIVEN 単独の Codex の Session があり、サブエージェントは無く、Codex が会話の状態として `blocked` を知らせていて、行は黄である
WHEN Stop が届く
THEN 行は緑になる

## B-035: 応答を始める前に新しい attempt に置き換えられた実行の行は黄にならない

GIVEN 実行木 T の Session の Node N に、workflow が最初の指示を渡して起動した実行 A があり、provider の通知は 1 件も届いていない
WHEN 利用者の Resume によって、N の実行が、新しい attempt の実行 B に置き換えられる
THEN A は、B の行の過去の attempt として出る
AND A の行は黄でない

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002、B-003 |
| R-003 | B-004、B-005 |
| R-004 | B-006、B-007、B-008 |
| R-005 | B-009、B-010、B-011 |
| R-006 | B-012、B-013、B-014 |
| R-007 | B-015、B-016 |
| R-009 | B-018、B-019、B-020 |
| R-010 | B-021、B-022、B-023 |
| R-011 | B-024、B-025、B-026、B-027、B-028 |
| R-012 | B-029 |
| R-013 | B-030、B-031、B-032、B-033、B-034 |
| R-014 | B-035 |
