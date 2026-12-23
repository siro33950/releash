# Context

- 入力文書は [#2268「会話ファイルのパスなしで紐付いた Session を再開すると、開始通知と Stop が拒否され Node が完了しない」](https://github.com/siro33950/releash/issues/2268) である。
- [#1969](https://github.com/siro33950/releash/issues/1969) は、provider の通知が Releash に届かなかった Session Node を扱う。#2268 は、届いた通知を Releash が拒否する場合を扱う。
- Session Node は、Session が今回の呼び出しに提出し、提出した応答が終わると完了する（`docs/glossary/DOMAIN.md` の「Session の会話とプロセス」）。
- この文書の「会話」は、provider CLI が持つ会話を指す。
- この文書の「会話 ID」は、provider が会話に付ける ID を指す。
- この文書の「会話ファイルのパス」は、provider が会話を記録するファイルの場所を指す。provider の通知では `transcript_path` の値である。
- この文書の「開始の通知」は、provider がプロセスの起動時に Releash へ送る通知（hook の SessionStart）を指す。開始の通知は会話 ID を持つ。会話ファイルのパスは、持つ場合と持たない場合がある。
- この文書の「応答終了の通知」は、provider が応答を終えたときに Releash へ送る通知（hook の Stop）を指す。
- この文書の「紐付く」は、Releash が開始の通知を受け付けて、Session にその会話 ID を記録することを指す。
- この文書の「再開」は、プロセスが止まった Session のプロセスを、サーバが同じ会話を保ったまま起こすことを指す。サーバが再開するのは、利用者が Terminal を開くときと、workflow が Session を再び呼び出すときである。

# Outcome

対象者は、Session Node を持つ workflow を動かす開発者である。

会話ファイルのパスを持たない開始の通知で紐付いた Session を再開し、再開後の開始の通知が会話ファイルのパスを持つと、Releash は、その開始の通知と、続く応答終了の通知を拒否する。
応答終了の通知が記録されないので、Session が提出を終えていても Node は完了せず、実行木は先へ進まない。
開発者が画面から Node を先へ進める手段はない。

変更後は、同じ条件で、Releash が再開後の開始の通知と応答終了の通知を受け付ける。
提出済みの Session が再開後に応答を終えると、完了に承認を要求しない Node は完了し、実行木が先へ進む。
完了に承認を要求する Node は承認待ちになり、開発者が承認すると完了する。

# Current Behavior

2026-12-22 に確認した。
コードから読み取った挙動、テストで再現した挙動、実行の記録から確かめた挙動を、節を分けて書く。
テストは、この確認のために足した統合テストである。
#2268 の「再現」の節も、main の 4bd8de55e で一時テストを実行した結果を載せている。

## コードから読み取った挙動

main の 4bd8de55e を読んだ。

- 通知の `transcript_path` は省略できる（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:31`、`118-119`）。
- サーバは、開始の通知を受けると、通知の会話 ID と会話ファイルのパスを Session に当てはめる（`server/src/usecase/provider_lifecycle/ingress.rs:175-183`、`server/src/usecase/agent_session/usecase.rs:317-334`）。
- Session の会話 ID が通知と同じで、Session がパスを持たず、通知がパスを持つとき、Session は紐付けの事実を新しく出す。通知がパスを持たないときと、パスが Session のものと同じときは、事実を出さない（`server/src/domain/agent_session/aggregates/agent_session.rs:735-748`）。
- 紐付けの事実があると、サーバは保存の前に、その会話 ID の所有者を確かめる。所有者が既に同じ Session なら、保存は失敗する（`server/src/adaptor/gateway/agent_session/agent_session_repository.rs:870-882`、`363-374`）。
- この失敗は、開始の通知の呼び出しの失敗として返る（`server/src/usecase/provider_lifecycle/ingress.rs:193-208`、`509-511`）。
- サーバは、再開のたびに、通知を受け付ける binding を作り直す（`server/src/usecase/agent_session/authorized_resume.rs:144-152`）。作り直した binding は会話 ID を持たない（`server/src/domain/provider_lifecycle/entities/provider_lifecycle_binding.rs:46-63`）。
- 開始の通知の保存が失敗すると、binding は会話 ID を持たないまま残る（`server/src/usecase/provider_lifecycle/mod.rs:231-234`）。
- 会話 ID を持たない binding は、応答終了の通知を拒否する（`server/src/domain/provider_lifecycle/entities/provider_lifecycle_binding.rs:174-181`、`227-229`）。
- Node の完了には、提出と応答終了の通知の両方が要る。会話を引き継ぐ定義の Node では、提出の後に届いた応答終了の通知だけを数える。会話を引き継がない定義の Node では、提出より前に届いた応答終了の通知も数える（`server/src/domain/workflow/value_objects/node_execution.rs:31-44`、`server/src/domain/workflow/value_objects/node_fact.rs:148-164`、`server/src/domain/workflow/entities/workflow_execution/mod.rs:365-376`）。

最初の開始の通知と再開後の開始の通知の組み合わせごとに、コードから読み取った結果は次のとおりである。
#2268 の再現の表と一致する。

| 最初の開始の通知 | 再開後の開始の通知 | 再開後の開始の通知の結果 | 再開後の応答終了の通知の結果 |
| --- | --- | --- | --- |
| パスなし | パスあり | 呼び出しが失敗する | 拒否される |
| パスなし | パスなし | 受け付けられる | 受け付けられる |
| パスあり | 同じパス | 受け付けられる | 受け付けられる |

## テストで再現した挙動

main の 4bd8de55e に、統合テスト `test_provider通知受付_再開後に同じ会話へtranscript_pathが付いてもsession_startとstopを受け付ける`（`server/tests/internal/`）を足して実行した。
テストは、通知の JSON の解釈、通知を受け付ける処理、SQLite の event store への Session の保存、再開の手順を、製品のコードのままつなぐ。
応答終了の通知を実行木に記録する処理、provider の起動、Terminal は、テスト用の実装に置き換えている。
provider は Codex である。
テストから通知を受け付ける処理を呼ぶために、`server/src/integration_test_support.rs` の `providers` に、`ProviderPayloadReceiver` の再公開を 1 行足している。
この 1 行とテストのほかに、main の 4bd8de55e からの変更は無い。

### 手順

1. Session を作り、会話 ID を持ち `transcript_path` を持たない開始の通知を送る。
2. プロセスの終了を記録し、Session を再開する。
3. 同じ会話 ID と `transcript_path` を持つ開始の通知を送る。
4. 同じ会話 ID と、手順 3 と同じ `transcript_path` を持つ応答終了の通知を送る。
5. 手順 3 と手順 4 の結果が、どちらも受け付けであることを確かめる。
6. 比較のために、手順 3 と手順 4 の通知から `transcript_path` を外して、同じコマンドでテストを実行する。実行の後で、テストを元に戻す。

実行したコマンドである。

```sh
mise exec -- cargo test -p releashd --test internal_integration transcript_pathが付いても
```

### 出力

手順 1 の通知は受け付けられ、手順 2 の再開は成功した。
テストは手順 5 で失敗した。

```text
assertion `left == right` failed
  left: (Err(InvalidInput), Ok(Rejected(SessionNotAssociated)))
 right: (Ok(Applied), Ok(Applied))
```

`left` が実際の結果、`right` が期待する結果である。
組の 1 つ目が手順 3 の結果、2 つ目が手順 4 の結果である。
手順 6 の出力である。
`transcript_path` を外すと、テストは通った。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1258 filtered out; finished in 0.04s
```

## 実行の記録から確かめた挙動

#2268 の「実際に起きた例」の Session について、サーバが記録した事実と、provider の会話の記録を読んだ。

### 手順

1. `~/Library/Application Support/releash/local-event-store.sqlite3` を読み取り専用で開く。
2. `node_events` から、`event_type` が `session_attached` の行を数える。そのうち `detail` が `providerSessionId` を持つ行を数える。さらにそのうち `transcriptRef` を持たない行を引く。
3. 手順 2 で引いた行のうち、2026-12-22 08:07 の行の Node の実行（`a7f48325-7704-40bf-b9ef-69db646e4ec7`、Node 名 `reviewer_architecture_codex`）について、すべての行を `seq` の順に引く。
4. 手順 3 の行の `providerSessionId` を名前に持つ会話の記録（`~/.codex/sessions/2026/12/22/` の `.jsonl`）から、応答の開始（`task_started`）と終了（`task_complete`）の行の時刻を読む。会話の記録の時刻は UTC なので、日本時間に直す。
5. `~/Library/Application Support/releash/logs/` のログから、2026-12-22 08:50 から 08:59 までの行を引く。

### 出力

手順 2 の出力である。
`session_attached` の行は 33,596 行あり、16,659 行が `providerSessionId` を持つ。
そのうち `transcriptRef` を持たない行は 3 行で、3 つの Session の行である。

| 時刻 | Node 名 |
| --- | --- |
| 2026-11-05 08:45:52 | `thread_verifier` |
| 2026-12-22 08:07:33 | `reviewer_architecture_codex` |
| 2026-12-22 17:02:42 | `stub_check_codex` |

手順 3 と手順 4 の出力を、時刻の順に並べる。

| 時刻 | 記録 | 内容 |
| --- | --- | --- |
| 08:07:33.702 | `session_attached` | `providerSessionId` を持ち、`transcriptRef` を持たない |
| 08:09:29.138 | `submit_received` | |
| 08:09:35.632 | 会話の記録の `task_complete` | 1 回目の応答の終了 |
| 08:27:12.676 から 08:27:40.568 | `resume_requested` と `process_exited` が 4 組 | `process_exited` の `exitCode` は 4 回とも 1 |
| 08:58:34.195 | `resume_requested` | |
| 08:58:48.534 | 会話の記録の `task_started` | 2 回目の応答の開始 |
| 08:58:53.723 | 会話の記録の `task_complete` | 2 回目の応答の終了 |
| 09:15:19.168 | `stop_received` | |
| 09:15:19.185 | `process_exited` | `exitCode` は 0 |

08:58:34 の再開から 09:15:19 までの間に、`session_attached` と `stop_received` の行は無い。
2 回目の応答は、1 回目の応答と同じ会話の記録のファイルに入っている。

手順 5 では、該当する時刻の行は 1 行も無かった。
確認の時点で、ログのファイルには、その時刻の行が残っていない。

### 読み取れること

- 再開した Session は、08:58:53 に応答を終えたが、応答終了の通知は記録されなかった。この結果は、コードから読み取った「パスなし」「パスあり」の組み合わせの結果と合う。
- 1 回目の応答が 08:09:35 に終わった後も、`stop_received` の行は無い。再開より前なので、この文書が扱う条件には当たらない。原因は確かめていない。

## 確かめていないこと

- 実例の 08:58:34 の再開で、provider が開始の通知と応答終了の通知を送ったかと、サーバがそれを拒否したか。ログが残っていない。
- 実例の 08:58:34 の再開で、開始の通知が会話ファイルのパスを持っていたか。
- 09:15:19 の `stop_received` が、手動で送った通知によるものか。#2268 は、パスを持たない開始の通知と応答終了の通知を手動で送ったと書いている。
- 実際の provider を、サーバを通して再開した場合の結果。#2268 も、この形では再現していないと書いている。
- 応答終了の通知が受け付けられた後の、実行木への記録と Node の完了。テストは、実行木に記録する処理を置き換えている。
- provider が Claude のときに、開始の通知が会話ファイルのパスを持たないことがあるか。

# Scope / Non-goals

## Scope

- 会話ファイルのパスを持たない開始の通知で紐付いた Session を再開したときの、再開後の開始の通知と応答終了の通知の受け付け。
- その Session の Node の完了。

## Non-goals

- 通知が Releash に届かなかった Session Node の完了と復旧。#1969 が扱う。

# Requirements

- R-001: 会話ファイルのパスを持たない開始の通知で紐付いた Session が再開され、紐付いた会話 ID と会話ファイルのパスを持つ開始の通知が Releash に届いたとき、Releash はその通知を受け付ける。
- R-002: Releash が R-001 の開始の通知を受け付けた後に、同じ会話 ID を持つ応答終了の通知が Releash に届いたとき、Releash はその通知を受け付ける。ここでの応答終了の通知は、会話ファイルのパスを持たないか、R-001 の開始の通知と同じパスを持つものである。
- R-003: Session が今回の呼び出しに提出済みで、Node が完了していないとき、Releash が R-002 の応答終了の通知を受け付けると、開発者が操作しなくても Node が完了し、実行木が先へ進む。この要求は、完了に承認を要求しない Node（`completion` に `require: approval` を書かない Node）に当てはまる。

# Assumptions

- 要求は provider を限定しない。#2268 の再現と実例は、provider が Codex の場合である。
- 開始の通知が会話ファイルのパスを持つかどうかは、provider が決める。Releash は、どちらの通知も届くものとして扱う。

# Invariants

- 完了に承認を要求する Node（`completion` に `require: approval` を書いた Node）は、提出と応答終了の通知が揃うと承認待ちになり、開発者が承認すると完了する（`docs/specs/issues-1732/behavior.md` の B-002）。この挙動は変えない。

# Risks

なし
