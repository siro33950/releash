## B-001: lint の設定に規則を外す指定が無い

GIVEN 変更後のリポジトリがある
WHEN 開発者が `buf.yaml` の lint の設定を読む
THEN 使う規則は STANDARD である
AND 規則を外す指定（`ignore`、`ignore_only`、`except`）と、規則を緩める指定は無い

## B-002: proto の全体が lint を通る

GIVEN 変更後のリポジトリがある
WHEN 開発者がリポジトリ直下で `buf lint` を実行する
THEN 違反は 0 件で、終了コードは 0 である

## B-003: 既存のファイルに足した違反で lint が失敗する

GIVEN 変更後のリポジトリがある
WHEN 開発者が、`ClientService` を定義するファイルに、0 番に実際の値を置く enum を足して `./nx run workspace:lint` を実行する
THEN `./nx run workspace:lint` は失敗する

## B-004: 応答の型を共有する RPC を足すと lint が失敗する

GIVEN 変更後のリポジトリがある
WHEN 開発者が、`ClientService` に、ほかの RPC と同じ応答の型を返す RPC を足して `./nx run workspace:lint` を実行する
THEN `./nx run workspace:lint` は失敗する

## B-005: status が protocol 2 を表示する

GIVEN 変更後のサーバが稼働している
WHEN 利用者が、変更後の CLI で `releash status --json` を実行する
THEN client の protocol と server の protocol は 2 である

## B-006: 変更後の CLI のコマンドが、変更前のサーバを拒む

GIVEN 変更前のサーバが稼働している
WHEN Session が、変更後の CLI で `releash review list` を実行する
THEN コマンドは `failed_precondition`、終了コード 1 で失敗する
AND 出力は `releash server restart` の案内を含む

## B-007: 変更後の CLI の status が、変更前のサーバを古いと表示する

GIVEN 変更前のサーバが稼働している
WHEN 利用者が、変更後の CLI で `releash status --json` を実行する
THEN 判定は `server_older` である
AND 案内は `releash server restart` を含む
AND 終了コードは 0 である

## B-008: 変更後の CLI が、変更前のサーバを変更後のサーバに入れ替える

GIVEN 変更前のサーバが稼働している
WHEN 利用者が、変更後の CLI で `releash server restart` を実行する
THEN 変更前のサーバは止まる
AND 続けて実行した `releash status --json` で、server の protocol は 2 である

## B-009: 変更前の CLI のコマンドが、変更後のサーバで失敗する

GIVEN 変更後のサーバが稼働している
WHEN Session が、変更前の CLI で `releash review list` を実行する
THEN コマンドは `failed_precondition`、終了コード 1 で失敗する
AND 出力はクライアントの更新の案内を含む

## B-010: 変更前の CLI の status が、クライアントを古いと表示する

GIVEN 変更後のサーバが稼働している
WHEN 利用者が、変更前の CLI で `releash status --json` を実行する
THEN 判定は `client_older` である
AND 案内はクライアントの更新を含む
AND 終了コードは 0 である

## B-011: 変更後のアプリが、変更前のサーバにつながない

GIVEN 変更前のサーバが稼働している
WHEN 利用者が変更後のアプリを起動する
THEN 画面は「サーバに接続できません」を表示する
AND 画面は、互換性が無いことと `releash server restart` の案内を表示する
AND 画面は、Workspace の一覧などのサーバの状態を表示しない

## B-012: サーバを再起動して再試行するとつながる

GIVEN 変更前のサーバが稼働していて、変更後のアプリが「サーバに接続できません」を表示している
WHEN 利用者が、変更後の CLI で `releash server restart` を実行し、画面の「再試行」を押す
THEN 画面は変更後のサーバにつながり、Workspace の一覧を表示する

## B-013: CLI の JSON の形と値が変わらない

GIVEN 変更後のサーバが稼働していて、open の Thread と resolved の Thread がある
WHEN Session が、変更後の CLI で `releash review list --json` を実行する
THEN JSON の形は変更前と同じである
AND open の Thread の `state` は `"open"`、resolved の Thread の `state` は `"resolved"` である

## B-014: CLI の文言と終了コードが変わらない

GIVEN 変更後のサーバが稼働している
WHEN 利用者が、変更後の CLI で、変更前に成功するコマンドと失敗するコマンドを同じ引数で実行する
THEN それぞれの出力の文言と終了コードは、`releash status` が表示する protocol を除いて、変更前の CLI と変更前のサーバで実行したときと同じである

## B-015: 画面の表示と操作が変わらない

GIVEN 変更後のサーバが稼働していて、実行中の Workspace、人の番の Workspace、どちらの番でもない Workspace がある
WHEN 利用者が変更後のアプリで Workspace の一覧を開く
THEN 各行の状態の色と表示は、変更前のアプリと変更前のサーバで開いたときと同じである
AND 画面の操作は、変更前と同じ結果になる

## B-016: 保存済みのデータを同じ内容で読む

GIVEN 変更前のサーバが、Workspace、workflow の実行、Thread を保存した data dir がある
WHEN 利用者が、その data dir で変更後のサーバを起動する
THEN 変更後の CLI と画面は、保存された Workspace、workflow の実行、Thread を、変更前と同じ内容で表示する

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002 |
| R-003 | B-003, B-004 |
| R-004 | B-005 |
| R-005 | B-006, B-007 |
| R-006 | B-008 |
| R-007 | B-009, B-010 |
| R-008 | B-011 |
| R-009 | B-012 |
| R-010 | B-013, B-014 |
| R-011 | B-015 |
| R-012 | B-016 |
