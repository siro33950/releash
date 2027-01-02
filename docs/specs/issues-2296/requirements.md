# Context

- 入力文書は [#2296「builtin の read-only の Session が、提出コマンドを実行できずに完了しない」](https://github.com/siro33950/releash/issues/2296) である。この開発の `goal` は空だったので、ブランチ名 `feat/issues/2296` から入力文書を決めた。
- #2296 は commit `baddc5dba` のコードで書かれている。この文書は main `ace291e71`（v0.5.25）のコードを今の挙動とする。
- この文書の「builtin の定義」は、`workflows/*.yml` の 5 本（`development`、`simple`、`bugfix`、`review`、`review-fix`）と、同じ定義を生成する `workflows/lua/*.lua` を指す。
- この文書の「提出コマンド」は、Session が完了時に実行する `releash workflow output submit` を指す。Session は、提出コマンドが成功した後に完了する。
- `permission` の 4 値の意味と、provider の起動オプションへの対応は、`docs/glossary/WORKFLOW.md:336-345` が定めている。`read-only` の Claude の Session は `--permission-mode plan` で起動し、自動では完了しないと書いてある。
- [#1661](https://github.com/siro33950/releash/issues/1661) の spec は、Claude の `read-only` が自動では完了しないことを受け入れ、builtin の Session を全て `auto` にすると決めている（`docs/specs/issues-1661/requirements.md:142-143`）。
- builtin の定義に `read-only` を入れたのは、[#2187](https://github.com/siro33950/releash/pull/2187) と [#2266](https://github.com/siro33950/releash/pull/2266) である。#2266 の本文は、`review` を「読み取り専用で承認は挟まない」と説明している。

# Outcome

対象者は、builtin の `development`、`review`、`review-fix` を実行する利用者である。

今は、この 3 本に `permission: read-only` の Claude の Session が 14 個ある。
Releash はこの Session を plan mode で起動し、提出コマンドを許可する設定を渡さない。
Claude Code が提出コマンドを承認の確認に回すか拒否する条件では、利用者が Session ごとに提出を承認するか、Terminal から手で進めるまで、workflow がその Session で止まる。

変更後は、builtin の定義の Session が全て `permission: auto` になる。
`read-only` だった 14 個の Session は、builtin の他の 11 個の Session と同じ起動オプションで動き、利用者が提出を承認しなくても完了する。

# Current Behavior

main `ace291e71` で確かめた。

## builtin の定義

- builtin の定義の Session は 25 個で、全て `provider: claude` である。そのうち 14 個が `permission: read-only`、11 個が `permission: auto` である。`read-only` の Session は次のとおり。

  | 定義 | Session | 行 |
  | --- | --- | --- |
  | `workflows/development.yml` | `analyze`、`investigate`、`design`、`plan`、`correctness`、`review-only` | 179、197、216、237、273、321 |
  | `workflows/review.yml` | `gather`、`merge`、`reviews-correctness`、`reviews-coverage`、`extended-correctness`、`extended-coverage`、`extended-security` | 48、85、95、105、115、125、135 |
  | `workflows/review-fix.yml` | `decide` | 82 |

- Lua の定義も同じ Session に `permission = 'read-only'` を書いている（`workflows/lua/development.lua:17,34,40,53,62,78`、`workflows/lua/review.lua:11,19,32`、`workflows/lua/review-fix.lua:11`）。
- main `ace291e71` のテスト `test_組み込み定義_レビュー専用のsessionを読み取り専用にする`（`server/tests/internal/adaptor_gateway_workflow_definition_repository.rs:216-257`）は、この 14 個を `ReadOnly`、残りを `Auto` と期待していた。
- このテストを、25 個の Session が全て `Auto` であると期待する `test_組み込み定義_すべてのsessionの権限がautoである` に書き換えて実行し、今の定義で落ちることを確かめた。

  ```text
  $ cargo nextest run --locked --test internal_integration -p releashd -E 'test(test_組み込み定義_すべてのsessionの権限がautoである)'
  FAIL [   0.026s] (1/1) releashd::internal_integration adaptor_gateway_workflow_definition_repository::test_組み込み定義_すべてのsessionの権限がautoである
  panicked at server/tests/internal/adaptor_gateway_workflow_definition_repository.rs:229:13:
  assertion `left == right` failed: .../workflows/development.yml:analyze
    left: Some(ReadOnly)
   right: Some(Auto)
  Summary [   0.028s] 1 test run: 0 passed, 1 failed, 1012 skipped
  ```

## `read-only` の Claude の Session の起動と提出

- Releash は、`read-only` の Claude の Session を `--permission-mode plan` で起動する（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:245-247`）。
- Releash が Claude に `--settings` で渡す設定は `statusLine` だけで、提出コマンドを許可する allow rule は無い（同 `:143-144`）。
- Releash が Claude に渡す hook は、`PreToolUse` と `PermissionRequest` を含む 8 種類である（同 `:284-297`）。サーバは、この 2 つを Session の活動の記録に使い、ツールの実行を許可する判定を返さない（`server/src/adaptor/gateway/provider_lifecycle/payload.rs:89-101`）。
- Session に渡す最初の指示は、完了の手順として提出コマンドの実行を求める（`server/src/domain/workflow/services/prompt_composition.rs:7-39`）。
- Claude Code の文書 [Permission modes](https://code.claude.com/docs/en/permission-modes) の「Analyze before you edit with plan mode」は、plan mode の shell コマンドの扱いを、起動の条件で次の 3 つに分けている。最初に当たる条件が適用される。
  1. bypass permissions が使える対話の Session では、確認も classifier の審査も無しに実行する。
  2. auto mode が使え、設定 `useAutoModeDuringPlan` が on（既定）なら、classifier が審査する。2027-02-16 以降は、承認の確認がこの審査に置き換わりうる。
  3. それ以外では、読み取りだけのコマンドの一覧に無いコマンドは、承認の確認になる。
- `docs/specs/issues-1661/requirements.md:87-100` は、Claude Code 2.1.240 を `--permission-mode plan --print` で実行し、提出コマンドが拒否されたことを記録している。`--print` は対話でない実行で、Releash が起動する対話の Session とは条件が違う。

## 確かめていないこと

- 手元の Claude Code 2.1.358 で builtin の workflow を実行して、`read-only` の Session が提出で止まることは確かめていない。上の文書のとおりなら、auto mode が使える環境では classifier が提出コマンドを審査するので、止まらない場合がある。
- provider CLI は、テストでモックに差し替える対象である（`docs/architecture/TEST.md` の「種類」）。Claude Code が提出で止まることを、リポジトリのテストで再現することはできない。

# Scope / Non-goals

## Scope

- builtin の定義（YAML と Lua）で、`permission` が `read-only` の 14 個の Session を `auto` にする。
- builtin の定義の Session の `permission` を期待するテストを、全て `auto` の期待にする。

## Non-goals

- `read-only` の意味、provider の起動オプションへの対応、`read-only` の Session が提出できるかどうかは変えない。
- `docs/glossary/WORKFLOW.md:345` と `docs/guide/workflow/yaml.md:205` の、Claude の `read-only` は自動では完了しないという記述は変えない。
- builtin のレビュー、調査、計画の Session に、ファイルの書き込みを許さないことは求めない。

# Requirements

- R-001: builtin の 5 本の定義にある Session は、YAML でも Lua でも、全て `permission` が `auto` である。

# Assumptions

- `permission: auto` の Claude の Session は、提出コマンドを利用者の承認なしに実行できる。`docs/specs/issues-1661/requirements.md:141` の R-007 が定めており、builtin の他の 11 個の Session が同じ前提で動いている。

# Invariants

なし

# Risks

なし
