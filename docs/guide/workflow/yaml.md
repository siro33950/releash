# YAML リファレンス

この文書は、workflow を YAML で書く方法を説明します。各要素の意味は [Workflow の概念](./concepts.md)、置き場所・名前の規則・Diagnostic のコードは [共通リファレンス](./common.md) を参照してください。

例はすべて、`releash workflow diagnostics --dir` で Diagnostic が 0 件になる定義から抜き出しています。

## 最小の定義

`request` を Session で要約し、その Artifact を Command で出力する定義です。

例: `summarize-request.yml`

```yaml
description: request を要約し、要約文を出力する
schemas:
  summary:
    type: object
    properties:
      text:
        type: string
    required:
      - text
nodes:
  main:
    sequence:
      children:
        - summarize:
            inputs:
              task: request
            next: print_summary
        - print_summary:
            inputs:
              result: summarize
            next: exit
  summarize:
    session:
      provider: claude
      prompts:
        user:
          - facets/instructions/summarize.md
    input:
      - task
    artifact: summary
  print_summary:
    command:
      run: 'printf "%s\n" "$TEXT"'
      env:
        TEXT: result.text
    input:
      - result: summary
```

この定義は、利用者の層の `facets/instructions/summarize.md` を参照します。

```markdown
# request を要約する

input の `task` の依頼を3行以内で要約する。
```

## トップレベル

```yaml
description: 計画を立て、手順の数を数える
schemas:
  step-text: string
```

| field | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `description` | string | 必須 | 一覧に表示する説明 |
| `schemas` | map | 任意 | Contract 名 → Contract。[schemas](#schemas) を参照 |
| `nodes` | map | 必須 | Node 名 → Node。`main` が必要 |

- workflow の名前は、拡張子を除いたファイル名です。定義の中には書きません。
- 上の表にない field を書くと `WFS002` になります。`name` と `builtin` も同じです。

## nodes

`nodes` は、Node 名をキーにした map です。実行は `nodes.main` から始まります。

```yaml
nodes:
  main:
    sequence:
      children:
        - make_plan:
            inputs:
              task: request
            next: count_steps
        - count_steps:
            inputs:
              plan: make_plan
            next: exit
```

各 Node は、種類を決める field（`session` / `command` / `sequence` / `fanout`）をちょうど一つ持ち、同じ階層に次の共通 field を書けます。

| field | 型 | 書ける Node | 説明 |
| --- | --- | --- | --- |
| `input` | list | すべて | 受け取るパラメータ。[input](#input) を参照 |
| `artifact` | string | Session / Command | Artifact の Contract 名 |

- 種類を決める field が無い、または2つ以上あると `WFS004` になります。
- Node の直下に、種類を決める field と上の表の field のほかを書くと `WFS002` になります。`inputs` / `next` / `loop_guard` / `each` / `approval` / `isolated` は Sequence / Fanout の children のエントリに書きます。
- Sequence / Fanout に `artifact` を書くと `WFS002` です。

## session

Sequence の `children` で Session を呼ぶエントリに、会話を引き継ぐ範囲を `lifetime` で指定します。

- `transient`（省略時）は、呼び出すたびに新しい会話を始めます。
- `scoped` は、親の Sequence の同じ実行の中で会話を続けます。Sequence を実行し直すと、新しい会話を始めます。
- `singleton` は、同じ実行木の中で、親の Sequence を実行し直しても会話を続けます。

ほかの値を指定すると `WFS004` になります。
Fanout の `each` を指定した子から届く場合や、同じ Fanout の複数の子から届く場合に `singleton` を指定すると、`WFR001` になります。

会話を引き継ぐときも、Session は今回の呼び出しの作業場所で動きます。
子の要素に `isolated: true` を書くと新しい専用 worktree を作り、それ以外は今回の親の worktree を使います。

次の例では、計画担当、実装担当、レビュー担当の順に進み、レビューから計画に戻ります。Sequence の辺で戻っても、各担当は自分の前回の会話を引き継ぎます。例を使うには、利用者の層の `facets/instructions/` に、各担当の指示を `plan.md`、`implement.md`、`review.md` として用意してください。

```yaml
description: 計画、実装、レビューを繰り返す
nodes:
  main:
    sequence:
      children:
        - plan:
            lifetime: scoped
            next: implement
        - implement:
            lifetime: scoped
            next: review
        - review:
            lifetime: scoped
            loop_guard:
              max_iterations: 3
              on_exhausted: done
            next: plan
        - done:
            next: exit
  plan:
    session:
      provider: claude
      prompts:
        user:
          - facets/instructions/plan.md
  implement:
    session:
      provider: claude
      prompts:
        user:
          - facets/instructions/implement.md
  review:
    session:
      provider: claude
      prompts:
        user:
          - facets/instructions/review.md
  done:
    command:
      run: "true"
```

```yaml
make_plan:
  session:
    provider: claude
    model: sonnet
    permission: auto
    prompts:
      system:
        - facets/policies/planner.md
      user:
        - facets/knowledge/project-rules.md
        - facets/instructions/make-plan.md
  input:
    - task
  artifact: plan
```

| field | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `provider` | string | 必須 | `claude` / `codex` |
| `model` | string | 任意 | provider CLI にそのまま渡すモデル名 |
| `permission` | string | 任意 | `manual` / `auto` / `bypass` / `read-only` |
| `prompts.system` | list | 任意 | 本文を、最初の指示とは別に provider へ渡すファイルのパス（複数可、この順で連結）。Claude では system prompt の末尾に足し、Codex では developer の役割のメッセージにする |
| `prompts.user` | list | 任意 | 本文を最初の指示の本文にするファイルのパス（複数可、この順で連結） |

- `prompts` のパスは、層の直下から見た相対パスです。同じパスのファイルは、[層の並び](./common.md#層の並び) の順に探されます。書き方と探し方は [共通リファレンスの Session に渡すファイル](./common.md#session-に渡すファイル) を参照してください。
- `prompts` は省略できます。`system` も `user` も無い Session には、input の値と提出コマンドの使い方だけが最初の指示として渡ります。
- `permission` は、provider CLI の起動オプションに次のように対応します。

| `permission` | 意味 | claude | codex |
| --- | --- | --- | --- |
| `manual` | ツールを使うたびに確認を求める | `--permission-mode default` | `--sandbox workspace-write --ask-for-approval on-request` |
| `auto` | 自動レビューを挟んで自動承認する | `--permission-mode auto` | `--approve-for-me` |
| `bypass` | 確認しない | `--permission-mode bypassPermissions` | `--dangerously-bypass-approvals-and-sandbox` |
| `read-only` | 書き込みを許さない | `--permission-mode plan` | `--sandbox read-only --ask-for-approval never` |

注: claude の `read-only` は完了時の提出コマンドを拒否するため、Session が自動では完了しません。

## command

```yaml
count_steps:
  command:
    run: 'printf "%s" "$STEPS" | jq "{count: length}"'
    env:
      STEPS: plan.steps
  input:
    - plan: plan
  artifact: step-count
```

`run` と `env` は、`command:` の中に書きます。

| field | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `run` | string | 必須 | worktree を作業ディレクトリにして shell で実行する文字列。空にできない |
| `env` | map | 任意 | `<環境変数名>: <パラメータ>` または `<環境変数名>: <パラメータ>.<field>...` |

- `env` の値には、同じ Node の `input` で宣言したパラメータだけを使えます。値が string ならそのまま、それ以外は JSON 文字列として渡ります。
- 環境変数名は `[A-Za-z_][A-Za-z0-9_]*` です。`RELEASH_` で始まる名前は使えません（`WFS004`）。
- `run` は、書いたとおりの文字列が shell に渡ります。input の値は `run` に埋め込まれません。`env` で渡して `"$STEPS"` のように引用付きで参照してください。

## sequence

```yaml
main:
  sequence:
    children:
      - run_tests:
          next:
            check: run_tests.passed
            pass: report
            fail: fix
      - fix:
          inputs:
            result: run_tests
          loop_guard:
            max_iterations: 3
            on_exhausted: report
          next: run_tests
      - report:
          next: exit
```

| field | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `children` | list | 必須 | 子のエントリ。空にできない。[children](#children) を参照 |

- Sequence は、`children` の先頭のエントリから始まります。
- Sequence の Artifact は `<Sequence>.<エントリ名>.<field>` で参照します。

## fanout

```yaml
review_files:
  fanout:
    children:
      - review_one:
          each: files
          inputs:
            path: item
  input:
    - files: file-list
review_one:
  session:
    provider: claude
    prompts:
      user:
        - facets/instructions/review-file.md
  input:
    - path: file-path
  artifact: review
```

```yaml
checks:
  fanout:
    children:
      - lint
      - test
lint:
  command:
    run: 'pnpm lint'
test:
  command:
    run: 'pnpm test'
```

| field | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `children` | list | 必須 | 並列に動かすエントリ。空にできない。最大 64 |

- 配列の要素ごとに子を動かすには、エントリに `each` を書きます。`each` には、Fanout 自身の input か、その field で、配列を指す参照を書きます。配列は、Fanout を子に持つ Sequence / Fanout が、Fanout の input に配線します。
- `each` を書いた子は要素の数だけ動き、その回の要素を供給元 `item` で受け取ります。`each` を書かない子は一度動きます。
- 型付きの input で要素を受ける場合、配列の要素の Contract と一致させます。一致しないと `WFR001` になります。
- Fanout のエントリに `next` と `loop_guard` は書けません（`WFS002`）。
- Artifact の参照は、`each` を書かない子なら `checks.lint.ok`、`each` を書いた子なら `review_files.review_one.0.approved` です。

## children

Sequence と Fanout の `children` のエントリには、2つの書き方があります。

```yaml
- classify:
    next:
      match: classify.verdict
      cases:
        SHIP: publish
        HOLD: rework
      default: rework
- publish:
    next: exit
- rework:
    next: exit
```

```yaml
- lint
- review_one:
    each: files
    inputs:
      path: item
```

| 書き方 | 例 | 意味 |
| --- | --- | --- |
| 名前 | `- lint` | `nodes` の Node を参照する |
| 名前とエントリの field | `- classify:` の下に `next` | `nodes` の Node を参照し、エントリの field を書く |

Node は `nodes` の直下に書きます。エントリには、次の field だけを書けます。ほかの field は `WFS002` になります。

| field | 型 | 書けるエントリ | 説明 |
| --- | --- | --- | --- |
| `inputs` | map | すべて | `<パラメータ名>: <供給元>`。[input](#input) を参照 |
| `lifetime` | string | Session を呼ぶ Sequence の子 | 会話を引き継ぐ範囲。[session](#session) を参照 |
| `next` | string / map | Sequence の子（必須） | 次に進む先。[next](#next) を参照 |
| `loop_guard` | map | Sequence の子 | このエントリを始められる回数の上限。[next](#next) を参照 |
| `each` | string | Fanout の子 | 要素ごとに子を動かす配列の参照。[fanout](#fanout) を参照 |
| `approval` | boolean | すべて | 承認。[approval](#approval) を参照 |
| `isolated` | boolean | すべて | 別の worktree で動かす指定。[isolated](#isolated) を参照 |

- Sequence の子に `next` が無いと `WFS003` になります。
- 同じ Node を複数の Sequence や Fanout の子にできます。同じ `children` に同じ名前を 2 回書くと `WFN003` になります。
- `children` を辿って自分に戻る Node があると `WFR001` になります。`main` から届く Node の子に `main` を書くと循環します。`main` から届かない Node の子に `main` を書いても、循環しなければ誤りになりません。

## input

Node の `input` で受け取るパラメータを宣言し、エントリの `inputs` で値を渡します。

```yaml
input:
  - task
  - result: summary
```

| 要素 | 意味 |
| --- | --- |
| `- <名前>` | 型なしのパラメータ |
| `- <名前>: <Contract 名>` | 型付きのパラメータ |

`inputs` の供給元には次を書けます。

| 供給元 | 書ける場所 | 値 |
| --- | --- | --- |
| `request` | すべて | 起動時の依頼文 |
| `<Node>` | Sequence の子 | 兄弟の Node の Artifact |
| `<Node>.<field>...` | Sequence の子 | その field |
| `<パラメータ>` / `<パラメータ>.<field>...` | すべて | 親の Sequence / Fanout 自身の input |
| `item` / `item.<field>...` | `each` を書いた Fanout の子 | その回の要素 |

- field は `.` で区切ります。各段は ASCII 英数字で始まり、ASCII 英数字・`-`・`_` だけを使います（`WFN001`）。
- 子が `input` で宣言したパラメータは、すべて `inputs` で配線します。配線の無いパラメータがあると `WFR002` になります。
- 配線先は、子が `input` で宣言したパラメータでなければなりません（`WFR001`）。
- 兄弟の Node と親のパラメータの両方に同じ名前があると、曖昧なので `WFR001` になります。
- `request` と `item` はパラメータ名に使えません（`WFN002`）。

## next

`next` は、Sequence のエントリが次にどこへ進むかを指定します。Sequence のエントリには必ず書きます。条件は、そのエントリの Node の Artifact を `<Node>.<field>...` で参照します。

| 要素 | 形 | 振る舞い |
| --- | --- | --- |
| 無条件 | `next: <Node>` | 常にその Node へ進む |
| 終了 | `next: exit` | Sequence を終える |
| 真偽 | `next` の `check`、`pass`、`fail` | `check` が true なら `pass` へ進む。false か、値が無ければ `fail` へ進む |
| 列挙 | `next` の `match`、`cases`、`default` | `match` の値に対応する `cases` の行き先へ進む。どの値にも当たらないか、値が無ければ `default` へ進む |
| 回数制限 | エントリの `loop_guard` の `max_iterations` と `on_exhausted` | このエントリを上限回数だけ始めていたら、代わりに `on_exhausted` へ進む |

例: 真偽で分岐する（[sequence](#sequence) の `run_tests`）。

例: 列挙で分岐する（[children](#children) の `classify`）。

- `check` の field は boolean でなければなりません（`WFR001`）。Command の `ok` は宣言なしで使えます。
- `match` の field は string の `enum` でなければならず、`cases` のキーには `enum` の値を書きます（`WFR001`）。`default` は、すべての値を `cases` に書いた場合も必要です（`WFS003`）。
- `check` と `match` の field は、Contract の `required` に無くてもかまいません。
- `check` と `match` は、そのエントリの Node の Artifact だけを参照できます（`WFR001`）。
- 前のエントリへ戻るループを回数で止めるには、ループの中のエントリに `loop_guard` を書きます。`loop_guard` は任意です。`max_iterations` は1以上です（`WFS004`）。
- 行き先（`next` / `pass` / `fail` / `cases` の値 / `default` / `on_exhausted`）には、同じ `children` にある Node の名前か `exit` を書きます。その Sequence 自身やそれを含む Sequence など、同じ `children` に無い名前は `WFR001` になります。
- `each` を書いた子しか無く、どの配列も空の Fanout は、Session も Command も動かさずに完了します。Session も Command も始まらないまま、この完了が 1,000 回続くと、次の 1 回で実行は失敗します。Session か Command が 1 つ始まると、回数は 0 に戻ります。子の要素に `approval: true` を書いた Fanout の呼び出しは、承認を待って完了するので、この回数に数えません。
- `main` から届かない Node は実行されません。届かないこと自体は誤りになりませんが、宣言は届く Node と同じ検査を受けます。

## approval

Sequence や Fanout の子のエントリに `approval` を書きます。この例では、`report` の呼び出しが承認を待ちます。`prompts` には[共通リファレンス](./common.md)の例のファイルを使います。

```yaml
description: 報告を承認する
nodes:
  main:
    sequence:
      children:
        - report:
            approval: true
            next: exit
  report:
    session:
      provider: claude
      prompts:
        user:
          - facets/instructions/write-report.md
```

| エントリの値 | 呼び出しの振る舞い |
| --- | --- |
| 省略 / `false` | 完了条件を満たした時点で完了する |
| `true` | 完了条件を満たした後に承認待ちにする |

- boolean 以外の値は `WFS004` です。

## isolated

Sequence や Fanout の子のエントリに `isolated` を書きます。親が隔離されていれば、その親の専用 worktree が分岐元です。

| エントリの値 | 呼び出しの振る舞い |
| --- | --- |
| 省略 / `false` | 親の worktree で動く |
| `true` | 親の worktree の HEAD から新しい branch と worktree を作って動く |

- boolean 以外の値は `WFS004` です。

`seq` の子 `implement` のエントリに `isolated: true` を書いた場合だけ、`seq.implement.worktree.branch` と `seq.implement.worktree.path` を参照できます。隔離しない呼び出しの `worktree` を参照すると `WFR001` になります。

## schemas

```yaml
schemas:
  step-text: string
  plan:
    type: object
    properties:
      title: string
      steps:
        type: array
        items: step-text
      risk:
        type: string
        enum:
          - low
          - high
    required:
      - title
      - steps
      - risk
  step-count:
    type: object
    properties:
      count:
        type: integer
    required:
      - count
```

| 型 | 書き方 |
| --- | --- |
| object | `type: object`、`properties`（field 名 → 型）、`required`（field 名のリスト） |
| array | `type: array`、`items`（同じ `schemas` の Contract 名） |
| string | `type: string`、`enum`（任意、空にできない）。`string` とだけ書いてもよい |
| boolean / integer / number | `type: boolean` / `type: integer` / `type: number` |

- `properties` の中の型は、同じ書き方で入れ子にできます。
- `required` の field は `properties` に無ければなりません。
- array の `items` と、Node の `artifact` / `input` が参照する Contract は、同じ `schemas` に無ければなりません（`WFR001`）。
