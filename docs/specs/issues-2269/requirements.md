# Context

- 入力文書は [#2269「Codex の別の会話 ID が先に Session へ紐付き、本来の会話を再開も完了もできない」](https://github.com/siro33950/releash/issues/2269) である。
- [#2268](https://github.com/siro33950/releash/issues/2268) は、会話ファイルのパスなしで紐付いた Session を再開した後の拒否を扱う。[#1876](https://github.com/siro33950/releash/issues/1876) は、会話を切り替えた後の会話 ID の更新を扱う。どちらも #2269 が参照している。
- Session の会話とプロセスの規則は `docs/glossary/DOMAIN.md` の「Session の会話とプロセス」にある。
- この文書の「会話」は、provider CLI が持つ会話を指す。
- この文書の「会話 ID」は、provider が会話に付ける ID を指す。Releash は、Session に紐付いた会話 ID を使って、同じ会話でプロセスを起こす。
- この文書の「開始通知」は、provider が会話の始まりを Releash に知らせる通知を指す。Codex では、hook の `SessionStart` である。
- この文書の「会話ファイルのパス」は、開始通知が持つ、会話を保存したファイルのパスを指す。Codex の通知では `transcript_path` の値である。
- この文書の「パスなしの開始通知」は、会話ファイルのパスが null の開始通知を指す。
- この文書の「本来の会話」は、Releash が起動した Codex のプロセスで、Session の Terminal に表示される会話を指す。
- この文書の「記憶の整理」は、Codex が、本来の会話と同じプロセスの中で、利用者の操作なしに動かす内部のスレッドを指す。`~/.codex/memories/` のファイルを書き換える。
- 人は、Codex のパスなしの開始通知では Session に会話 ID を紐付けないと決めた（2026-12-22）。このとき人は、本来の会話の開始通知がパスなしで届く版の Codex では、その Session に会話 ID が紐付かず、Node が完了しないことを受け入れた。

# Outcome

対象者は、provider が Codex の Session を持つ workflow 定義を動かす利用者である。

#2269 は、次の症状を報告している。
Codex の Session に、本来の会話とは別の会話 ID が紐付くことがある。
Releash は先に届いた ID を採用し、後から届いた本来の会話の ID を拒否する。
その結果、agent が提出して応答を終えても Node は完了せず、後続の Node も始まらない。
利用者がその Session の Terminal を開いても、紐付いた ID の会話は保存されていないので、Codex は会話を開けない。

変更後は、パスなしの開始通知が届いても、その通知の会話 ID は Session に紐付かない。
Codex 0.179.0 のソースから読み取ったとおりに記憶の整理の開始通知がパスなしであれば、その通知が本来の会話の開始通知より先に届いた Session にも、本来の会話の ID が紐付く。
その Session の、承認を要求しない Node は、agent が提出して応答を終えると完了する。
その Session のプロセスが止まった後で、利用者が Terminal を開き、Releash が同じ会話でプロセスを起こすときは、本来の会話でプロセスが起きる。

# Current Behavior

2026-12-22 に、main の 4bd8de55e のコードと、Codex の `rust-v0.179.0` のソースを読んで確かめた。
2026-12-23 に、Releash が通知を受けた後の挙動を、テストを実行して確かめた。
Codex が実際に出す通知は、記録していない。
#2269 が報告する実例と再現の結果は、節を分けて書く。

## Releash のコードから読み取った挙動

- Releash は、Codex の hook を起動引数（`-c hooks.SessionStart=…` など 6 種）で渡す（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:152-186`）。
- Releash は、Codex の開始通知を、会話ファイルのパスが null でも受け入れる（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:31-43`）。テストがこの挙動を定めている（`server/src/adaptor/gateway/provider_lifecycle/mod_test.rs:230-251`）。
- Releash は、Claude の通知が `agent_id` を持つと、サブエージェントの通知として扱い、Session に反映しない。Codex の通知には、この判定が無い（`payload.rs:28-30`）。
- 会話 ID が紐付いていない Session は、最初に届いた開始通知の会話 ID を採用する（`server/src/domain/agent_session/aggregates/agent_session.rs:740-747`、`server/src/domain/provider_lifecycle/entities/provider_lifecycle_binding.rs:154-164`）。
- 会話 ID が紐付いた Session は、異なる会話 ID の開始通知を拒否する（`agent_session.rs:722-728`）。通知を受けた処理は `InvalidInput` を返す（`server/src/usecase/agent_session/usecase.rs:329-332`、`server/src/usecase/provider_lifecycle/ingress.rs:175-183`、`ingress.rs:481-485`）。
- 会話 ID が紐付いた Session は、異なる会話 ID の Stop を `ProviderSessionMismatch` で拒否する（`provider_lifecycle_binding.rs:174-181`、`provider_lifecycle_binding.rs:227-235`）。
- 承認を要求しない Node は、提出した応答が終わると完了する（`docs/glossary/DOMAIN.md:126`）。Releash は、provider の `Stop` の通知を応答の終わりとして受け取り、実行木に記録する（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:44-53`、`server/src/usecase/provider_lifecycle/ingress.rs:225-262`）。
- Releash は、Session のプロセスが居るかを確かめる。居なければ、Session がアーカイブされておらず、Session に会話 ID が紐付いていて、作業場所があるときに限り、会話を再開する起動でプロセスを起こす（`server/src/usecase/agent_session/agent_session_lifecycle.rs:284-298`、`302-318`、`server/src/domain/agent_session/aggregates/agent_session.rs:927-952`）。会話を再開する起動は、Session に紐付いた会話 ID を指定する（`server/src/domain/agent_session/aggregates/agent_session.rs:547-554`、`954-960`、`server/src/domain/agent_session/provider_launch.rs:80-92`）。条件を欠くときの結果は `docs/glossary/DOMAIN.md:134-140` にある。
- `server/src` に、Codex を `ephemeral` で起動する箇所は無い。`grep -rn "ephemeral" server/src` は 0 件だった。

## テストを実行して確かめた挙動

2026-12-23 に、main の 4bd8de55e の作業ツリーに、統合テスト `test_codex開始通知_会話ファイルのパスなしの通知が先に届いても本来の会話が紐付きstopを受け入れる` を足して実行した。
このテストは `server/tests/internal/` にあり、この文書を書いた時点でコミットしていない。

- テストは、Codex の通知の JSON を、Releash の通知の解釈、通知を受ける処理、SQLite への Session の保存につないで渡す。Codex は起動しない。通知の JSON は、Codex 0.179.0 のソースから読み取った項目で書いた。
- テストは、次の 3 通を順に渡す。1 通目は、会話 ID が `other-thread` の、パスなしの開始通知である。2 通目は、会話 ID が `conversation` の、会話ファイルのパスを持つ開始通知である。3 通目は、会話 ID が `conversation` の Stop である。
- テストは、次の 4 つの値を、テストに書いた値と比べる。1 通目の後で Session に紐付いている会話 ID、2 通目の結果、2 通目の後で Session に紐付いている会話 ID、3 通目の結果である。1 通目の結果は、比較が合わないときのメッセージに出す。
- テストに書いた値は、順に、会話 ID が紐付いていないこと、`Applied`、`conversation`、`Applied` である。通知の結果（`Applied` など）は、通知を受ける処理が返す値である。この文書の Requirements が定める結果ではない。
- テストは、Node が完了するかを確かめない。テストは、Stop を受けた後の処理を、通知を記録するだけの処理に差し替えている。
- 実行したコマンドは `cargo test -p releashd --test internal_integration codex開始通知` である。このテスト 1 本が走り、比較が合わずに失敗した。出力のうち、比較の結果は次の 3 行である。`left` が実行で得た値、`right` がテストに書いた値である。

```text
assertion `left == right` failed: 会話ファイルのパスなしの開始通知の結果: Ok((Applied, true))
  left: (Some("other-thread"), Err(InvalidInput), Some("other-thread"), Ok(Rejected(ProviderSessionMismatch)))
 right: (None, Ok(Applied), Some("conversation"), Ok(Applied))
```

- 1 通目の結果は `Applied` で、Session に `other-thread` が紐付いた。
- 2 通目の結果は `InvalidInput` で、Session に紐付いた会話 ID は `other-thread` のままだった。
- 3 通目の結果は `Rejected(ProviderSessionMismatch)` だった。
- 3 通の結果は、#2269 が報告する一時テストの結果と同じである。

## Codex 0.179.0 のソースから読み取った挙動

パスは Codex のリポジトリ（`https://github.com/openai/codex`、タグ `rust-v0.179.0`）のものである。

- 記憶の整理は、本来の会話と同じプロセスの中で、内部のスレッドとして始まる（`codex-rs/memories/write/src/runtime.rs:410-427`）。
- Codex は、サブエージェントのスレッドには `SessionStart` の hook を走らせない。記憶の整理のスレッドには、本来の会話と同じ `SessionStart` の hook を走らせる（`codex-rs/core/src/hook_runtime.rs:147-173`）。
- `SessionStart` の通知が持つ項目は、`session_id`、`transcript_path`、`cwd`、`hook_event_name`、`model`、`permission_mode`、`source` である。スレッドの種類を表す項目は無い（`codex-rs/hooks/src/schema.rs:532-543`）。
- 記憶の整理のスレッドは、会話を保存しない設定（`ephemeral = true`）で、`cwd` を記憶のディレクトリにして動く（`codex-rs/memories/write/src/phase2.rs:320-322`）。
- Codex は、会話を保存するスレッドでは、会話ファイルを作ってから、そのパスを通知に入れる。会話を保存しないスレッドでは、null を入れる（`codex-rs/core/src/session/mod.rs:6903-6915`）。
- Codex は、記憶の整理のスレッドの `Stop` の hook のうち、起動引数で渡した hook を走らせない（`codex-rs/hooks/src/events/stop.rs:67-75`、`codex-rs/hooks/src/engine/mod.rs:234-244`）。
- 通知の `session_id` は、スレッドの ID とは別に持つ ID である（`codex-rs/core/src/hook_runtime.rs:175`、`codex-rs/core/src/session/session.rs:738-741`）。
- 記憶の整理の開始通知がパスなしであることは、上の箇所から読み取った。実際の通知を記録して確かめてはいない。
- Codex が本来の会話のほかに動かすスレッドのうち、会話ファイルのパスを持つ開始通知を出すものがあるかは、確かめていない。

## #2269 が報告する挙動

この節の内容は、#2269 の本文にある。
この文書を書くときに、実例の記録の読み直しはしていない。
最後の項目と同じ順の通知は、「テストを実行して確かめた挙動」の節のテストで確かめた。

- 2026-12-22 に、v0.5.15 と v0.5.16、Codex 0.179.0 で、2 つの Session にこの症状が起きた。どちらも、パスなしの開始通知で、本来の会話とは別の会話 ID が紐付いた。
- 2 件目では、紐付けの 1 秒前に、同じ Codex のプロセスで別のスレッドが始まり、同じ時間に `~/.codex/memories/` のファイルが書き換わった。
- 1 件目の実例を調べた時点で、直近 2,490 件の紐付け（Claude を含む）のうち、会話ファイルのパスが null だったのは、1 件目の実例の 1 件である。2 件目の実例を含めた集計は、#2269 に無い。
- main の 4bd8de55e の一時テストで、パスなしの開始通知（別の ID）、パスありの開始通知（本来の ID）、Stop（本来の ID）の順に通知を渡すと、結果は順に `Applied`、`InvalidInput`、`Rejected(ProviderSessionMismatch)` になった。

# Scope / Non-goals

## Scope

- Codex の Session が、パスなしの開始通知を受けたときの、会話 ID の紐付け。

## Non-goals

人が今回の対象から外すと決めた事項は無い。

# Requirements

- R-001: Codex の Session にパスなしの開始通知が届いても、その通知の会話 ID は Session に紐付かない。
- R-002: Codex の Session に、パスなしの開始通知が届いた後で、会話ファイルのパスを持つ、本来の会話の開始通知が届くと、Session に本来の会話の会話 ID が紐付く。
- R-003: R-002 の Session で、agent が提出して本来の会話の応答を終えると、その Session の、承認を要求しない Node が完了する。
- R-004: R-002 の Session のプロセスが止まった後で、利用者がその Session の Terminal を開き、Releash が同じ会話でプロセスを起こすとき、起きるプロセスの会話は本来の会話である。
- R-005: 本来の会話の会話 ID が紐付いた Codex の Session に、別の会話 ID を持つパスなしの開始通知が届いても、Session に紐付いた会話 ID は変わらない。
- R-006: R-005 の Session で、agent が提出して本来の会話の応答を終えると、その Session の、承認を要求しない Node が完了する。

# Assumptions

- Releash が起動した Codex の本来の会話は、開始通知に会話ファイルのパスを持つ。確かめた版は Codex 0.179.0 だけで、確かめた箇所は Current Behavior に書いた。ほかの版では確かめていない。この仮定が外れる版の Codex では、本来の会話の会話 ID が Session に紐付かず、Node が完了しない。人は、パスなしの開始通知を紐付けないと決めたときに、この結果を受け入れた（2026-12-22）。

# Invariants

- Session の Node が完了する条件は変わらない。承認を要求する Session の Node は、agent の提出と応答の終了が揃うと、今と同じく承認待ちになる。

# Risks

- Codex が本来の会話のほかに動かすスレッドが、会話ファイルのパスを持つ開始通知を出すかは、確かめていない。出すなら、その通知が本来の会話の開始通知より先に届いた Session には、その通知の会話 ID が紐付く。Releash は、会話 ID が紐付いた Session に届いた、異なる会話 ID の開始通知を拒否するので、その Session では R-002 を満たせない。
