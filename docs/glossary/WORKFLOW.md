# Workflow 定義構文

この文書は Releash が受理する workflow 定義の正本である。YAML と Lua は load 後に同じ `WorkflowDefinition` になり、実行・事実ログ・read model・Session の再開 に定義形式の違いは残らない。語彙と実行モデルは [`DOMAIN.md`](./DOMAIN.md) を正とする。完成形の唯一の例は [`../../workflows/examples/full-cycle-development.yml`](../../workflows/examples/full-cycle-development.yml) である。

## 境界

| 境界 | 所有するもの |
| --- | --- |
| definition grammar | root、Contract、Node、children、辺の受理形 |
| load-time validation | Diagnostic。型、参照の解決、名前の規則の検査 |
| runtime | Node の実行、Artifact、辺の進行、実行木のアーカイブと復元、Session の再開、Command の Retry |
| execution trigger | UI / CLI / API からの WorkflowExecution 起動 |

定義は起動時刻、周期、外部イベント購読を持たない。未知 field、旧形式、互換 alias は受理せず、Error Diagnostic が一つでもある定義は実行できない。

保存済み実行の参照では、定義の解釈可否と記録の取得可否を分ける。現行の型に変換できないNode定義があっても、Nodeの識別・親子関係、Sessionの接続情報、Commandの保存済み出力を保持する。未使用・過去の定義が現在の処理に不要なら継続できる。必要な完了条件・遷移規則・入力・成果を確定できない処理だけを制限し、理由を示す。未対応定義を未起動や通常の失敗として扱わず、旧記法の実行規則や自動移行は追加しない。

合成Nodeの成果とSessionのWorkflow上の完了は定義と事実から再導出するため、定義を解釈できない実行の完了・成果を推定で補わない。Session自体の表示・接続・provider sessionの再開は、そのSessionの接続情報と個別の事実から行う。

## 定義ファイル

workflow 定義と、Session に渡すファイルは、次の 3 つの層にある。

| 層 | 場所 |
| --- | --- |
| リポジトリの層 | 対象の worktree の直下の `.releash/` |
| 利用者の層 | `~/.releash`。`RELEASH_WORKFLOWS_DIR` を指定してサーバを起動した場合は、指定したディレクトリ |
| builtin | Releash に同梱された定義と、Session に渡すファイル |

サーバは、定義、Lua の `require` が読む部品、Session に渡すファイルを、対象の worktree から決まる層の並びの順に探し、先に見つけた層のファイルを使う。並びで先にある層を近い層、後にある層を遠い層と呼ぶ。

- 利用者が信用したリポジトリの worktree を対象にする場合は、リポジトリの層、利用者の層、builtin の順に探す。
- それ以外の場合は、利用者の層、builtin の順に探す。worktree を対象にしない場合と、利用者が信用していないリポジトリの worktree を対象にする場合が当たる。
- 一覧、詳細、起動、診断、起動メニューは、同じ worktree を対象にすると、同じ並びを使う。
- `require` と `prompts` のパスは、それを書いた定義か部品がどの層にあっても、全部の層を同じ順で探す。リポジトリの層の定義は、利用者の層か builtin にだけある部品とファイルを使える。

### リポジトリの信用

リポジトリの層の定義は、コマンドを利用者の権限で実行しうる。そのため、サーバは、利用者が信用したリポジトリに限って、リポジトリの層を読む。

- 信用の単位は、登録したリポジトリである。利用者があるリポジトリを信用すると、サーバは、そのリポジトリのすべての worktree で、それぞれの `.releash/` を読む。
- サーバは、信用していないリポジトリの `.releash/` のファイルを、定義、部品、Session に渡すファイルのどれとしても読まない。利用者が信用するかをまだ決めていないリポジトリも、信用していないリポジトリとして扱う。
- Releash は、信用の記録をリポジトリの中に作らない。

### workflow の名前

- 層の直下にある `.yml` と `.lua` だけが workflow 定義である。サブディレクトリの `.yml` は定義として扱わない。サブディレクトリの `.lua` は、`require` が読む部品である。
- 名前が `.` で始まるフォルダの中のファイルは、定義としても部品としても扱わない。
- workflow の名前は、定義ファイルの拡張子を除いたファイル名である。先頭は ASCII 英数字、2文字目以降は ASCII 英数字・`-`・`_` だけを使う。規則に合わないファイル名の定義は `WFN001` になる。
- 複数の層に同じ名前の定義がある場合は、最も近い層の定義を使い、遠い層の定義は隠れる。近い層の定義に誤りがある場合も、遠い層の定義で代用しない。
- 同じ層の直下に同じ名前の `.yml` と `.lua` がある場合は、名前の重複として2つのファイルのそれぞれが `WFN003` になる。重複した定義は起動できない。

### Session に渡すファイルの参照

定義は、Session に渡すファイルを、Session の `prompts` にパスで書く。パスは、層の直下を起点とする相対パスである（例: `facets/policies/coding.md`）。YAML と Lua に同じパスを書くと、同じファイルを参照する。

- パスは、層の並びの順に探し、最も近い層のファイルの本文を使う。builtin の定義に書かれたパスも同じ順で探す。
- パスは書いたとおりに探す。フォルダの名前と拡張子は補わない。どの層にもファイルが無いパスは `WFR001` になる。
- 空の文字列、`./` か `../` で始まる指定、`/` で区切った要素のどれかが `..` である指定、絶対パスは `WFS004` になる。
- ファイルの扱いは、パスを書いた `prompts` の field（`system` / `user`）で決まる。ファイルを置いたフォルダの名前は扱いに関わらない。
- 実行は、開始時に読んだファイルの本文を最後まで使う。実行を始めた後にファイルを編集、改名、削除しても、その実行が Session に渡す本文は変わらず、その実行は失敗しない。編集後の本文を使うのは、編集の後に始めた実行である。

## YAML

### トップレベルと `main`

```yaml
description: 入力収集から実装とレビューまでを実行する
nodes:
  main:
    sequence:
      children:
        - collect_request:
            next: implement
        - implement:
            next: exit
  collect_request:
    session:
      provider: claude
```

- `description`: 必須の文字列。
- `schemas`: 任意。名前付き Contract の map。
- `nodes`: 必須かつ非空。Node 名をキーにした map。配列ではない。
- root は `nodes.main` という規約で決まる。`main` が無ければ Diagnostic になる。
- 一つの定義は最大 256 Node、一つの Fanout は最大 64 children エントリを持つ。

`nodes` は単一名前空間であり、Node は `command` / `session` / `fanout` / `sequence` の kind block をちょうど一つ持つ。Node は遷移を持たず、配線と辺は、その Node を子として扱う合成子の `children` に置く。

### Node の4種

| 種別 | 役割 | 形 |
| --- | --- | --- |
| Session | provider CLI と継続対話する Node | `session:` |
| Command | shell command を一度実行する葉 Node | `command:` |
| Fanout | children を並列に束ねる合成子 | `fanout:` |
| Sequence | children を時系列に束ねる合成子 | `sequence:` |

合成子の child には4種すべてを置ける。Sequence の子の Sequence、Fanout の子の Sequence や Fanout も通常の再帰構造として扱う。

### Node の Interface と children の配線

Node の Interface（`input`、`artifact`）と Node の扱い（`approval`、`isolated`）の field は、kind block の外に書く。kind ごとの設定は、kind block の中に書く。

| field | 意味 |
| --- | --- |
| `input` | Node が受け取るパラメータのリスト。文字列は型なし、`- name: Contract` は型あり |
| `artifact` | Node が産出する Artifact の Contract 名。Session と Command に書く。Sequence / Fanout に書くと `WFS002` になる |
| `approval` | `true` / `false`。`true` の Node は、本来の完了条件を満たした後に承認を待つ。省略時は `false`。[approval](#approval) を参照 |
| `isolated` | `true` / `false`。`true` の Node は、新しい worktree で動く。省略時は `false` で、親の実行worktreeを継承する。[isolated](#isolated) を参照 |

`input` と `artifact` は Node の Interface であり、`inputs` は children エントリに置く配線である。本文はパラメータ名を参照し、供給元 Node 名は配線にだけ現れる。

```yaml
nodes:
  judge:
    command:
      run: "printf '%s' \"$REVIEWS\" | jq '{all_lgtm: all(.[].lgtm)}'"
      env:
        REVIEWS: reviews
    input:
      - reviews: review_verdicts
    artifact: judge_result

  main:
    sequence:
      children:
        - review_all:
            next: judge
        - judge:
            inputs:
              reviews: review_all
            next: exit
```

children の `inputs` は `<パラメータ名>: <供給元>` の map である。

- Sequence の子: 兄弟エントリ、`<兄弟>.<field>...`、Sequence 自身の input、`request`。
- Fanout の子: Fanout 自身の input、field path、`request`、その回の要素を表す `item`。
- `request` は起動時の String input で、どの合成子の配線からも参照できる。
- Fanout の子は並走するため、兄弟の Artifact を直接参照しない。外側の値は親から input を一段ずつ渡す。
- `item` は本文の特殊名ではない。child の input パラメータへ配線し、そのパラメータ名を本文で参照する。
- 配線先は child が宣言した input パラメータでなければならない。供給元は `<name>` または `<name>.<field>...` で、参照先の Node と各 field が存在し、Node 供給元は Artifact を産出する必要がある。Sequence は宣言なしに統合 map を産出し、`<sequence>.<child>.<field>...` で child の値を参照できる。
- child が宣言した input は、すべて `inputs` で配線する。配線の無い input があると `WFR002` になる。input が 1 つだけの child にも、`each` を書いた child にも、例外は無い。
- Fanout は宣言なしに、child の名前をキーにした Artifact の map を産出し、`<fanout>.<child>.<field>...` で child の値を参照できる。`each` を書いた child の値は、`<fanout>.<child>.<要素の番号>.<field>...` で参照する。合成子の内側にある場合も、`<合成子>.<fanout>.<child>.<field>...` で参照できる。例えば Sequence `outer_seq` の child に Fanout `parallel_checks` があり、その child `check_a` が `passed` field を持つ Artifact を産出する場合、`outer_seq.parallel_checks.check_a.passed` で参照できる。合成子経由で辿る各段の child は Artifact を産出する Node に限る。Command / Fanout / Sequence は常に Artifact を持つが、Session は `artifact` 宣言があるか `isolated: true` の場合に Artifact を持ち、参照の供給元と段にできる。配線 `inputs` と、辺の `check` / `match` は、同じ map を辿る。Fanout 全体を渡す場合は field path なしで配線する（例: `results: full_review_fanout`）。
- 同じ名前が Sequence の兄弟 Node と Sequence 自身の input パラメータの両方に一致する配線は曖昧なので拒否される。その child 自身の Artifact を供給元にした配線も拒否される。`request` と `item` は予約供給元名であり、Node の input パラメータ名には使えない。`request` に field は無い。`item` は、`each` を書いた Fanout の child の `inputs` でだけ使え、`item.<field>...` で要素の field を参照できる。

配線 `inputs`、Command の `env`、`each`、辺の `check` / `match` の field path は `.` で区切り、各段は先頭が ASCII 英数字、以降が ASCII 英数字・`-`・`_` である。書く場所によらず、同じ規則に従う。規則に合わない段は `WFN001` になる。参照文字列の前後に空白を含めることはできない。段数に上限はない。起点に Contract がある参照は、各段を Object の `properties` に沿って load 時に解決する。存在しない field と、Object でない値から field を引く段は、Error Diagnostic `WFR001` になる。中間 Object の field は `required` でなくてもよく、array の要素 Contract を経由して次の段を解決しない。型なし input パラメータを起点とする field path は、load 時に Contract 検査を行わず、実行時の Object 値を各段に沿って引く。末端の型は、`check`、`match`、`each` と、`item` を受ける型付き input で確かめる。配線の供給元の型が配線先の input の Contract と合うかは、`item` のほかは確かめない。

### children の2形式

Sequence と Fanout の `children` は同じリスト形式を使う。

```yaml
children:
  - run_lint
  - review_one:
      each: files
      inputs:
        path: item
```

1. 文字列: カタログ Node の参照。
2. 単一名 map: カタログ参照と、その children エントリの field。field を 1 つも持たない map は、文字列の形と同じ意味になる。

Node は `nodes` の直下に書く。エントリの map に書けるのは、次の field だけである。

| field | Sequence の子 | Fanout の子 | 意味 |
| --- | --- | --- | --- |
| `inputs` | 書ける | 書ける | 配線 |
| `lifetime` | Session のみ書ける | 書けない | 会話を引き継ぐ範囲。[Sequence](#sequence) を参照 |
| `next` | 必須 | 書けない | 辺。[辺](#辺) を参照 |
| `loop_guard` | 書ける | 書けない | エントリを始められる回数の上限。[辺](#辺) を参照 |
| `each` | 書けない | 書ける | 要素ごとに child を動かす配列の参照。[Fanout](#fanout) を参照 |

表に無い field と、その合成子の子に書けない field は `WFS002` になる。`next` の無い Sequence の子は `WFS003` になる。Sequence の子は `next` が必須なので、map の形で書く。

合成子の `children` は非空でなければならず、カタログ参照は存在する Node を指す必要がある。同じ Node を同じ合成子から複数回参照すると `WFN003`、複数の合成子の child として共有すると `WFR001` になる。root の `main` は別の合成子の child にできない。

### Sequence

```yaml
main:
  sequence:
    children:
      - run_tests:
          next:
            check: run_tests.ok
            pass: publish
            fail: fix_tests
      - fix_tests:
          inputs:
            test_result: run_tests
          loop_guard:
            max_iterations: 3
            on_exhausted: give_up
          next: run_tests
      - publish:
          next: exit
      - give_up:
          next: exit
```

- Sequence は、常に `children` の先頭のエントリから始まる。
- `children`: 実行対象と、各 child の配線・辺。Sequence の kind block に書くのは `children` だけである。
- 各エントリは、完了すると `next` に書いた先へ進む。`next` は必須である。
- `next` の行き先に `exit` を書くと、Sequence を終える。

Sequence の Artifact は、宣言なしに常に engine が産出する JSON object である。その実行で通り Artifact を産出した children の成果を、children エントリ名をキーにした統合 map として返す。各キーの値は child の Artifact そのものである。通らなかった child と Artifact を産出しなかった child はキーに現れず、該当する child がなければ空の object になる。ループで同じ child を複数回通った場合は、最後の結果が残る。Sequence 自身には `artifact` や Contract を宣言しない。

```json
{ "run_tests": { "ok": true }, "publish": { "version": "1.0.0" } }
```

同じ定義の Session を呼び直したときに会話を引き継ぐ範囲は、Sequence の `children` でその Session を呼ぶ要素の `lifetime` に書く。
Lua では `r.child` の引数に同じ値を文字列で書く。

- `transient`（省略時）は、呼び出しごとに新しい会話を始める。
- `scoped` は、その要素を持つ Sequence の同じ実行の中で会話を引き継ぐ。Sequence を実行し直すと、新しい会話を始める。
- `singleton` は、同じ実行木の中で、Sequence を実行し直しても会話を引き継ぐ。

これ以外の値は `WFS004` になる。
Fanout の `each` を書いた子から届く要素や、同じ Fanout の複数の子から届く要素に `singleton` を指定すると、`WFR001` になる。

Session / Command の起動が失敗した場合は、新しい attempt を作りながら最大 4 回自動で起動し直す。待機は 1、2、4、8 秒と長くなる。使い切っても Node は Running のままとし、プロセス在否を別に示す。未完了の Command は、プロセスの不在を確認できれば Retry できる。

未完了の Session Node でプロセスがなく、今回の呼び出しで用意した Session も引き継いだ Session もない場合、利用者は Retry で新しい attempt を始められる。
親や実行木の worktree を使う場合、サーバは Command と同じく、そのフォルダがなければ Retry を受け付けない。
Session が専用の隔離 worktree を持つ場合は、フォルダがなくても Retry できる。

サーバが Session を用意した後にプロセスの起動に失敗した Node は、Retry できない。
Node の詳細には、押せない状態で Retry が表示される。
利用者がその行から Terminal を開くと、サーバは次の段落にある、会話の記録か作業場所がない場合の規則に従って再開方法を決める。

Terminal を開くときとは、`docs/glossary/DOMAIN.md` の「Session の会話とプロセス」が定めるとおり、client が Session のタブを表示して、その Session の配信の購読を始めるときである。
利用者が Terminal を開いたときに provider の会話の記録か作業場所がなければ、サーバは実行中の実行木の未完了 Node に限り、新しい attempt で最初の指示を送る。
ただし、Session が親や実行木の worktree を使い、その worktree が失われている場合は、新しい attempt でも作業場所を確保できない。
この場合、サーバは新しい attempt を作らず、Session のタブが、Session を開けなかったことと、その理由を表示する。
利用者が worktree を戻して Terminal を開くと、サーバはその時点の会話の記録と worktree の有無で再開方法を決め直す。

### Fanout

```yaml
fix_each:
  fanout:
    children:
      - fix_one:
          each: threads
          inputs:
            thread: item
            plan: plan
  input:
    - threads
    - plan
```

- `children`: Sequence と同じ2形式。Fanout の kind block に書くのは `children` だけである。
- Fanout の children エントリに `next` と `loop_guard` は書けない。Fanout children は並列展開であり辺を持たないため、書くと `WFS002` になる。
- `each`: 要素ごとに child を動かす指定。Fanout 自身の input か、その field path で、配列を指す参照を書く。Fanout の外の Artifact は直接指さず、親が Fanout の input に配線する。参照でない値は `WFS004` になる。
- `each` を書いた child は、配列の要素の数だけ動く。`each` を書かない child は 1 回動く。1 つの Fanout に両方を混ぜられる。
- `each` を書いた child は、その回の要素を、`inputs` の供給元 `item` で受け取る。
- `each` が Fanout 自身の input を指さない場合と、指す input の Contract が決める型が配列でない場合は、`WFR001` になる。Contract の無い input を指す `each` の型は確かめない。
- 型付き child input が `item` を受ける場合、配列の要素 Contract がその Contract と一致する必要がある。一致しないと `WFR001` になる。
- Fanout の Artifact は、child の Artifact を、`each` の有無によらず child の名前をキーにして持つ map である。`each` を書かない child のキーの値は、その child の Artifact そのものである。`each` を書いた child のキーの値は object で、0 から始まる要素の番号の文字列をキーにして、回ごとの Artifact を持つ。
- 完了した child が Artifact を産出しなかった場合（`artifact` を宣言せず親の worktree で動く Session child など）はキーとして残り、値が `null` になる。
- `each` の配列が空で child が 1 回も動かない場合、その child のキーの値は空の object `{}` になる。

```json
{ "run_lint": { "ok": true }, "fix_one": { "0": { "ok": true }, "1": { "ok": true } } }
```

上は、`each` を書かない `run_lint` と、`each` を書いた `fix_one` を持つ Fanout で、配列の要素が2件の例である。

要素の番号のキーは正準な10進表記だけを解決し、`007`、`+1`、`1.0`、前後に空白を含むキーは解決しない。load 時は対応する children エントリの Contract を検査し、実行時に決まる要素の数による番号の上限は検査しない。Lua で要素の番号を参照する場合は `fan.fix_one["0"].ok` と書く。field path の区切り・文字種・段数の規則は変わらない。

### Command

```yaml
materialize_requirements:
  command:
    run: "printf '%s' \"$DOC\" > \"$SPEC_DIR/requirements.md\""
    env:
      DOC: doc
      SPEC_DIR: context.spec_dir
  input:
    - doc
    - context
```

Command は kind block `command` の中に、コマンドの文字列を `run`、環境変数を `env` として書く。`input`、`artifact`、`approval`、`isolated` は kind block の外に書く。

`artifact` を宣言する Command は、stdout 全体に対応する JSON を出力する。

```yaml
record_revision:
  command:
    run: 'jq -n --arg revision "$(git rev-parse HEAD)" ''{revision: $revision}'''
  artifact: revision_info
```

`run` は worktree を cwd として shell で一度実行する非空文字列である。書いたとおりの文字列が shell に渡り、値の埋め込みは行わない。結果は `ok`、`exit_code`、`stdout`、`stderr`、`duration` を持つ。`artifact` があれば stdout 全体を JSON として parse・Contract 検証し、予約 field と同じ Object Artifact に合成する。process 起動不能は起動失敗の事実として記録し、非ゼロ exit codeまたは stdout 検証失敗は `ok: false` の確定結果になる。

`env` は任意の map で、`<環境変数名>: <input パラメータ名>` または `<環境変数名>: <input パラメータ名>.<field>...` を宣言する。参照先は同じ Command が `input` で宣言したパラメータと、その Contract の Object を各段に沿って辿った field である。map 以外の値、受理形でない参照、未宣言パラメータ、型ありパラメータから解決できない field path は load 時に Error Diagnostic になる。`env` は Command の kind block の中にだけ書ける。

環境変数名は `[A-Za-z_][A-Za-z0-9_]*` に一致しなければならない。`RELEASH_` で始まる名前はすべて engine の予約名であり、宣言すると load 時に Error Diagnostic になる。参照した値が string なら文字列をそのまま、string 以外なら compact JSON テキストを子 process の環境変数へ渡す。`PATH` を宣言しても、参照した値は子 process に渡らず、子 process は Releash が組み立てた `PATH` を受け取る。値に shell 解釈は行わない。

Command は、input の値を `env` で受け取る。`run` の中では、上の例の `"$DOC"` のように引用付きの shell 変数として参照する。信頼できない値を shell syntax へ直接連結しない。

### Session

```yaml
review:
  session:
    provider: claude
    model: claude-opus-4-1
    permission: auto
    prompts:
      system:
        - facets/policies/reviewing.md
      user:
        - facets/knowledge/releash-review.md
        - facets/instructions/review-diff.md
  artifact: review_verdict
  approval: true
```

- `provider`: 必須。`claude` または `codex`。
- `model`: 任意。指定した値を変換せず provider CLI の起動設定として渡す。`permission` の指定または省略によって意味は変わらない。
- `permission`: 任意。Releash が所有する provider 非依存の4値だけを受理し、provider ごとの起動フラグ列へ写像する。
- `prompts`: 任意。`system` / `user` に [ファイルのパス](#session-に渡すファイルの参照) のリストを書く。どちらも複数書け、省略できる。`system` も `user` も無い Session は誤りではなく、input の値と提出の手順だけが最初の指示として届く。
  - `system` のファイルの本文は、書いた順につないで、最初の指示とは別に provider へ渡す。Claude では system prompt の末尾に足し、Codex では developer の役割の独立したメッセージにする。会話を引き継いで provider を起動し直すときも渡す。
  - `user` のファイルの本文は、書いた順につないで最初の指示の本文にする。最初の指示は、その本文、input の値、提出の手順の順である。会話を引き継いだ2回目以降の呼び出しの指示には入らない。
  - 本文は、書いたとおりの文字列として渡り、値の埋め込みは行わない。本文は input をパラメータ名で指す。
- `artifact`: Submit に添付できる Artifact の Contract。宣言時は検証済み Artifact を含む Submit だけが有効。

| `permission` | 意味 | claude | codex |
| --- | --- | --- | --- |
| `manual` | ツールを使うたびに人間へ確認を求める | `--permission-mode default` | `--sandbox workspace-write --ask-for-approval on-request` |
| `auto` | 自動レビューを挟んで自動承認する | `--permission-mode auto` | `--approve-for-me` |
| `bypass` | 確認しない | `--permission-mode bypassPermissions` | `--dangerously-bypass-approvals-and-sandbox` |
| `read-only` | 書き込みを許さない | `--permission-mode plan` | `--sandbox read-only --ask-for-approval never` |

`manual` の確認頻度は provider 間で完全には一致しない。claude の `default` はツールの初回使用ごとに Claude Code が必ず確認を求め、codex の `on-request` は確認が必要かをモデルが判断する。この決定者の差は provider CLI の仕様として受け入れる。

`read-only` では provider CLI の判定方式が異なる。claude の `plan` は完了時の `releash workflow output submit` を拒否するため、Session Node は自動では完了しない。完了させる場合は人間が provider 側で権限を変更する。codex の `read-only` は同じ完了提出を拒否しない。

`approval` が `false`（省略時を含む）の Session は、同一 Node attempt の Submit と provider Stop の二信号が揃ったときに完了する。順序は問わず、一方だけでは完了しない。`approval: true` を書くと二信号が揃った後に WaitingApproval となり、人間の Approve で完了する。

### approval

`approval` は全4種の Node に書ける boolean である。`true` の Node は、本来の完了条件を満たした後に WaitingApproval となり、人間が承認するまで完了を保留する。`false`（省略時を含む）の Node は、本来の完了条件を満たした時点で完了する。boolean 以外の値は `WFS004` になる。

| Node | `approval: false`（省略時を含む） | `approval: true` |
| --- | --- | --- |
| Session | Submit と provider Stop の二信号 | 二信号の後に Approve |
| Command | process 終了 | 終了後に Approve |
| Fanout | 全 child が決着 | 全 child 決着後に Approve |
| Sequence | 終端へ到達 | 終端到達後に Approve |

### 辺

辺は Sequence の children エントリが `next` として所有する。`next` に書けるのは、次の4形である。

| 形 | 書き方 | 進行 |
| --- | --- | --- |
| Node | `next: <Node>` | その Node へ進む |
| `exit` | `next: exit` | Sequence を終える。その Sequence の Node は完了する |
| boolean の分岐 | `next: { check, pass, fail }` | `check` の指す boolean が true なら `pass` へ進む。false か、値が無ければ `fail` へ進む |
| enum の分岐 | `next: { match, cases, default }` | `match` の指す enum の値に合う case があれば、その case の行き先へ進む。どの case にも当たらないか、値が無ければ `default` へ進む |

```yaml
children:
  - tested:
      next:
        check: tested.clean
        pass: reporter
        fail: conductor
  - conductor:
      loop_guard:
        max_iterations: 10
        on_exhausted: reporter
      next:
        match: conductor.decision
        cases:
          retest: tested
          done: reporter
        default: reporter
  - reporter:
      next: exit
```

- 行き先を書く所（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）には、同じ Sequence の child の Node、どの Sequence と Fanout の child でもない Node、`exit` を書ける。`nodes` に無い名前と、別の Sequence か Fanout の child の Node は `WFR001` になる。`exit` は `request` と同じく engine が用意する名前で、Node 名には使えない。
- どの Sequence と Fanout の child でもない Node を行き先にすると、進行はその Node を、その Sequence の中で動かす。その Node が完了すると Sequence は終わる。その Node は children のエントリを持たないので、`inputs`、`next`、`loop_guard` を持たない。その Node が `input` を宣言すると `WFR002` になる。同じ Node を、複数の Sequence から行き先にできる。
- 行き先が、その Sequence 自身か、その Sequence を含む Sequence のときは、その Sequence の中で、行き先の Sequence がもう一度始まる。`loop_guard` の回数は Sequence の実行ごとに数えるので、中で始まった実行は 0 から数える。この繰り返しを止めるのは、`exit` へ進む分岐である。
- `check` と `match` は、配線と同じ `<Node>.<field>...` の形で書き、そのエントリの Node の Artifact だけを指せる。ほかの Node の Artifact を指す参照は `WFR001` になる。
- `check` に書けるのは、boolean の field を 1 つ指す参照だけである。参照でない値は `WFS004`、boolean でない field を指す参照は `WFR001` になる。
- `match` の指す field は、string の enum でなければならない。`cases` のキーには enum の値だけを使う。enum でない field を指す参照と、enum の値に無いキーは `WFR001` になる。
- `default` は、case が enum の値を網羅していても必須である。無いと `WFS003` になる。
- `check` と `match` の指す field は、`required` でなくてよい。値が無いときの行き先は、`fail` と `default` が決める。
- Artifact を宣言しない Session child の field では分岐できない。Command の予約結果 `ok` は宣言なしで使える。Sequence を child とするエントリでは、統合 map の `<sequence>.<child>.<field>...` で分岐できる（例: `review_scan.check_full_review_threads.has_open_threads`）。Fanout を child とするエントリでは、`<fanout>.<child>.<field>...` で分岐できる。
- `loop_guard` は辺ではなく、エントリの field として `max_iterations` と `on_exhausted` を書く。エントリの開始の回数が `max_iterations` に達していると、進行はそのエントリの代わりに `on_exhausted` へ進む。`max_iterations` は1以上で、1未満は `WFS004` になる。`loop_guard` は任意で、辺が cycle を作る Sequence でも書かなくてよい。
- 動かす child が 0 件の Fanout（`each` を書いた child しか無く、どの配列も空の Fanout）は、Session も Command も待たずに完了する。Session も Command も始まらないまま、この完了が 1,000 回続いた後に、動かす child が 0 件の Fanout がもう 1 つ完了しようとすると、進行は失敗する。Session か Command が 1 つ始まると、回数は 0 に戻る。`approval: true` の Fanout は、承認を待って完了するので、この回数に数えない。これは定義の検査ではなく、定義は Error にならない。
- children を通じて自分自身を含む Sequence か Fanout は、`WFR001` になる。
- 全 Node は `main` から children と行き先を辿って到達可能でなければならない。到達できない Node は `WFR001` になる。Sequence の先頭のエントリから `next` と `on_exhausted` を辿って到達できない child は、誤りにしない。
- 比較・計算・配列集約の式言語はない。Command または Session が routing 用 boolean / enum を Artifact にする。

### Contract / schemas

`schemas` は `type`、`properties`、`required`、`items`、`enum` だけを持つ JSON Schema subset である。型は `object` / `array` / `string` / `boolean` / `integer` / `number`。Contract 名、Contract の property 名、`artifact` / `input` の Contract 参照名は、先頭が ASCII 英数字、2文字目以降が ASCII 英数字・`-`・`_` の安全な identifier でなければならない。規則に合わない名前は `WFN001` になる。

```yaml
schemas:
  review_verdict:
    type: object
    properties:
      approved:
        type: boolean
      verdict:
        type: string
        enum:
          - SHIP
          - HOLD
    required:
      - approved
      - verdict
```

`required` の各 field は同じ Object の `properties` に存在しなければならない。配列の `items` は同じ `schemas` 内に存在する名前付き Contract を参照し、string の `enum` は宣言するなら非空でなければならない。Node の `artifact` / 型付き `input` が参照する Contract も同じ `schemas` 内に存在する必要がある。

`artifact` は Session / Command で Object Contract を参照する。Sequence は child Artifact の統合 map、Fanout は child Artifact の map を engine が組み立てるため、どちらも `artifact` を宣言しない。`check` / `match` が指す routing field は `properties` に宣言する。`required` でなくてよい。Command の `ok` は宣言なしで boolean routing field として使える。全 Node の Artifact Contract の直下に `worktree` を再宣言しない。Command の Artifact Contract には標準結果 field の `ok` / `exit_code` / `stdout` / `stderr` / `duration` を再宣言しない。

### 予約語

次は Node 名に使えない。

```text
command session fanout sequence input artifact approval isolated
children inputs next loop_guard each exit request worktree
```

kind block の中と、`next`、`loop_guard`、`prompts` の中にだけ書く field の名前（`run`、`env`、`check`、`default`、`system` など）は、Node 名に使える。

`request` と `item` は input 配線の予約供給元名であり、input パラメータ名には使えない。`request` は `schemas` の Contract 名としても使えない。

予約語を使った名前は `WFN002` になる。

### isolated

`isolated` は全4種の Node に書ける boolean である。`false`（省略時を含む）の Node は、その Node を子として扱う実行の worktree を継承する。boolean 以外の値は `WFS004` になる。

`isolated: true` を書くと、サーバは NodeExecution の attempt ごとに、親 worktree の HEAD から新しい branch と worktree を作る。
会話を引き継ぐ Session も、`isolated: true` なら今回の呼び出しのために作る新しい worktree で動き、それ以外は今回の親の worktree で動く。

Sequence / Fanout に `isolated: true` を書くと children 全員がその1つの worktreeで動き、Fanout の child Node に書くと実行ごとに独立する。入れ子の `isolated: true` は直近の隔離 worktreeから分岐する。

engine は隔離 Node の Artifact に `worktree: { branch, path }` を合成する。`artifact` 宣言のない隔離 Session もこのキーだけを持つ Artifact を産出するため、Sequence の map に現れ、Fanout の map の値は `null` にならない。合成子自身の `worktree` は children の map と同じ階層に入る。配線と辺の参照は `worktree.branch` / `worktree.path` を string として解決できる。たとえば `seq.work.worktree.path` で隔離 child の pathを参照できる。

`worktree` は Artifact の予約キーでもあり、全 Node で Artifact Contract の直下への再宣言を拒否する。Node の `isolated` の値によらない。branch/path は Artifact 産出前から Node の詳細、API、CLI に表示され、失敗後にも保持される。生成失敗は事実として記録し、Node の状態は Running のまま保つ。Session / Command の起動失敗には上記の自動再起動を適用する。engine は成果の統合や worktree・branch の削除を行わない。

## Lua

`.lua` は load 時に一度だけ評価され、YAML と同じ `WorkflowDefinition` を構築する。Lua は YAML と同じ定義を生成するだけであり、構築した定義は YAML と同じ検査を通る。同じ定義上の誤りは、YAML でも Lua でも同じ `code`・`stage`・`message` の Diagnostic になる。実行中に Lua は評価されない。chunk は `r.workflow{...}` を返す必要がある。

```lua
local r = require("releash")

local implement = r.session{
  provider = "claude",
  prompts = { user = { "facets/instructions/implement_fix_plan.md" } },
  artifact = r.schema.object{
    name = "review_verdict",
    properties = { approved = r.schema.boolean() },
    required = { "approved" },
  },
  approval = true,
}

local main = r.sequence{
  children = {
    r.child{ node = implement, next = r.exit },
  },
}

return r.workflow{
  description = "Implement a fix plan",
  main = main,
}
```

### Lua API

| API | 戻り値 |
| --- | --- |
| `r.command{ name?, run, env?, artifact?, input?, approval?, isolated? }` | Node |
| `r.session{ name?, provider, model?, permission?, prompts?, artifact?, input?, approval?, isolated? }` | Node |
| `r.fanout{ name?, children, input?, approval?, isolated? }` | Node |
| `r.sequence{ name?, children, input?, approval?, isolated? }` | Node |
| `r.child{ node, inputs?, lifetime?, each?, next?, loop_guard? }` | Child |
| `r.input(name, contract?)` | Input |
| `r.request` / `r.item` | Source |
| `r.exit` | Exit（行き先に指定する。Sequence を終える） |
| `r.schema.object{ name?, properties, required? }` | Schema |
| `r.schema.array{ name?, items }` | Schema |
| `r.schema.string{ enum? }` / `boolean()` / `integer()` / `number()` | Schema |
| `r.workflow{ description, main }` | Workflow |

Lua は、YAML と同じものを同じ名前で書く。handle は参照にだけ使い、決まった候補から選ぶ値は YAML と同じ値で書く。`provider` は文字列 `"claude"` / `"codex"`、`approval` と `isolated` は `true` / `false` である。

`prompts` は `system` / `user` を持つ table である。どちらにも、[ファイルのパス](#session-に渡すファイルの参照) の文字列のリストを渡す。

辺は、`r.child` の `next` に、YAML と同じ名前の table で書く。行き先には Node か `r.exit` を渡す。`check` と `match` には、その child の Node から辿った Artifact field を渡す。`loop_guard` も `r.child` に書く。`next` と `loop_guard` を書けるのは Sequence の child だけで、Sequence の child では `next` が必須である。

```lua
r.child{ node = tested, next = { check = tested.clean, pass = reporter, fail = conductor } }
r.child{
  node = conductor,
  loop_guard = { max_iterations = 10, on_exhausted = reporter },
  next = { match = conductor.decision, cases = { retest = tested, done = reporter }, default = reporter },
}
r.child{ node = reporter, next = r.exit }
```

要素ごとに child を動かす指定は、Fanout の `r.child` の `each` に書く。`each` には Fanout 自身の Input か、その field を渡す。その回の要素は、`inputs` に `r.item` で配線する。

```lua
local files = r.input("files")
local checks = r.fanout{
  children = {
    r.child{ node = lint },
    r.child{ node = review_one, each = files, inputs = { path = r.item } },
  },
  input = { files },
}
```

Lua の Command は `env = { <環境変数名> = <Input>, <環境変数名> = <Input>.<field>... }` で同じ対応を宣言する。

```lua
local doc = r.input("doc")
local context = r.input("context")

local materialize_requirements = r.command{
  run = [[printf '%s' "$DOC" > "$SPEC_DIR/requirements.md"]],
  env = {
    DOC = doc,
    SPEC_DIR = context.spec_dir,
  },
  input = { doc, context },
}
```

Node、Input、`r.request`、`r.item` は値参照として配線する。`node.field...` と Contract 付き Input の `input.field...` は Object を各段に沿って辿る Source になり、YAML と同じ多段 field path の解決規則を使う。`r.request` に field はない。children の要素はすべて `r.child{}` で書く。同じ Node 値を同じ Sequence / Fanout に複数回置いた定義は、YAML で同じ Node を複数回置いた定義と同じ `WFN003` になる。部品は Sequence を返す関数として作り、再利用時は関数を再度呼んで独立した Node 群を得る。

Node の同一性は builder が返した値で決まり、`name` はラベルである。複数の Node に同じ `name` を付けても重複の Error にはならず、それぞれが互いに違う名前を持つ別の Node として読み込まれる。名前を付けない Contract のうち中身が同じものは、1 つの Contract として読み込まれる。名前を付けた Contract はまとめない。

Lua の定義だけに出る Diagnostic は、Lua の書き方の誤りに限る。定義の内容について Lua だけが行う検査は無い。

- builder を呼ぶ形の誤り。builder が値を作れない場合である。引数が table 1 つでない場合、`r.input` の名前が文字列でない場合、`r.workflow` の `main` が Node でない場合、`name` が文字列でない場合、`r.schema.object` に `properties` が無い場合、Node と Input 以外の値に添字を付けた場合が、これに当たる。code は、YAML の同じ種類の誤りと同じである（`WFS002`、`WFS003`、`WFS004`）。
- `WFS009`（構文）
- `WFS010`（評価。`r` に無い API の呼び出しを含む）
- `WFS011`（`require`）

Lua の書き方の誤りがあると、評価はその誤りで止まり、Diagnostic は 1 件になる。builder は、引数の内容（未知の項目、必須の項目の省略、値の形、参照）を確かめず、そのまま定義にする。評価を終えた定義の内容の誤りは、同じ内容の YAML の定義と同じものを報告する。ある誤りがその先の検査を止める場合も、YAML の定義と同じである。Node を指す Diagnostic の位置は、その Node を作った builder を書いた Lua の行である。Node を指さない Diagnostic の位置は、`main` の Node を作った builder の行である。

`require` は、[定義ファイル](#定義ファイル) の層の並びの順に、各層のディレクトリ配下を探す。`require("dev.checks")` は各層の `dev/checks.lua` を、`require("checks")` は各層の直下の `checks.lua` を指し、最も近い層のファイルを読む。合成後は単一の定義になる。評価環境は外部 I/O を持たず、命令数とメモリ量に上限がある。利用者の層の `.types/releash.lua` と `.luarc.json` は LuaLS の補完用生成物であり、load と実行の正本ではない。

## Diagnostic

Diagnostic は定義の検証結果であり lifecycle state ではない。定義の誤りは、型、参照の解決、名前の規則のどれかの Diagnostic になる。同じ種類の誤りは、書いた構文によらず同じ code になる。

| 分類 | `Diagnostic.stage` | 責務 |
| --- | --- | --- |
| 型 | `parse_shape` | YAML/Lua の構文、field の有無、値の形 |
| 参照の解決 | `resolve` | 参照が、その場所で使える値、Node、Contract、ファイルを指すか。誤りでない知らせ（Info）も、ここに入る |
| 名前の規則 | `name` | 識別子の規則、予約語、名前の重複 |

Rust backend が `code` / `stage` / `span` / `message` を返し、UI は表示だけを行う。YAML と Lua の同じ定義上の誤りには、同じ `code`・`stage`・`message` の domain Diagnostic が使われる。`span` は各表面の位置付けに従う。
