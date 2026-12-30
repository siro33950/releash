# Context

- 入力文書は [#2297「サブエージェントの動作中と、Session の起動直後に、行を黄色（介入待ち）にしない」](https://github.com/siro33950/releash/issues/2297) である。この Session の `goal` は空だったので、ブランチ名 `feat/issues/2297` から入力文書を決めた。[#2298](https://github.com/siro33950/releash/issues/2298) は #2297 に統合されている。
- #2297 は、main `7d256258f` のコードで書かれている。その後、[#1726](https://github.com/siro33950/releash/issues/1726) の修正が main に入った。この文書は、その修正を含む `cbf03e411` のコードを今の挙動とする。#2297 の本文と今の挙動の違いは、Current Behavior に書く。
- この文書の「行」は、Node 面の Session の行を指す。行の色は、青（実行中）、黄（利用者の対応待ち）、緑（どちらでもない）の 3 つである。
- この文書の「活動」は、サーバが Session ごとに持つ、作業中、回答待ち、指示待ちの 3 つの値を指す（`docs/glossary/DOMAIN.md` の「AgentSession」）。
- 行の色は、Node が出す色、Session が出す色、子の行の色のうち、黄、青、緑の順で先に当たるものである。Session が出す色は、活動から決まる。この文書を書いた時点の決まりを、次の表に示す。Node が承認待ちの行、バックグラウンドの失敗がある行、プロセスが居ない Session の行は、活動によらず黄になることがある。

  | Session の行 | 作業中 | 回答待ち | 指示待ち |
  | --- | --- | --- | --- |
  | Node が完了しておらず、提出していない | 青 | 黄 | 黄 |
  | Node が完了しておらず、提出済みである | 青 | 黄 | 黄 |
  | Node が完了している（単独の Session を含む） | 青 | 黄 | 緑 |

- この文書の「提出済み」は、Session が `releash workflow output submit` で Artifact を提出し、Stop がまだ届いていない状態を指す。提出済みの Node は、提出の後に Stop が届くと完了する。
- この文書の「単独の Session」は、利用者が workflow の外で開いた Session を指す。利用者は、指示を渡さずに開く。単独の Session の Node は、作られた時点で完了している。workflow の Session は、最初の指示を渡されて起動する。
- この文書の「親」は、Session の会話そのものを指す。「サブエージェント」は、provider が親から起こして、親とは別に動かすエージェントを指す。Codex が承認の自動審査に使う内部のエージェントは、サブエージェントに含めない。
- この文書の「Claude の workflow」は、Claude Code が背景で動かす、複数のエージェントの実行を指す（[Claude Code の workflow](https://code.claude.com/docs/en/workflows)）。Releash の workflow とは別のものである。
- この文書の「Codex が知らせる状態」「会話の状態」「確認画面の状態」は、`docs/specs/issues-1726/requirements.md` の Context と同じ意味で使う。
- Claude Code について、公式文書で次を確かめた。実機では動かしていない。手元の Claude Code は 2.1.358 である。
  - Claude が親から起こすサブエージェントは、設定しなければ背景で動く。親は、サブエージェントが終わるのを待たずに応答を終えることがある（[Run subagents in foreground or background](https://code.claude.com/docs/en/sub-agents#run-subagents-in-foreground-or-background)）。
  - 背景のサブエージェントが終わると、Claude は、完了の通知で親の次の応答を始める（同じ節の「A background subagent's results reach Claude as a completion notification in a later turn」）。
  - 2.1.145 以降、`Stop` hook の入力は、動作中の背景の作業の一覧 `background_tasks` を持つ。作業の種類は、`shell`、`subagent`、`monitor`、`workflow`、`teammate`、`cloud session`、`MCP task` である（[Stop input](https://code.claude.com/docs/en/hooks#stop-input)）。公式文書は、この一覧の目的を、終わった Session と、背景の作業を待っている Session の区別としている。
  - `Stop` hook が発火するのは、応答を正常に終えたときである。API のエラーで終えたときは `StopFailure` hook が発火する。利用者が中断したときは、`Stop` は発火しない（同じ文書の `Stop` の節）。
  - Claude 自身は、背景のエージェントか Claude の workflow が残っている間を実行中とし、背景の shell だけが残っている間を実行中としない（[環境変数](https://code.claude.com/docs/en/env-vars) の `CLAUDE_CODE_BG_TASKS_REPORT_RUNNING` の説明）。
  - 2.1.186 以降、背景のサブエージェントが許可の要る tool 呼び出しに達すると、Claude は、親の画面に許可の確認を出す（[CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) の 2.1.186）。
  - 2.1.326 以降、Claude は、フォルダの信頼の確認画面で利用者を待っている間、OSC 7501 でそれを端末に知らせる（CHANGELOG の 2.1.326）。
  - Claude が OSC 7501 で状態を知らせるのは、2.1.295 以降で、端末が対応しているときだけである。Claude は、端末が対応しているかを自分で確かめる（[See session status in your terminal](https://code.claude.com/docs/en/terminal-config)）。今のサーバは、OSC 7501 の知らせを読むだけで、Claude の問い合わせに応答しない（`server/src/adaptor/gateway/terminal_surface/program_status.rs`）。
  - hook は、サブエージェントの中でも発火する。その入力は、サブエージェントを識別する `agent_id` を持つ（[Hooks](https://code.claude.com/docs/en/hooks) の「Hooks from settings files, managed policy settings, and plugins also run inside subagents」）。同じ文書は、サブエージェントの中で発火する hook の例に `PermissionRequest` を挙げている（共通の入力 `model` の説明）。
  - `PermissionRequest` hook が発火するのは、Claude が利用者に許可を求める直前である。利用者が許可の確認で拒否したときに発火する hook は無い（同じ文書の `PermissionRequest` と `PermissionDenied` の節）。
- Codex 0.180.0 について、ソースと公式文書で次を確かめた。実機では動かしていない。
  - 親は、サブエージェントが動いている間に応答を終えることがある。サブエージェントが終わっても、Codex は親の応答を始めない（[`agent/control.rs#L575-L581`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/control.rs#L575-L581)）。応答を始める機能は、設定しなければ無効である（[openai/codex#54961](https://github.com/openai/codex/pull/54961)）。
  - 会話の状態は、表示中の会話のものである。サブエージェントの動作を含まない（[`status_surfaces.rs#L332-L348`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/status_surfaces.rs#L332-L348)）。
  - `Stop` hook の入力は、動作中のサブエージェントの一覧を持たない（[`stop.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/hooks/src/events/stop.rs)）。
  - サブエージェントの開始と終了を伝える `SubagentStart` hook と `SubagentStop` hook がある。`SubagentStop` が発火するのは、サブエージェントが応答を正常に終えたときだけである（[`hook_runtime.rs#L438-L483`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/hook_runtime.rs#L438-L483)、[`turn.rs#L1223-L1245`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/turn.rs#L1223-L1245)）。エラーで終えたときと、中断されたときは発火しない（[`turn.rs#L1108-L1176`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/turn.rs#L1108-L1176)）。[openai/codex#38142](https://github.com/openai/codex/issues/38142) に、0.179.0 での再現の報告がある。
  - サブエージェントは、自分の会話の記録を持つ。記録には、応答の開始、正常な終わり、エラーでの終わり、中断が残る（[`rollout/src/policy.rs#L150-L156`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/rollout/src/policy.rs#L150-L156)、[`protocol.rs#L2529-L2532`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/protocol/src/protocol.rs#L2529-L2532)）。公式文書は、会話の記録の形式を、安定した interface ではないとしている（[Hooks](https://learn.chatgpt.com/docs/hooks)）。
  - 表示していない会話に、利用者の許可の要求があると、Codex は、表示中の画面に承認の画面を出す（[`thread_routing.rs#L1664-L1699`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/app/thread_routing.rs#L1664-L1699)）。承認の画面が出ている間、Codex は `blocked` を知らせる（[`approval_overlay.rs#L145-L155`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/bottom_pane/approval_overlay.rs#L145-L155)、[`bottom_pane/mod.rs#L2052-L2076`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/bottom_pane/mod.rs#L2052-L2076)）。自動の審査に回った要求では、承認の画面は出ない。
  - `SubagentStart` hook の入力は、サブエージェントの ID（`agent_id`）と、サブエージェントの会話の記録の場所（`transcript_path`）を持つ（[`hook_runtime.rs#L1161-L1168`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/hook_runtime.rs#L1161-L1168)、[`session/mod.rs#L6939-L6951`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/mod.rs#L6939-L6951)）。

# Outcome

対象者は、Releash で Claude と Codex の Session を動かす開発者である。

今は、開発者の対応が要らないのに、行が黄になる場面がある。
親が応答を終えると、サブエージェントが作業を続けていても、行は黄になる。
workflow が最初の指示を渡して起動した Session は、provider が応答を始めるまで、行が黄になる。
このため開発者は、行が黄になるたびに端末を開いて、対応が要るかを確かめている。

変更後は、サブエージェントが動作中の間と、最初の指示を渡して起動した直後は、行が青である。
親もサブエージェントも止まって次の指示を待っているときと、親かサブエージェントが利用者の操作を待っているときは、行が黄である。
プロセスが居なくなった Session の行の色は、今までの決まりのままである。
開発者は、行の色だけを見て、自分の対応が要るかを判断できる。

# Current Behavior

2026-12-29 に、`cbf03e411` のコードを読み、再現のテストを 2 本実行して確かめた。
アプリを起動して画面を見ることと、Claude と Codex を実機で動かすことはしていない。

## Claude の親が応答を終えると、サブエージェントが動作中でも黄になる

- サーバは、Claude の活動を hook の通知から決める（`server/src/domain/provider_lifecycle/value_objects/provider_kind.rs:31-36`）。
- サーバは、Stop を受け付けると、活動を指示待ちにする（`server/src/domain/agent_session/activity.rs:91-98`）。
- サーバが `Stop` hook の入力から読む項目に、`background_tasks` は無い（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:118-131`）。
- Node が完了しておらず、活動が指示待ちの Session の行は黄である（`server/src/domain/workspace_tree/value_objects.rs:517-530`）。
- 再現のテストは `server/tests/workflow_control_plane_acceptance_test.rs:1568` の `test_会話の活動_claudeの親が応答を終えてもサブエージェントが動作中なら提出前のnodeがactiveのままになる` である。Claude の Session を作業中にし、動作中のサブエージェントを 1 つ持つ `background_tasks` を入れた `Stop` hook の通知を送る。その後、行が青（`Active`）であることを確かめる。今のコードでは落ちる。

  ```text
  $ cargo nextest run --locked --test workflow_control_plane_acceptance_test -p releashd -E 'test(/claudeの親が応答を終えてもサブエージェントが動作中/) | test(/最初の指示を渡して起動した会話は最初の活動の前から/)'
          FAIL [   2.090s] (1/2) releashd::workflow_control_plane_acceptance_test test_会話の活動_claudeの親が応答を終えてもサブエージェントが動作中なら提出前のnodeがactiveのままになる
      panicked at server/tests/workflow_control_plane_acceptance_test.rs:1620:9:
      assertion `left == right` failed: サブエージェントが動作中の間、行は青のままである
        left: Some(Attention)
       right: Some(Active)
  ```

## Codex の親が応答を終えると、サブエージェントが動作中でも黄になる

コードを読んだ結果である。テストと実機では確かめていない。

- サーバは、Codex の活動を Codex が知らせる状態から決める（`server/src/domain/provider_lifecycle/value_objects/provider_kind.rs:31-36`）。会話の状態が `working` でなければ、活動は指示待ちである（`server/src/domain/agent_session/activity.rs:34-42`）。
- Codex は、親が応答を終えると、サブエージェントが動作中でも、会話の状態として `done` を知らせる（Context）。このため、活動は指示待ちになる。
- サーバが Codex に登録する hook は、`SessionStart` と `Stop` である（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:151-169`）。`SubagentStart` と `SubagentStop` は登録していない。

## Claude のサブエージェントが許可を待っていても、行の色は変わらない

コードを読んだ結果である。テストと実機では確かめていない。

- サーバは、Claude のサブエージェントが発火した hook の通知（`agent_id` を持つもの）を、すべて無視する（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:28-30`、`server/src/usecase/provider_lifecycle/ingress.rs:571-575`）。

## Codex のサブエージェントの許可に答えると、サブエージェントが動作中でも黄になる

コードを読んだ結果である。テストと実機では確かめていない。

- Codex は、サブエージェントが利用者の許可を待つ間、`blocked` を知らせる（Context）。サーバは、`blocked` の知らせがあると、活動を回答待ちにする（`server/src/domain/agent_session/activity.rs:34-42`）。この間、行は黄である。
- 利用者が答えると、Codex が知らせる会話の状態は、親が応答を終えた後の `done` か `idle` に戻る。サーバは、会話の状態が `working` でなければ、活動を指示待ちにする。サブエージェントが作業を続けていても、行は黄になる。

## 最初の指示を渡して起動した Session は、provider が応答を始めるまで黄になる

- 活動の既定値は、指示待ちである（`server/src/domain/agent_session/activity.rs:15-16`）。
- workflow の Session は、最初の指示を渡されて起動する（`server/src/usecase/agent_session/agent_session_launch.rs:582`）。接続してから provider の最初の通知が届くまで、活動は既定値のままである。
- 再現のテストは `server/tests/workflow_control_plane_acceptance_test.rs:1631` の `test_会話の活動_最初の指示を渡して起動した会話は最初の活動の前から提出前のnodeがactiveになる` である。workflow の Claude の Session を起動し、provider の通知を 1 件も送らずに、行が青（`Active`）であることを確かめる。今のコードでは落ちる。上と同じコマンドの出力を示す。

  ```text
          FAIL [   2.090s] (2/2) releashd::workflow_control_plane_acceptance_test test_会話の活動_最初の指示を渡して起動した会話は最初の活動の前から提出前のnodeがactiveになる
      panicked at server/tests/workflow_control_plane_acceptance_test.rs:1656:9:
      assertion `left == right` failed: 最初の指示を渡して起動した会話の行は、起動直後から青である
        left: Some(Attention)
       right: Some(Active)
       Summary [   2.091s] 2 tests run: 0 passed, 2 failed, 26 skipped
  ```

## 指示を渡さずに開いた単独の Session は、すでに緑である

- 単独の Session は、指示を渡されずに起動する（`server/src/usecase/agent_session/agent_session_launch.rs:531`）。
- 単独の Session の Node は、作られた時点で完了している（`server/src/domain/workflow/value_objects/node_fact.rs:493`）。完了した Node が出す色は緑で、指示待ちの Session が出す色も緑である（`server/src/domain/workspace_tree/value_objects.rs:509-510`、`574`）。
- 単独の Claude の Session を起動し、provider の通知を 1 件も送らずに、行が緑（`Idle`）であることを確かめるテストを書いて実行した。テストは通った。再現のテストに当たらないので、残していない。

## #2297 の本文との違い

#2297 の「現状」は `7d256258f` で書かれている。`cbf03e411` では、次の点が違う。

- #2297 は、指示を渡さずに開いた Session が最初の入力まで黄になるとしている。今のコードでは、上のとおり緑である。
- #2297 は、Codex の活動も `Stop` hook で決まるとしている。今のコードでは、Codex の活動は Codex が知らせる状態で決まる。
- 今のコードでは、提出済みで活動が指示待ちの Session の行は黄である（Context の表）。

# Scope / Non-goals

## Scope

- 起動した直後の Session の活動。
- 親が応答を終えた後の、サブエージェントが動作中の Session の活動。Claude と Codex の両方を扱う。
- サブエージェントが利用者の許可を待っている Session の活動。Claude と Codex の両方を扱う。
- Claude が起動時の確認画面で利用者の操作を待っている Session の活動。
- 新しい attempt に置き換えられた実行の行の色。
- `docs/glossary/DOMAIN.md` の、活動の記述と、置き換えられた実行の行の記述。

## Non-goals

- 行の色を増やすこと。色は今の 3 つのままである。
- Claude の背景の作業のうち、サブエージェントと Claude の workflow 以外（`shell`、`monitor`、`teammate`、`cloud session`、`MCP task`、予約した起動）を、動作中として扱うこと。
- 会話を再開した Session の、再開した直後の行の色。この文書は定めない。
- 親が応答を終えた後で、利用者が Claude のサブエージェントを止めた Session の活動。サーバが、止められたことを知る手段が無い（Risks）。この文書は定めない。その Session の活動は、R-007 のとおり、親が次の応答を終えるまで作業中のままである。
- 0.164.0 より前の Codex と、2.1.145 より前の Claude Code の Session の行の色。この文書は定めない。

# Requirements

- R-001: 指示を渡さずに開いた Session は、接続してから利用者が最初の入力を送るまで、活動は指示待ちである。単独の Session の行は、今までどおり緑である。
- R-002: 最初の指示を渡して起動した Session は、接続した時点から、活動は作業中であり、行は青である。provider の通知が 1 件も届いていなくても同じである。Claude と Codex のどちらでも同じである。Codex が、最初の応答を始める前に会話の状態として `idle` を知らせても、活動は作業中のままである。
- R-003: R-002 の Session の活動は、provider が応答を始めた後は、今までの決まりと R-005 から R-013 で決まる。provider が応答を始める前に、Stop が届くか、Codex が会話の状態として `done` か `error` を知らせると、活動は指示待ちになる。provider が応答を始める前にプロセスが居なくなると、今までどおり、行は黄になる。新しい attempt に置き換えられた実行の行は、R-014 に従う。
- R-004: Claude が、起動時の確認画面（フォルダの信頼の確認など）で利用者の操作を待っている間、活動は回答待ちであり、行は黄である。最初の指示を渡して起動した Session でも、指示を渡さずに開いた Session でも同じである。利用者が答えて確認画面が閉じると、活動は、R-001 か R-002 のとおりになる。Codex の確認画面は、今までどおり、`docs/specs/issues-1726/requirements.md` の R-001 と R-002 に従う。
- R-005: Claude の親が応答を正常に終えたとき、動作中のサブエージェントか Claude の workflow が 1 つでもあれば、活動は作業中のままであり、行は青である。Node が完了しているかにも、提出済みかにもよらない。
- R-006: Claude の親が応答を正常に終えたとき、動作中のサブエージェントも Claude の workflow も無ければ、今までどおり、活動は指示待ちになる。背景の shell だけが残っているときも、指示待ちになる。親が API のエラーで応答を終えたときは、サブエージェントが動作中でも、今までどおり、活動は指示待ちになる。
- R-007: R-005 の後で、最後のサブエージェントか Claude の workflow が自分で終わっても、活動は作業中のままである。Claude が完了の通知で始めた親の応答が終わると、活動は、その時点で R-005 か R-006 のとおりに決まる。
- R-009: Claude のサブエージェントが利用者の許可を待つと、活動は回答待ちになり、行は黄になる。親が応答の途中でも、応答を終えた後でも同じである。利用者が答えて、サブエージェントの作業が進むと、活動は作業中に戻る。
- R-010: Codex の親が応答を正常に終えたとき、動作中のサブエージェントが 1 つでもあれば、活動は作業中のままであり、行は青である。Codex が会話の状態として `done` を知らせても、その後で `idle` を知らせても、Stop が届いても同じである。Node が完了しているかにも、提出済みかにもよらない。親がエラーで応答を終えたときと、利用者が親の応答を中断したときは、サブエージェントが動作中でも、今までどおり、活動は指示待ちになる。
- R-011: R-010 の後で、親が次の応答を始めていない間に、最後のサブエージェントが終わると、活動は指示待ちになる。サブエージェントの終わり方が、正常、エラー、中断、親による終了のどれでも同じである。
- R-012: R-010 の後で、Codex の親が次の応答を始めると、今までどおり、活動は作業中になる。その応答の途中で最後のサブエージェントが終わっても、活動は作業中のままである。その応答が終わると、活動は、その時点で R-010 か今までの決まりのとおりに決まる。
- R-013: Codex のサブエージェントが利用者の許可を待つと、活動は回答待ちになり、行は黄になる。親が応答の途中でも、応答を終えた後でも同じである。利用者が答えて、サブエージェントの作業が進むと、活動は作業中に戻る。サブエージェントの承認の要求が自動の審査に回っている間は、活動を回答待ちにしない。サブエージェントが許可を待っている間に Stop が届いても、活動は回答待ちのままである。動作中のサブエージェントが無い Session に Stop が届いたときは、今までどおり、Codex が `blocked` を知らせている間でも、活動は指示待ちになる（`docs/specs/issues-1726/requirements.md` の R-009）。
- R-014: 新しい attempt に置き換えられた実行の行は、Session が出す色を持たない。その実行が接続した Session の活動が何であっても同じである。最初の指示を渡して起動した Session の実行が、provider が応答を始める前に新しい attempt に置き換えられても、置き換えられた実行の行は、今までどおり、黄にならない。

# Assumptions

- Session で動く Claude Code は、2.1.145 以降である。R-004 は、2.1.326 以降の Claude Code を前提とする。
- Session で動く Codex は、0.164.0 以降である。

# Invariants

- Node の完了条件は変わらない。提出済みの Node は、サブエージェントが動作中でも、提出の後に Stop が届くと完了する。
- 活動から行の色を決める決まり（Context の表）は変わらない。
- プロセスが居なくなった Session の行の色の決まりは変わらない。新しい attempt に置き換えられた実行の行だけは、R-014 に従う。

# Risks

- Claude の `background_tasks` に、動作中の作業が載らない場面の報告がある。完了の通知が待ち行列にある間は一覧が空になる（[anthropics/claude-code#102617](https://github.com/anthropics/claude-code/issues/102617)）。自分の shell を待つサブエージェントが一覧から消える（[anthropics/claude-code#102765](https://github.com/anthropics/claude-code/issues/102765)）。どちらも利用者の報告で、open である。その場面では、R-005 を満たせない。
- 利用者が Claude のサブエージェントを止めたことを、サーバが知る手段は見つかっていない。確かめたのは、公式文書、CHANGELOG、手元の Claude Code 2.1.358 の実行ファイルに含まれる文字列である。2.1.358 の実行ファイルは処理の中身を読めない形式で、止めたときに発火する hook があるかは確かめられなかった。止められたサブエージェントでは `SubagentStop` hook も次の `Stop` hook も発火しない、という利用者の報告がある（[anthropics/claude-code#92716](https://github.com/anthropics/claude-code/issues/92716)、[anthropics/claude-code#100201](https://github.com/anthropics/claude-code/issues/100201)。どちらも、対応されないまま閉じられている）。`SubagentStop` hook が発火するとしても、その入力から、自分で終わったサブエージェントと、止められたサブエージェントを見分けられない。このため、利用者がサブエージェントを止めた後の活動は定めない（Non-goals）。
- Claude のサブエージェントの許可の確認で `PermissionRequest` hook が `agent_id` 付きで発火することは、公式文書の記述から読み取った（Context）。実際の通知は見ていない。発火しないと、R-009 を満たせない。
- 利用者が Claude のサブエージェントの許可の確認に答えた後、サーバが作業の進みを知るのは、そのサブエージェントの次の hook の通知が届いたときである。許可した tool の実行が長いと、実行が終わるまで、活動は回答待ちのままである。親の許可の確認でも、今のコードは同じである。
- Claude が OSC 7501 で状態を知らせるのは、端末が Claude の問い合わせに応答したときだけである（Context）。R-004 は、サーバが問い合わせに応答することを前提とする。サーバが応答したときに Claude が状態を知らせることを、実機では確かめていない。画面を表示している client も問い合わせに応答するので、Claude は応答を 2 回受け取ることがある。そのときの Claude の動きも確かめていない。
- Codex のサブエージェントが動作中かは、サブエージェントの会話の記録から決める。`SubagentStop` hook は、エラーと中断で終わったサブエージェントでは発火しない。`SubagentStart` hook が発火するのは、サブエージェントが起こされて最初の応答を始めるときだけである。親が続きの入力を渡して始めた 2 回目以降の応答では発火しない（[`hook_runtime.rs#L139-L161`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/hook_runtime.rs#L139-L161)）。会話の記録の形式は、公式には安定していない。形式が変わると、R-010 と R-011 を満たせない。
- サーバは、Codex のサブエージェントの会話の記録を、繰り返し読む。サブエージェントが終わってから活動が指示待ちになるまでに、読む間隔だけの遅れがある。
- サーバは、プロセスが居なくなったことを記録した後、そのプロセスが知らせた状態を活動に反映しない。サブエージェントは、プロセスと一緒に居なくなる。居なくなった後で状態を反映すると、動作中だったサブエージェントを除いて活動が決まり、居なくなる前とは違う活動になる。このため、Codex が状態を知らせた直後にプロセスが居なくなり、サーバがその状態の保存に 2 回続けて失敗すると、最後に知らせた状態は活動に反映されない。そのときの行の色は、その前に記録した活動から決まる。
- 応答の途中の Codex のサブエージェントを親が閉じると、会話の記録に中断が残る。応答の途中でないサブエージェントを閉じても、何も残らない。そのサブエージェントは、すでに応答を終えたものとして扱っているので、R-011 に影響しない。Codex のプロセスが落ちると、何も残らない。そのときは、プロセスが居なくなった Session の決まりに従う。
- Codex が、表示していないサブエージェントの要求を、表示中の画面に出さない場面がある。利用者への質問（`request_user_input`）は出さない。利用者が別の会話を横に開いている間も出さない（[`thread_routing.rs#L1664-L1699`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/app/thread_routing.rs#L1664-L1699)）。その場面では、R-013 を満たせない。
- Claude と Codex のどちらも、サブエージェントを実機で動かして確かめていない。確かめたのは、公式文書、Codex のソース、手元の会話の記録である。手元の Codex の会話の記録に、利用者が起こしたサブエージェントの例は無い。
