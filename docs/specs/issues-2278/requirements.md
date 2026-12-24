# Context

- 入力文書は [#2278「Codex の Session が起動直後に workspace routing discovery の時間切れで落ち、Node が止まる」](https://github.com/siro33950/releash/issues/2278) である。
- 起動に失敗した Node を、間隔を延ばしながら起動し直す規則は、[#1890](https://github.com/siro33950/releash/issues/1890) の R-001、R-002、R-005 にある。#1890 は main に入っている。要求は `docs/specs/issues-1890/requirements.md` にある。
- Session の会話とプロセスの規則は、`docs/glossary/DOMAIN.md` の「Session の会話とプロセス」にある。
- この文書の「プロセス」は、provider CLI のプロセスを指す。
- この文書の「会話 ID」は、provider が会話に付ける ID を指す。Releash は、provider から会話の始まりの通知を受けると、その会話 ID を Session に紐付ける。
- この文書の「会話が始まる前の異常終了」は、Session のプロセスが、その Session に会話 ID が紐付かないまま、0 以外の終了コードで終わることを指す。
- この文書の「起動し直す」は、サーバが、Node に新しい attempt を作り、新しい Session のプロセスを起動して、Node の最初の指示を送ることを指す。
- 人は、会話が始まる前に異常終了した Session の Node を、サーバが自動で起動し直すと決めた（2026-12-23）。同じ Node で異常終了が続くあいだ、サーバが起動し直すのは最大 4 回で、起動し直すまでの待機は 1、2、4、8 秒である。4 回を使い切った後は、今と同じ扱いにする。
- 起動し直しを待っているあいだにサーバが止まったときの扱いは、#2278 に記述が無い。workflow の conductor は、サーバが次に起動した後に起動し直しを引き継がないと決めた（2026-12-24）。#1890 の起動の再試行も、サーバが止まるときに終わる（Current Behavior の「コードから読み取った挙動」）。

# Outcome

対象者は、Session を持つ workflow 定義を動かす利用者である。

今は、workflow が起動した Session のプロセスが、会話が始まる前に異常終了することがある。
#2278 は、Codex の Session が、起動して 18 秒から 21 秒後に、何も作業しないまま終了コード 1 で終わると報告している。
このとき、Node は未完了のまま、プロセスが居ない状態で残る。
利用者がその Session の Terminal を開くまで、実行木は先に進まない。
#2278 の記録では、プロセスが終わってから新しい attempt が始まるまでに、8 秒から約 4 時間かかっている。

変更後は、会話が始まる前の異常終了が起きると、サーバが、利用者の操作なしに、その Node を起動し直す。
起動し直した Session も同じように終わるあいだ、サーバは、待機を 1、2、4、8 秒と延ばしながら、最大 4 回起動し直す。
4 回起動し直しても同じように終わるときは、今と同じく、利用者がその Session の Terminal を開くまで、Node は止まる。
利用者は、Session が起動直後に落ちたことに気づかなくても、実行木が先に進むのを待てる。

# Current Behavior

2026-12-23 に、main の 75b3e385a のコードを読んで確かめた。
同じ日に、この Mac の event store を読み取り専用で開いて、記録を集計した。
同じ日に、会話が始まる前の異常終了の後の挙動を、テストを実行して確かめた。
#2278 が報告する内容は、節を分けて書く。

## コードから読み取った挙動

- サーバは、workflow が起動した Session のプロセスの終了を受けると、終了を記録して、Session を止まった状態にする。終了コードが 0 でも 0 以外でも同じである（`server/src/domain/agent_session/aggregates/agent_session.rs:850-877`）。
- プロセスの終了を受けた処理は、Session の後始末だけを行う。実行木を進める処理も、Node を起動し直す処理も呼ばない（`server/src/usecase/agent_session/agent_session_lifecycle.rs:484-553`）。
- 実行木は、Session のプロセスの終了の記録では、Node の状態を変えない（`server/src/domain/workflow/services/fact_replay.rs:497-524`）。Node は未完了のまま残る。未完了の Node のプロセスが居ない場合、Releash はその Node を介入待ちとして分類する（`docs/glossary/DOMAIN.md:120`）。
- 利用者が、会話の記録が無い Session の Terminal を開くと、サーバは、実行中の実行木の未完了 Node に限り、新しい attempt で最初の指示を送る（`docs/glossary/DOMAIN.md:136`）。ただし、Session が親や実行木の worktree を使い、その worktree が失われているときは、サーバは新しい attempt を作らず、Session のタブが、Session を開けなかったことと、その理由を表示する（`docs/glossary/DOMAIN.md:137-138`、`server/src/domain/workflow/entities/workflow_execution/mod.rs:2369-2373`）。
- サーバは、Node を起動する手順が失敗し、その失敗がやり直す分類であると、その Node を起動の再試行に回す（`server/src/usecase/workflow/execution_progress/node_start.rs:34-46`、`354-371`）。Session の Node を起動する手順の失敗は、Node の隔離 worktree を作れないこと、引き継ぐ Session の状態を確かめられないこと、引き継ぐ Session の作業場所を使えないこと、Session を用意できないこと、用意した Session のプロセスを起動できないこと、引き継ぐ Session に続きの指示を渡せないことである（`server/src/usecase/workflow/execution_progress/node_start.rs:109-130`、`167-175`、`213-239`、`405-419`、`451-459`）。起動した後でプロセスが終わることは、含まない。
- 起動の再試行は、失敗が一時的な失敗か、実行木の版の競合であるあいだ続く（`server/src/usecase/workflow/execution_progress/startup_retry.rs:132-189`、`server/src/usecase/failure.rs:94-100`）。回数の上限は無い（`server/src/common/retry.rs:197-237`）。
- 一時的な失敗の後の待機は、初回が 5 ミリ秒で、失敗が続くたびに 2 倍になり、上限は 1000 秒である。版の競合の後の待機は、初回が 10 ミリ秒で、失敗が続くたびに 5 倍になり、上限は 1 秒である。どちらの待機にも、0.8 倍から 1.2 倍のばらつきが掛かる（`server/src/common/retry.rs:5`、`15-17`、`31-39`、`82-84`、`217-222`）。サーバは、この待機の後で、サーバ全体のやり直しの枠に空きがあるかを確かめ、空きが無ければ空くまで待つ。枠は 100 回分あり、1 秒に 10 回分ずつ戻る（`server/src/common/retry.rs:49-67`、`138-156`、`229-232`）。枠が空くのを待つあいだ、実際の待機は上の値より長くなる。
- 起動の再試行は、サーバが実行木のプロセスをすべて止めるときと、サーバ自身が止まるときに終わる（`server/src/usecase/workflow/execution_progress/tree.rs:95-107`、`server/src/usecase/workflow/execution_progress/startup_retry.rs:331-353`）。
- `docs/glossary/WORKFLOW.md:184` は、起動の失敗を「最大 4 回自動で起動し直す。待機は 1、2、4、8 秒」と書いている。回数と待機について上の項目に書いたコードは、この記述と食い違う。#1890 の R-001 と R-002 は、回数の上限が無いことと、待機の式を定めている。
- workflow の文書と用語集に、Fanout が同時に起動する Session の数を制限する規則は見つからなかった。`docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` を「同時」「並列」で検索して確かめた。

## 記録から確かめた挙動

`sqlite3` で `~/Library/Application Support/releash/local-event-store.sqlite3` を読み取り専用（`mode=ro`）で開き、`node_events` と `session_projection` を集計した。
対象は、2026-12-22 0 時から 2026-12-23 22 時（どちらも日本時間）までの記録である。

集計の手順は次のとおりである。

- 終了の記録は、`node_events` のうち、`kind` が `session`、`event_type` が `process_exited`、`timestamp` が上の期間にある行である。終了コードは、`detail` の `exitCode` から読んだ。
- 終了の記録と、ほかの記録は、`node_execution_id` が同じであることで対応付けた。活動の記録は `event_type` が `agent_activity_observed` の行、再試行の記録は `retry_requested` の行、Session の接続の記録は `session_attached` の行である。
- 接続の記録は、Session を NodeExecution に接続したときのほか、Session に会話 ID を紐付けたときと、最初の指示を受け付けたときにも追加される。接続の時刻と Session の ID は、同じ `node_execution_id` の接続の記録のうち、`seq` が最も小さい行から読んだ。
- 終了までの時間は、終了の記録の `timestamp` から、その接続の記録の `timestamp` を引いた値である。
- 会話 ID が紐付いたかは、`session_projection` に、`projection` の `agentSessionId` がその Session の ID と同じで、`providerSessionId` を持つ行があるかで判定した。この行は、Session に会話 ID を紐付けるときに作られる（`server/src/adaptor/gateway/agent_session/agent_session_repository.rs:363`、`1040`）。接続の記録が追加される箇所は、同じファイルの `187-202` である。

終了コード 1 の記録を、活動の記録の有無と会話 ID の有無で分けた問い合わせは、次のとおりである。

```sql
with exits as (
  select e.node_execution_id, e.timestamp ts,
    (select a.session_id from node_events a where a.node_execution_id = e.node_execution_id and a.event_type = 'session_attached' order by seq asc limit 1) sid,
    (select a.timestamp from node_events a where a.node_execution_id = e.node_execution_id and a.event_type = 'session_attached' order by seq asc limit 1) attached_ts,
    (select count(*) from node_events a where a.node_execution_id = e.node_execution_id and a.event_type = 'agent_activity_observed') acts
  from node_events e
  where e.kind = 'session' and e.event_type = 'process_exited'
    and e.timestamp >= strftime('%s', '2026-12-21 15:00:00') * 1000
    and e.timestamp < strftime('%s', '2026-12-23 13:00:00') * 1000
    and json_extract(e.detail, '$.exitCode') = 1
)
select acts > 0 has_activity,
  (select count(*) from session_projection p where json_extract(p.projection, '$.agentSessionId') = x.sid and json_extract(p.projection, '$.providerSessionId') is not null) > 0 has_conversation,
  count(*) n, min((ts - attached_ts) / 1000) min_s, max((ts - attached_ts) / 1000) max_s,
  sum((select count(*) from node_events r where r.node_execution_id = x.node_execution_id and r.event_type = 'retry_requested') > 0) retried
from exits x group by 1, 2;
```

結果は次の 3 行だった。

```text
has_activity|has_conversation|n|min_s|max_s|retried
0|0|31|16|20|31
0|1|1|102414|102414|0
1|1|4|1196|1220|0
```

結果から読み取ったことは、次のとおりである。

- Session のプロセスの終了の記録は 1,136 件あった。終了コードは、0 が 1,100 件、1 が 36 件で、ほかの値は無かった。
- 終了コード 1 の 36 件のうち 31 件は、活動の記録（`agent_activity_observed`）が 0 件で、Session に会話 ID が紐付いた記録が無かった。この 31 件は、Session の接続から 16 秒から 20 秒後に終わっていた。
- この 31 件は、どれも、同じ NodeExecution に `retry_requested` が記録されていた。この記録が、利用者のどの操作で作られたかは、確かめていない。
- 残りの 5 件は、Session に会話 ID が紐付いた記録があった。このうち 4 件は活動の記録があり、接続から 1,196 秒から 1,220 秒後に終わっていた。1 件は活動の記録が無く、接続から 102,414 秒後に終わっていた。
- 31 件の Session の provider は、集計していない。#2278 は、落ちた Session がすべて Codex だと報告している。

## テストを実行して確かめた挙動

main の 75b3e385a の作業ツリーに、統合テスト `test_会話の起動_会話の記録前にプロセスが異常終了すると操作なしで新しい会話を始める` を足して実行した。
このテストは `server/tests/workflow_control_plane_acceptance_test.rs` にあり、この文書を書いた時点でコミットしていない。

- テストは、Codex の Session Node を 1 つ持つ workflow を始める。Codex は起動せず、代わりのスクリプトを provider のプロセスとして起動する。スクリプトは、初回の起動では合図のファイルを待って終了コード 1 で終わり、2 回目からの起動では終わらずに動く。
- テストは、プロセスを終わらせる前に、実行木と Node が実行中であること、provider のプロセスが 1 つ動いていること、Session に会話 ID が紐付いていないことを確かめる。
- テストは、合図のファイルを置いてプロセスを終わらせ、その Node に、終了コード 1 のプロセスの終了が記録されるまで待つ。Terminal を開く操作と Retry はしない。
- テストは、その後 10 秒のあいだ、同じ Node に attempt 2 の NodeExecution と新しい Session ができるのを待つ。できた後で、新しい Session のプロセスが動いていることを確かめる。新しい Session に Node の最初の指示が届くことは、確かめない。
- 実行したコマンドは `cargo test --locked -p releashd --test workflow_control_plane_acceptance_test -- --exact test_会話の起動_会話の記録前にプロセスが異常終了すると操作なしで新しい会話を始める` である。このテスト 1 本が走り、attempt 2 を待つ期限が切れて失敗した。出力のうち、失敗の箇所は次のとおりである。

```text
panicked at server/tests/workflow_control_plane_acceptance_test.rs:342:19:
Leaf 1 must attach an AgentSession: Ok(Some(AcceptanceWorkflowExecution { id: "30ff2f06-7a2f-47ba-9926-703076376e13", status: Running, node_executions: [AcceptanceNodeExecution { id: "172f4383-f847-4850-b6f4-f079ddef6970", node_name: "agent", kind: Session, attempt: 1, status: Running, agent_session_id: Some("agent-session-931551755767e9a2fbf866bc3c9162b7"), submit_received: false, stop_received: false, can_approve: false, can_retry: false, has_artifact: false, artifact: None }] }))
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 23 filtered out; finished in 10.13s
```

- プロセスを終わらせる前の確認と、終了コード 1 の記録の確認は通った。失敗したのは、attempt 2 を待つ箇所である。
- 期限が切れた時点で、その Node の NodeExecution は attempt 1 の 1 件だけで、状態は実行中のままだった。Retry はできない状態（`can_retry: false`）だった。

## #2278 が報告する挙動

この節の内容は、#2278 の本文にある。
この文書を書くときに、端末の記録の読み直しと、Codex の起動の再現はしていない。

- 落ちた Codex は、端末に `Error: account/read failed: account/read failed: workspace routing discovery timed out (code -32603)` を出していた。このエラーは、2026-12-22 以降の端末の記録に 31 件あった。
- 5 秒以内に起動した Codex の Session の数で分けると、落ちた割合は、1 本から 5 本では 544 本のうち 0 本、6 本から 10 本では 250 本のうち 30 本だった。
- プロセスが終わってから `retry_requested` までの時間は、8 秒から約 4 時間だった。
- 同じ Mac で、Codex の TUI を 8 本同時に起動する試みを 2 回行い、16 本とも落ちなかった。#2278 は、この落ち方を再現していない。
- Codex が時間切れになる理由は、#2278 でも確かめられていない。
- 確かめた版は、codex-cli 0.179.0 である。

# Scope / Non-goals

## Scope

- workflow が起動した Session のプロセスが、会話が始まる前に異常終了したときの、Node の起動し直し。

## Non-goals

- 同時に起動する Session の数を抑えること。人は、2026-12-23 に、この案を採らないと決めた。

# Requirements

- R-001: 実行中の実行木の未完了の Session Node で、会話が始まる前の異常終了が起きると、サーバは、利用者の操作なしに、その Node を起動し直す。その Node には新しい attempt ができ、新しい attempt の Session のプロセスが起動して、その Session に Node の最初の指示が一度だけ届く。Session の provider がどれでも同じである。
- R-002: 起動し直した attempt の Session でも、会話が始まる前の異常終了が起きると、サーバは、その Node をもう一度起動し直す。同じ Node で会話が始まる前の異常終了が続くあいだ、サーバが起動し直すのは最大 4 回である。起動し直すまでの待機は、1 回目が 1 秒、2 回目が 2 秒、3 回目が 4 秒、4 回目が 8 秒である。
- R-003: アーカイブされた実行木では、サーバは Node を起動し直さない。アーカイブで Session のプロセスが止まったときも、起動し直しを待っているあいだに実行木がアーカイブされたときも、同じである。
- R-004: 起動し直しを待っているあいだに、利用者が Terminal を開くなどして、その Node に新しい attempt ができたときは、サーバは重ねて起動し直さない。その Node の新しい attempt は 1 つだけであり、Node の最初の指示が届く Session も 1 つだけである。
- R-005: Session に会話 ID が紐付いた後でプロセスが終わったときと、プロセスが終了コード 0 で終わったときは、今までどおり、サーバは Node を起動し直さない。
- R-006: サーバが 4 回起動し直した後の attempt の Session でも、会話が始まる前の異常終了が起きると、サーバは、その Node をそれ以上起動し直さない。Node は、今までどおり、未完了のまま、プロセスが居ない状態で残る。利用者がその Session の Terminal を開くと、今までどおり、サーバは新しい attempt で最初の指示を送る。Session が親や実行木の worktree を使い、その worktree が失われているときに、サーバが新しい attempt を作らず、Session のタブが、Session を開けなかったことと、その理由を表示することも、今までどおりである。利用者の操作でできた attempt の Session で会話が始まる前の異常終了が起きると、サーバは、それより前に起動し直した回数にかかわらず、R-002 の 1 回目として、1 秒の待機の後でその Node を起動し直す。
- R-007: 起動し直しを待っているあいだにサーバが止まったときは、サーバは、次に起動した後も、その Node を起動し直さない。Node は、未完了のまま、プロセスが居ない状態で残る。利用者がその Session の Terminal を開いたときの扱いは、今までどおりである。

# Assumptions

なし

# Invariants

なし

# Risks

なし
