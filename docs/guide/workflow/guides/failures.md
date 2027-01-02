---
description: Session や Command が起動できなかったとき、プロセスが居なくなったとき、実行木をアーカイブ・復元するとき、Retry や Terminal で何が起きるかを知りたいときに読む。
---

# 起動の失敗と利用者の操作

## 自動の起動し直し

Session か Command の起動に失敗すると、サーバは新しい attempt を作って、最大 4 回、自動で起動し直します。
待つ時間は、1、2、4、8 秒と長くなります。
使い切った Node は、実行中のまま利用者の操作を待ちます。

- プロセスが居るかは、Node の状態とは別に出ます。プロセスが居ない Node は、介入待ちに分類されます。
- Session の異常終了も、Node の失敗にはなりません。
- 0 以外の終了コードで終わった Command は、`ok: false` の Artifact を残して完了します。次にどこへ進むかは、定義の分岐で決めます（[Command](./commands.md)）。

## 利用者の操作

| 操作 | 対象と振る舞い |
| --- | --- |
| アーカイブ | 実行木を一覧から History に移す。Session か Command のプロセスがあれば、確認してから止める。アーカイブ中は次の Node へ進まない |
| 復元 | History から実行木を一覧に戻す。未完了の実行木は、続きから進む。アーカイブで止まった Session は、復元の後に Node の行から Terminal を開くと、サーバが同じ会話で再開する |
| Terminal を開く | プロセスが無い Session では、サーバが同じ会話でプロセスを起こす。完了した Node でも、会話を再開できる |
| Retry | プロセスが無い未完了の Node を、新しい attempt で起動する。対象は下の [Retry](#retry) のとおり |
| Approve | 承認を待つ Node を完了させる（[承認](./approval.md)） |

サーバは、同じ会話を再開するとき、会話の続きを促す指示を自動では送りません。

## Retry

Retry の対象は、次の Node です。

- プロセスが無い、未完了の Command。
- プロセスが無い、未完了の Session のうち、今回の呼び出しで Session を用意しておらず、引き継いでもいないもの。

Retry には、その Node が動く worktree のフォルダが要ります。

- 親か実行木の worktree を使う Node は、そのフォルダが無いと、サーバは Retry を受け付けません。
- 専用の隔離した worktree を持つ Session は、そのフォルダが無くても Retry できます。

サーバが Session を用意した後に、プロセスの起動に失敗した Node は、Retry できません。
Node の詳細には、押せない状態の Retry が出ます。
この Node は、Terminal を開いて再開します。

Submit と provider の Stop のうち片方だけが届いていることは、Retry の理由になりません。

## Terminal を開いたときの再開

Terminal を開くとは、Session のタブを出して、その Session の配信の購読を始めることです。
Terminal を開いたときに、provider の会話の記録か作業場所が無い場合、サーバは次のように決めます。

- 実行中の実行木の未完了の Node に限り、新しい attempt で最初の指示を送ります。
- ただし、Session が親か実行木の worktree を使い、その worktree が失われている場合は、新しい attempt でも作業場所を用意できません。この場合、サーバは新しい attempt を作らず、Session のタブが、Session を開けなかったことと、その理由を出します。
- 利用者が worktree を戻して Terminal を開き直すと、サーバは、その時点の会話の記録と worktree の有無で、再開の方法を決め直します。
