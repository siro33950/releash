# Context

- 入力文書は [#2189「singleton の Session を再び呼び出すと、続きの指示が送られず下書きのまま残る」](https://github.com/siro33950/releash/issues/2189) である。
- [#2181](https://github.com/siro33950/releash/issues/2181) は、`singleton` の Session のプロセスを止める時機を変えた。#2181 の要求は `docs/specs/issues-2181/requirements.md` にある。#2181 は main に入っている。
- [#1916](https://github.com/siro33950/releash/issues/1916) は、`lifetime: singleton` の Session の振る舞いを定めた。#1916 の要求は `docs/specs/issues-1916/requirements.md` にある。
- この文書で「#2181 の R-003」「#1916 の R-005」のように書いた項目は、それぞれの文書の項目を指す。
- この文書の「呼び出し」は、実行木が Session の定義を 1 回実行することを指す。呼び出しごとに、Node の実行が 1 つできる。
- この文書の「会話」は、provider CLI が持つ会話を指す。
- この文書の「プロセス」は、provider CLI のプロセスを指す。
- この文書の「同じ会話でプロセスが起きる」は、プロセスが止まった Session のプロセスが、前の呼び出しの会話を保ったまま起動することを指す。provider の会話が記録されていて、Session の作業場所があるときに、こうなる。provider の会話が記録されていないときは #1916 の R-009、作業場所が無くなっているときは #1916 の R-005 が、結果を定めている。
- この文書の「同じ会話が続く呼び出し」は、`singleton` の Session の 2 回目以降の呼び出しのうち、プロセスが居るものと、同じ会話でプロセスが起きるものを指す。
- この文書の「続きの指示」は、Releash が `singleton` の Session の 2 回目以降の呼び出しで Session に渡す指示を指す。中身は、今回の入力の値と、今回の呼び出しへの提出の手順である。
- この文書の「入力欄」は、provider の画面のうち、利用者が指示を打ち込む欄を指す。
- この文書の「下書き」は、入力欄に入っていて、まだ会話に入力されていない文字を指す。
- この文書の「会話に入力される」は、provider が指示を会話の入力として受け取ることを指す。provider は、受け取った指示への応答を始める。

# Outcome

対象者は、`lifetime: singleton` の Session を持つ workflow 定義を動かす利用者である。

#2189 は、次の症状を報告している。
`singleton` の Session が再び呼ばれたとき、続きの指示が入力欄に下書きとして残る。
利用者が下書きを手で送るまで、その Node は進まない。
#2181 の R-003 が定めた、利用者が操作しなくても続きの指示が届くという結果が、得られていない。
この症状を確かめた範囲は、Current Behavior に書く。

変更後は、同じ会話が続く呼び出しでは、プロセスが居ても止まっていても、利用者が操作しなくても、続きの指示が会話に入力され、provider がその指示への応答を始める。

# Current Behavior

2026-12-20 に確認した。
実行の記録から確かめた挙動と、コードから読み取った挙動を、節を分けて書く。
症状を自分で再現してはいない。

## 実行の記録から確かめた挙動

サーバが記録した事実と、provider の会話の記録を読んだ。
サーバの版について確かめたのは、確認の時点で動いていたサーバのプロセスの起動時刻と、その実行ファイルを持つ app の版だけである。
確かめ方は手順 9、結果は「出力」の最後に書く。
それぞれの記録を書いたサーバの版は、確かめていない。

### 手順

1. `~/Library/Application Support/releash/local-event-store.sqlite3` を読み取り専用で開く。
2. `node_events` から、2026-12-17 00:00 から 2026-12-20 20:20 までの `session_continuation_admitted` の行を引く。この行は、サーバが続きの指示を受け付けた時刻を持つ。`node_events` の時刻は、ミリ秒の精度である。
3. 同じ Node の実行について、最初の `resume_requested` の時刻と、最初の `agent_activity_observed`（`activity` が `working`）の時刻を引く。`resume_requested` は、サーバが会話を再開する起動でプロセスを起こしたときに記録される。`resume_requested` の時刻が受け付けより前にある呼び出しを「再開あり」、それ以外を「再開なし」に分ける。
4. 受け付けから `working` までの差は、`working` の時刻から受け付けの時刻を引いた値である。ミリ秒のまま計算し、丸めない。
5. 続きの指示を受け付けた Node の実行ごとに、同じ実行木の `session_inherited` の行から、引き継いだ Session の ID と、引き継ぎ元の Node の実行（`source`）を読む。引き継ぎ元の Node の実行について、受け付けより前の `process_exited` の行の有無を引く。
6. 手順 5 の Session の ID を持つ `session_attached` の行から、会話の記録のパス（`transcriptRef`）を読む。パスが `~/.claude/` の下なら claude、`~/.codex/` の下なら codex の Session である。
7. 実行木 `75650257-b466-44c8-9c42-0467ef84a423` の Session `spec` の 1 回目の呼び出し（Node の実行 `e74a440e`）について、`session_attached` の最初の行の時刻と、最初の `agent_activity_observed`（`activity` が `working`）の時刻を引く。
8. 2026-12-20 の「再開あり」の呼び出しの Session について、会話の記録（手順 6 のパスの `.jsonl`）から、`type` が `user` で、本文が文字列の行を引く。行の本文にある提出の手順の `--node-execution` の値で、その行がどの Node の実行への続きの指示かを決め、その行の時刻を読む。会話の記録の時刻も、ミリ秒の精度である。
9. `~/Library/Application Support/releash/client-api.json` の `pid` を読み、`ps -o pid=,lstart=,comm= -p <pid>` で、動いているサーバのプロセスの起動時刻と実行ファイルを見る。`defaults read /Applications/Releash.app/Contents/Info.plist CFBundleShortVersionString` で、その実行ファイルを持つ app の版を見る。

### 出力

続きの指示を受け付けた呼び出しは 327 回あった。
どの呼び出しにも、`working` の行がある。

| 分類 | provider | 回数 | 受け付けから `working` まで |
| --- | --- | --- | --- |
| 再開なし | claude | 180 | 0.031 秒から 0.419 秒 |
| 再開なし | codex | 122 | 0.197 秒から 1.089 秒 |
| 再開あり | claude | 15 | 5.636 秒から 4244.407 秒 |
| 再開あり | codex | 10 | 3.106 秒から 4273.504 秒 |

「再開あり」の 25 回は、2026-12-18 の 18 回と、2026-12-20 の 7 回である。

2026-12-18 の 18 回は、実行木 `a1e2aa2a-fddd-4b8c-9b97-24a317e8f966` の呼び出しである。
引き継ぎ元の Node の実行に、`process_exited` の行は無い。
claude の 8 回は、受け付けから `working` までが 285.815 秒から 4244.407 秒である。
codex の 10 回のうち、8 回は 3.106 秒から 9.315 秒、残りの 2 回は 284.692 秒と 4273.504 秒である。

2026-12-20 の 7 回は、実行木 `75650257-b466-44c8-9c42-0467ef84a423` の Session `spec` の 6 回と、実行木 `6d5e9c42-2274-4613-b581-0d87d44f3a62` の Session `spec` の 1 回である。
どちらの Session も claude である。
後者は、この文書を書いている Session である。
どの呼び出しでも、引き継ぎ元の Node の実行に、受け付けより前の `process_exited` の行がある。

| 実行木 | Node の実行 | 続きの指示の受け付け | `working` | 差 | 会話の記録の行の時刻 |
| --- | --- | --- | --- | --- | --- |
| `75650257` | `98f84478` | 19:51:02.318 | 19:52:10.124 | 67.806 秒 | 19:52:10.104 |
| `75650257` | `8cc7f7df` | 19:59:13.493 | 19:59:19.129 | 5.636 秒 | 19:59:19.109 |
| `75650257` | `b44f5d71` | 20:02:59.563 | 20:07:33.541 | 273.978 秒 | 20:07:33.506 |
| `75650257` | `d3d0bebb` | 20:11:07.145 | 20:11:27.260 | 20.115 秒 | 20:11:27.239 |
| `75650257` | `91b20745` | 20:14:44.867 | 20:15:26.204 | 41.337 秒 | 20:15:26.170 |
| `6d5e9c42` | `f391a1f7` | 20:18:25.875 | 20:19:47.122 | 81.247 秒 | 20:19:47.079 |
| `75650257` | `038b1960` | 20:19:10.006 | 20:19:43.930 | 33.924 秒 | 20:19:43.910 |

会話の記録には、表の 7 つの Node の実行を `--node-execution` に持つ行が、1 行ずつある。
どの行の時刻も、同じ Node の実行の `working` の時刻の、0.020 秒前から 0.043 秒前である。
実行木 `75650257` の Session `spec` の 1 回目の呼び出しでは、`session_attached`（19:32:08.805）から `working`（19:32:09.346）までが 0.541 秒である。

手順 9 の出力である。

```text
14083 Sun Dec 20 19:29:03 2026     /Applications/Releash.app/Contents/Helpers/releashd
0.5.14
```

確認の時点で動いていたサーバのプロセスは、2026-12-20 19:29:03 に起動している。
実行ファイルは `/Applications/Releash.app` の中にあり、確認の時点で、その app の版は 0.5.14 である。
上の表の 7 回の受け付けの時刻は、どれも、このプロセスの起動より後で、確認より前である。
このプロセスが起動した時点の実行ファイルの版は、確かめていない。

### 読み取れること

- 「再開なし」の 302 回では、続きの指示の受け付けから 1.089 秒以内に、Session が `working` になる。この 302 回について、会話の記録の行の時刻は引いていない。
- 「再開あり」の claude の 15 回では、受け付けから `working` までが、最も短くて 5.636 秒である。2026-12-20 の 7 回では、続きの指示が会話の記録に入った時刻が、`working` の時刻と 0.043 秒以内で合う。
- 「再開あり」の codex の 10 回では、8 回が 9.315 秒以内で、2 回が 284 秒を超える。

### 記録からは確かめられないこと

- 再び呼ばれた時点で、プロセスが居たか。
- 会話の再開のきっかけが、workflow の呼び出しか、利用者が Terminal を開いたことか。
- 受け付けから `working` までの間、続きの指示が入力欄に下書きとして残っていたか。利用者が手で送ったか。#2189 は、利用者が見た症状として、これを書いている。#2189 は 2026-12-20 20:10:19 に作られている。
- 「再開あり」の codex の 8 回で、続きの指示が、利用者の操作なしに会話に入力されたか。

## コードから読み取った挙動

main の ee260ab42 を読んだ。

- 最初の呼び出しの指示は、provider を起動するコマンドの引数で渡る（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:259-261`）。
- 続きの指示を渡すとき、サーバは、プロセスが居るかを確かめる。居れば何もせず、居なければ、会話を再開する起動でプロセスを起こす（`server/src/usecase/agent_session/workflow_node_session.rs:152-153`、`server/src/usecase/agent_session/agent_session_lifecycle.rs:261-275`、`278-307`。会話を再開する起動の引数は `server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:249-258`）。
- その後で、続きの指示が Terminal に書き込まれる。書き込むのは、bracketed paste で囲んだ指示と Enter で、1 度の書き込みである（`server/src/usecase/agent_session/workflow_node_session.rs:154-158`、`server/src/usecase/agent_session/agent_session_initial_instruction.rs:73-76`、`server/src/adaptor/gateway/agent_session/provider_agent_terminal_gateway.rs:102-114`）。
- プロセスを起こす手順は、Terminal にプロセスを起こし、起こしたことを記録した時点で戻る。プロセスを起こしてから書き込むまでの間に、provider の画面が入力を受け付ける状態になるのを待つ処理は無い（`server/src/usecase/agent_session/authorized_resume.rs:61-99`、`205-231`、`server/src/usecase/agent_session/workflow_node_session.rs:152-158`）。
- 続きの指示は、受け付けを記録してから書き込まれる。受け付けた続きの指示を渡し直しても、2 度目は、プロセスを起こさず、書き込まない（`server/src/usecase/agent_session/agent_session_initial_instruction.rs:65-72`、`server/src/usecase/agent_session/workflow_node_session.rs:141-151`）。
- 書き込みが失敗しても、続きの指示を渡す操作は成功で終わる（`server/src/usecase/agent_session/agent_session_initial_instruction.rs:73-79`、`server/src/usecase/agent_session/workflow_node_session.rs:154-158`）。
- Terminal に指示を書き込む操作は、ほかに、Thread を Session に送る操作がある。この操作は、プロセスが居る Session だけを対象にし、プロセスを起こさない（`server/src/domain/agent_session/services/agent_session_service.rs:34-53`、`server/src/domain/agent_session/aggregates/agent_session.rs:779-788`）。

## provider を直接起こして確かめた挙動

2026-12-20 に、claude 2.1.353 と codex-cli 0.179.0 を、Releash を通さずに、端末（24 行 80 桁）の中で直接起こして確かめた。
起こし方は、使い捨ての会話に対する、会話を再開する起動（`claude --resume <id>`、`codex resume <id>`）である。
書き込んだのは、サーバが書き込むのと同じ、bracketed paste で囲んだ指示と Enter で、1 度の書き込みである。
指示が会話に入力されたかは、provider の会話の記録に、その指示の行があるかで確かめた。

| 書き込んだ時機 | claude | codex |
|---|---|---|
| プロセスを起こした直後 | 1 回中 1 回、指示が入力欄に残り、会話の記録に入らなかった | 1 回中 1 回、指示が入力欄に残り、会話の記録に入らなかった |
| プロセスを起こしてから 1 秒後 | 1 回中 1 回、会話に入力された | 1 回中 1 回、会話に入力された |
| プロセスが、貼り付けを受け付けると端末に知らせた時点（`ESC[?2004h` の出力） | 3 回中 3 回、会話に入力され、応答が始まった。起こしてから約 0.19 秒である | 3 回中 3 回、会話に入力され、応答が始まった。起こしてから約 0.05 秒である |

プロセスを起こした直後の書き込みで、#2189 の症状と同じ結果になった。
同じ書き込みを、プロセスが貼り付けを受け付けると知らせた時点まで遅らせると、指示は会話に入力された。

## 開発用のサーバを通して確かめた挙動

2026-12-21 に、#2189 の変更を入れた作業ツリーから作ったサーバを、本番と別のデータの置き場所で、画面なしで起こして確かめた。
サーバのコードは、main の ee260ab42 に、commit していない #2189 の変更を足したものである。
その `server/` の中身は、workflow が取ったスナップショットの commit d4f6a8e3 の `server/` と同じである。
provider は、claude 2.1.353 と codex-cli 0.179.0 である。
サーバへの呼び出しは、Connect の ClientService の呼び出しで行った。
Terminal には、だれも入力していない。

### 手順

1. `lifetime: singleton` の Session を持つ Node が、1 つの実行木の中で 3 回呼ばれる workflow 定義を、provider ごとに作る。Session への指示は、「OK」と答えて出力を提出することだけである。
2. provider が信頼済みとしている場所に、使い捨ての git リポジトリを作り、作業場所にする。
3. `StartWorkflow` で実行を始め、実行木が完了するまで待つ。claude で 3 回、codex で 3 回、実行した。
4. サーバの `local-event-store.sqlite3` の `node_events` から、2 回目と 3 回目の呼び出しについて、次の時刻を引く。その呼び出しの Node の実行の `session_inherited` の行から、引き継ぎ元の Node の実行（`source`）を読む。引き継ぎ元の Node の実行について、`process_exited` の時刻を引く。その呼び出しの Node の実行について、`resume_requested`、`session_continuation_admitted`、最初の `agent_activity_observed`（`activity` が `working`）の時刻を引く。
5. `session_attached` の `transcriptRef` が指す会話の記録から、利用者の入力の行のうち、その Node の実行の ID を `--node-execution` に持つ行を数える。
6. 実行木が完了してプロセスが止まった Session について、`CreateReviewThread` で Thread を作る。`OpenAgentSession` でプロセスを起こし、戻ってから約 0.1 秒後に `SendThreadsToSession` でその Thread を送る。claude で 2 回、codex で 2 回、行った。会話の記録から、Thread の本文を持つ利用者の入力の行を数える。

### 出力

再び呼ばれた呼び出しは、claude が 6 回、codex が 6 回である。
12 回とも、事実は `process_exited`、`resume_requested`、`session_continuation_admitted` の順に並んだ。
12 回とも、会話の記録に、その Node の実行の ID を持つ行が 1 行あった。
12 回とも、Node は出力の提出まで進み、6 つの実行木は完了した。

| provider | 回数 | `session_continuation_admitted` から `working` まで | 会話の記録の行 |
| --- | --- | --- | --- |
| claude | 6 | 0.441 秒から 1.485 秒 | 6 回とも 1 行 |
| codex | 6 | 3.142 秒から 3.319 秒 | 6 回とも 1 行 |

続きの指示の行は、Artifact contract の見出しから始まり、facet の指示を含まない。

プロセスを起こした直後に Thread を送った 4 回の結果である。

| provider | `OpenAgentSession` を呼んでから `SendThreadsToSession` が戻るまで | 送信が戻ってから会話の記録に行が入るまで | 会話の記録の行 | プロセスの数 |
| --- | --- | --- | --- | --- |
| claude | 0.346 秒、0.218 秒 | 0.328 秒、0.302 秒 | 2 回とも 1 行 | 1 |
| codex | 0.231 秒、0.215 秒 | 3.222 秒、3.364 秒 | 2 回とも 1 行 | 1 |

4 回とも、送信は成功で戻り、provider は Thread への応答を始めた。

### 起動の直後に別の画面が出た場合

作業場所が provider にとって信頼済みでないとき、claude と codex は、最初の呼び出しの起動で、作業場所を信頼するかを問う画面を出した。
Session は `session_attached` の後に進まず、Node は実行中のままだった。
この確認では、問いに答えていない。
最初の呼び出しで止まったので、再び呼ばれる呼び出しには進んでいない。

## 確かめていないこと

- 会話を再開する起動の直後に、provider が、入力欄と別の画面（確認の問い合わせなど）を出した場合の結果。確かめたのは、最初の呼び出しの起動で別の画面が出て止まることだけである。
- 利用者が Terminal を開いてプロセスを起こした直後に、workflow が Session を再び呼んだ場合の結果。確かめたのは、プロセスが止まった後に再び呼ばれた場合と、プロセスを起こした直後に Thread を送った場合である。
- 続きの指示と Thread が会話に入力されるまでの間の、入力欄の表示。会話に入力されたことは、会話の記録の行で確かめた。
- 開発用のサーバで確かめた 12 回の続きの指示と 4 回の Thread について、サーバが受け取った時点で、provider が貼り付けを受け付けると知らせる前だったか。サーバは、指示を預かったか、すぐに書いたかを記録しない。記録から分かるのは、送信が成功で戻ったことと、会話に 1 回入力されたことである。続きの指示の 12 回では、`resume_requested` から `session_continuation_admitted` までが 0.001 秒から 0.014 秒だった。
- 実行の記録にある、`working` までが 284 秒を超えた codex の 2 回で、続きの指示が下書きとして残っていたか。

# Scope / Non-goals

## Scope

- `singleton` の Session が再び呼ばれたときの、続きの指示の届き方。プロセスが居る場合と、止まっている場合の両方を対象にする。人が、2 つの場合を分けずに 1 つの要求にまとめると決めた。provider が claude の Session と codex の Session を対象にする。
- Thread を Session に送る操作の、Thread の届き方。プロセスを起こした直後に送った場合を対象にする。この操作は、続きの指示と同じ書き込みで、Thread を Terminal に届ける（Current Behavior の「コードから読み取った挙動」の最後の項目）。人が、続きの指示だけに別の届け方を作らず、指示を届ける仕組みそのものを直すと決めた。

## Non-goals

なし

# Requirements

- R-001: `singleton` の Session が、同じ実行木の中で再び呼ばれ、同じ会話が続くとき、利用者が操作しなくても、続きの指示が会話に入力され、provider がその指示への応答を始める。続きの指示は、入力欄に下書きとして残らない。プロセスが居るときと、プロセスが止まっていて同じ会話でプロセスが起きるときの、どちらでも同じである。provider が claude のときと codex のときの、どちらでも同じである。前の呼び出しの Node が完了してプロセスが止まった直後に再び呼ばれたときと、利用者が Terminal を開いてプロセスを起こした直後に再び呼ばれたときも、同じである。プロセスが居るときは、プロセスは 1 つのままである。
- R-002: R-001 の呼び出しで、続きの指示が会話に入力される回数は、1 回である。
- R-003: R-001 で入力される続きの指示の中身と、入力される会話は、今までどおりである。入力されるのは、今回の入力の値と、今回の呼び出しへの提出の手順である。facet の指示は入力されない。続きの指示は、前の呼び出しのやり取りに続けて、同じ会話に入力される。
- R-005: 新しい会話で始まる呼び出しは、今の結果を保つ。`lifetime` を書かない Session と `transient` の Session は、呼び出しのたびに新しい会話で始まり、facet の指示、入力の値、提出の手順が、利用者の操作なしに会話に入力される。根拠は、#1916 の R-003 と、`docs/specs/issues-1916/requirements.md` の Current Behavior の「Session に届く指示」である。`singleton` の Session の最初の呼び出しも、新しい会話で始まり、facet の指示、入力の値、提出の手順が、利用者の操作なしに会話に入力される。根拠は、#1916 の R-006 と、この文書の Current Behavior の「コードから読み取った挙動」の 1 項目めである。
- R-006: 利用者が、プロセスが居る Session に Thread を送ったとき、provider の画面がまだ入力を受け付けていなくても、送った Thread は入力欄に下書きとして残らず、provider が入力を受け付けた時点で、1 回の入力として会話に入力される。送信の成功は、Thread を会話に入力したか、provider が入力を受け付けた時点で入力するように預かったことを表す。預かった Thread を入力する前にプロセスが終わったとき、その Thread は入力されない。provider の画面が入力を受け付けているときに送った Thread の結果は、今までどおりである。範囲は、#1761 の R-008 である。

# Assumptions

なし

# Invariants

- `singleton` の Session のプロセスを止める時機を保つ。範囲は、#2181 の R-001 と R-002 である。#2189 は、プロセスを止める時機を変えると書いていないからである。
- `singleton` の Session の会話と作業場所を引き継ぐ規則を保つ。範囲は、#1916 の R-004 から R-006、R-008 から R-013 である。#2189 が求めるのは、続きの指示が会話に入力されることだけだからである。

# Risks

- 続きの指示が会話に入力されることを確かめたのは、claude 2.1.353 と codex-cli 0.179.0 だけである。provider の版が変わり、貼り付けを受け付けると知らせる時点と、Enter を確定として受け取れる時点がずれた場合、R-001 を満たせない。
- provider が、起動の直後に、入力欄と別の画面を出す場合、続きの指示がその画面への入力として扱われ、会話に入力されないおそれがある。
