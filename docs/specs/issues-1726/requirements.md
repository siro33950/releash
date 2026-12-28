# Context

- 入力文書は [#1726「Codex の Session の行が、自動審査中に黄色になり、エラーで止まっても青のまま戻らない」](https://github.com/siro33950/releash/issues/1726) である。[#1754](https://github.com/siro33950/releash/issues/1754) は #1726 に統合されている。
- [#2297](https://github.com/siro33950/releash/issues/2297) は、サブエージェントの動作中と、起動直後の色を扱う別の Issue である。
- この文書の「行」は、Node 面の Session の行を指す。行の色は、青（実行中）、黄（利用者の対応待ち）、緑（どちらでもない）の 3 つである。
- この文書の「活動」は、サーバが Session ごとに持つ、作業中、回答待ち、指示待ちの 3 つの値を指す（`docs/glossary/DOMAIN.md` の「AgentSession」）。
- 行の色は、Node が出す色、Session が出す色、子の行の色のうち、黄、青、緑の順で先に当たるものである。Session が出す色は、活動から決まる。この文書を書いた時点の決まりを、次の表に示す。Node が承認待ちの行、バックグラウンドの失敗がある行、プロセスが居ない Session の行は、活動によらず黄になることがある。この文書は、その決まりを変えない。

  | Session の行 | 作業中 | 回答待ち | 指示待ち |
  | --- | --- | --- | --- |
  | Node が完了しておらず、提出していない | 青 | 黄 | 黄 |
  | Node が完了しておらず、提出済みである | 青 | 黄 | 青 |
  | Node が完了している（単独の Session を含む） | 青 | 黄 | 緑 |

- この文書の「提出済み」は、Session が `releash workflow output submit` で Artifact を提出し、Stop がまだ届いていない状態を指す。提出済みの Node は、提出の後に Stop が届くと完了する。
- この文書の「Codex が知らせる状態」は、Codex が端末に出す OSC 7501（[Program Status Protocol](https://control-codes.page/proposals/osc-7501/)）の状態を指す。状態は `idle`、`working`、`blocked`、`done`、`error` の 5 つである。Codex は、状態を取り消す通知（`clear`）も出す。Codex の Session の端末に出た OSC 7501 の状態は、Codex が起こしたプログラムが出したものも含めて、Codex が知らせた状態として扱う。OSC 7501 は、端末が `id` ごとに 1 つの記録を持つと定めていて、送り手ごとに記録を分けることを定めていない。送り手の名前（`app`）は、送り手が自分で名乗る値である。
- Codex は、会話の状態と、起動時の確認画面ごとの状態を、別々に知らせる。この文書では、前者を「会話の状態」、後者を「確認画面の状態」と呼ぶ。
- Codex 0.180.0 が状態を知らせる条件を、ソースを読んで確かめた。実機では動かしていない。
  - 出力先が端末のときに、状態を知らせる（[`terminal_capabilities.rs#L590-L610`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/terminal_capabilities.rs#L590-L610)）。知らせるのは、状態が変わったときだけである（[`terminal_program_status.rs#L52-L72`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/terminal_program_status.rs#L52-L72)）。
  - 会話の状態は、次の順で決まる（[`status_surfaces.rs#L334-L348`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/status_surfaces.rs#L334-L348)）。承認、質問、認証の画面が利用者の操作を待っていれば `blocked`。応答の途中なら `working`。どちらでもなければ、直前の応答の終わり方で決まる。
  - 応答を正常に終えると `done`、エラーで終えると `error`、利用者が応答を中断すると `idle` になる（[`turn_runtime.rs#L213-L217`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/turn_runtime.rs#L213-L217)、[`turn_runtime.rs#L397-L402`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/turn_runtime.rs#L397-L402)、[`input_restore.rs#L496-L500`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/input_restore.rs#L496-L500)）。起動した直後も `idle` である。`done` と `error` は、利用者が次に操作すると `idle` に替わる（[`status_surfaces.rs#L350-L358`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/status_surfaces.rs#L350-L358)）。
  - 承認の要求が自動の審査に回っている間、承認の画面は出ないので、会話の状態は `working` のままである。
  - 起動時の確認画面（フォルダの信頼、hook の確認、更新の案内）が出ている間、その確認画面の状態として `blocked` を知らせ、画面が閉じると取り消す（[`terminal_program_status.rs#L101-L170`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/terminal_program_status.rs#L101-L170)）。
  - 利用者が応答を中断すると、`Stop` hook は発火せず、`Interrupt` hook が発火する（[`turn.rs#L1108-L1110`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/turn.rs#L1108-L1110)、[`protocol.rs#L1816-L1831`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/protocol/src/protocol.rs#L1816-L1831)）。
- hook の発火の順序と、エラーで応答を終えたときの hook は、#1726 の「確認した事実」にある。

# Outcome

対象者は、Releash で Codex の Session を動かす開発者である。

今は、Codex の Session の行の色が、Codex の実際の状態と食い違う場面がある。
承認の要求が自動の審査に回り、Codex が作業を続けていても、行は黄になる。
Codex がエラーで応答を終えても、利用者が応答を中断しても、行は青のまま残る。
提出済みの Session は、応答を終えて指示を待っていても、Stop が届くまで青のまま残る。
このため開発者は、行の色を見ても、自分の対応が要るかを判断できず、端末を開いて確かめている。

変更後は、Codex の Session の活動が、Codex が知らせる状態で決まる。
行が回答待ちの黄になるのは、Codex が利用者の操作を待っている間だけである。
Codex がエラーや中断で応答を終えると、行は指示待ちの色になる。
提出済みの Session も、指示待ちになると黄になる。
開発者は、Session のタブを開かなくても、行の色から、Codex が作業しているか、自分の操作を待っているかを判断できる。

# Current Behavior

2026-12-27 に、`3f682bd6c` のコードを読み、再現のテストを 2 本実行して確かめた。
アプリを起動して画面を見ることと、Codex を実機で動かすことはしていない。

## 承認の要求で黄になる

- サーバは、provider の `PermissionRequest` hook を受けると、活動を回答待ちにする。Claude と Codex を区別しない（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:78-89`、`95-97`）。
- 回答待ちの Session が出す色は黄である（`server/src/domain/workspace_tree/value_objects.rs:561-571`）。
- 活動は、次の活動の観測か Stop が届くまで変わらない（`server/src/domain/agent_session/activity.rs:64-74`）。利用者が承認した後も、tool の実行が終わって `PostToolUse` hook が届くまで、行は黄のまま残る。
- 再現のテストは `server/src/adaptor/gateway/provider_lifecycle/payload_test.rs:194` の `test_provider信号変換_codexの承認要求を回答待ちへ変換しない` である。Codex の `PermissionRequest` hook の入力を渡し、回答待ちの活動にならないことを確かめる。今のコードでは落ちる。

  ```text
  $ cargo nextest run --locked --lib --bins -p releashd -E 'test(test_provider信号変換_codexの承認要求を回答待ちへ変換しない)'
          FAIL [   0.014s] (1/1) releashd adaptor::gateway::provider_lifecycle::payload::payload_tests::test_provider信号変換_codexの承認要求を回答待ちへ変換しない
      panicked at server/src/adaptor/gateway/provider_lifecycle/payload_test.rs:212:5:
      Codex の PermissionRequest は、利用者の回答待ちを意味しない
       Summary [   0.019s] 1 test run: 0 passed, 1 failed, 2405 skipped
  ```

## エラーで応答を終えても青のまま残る

- 活動を指示待ちにするのは、Stop の受け付け（`server/src/domain/agent_session/activity.rs:68-71`）と、`StopFailure` hook の受け取り（`server/src/usecase/provider_lifecycle/ingress.rs:268-277`）である。
- サーバが `StopFailure` を読むのは Claude だけである（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:54-77`）。Codex に登録する hook は `SessionStart`、`Stop`、`UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PermissionRequest` である（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:151-185`）。
- サーバは、provider の端末の出力から、OSC 7 を読んで作業ディレクトリを取り出し（`server/src/adaptor/gateway/terminal_surface/runtime_gateway_impl.rs:577`、`server/src/infrastructure/terminal/shell_observation.rs:46-94`）、OSC 777 の `cmd_done` を取り除く（`server/src/adaptor/gateway/terminal_surface/runtime_gateway_impl.rs:107-116`、`578`、`server/src/infrastructure/terminal/shell_integration.rs:48-49`、`73-94`）。OSC 7501 を読む処理は無い。`server/src`、`clients/cli/src`、`proto` を `7501` で検索して、該当が無いことを確かめた。
- 再現のテストは `server/tests/workflow_control_plane_acceptance_test.rs:1366` の `test_issue_1726_codexがエラーで応答を終えると提出前のnodeがattentionになる` である。Codex の Session を作業中にし、provider の代わりの実行ファイルに、Codex 0.180.0 がエラーで応答を終えたときと同じ `ESC ] 7501 ; state=error:app=codex ESC \` を端末へ出させる。その後、行が黄（`Attention`）になるのを待つ。今のコードでは、出力が端末に届いた後も行は青（`Active`）のままで、10 秒の期限で落ちる。

  ```text
  $ cargo nextest run --locked --test workflow_control_plane_acceptance_test -p releashd -E 'test(test_issue_1726_codexがエラーで応答を終えると提出前のnodeがattentionになる)'
          FAIL [  10.757s] (1/1) releashd::workflow_control_plane_acceptance_test test_issue_1726_codexがエラーで応答を終えると提出前のnodeがattentionになる
      panicked at server/src/test_support/mod.rs:248:25:
      waiting for node status Attention after Codex reported an error turn, last state: Some(Some(Active))
       Summary [  10.758s] 1 test run: 0 passed, 1 failed, 23 skipped
  ```

## 応答を中断しても青のまま残る

- サーバは Codex に `Interrupt` hook を登録していない（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:151-185`）。Codex は、中断では `Stop` hook を発火しない（Context）。
- このため、コードを読んだ範囲では、利用者が Codex の応答を中断した後、活動を指示待ちにする通知はサーバに届かない。テストと実機では確かめていない。

## 提出済みの Session が指示待ちでも青になる

- Session をいま使っている行で Node が出す色は、活動が指示待ちでも、提出済みなら青である。黄になるのは、提出も Stop も届いていないときと、Stop だけが届いたときである（`server/src/domain/workspace_tree/value_objects.rs:513-528`）。
- 提出済みの Node は、提出の後に Stop が届くと完了する（`server/src/domain/workflow/value_objects/node_execution.rs:23-27`）。エラーで応答を終えたときは Stop が届かないので、Node は完了しない。
- Claude の `StopFailure` も、活動を指示待ちにするだけで、Stop には数えない（`server/src/usecase/provider_lifecycle/ingress.rs:268-277`）。提出済みの Claude の Session が `StopFailure` で応答を終えたときも、コードを読んだ範囲では、行は青のまま残る。テストでは確かめていない。

# Scope / Non-goals

## Scope

- Codex の Session の活動の決まり方と、そこから決まる行の色。
- 提出済みで、活動が指示待ちの Session の行の色。provider を問わない。

## Non-goals

- 0.164.0 より前の Codex の Session の行の色。この文書は定めない。

# Requirements

- R-001: Codex が、会話の状態か確認画面の状態として `blocked` を知らせてから、その状態を別の状態に替えるか取り消すまで、その Session の活動は回答待ちであり、行は黄である。承認、質問、認証のどの待ちでも同じである。この間に、利用者の入力、tool の実行の前後、承認の要求を知らせる Codex の hook の通知が届いても、活動は回答待ちのままである。Stop が届いたときは、R-009 に従う。
- R-002: Codex が `blocked` の状態を替えるか取り消して、`blocked` の状態が 1 つも無くなると、活動は、Codex が最後に知らせた会話の状態から R-003 と R-005 のとおりに決まる。利用者が承認の画面に答えて、Codex が会話の状態として `working` を知らせ、`blocked` の状態がほかに残っていなければ、行は、tool の実行が終わるのを待たずに、作業中の色になる。`blocked` の状態がほかに残っている間は、R-001 のとおり、行は黄のままである。`blocked` の状態が 1 つも無くなった時点で、Codex が会話の状態を知らせていないか、取り消しているときは、活動は指示待ちになる。
- R-003: Codex が会話の状態として `working` を知らせると、R-001 の間を除き、活動は作業中になる。
- R-004: Codex の承認の要求の通知（`PermissionRequest` hook）は、活動を回答待ちにしない。承認の要求が自動の審査に回り、Codex が `blocked` を知らせない間、行は作業中の色のままである。
- R-005: Codex が会話の状態として `done`、`error`、`idle` のどれかを知らせるか、会話の状態を取り消すと、R-001 の間を除き、活動は指示待ちになる。Codex がエラーで応答を終えたときと、利用者が応答を中断したときが、これに当たる。活動は、Codex が次に `working` か `blocked` を知らせるまで、指示待ちのままである。この間に Codex の hook の通知が届いても、活動は変わらない。Codex が状態を知らせた直後にプロセスが終わっても、知らせた状態で活動が決まる。
- R-006: R-001 から R-005 の活動と行の色の変化は、Swift.app がサーバにつないでいるかにも、その Session のタブを開いているかにもよらない。Swift.app がつないでいない間に Codex が知らせた状態は、つないだ後の行の色に出ている。Session のタブを開いている Swift.app の処理が滞ると、サーバは、今までどおり、その Session の端末の出力を読むのを待つ。待っている間に Codex が知らせた状態は、サーバが読み取りを再開した後で、行の色に出る。
- R-007: 提出済みの Session の活動が指示待ちのとき、行は黄である。provider を問わない。Node は、今までどおり、Stop が届くまで完了しない。
- R-008: Claude の Session の活動の決まり方は変わらない。Claude が利用者に許可を求めると、今までどおり、活動は回答待ちになり、行は黄になる。
- R-009: Codex の Session に Stop が届くと、今までどおり、活動は指示待ちになる。Codex が `working` か `blocked` を知らせている間に届いても同じである。その後で Codex が状態を知らせると、活動は R-001 から R-005 のとおりに決まる。Stop と状態の前後は、サーバが受け取った順で決める。Codex が Stop より前に出した状態でも、サーバが Stop の後で読んだものは、Stop の後で知らせた状態として扱う。

# Assumptions

- Session で動く Codex は、0.164.0 以降である。

# Invariants

なし

# Risks

- Codex 0.180.0 が、Releash の Terminal の下で、Context に書いた条件のとおりに状態を知らせるかを、実機で確かめていない。確かめたのは Codex のソースである。知らせない場面があると、その場面で R-001 から R-005 を満たせない。
