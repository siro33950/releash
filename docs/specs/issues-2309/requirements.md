# Context

- 入力文書は [#2309「workflow の定義構文を、原則に沿って組み直す」](https://github.com/siro33950/releash/issues/2309) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2309` から、入力文書を #2309 と判断した。
- #2309 は、マイルストーン「08. Workflow 定義構文を原則に沿って組み直す」の 1 件目で、1 つの PR で行う。2 件目は [#2292](https://github.com/siro33950/releash/issues/2292) である。
- 構文と実装を決める原則は、#2309 の「対応案」の冒頭にある。この文書の要求は、その原則を前提にする。
- workflow 定義構文の正本は `docs/glossary/WORKFLOW.md` で、利用者向けの説明は `docs/guide/workflow/` にある。正本の例は `workflows/examples/full-cycle-development.yml` である。
- この文書の「builtin の定義」は、`workflows/*.yml` と `workflows/lua/*.lua` を指す。
- この文書の「定義を書く人」は、workflow 定義を YAML か Lua で書く開発者を指す。
- この文書の「provider」は、Session が起動する Claude と Codex の CLI を指す。
- 単独の Session も、サーバが Session 1 つの定義を作って実行木として始め、その定義を最初の事実に保存する（`server/src/domain/workflow/value_objects/node_fact.rs:468-486`、`server/src/domain/workflow/value_objects/resolved_definition.rs:337-366`）。この定義は、利用者が書いたものではない。
- Node、Session、Command、Sequence、Fanout、Artifact、Contract、Diagnostic、kind block、配線、供給元などの語は、`docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` の定義に従う。

# Outcome

対象者は、workflow 定義を YAML か Lua で書く開発者である。

今は、次の問題がある。

- 同じことに複数の書き方がある。Sequence の開始の子、辺、Fanout の要素、children の要素は、それぞれ 2 つ以上の書き方を持つ。
- YAML と Lua で、同じものの名前と値の書き方が違う。`when` の行き先は YAML が `then`、Lua が `on_true` である。`provider`、`worktree`、`completion` の値は、YAML が文字列、Lua が handle である。
- 参照の書き方と規則が、書く場所で変わる。分岐の条件は自分の Node からの相対で書き、配線は `<Node>.<field>` で書く。field path に使える文字も、分岐と配線で違う。Fanout の `items` だけが、Fanout の外の Node を直接指せる。
- Command だけが kind block を持たず、Command の設定である `env` が kind block の外にある。
- 定義の誤りを、構文ごとの個別の検査が検出する。`completion` の形、`switch` の `next` の要否、`items` があるときの `inputs` の省略は、それぞれ専用の規則と Diagnostic を持つ。
- Session に渡すファイルは 3 種類に分かれているが、種類による送り方の違いが無い。どのファイルも provider の system prompt に入らない。
- builtin の定義でも正本の例でも使われていない書き方が残っている。

変更後は、次の状態になる。

- 辺、Fanout の要素ごとの子、Node の扱い（承認と隔離）、Command の設定、名前の規則、Session に渡すファイルが、それぞれ 1 つの書き方になる。
- YAML と Lua は、同じ名前の同じ書き方になる。Lua の handle は参照にだけ使う。
- 定義の誤りは、型、参照の解決、名前の規則の Diagnostic として報告される。
- Session に渡すファイルは、利用者の指示とは別に provider へ渡すものと、最初の指示の本文にするものに分かれる。前者は、Claude では system prompt に足され、Codex では developer の役割のメッセージになる。
- Session に渡すファイルの表示は、Diagnostic、`releash workflow diagnostics` の出力、Settings の画面のどれでも、構文の field 名（`prompts`、`system`、`user`）で出る。
- builtin の定義、正本の例、`docs/glossary/WORKFLOW.md`、`docs/guide/workflow/`、`docs/glossary/DOMAIN.md` は、変更後の構文と語だけで書かれている。

# Current Behavior

2026-12-29 に、`feat/issues/2309` の cbf03e411 のコードと文書を読んで確かめた。テストとビルドは実行していない。provider の CLI は、手元の `claude`（2.1.358）と `codex`（codex-cli 0.180.0）のヘルプとバイナリを調べた。

## children の要素と Sequence の開始

- YAML の `children` の要素は 4 形式ある。文字列、kind block を持たない単一名の map、kind block を持つ単一名の map、kind か Node 共通の field で始まる無名の map である（`docs/glossary/WORKFLOW.md:145-169`、`server/src/adaptor/gateway/workflow/schema.rs:665-673`、`schema.rs:855-886`）。
- kind block を持つ単一名の map と無名の map は、その場で Node を定義する。サーバは、無名の Node に `<合成子名>#<index>` の名前を付ける（`schema.rs:930-967`、`server/src/domain/workflow/value_objects/definition.rs:161-170`）。
- Sequence は `entry` で開始する子を指定できる。省略すると先頭の子から始まる（`schema.rs:657-663`、`definition.rs:624-629`）。Lua は `r.sequence` の `entry` に Node を渡す（`server/src/adaptor/gateway/workflow/lua/mod.rs:867`）。
- builtin の YAML 5 ファイル（`workflows/*.yml`）と正本の例を Ruby の `YAML.load_file` で読み、Sequence と Fanout の children の要素を形式ごとに数えた。`entry` を書いた Sequence は無い。kind block を持つ単一名の map は正本の例に 4 か所あり、無名の map は無い。

## Sequence の辺

- 辺は、Sequence の子の `rules` に書く。要素は、`when` と `next` の組、`switch`（`next` は任意）、`loop_guard`、単独の `next` のどれかである（`schema.rs:1149-1202`）。
- `rules` を省略した子は、リストの次の子へ進む。末尾の子は、そこで Sequence が終わる。`rules: []` を書いた子も、そこで Sequence が終わる（`definition.rs:635-648`）。
- 1 つの `rules` に書ける分岐（`when` か `switch`）、`loop_guard`、単独の `next` は、それぞれ 1 つまでである。分岐と単独の `next` は併記できない（`server/src/domain/workflow/services/routing.rs:344-363`）。
- `switch` の `next` は、case が enum の値を網羅していれば書けず、網羅していなければ必須である。ただし、Artifact を宣言した Command の `ok` 以外の field で分岐するときは、網羅していても必須である（`routing.rs:396-417`）。
- 実行時に `switch.on` の値がどの case にも当たらず、`next` も無いと、進行は失敗する（`routing.rs:819-832`）。
- `when.on` の述語は、参照、`and`、`or` を入れ子にできる。値が無い参照と boolean でない参照は false として合成する（`server/src/domain/workflow/value_objects/predicate.rs:1-6`、`predicate.rs:41-53`、`routing.rs:809-817`）。Lua は `r.all` と `r.any` で書く（`lua/mod.rs:445-446`、`lua/mod.rs:972-1014`）。
- YAML の `when.on` と `switch.on` は、その子の Node の Artifact からの相対で書く（`routing.rs:373-385`、`routing.rs:809-824`）。Lua は Node の handle から field を引いて書き、`when` の行き先を `on_true` と書く（`lua/mod.rs:954-968`、`docs/glossary/WORKFLOW.md:500`）。
- 行き先にできるのは、同じ Sequence の子か、どの合成子にも属さない Node である（`docs/glossary/WORKFLOW.md:405`）。builtin の YAML と正本の例に、同じ Sequence の子でない Node を行き先にした `rules` は無い。builtin の YAML 5 ファイルと正本の例を Ruby の `YAML.load_file` で読み、`rules` の行き先（単独の `next`、`when` の `then`、分岐の中の `next`、`switch` の `cases` の値、`loop_guard` の `on_exhausted`）83 個を、その `rules` を書いた Sequence の children の名前と照らした。
- Fanout の子に `rules` を書くと `WFC007` になる（`server/src/domain/workflow/services/validation.rs:452-453`）。
- builtin の YAML と正本の例には、Sequence の子が 79 個ある。30 個が `rules` を省略し、6 個が `rules: []` を書いている。builtin の YAML 5 ファイルと正本の例を Ruby の `YAML.load_file` で読んで数えた。
- `and`、`or`、`r.all`、`r.any` を使う定義は無い。`workflows/*.yml`、`workflows/examples/`、`workflows/lua/` を `grep` で `and:`、`or:`、`r.all`、`r.any` を検索し、一致は 0 件だった。

## Fanout の要素ごとの子

- 要素ごとに子を動かす指定は、Fanout の kind block の `items` に書く。値は、配列そのものか、Artifact の配列 field を指す `<node>.<field>` の参照である（`schema.rs:649-655`、`definition.rs:716-735`）。
- `items` の参照は、Fanout の外の Node の Artifact を直接指す（`validation.rs:761-790`）。Fanout の子の配線は、Fanout 自身の input、`request`、`items` だけを供給元にできる（`validation.rs:961-1064`）。
- 子は、要素を供給元 `items` で受け取る。子の input が 1 つだけなら、その `inputs` を省略できる（`validation.rs:802-838`）。
- Fanout の Artifact のキーは、`items` が無ければ子の名前で、`items` があれば `item_index * children の数 + child_index` の 10 進の文字列である（`definition.rs:559-602`）。
- 子が宣言した input に配線が無いことを報告する検査は無い。配線の誤りの種類（`validation.rs:50-64`）と配線の検査（`validation.rs:897-1071`）を読み、誤りの定義の fixture（`server/src/adaptor/gateway/workflow/fixtures/invalid/`）の名前を調べた。
- 動かす子が 0 件の Fanout（`items` の配列が空の Fanout）は、展開の中でそのまま完了する（`server/src/domain/workflow/entities/workflow_execution/mod.rs:1291-1303`）。完了は親の Sequence を進め、次の Node を同じ呼び出しの中で始める（`mod.rs:1878`）。`max_iterations` に上限は無い（`definition.rs:869`）。
- `items` を書いた Fanout は、正本の例に 4 つある（`workflows/examples/full-cycle-development.yml:574`、`full-cycle-development.yml:1017`、`full-cycle-development.yml:1062`、`full-cycle-development.yml:1110`）。どれも Artifact の参照で、子は 1 つである。builtin の定義には無い。builtin の YAML 5 ファイルと正本の例を Ruby の `YAML.load_file` で読み、kind block に `items` を持つ Fanout の `items` の値と children の数を出した。builtin の Lua は、`workflows/lua/` を `grep` で `items` を検索し、一致は 0 件だった。

## Node の扱いと Command の設定

- 承認は `completion: { require: approval }` で求める。空の map、map でない値、`require` 以外のキー、`approval` 以外の `require` は、それぞれ別の文言の誤りになる（`server/src/adaptor/gateway/workflow/completion_wire.rs:7-40`）。Lua は `completion = { require = r.completion.approval }` と書く（`lua/mod.rs:479-487`、`lua/mod.rs:1416-1447`）。
- 隔離は `worktree: isolated` で指定する。`shared` は省略と同じである（`schema.rs:607-617`、`definition.rs:744-749`）。Lua は `r.worktree.shared` と `r.worktree.isolated` の handle だけを受け付ける（`lua/mod.rs:464-478`、`server/src/adaptor/gateway/workflow/lua/options.rs:62`）。
- YAML の Command は kind block を持たない。`command` の値がコマンドの文字列で、`env` は `command` と同じ階層に書く（`schema.rs:619-627`、`schema.rs:993-997`）。ドメインの型では、`command` と `env` はどちらも Command の設定に属する（`definition.rs:334-338`）。
- YAML の Session の `provider` は文字列 `claude` か `codex` である（`schema.rs:385-394`）。Lua は `r.provider.claude` と `r.provider.codex` の handle だけを受け付ける（`lua/mod.rs:748-752`、`lua/options.rs:59`）。同じ Session の `permission` と `lifetime` は、Lua でも文字列で書く（`lua/options.rs:57`）。
- Sequence と Fanout に `artifact` を書くと、専用の誤り（`WFS008`）になる（`validation.rs:1187-1206`、`validation.rs:441-443`）。
- `completion` は、builtin の YAML に 11 か所（`workflows/bugfix.yml` に 3、`development.yml` に 3、`review-fix.yml` に 3、`simple.yml` に 2）、正本の例に 2 か所ある。builtin の Lua は、`workflows/lua/checks.lua:2` の 1 か所で `r.completion.approval` を table に包み、ほかのファイルはそれを使う。`workflows/*.yml` と `workflows/examples/` を `grep` で `completion:` を、`workflows/lua/` を `r.completion` を検索した。
- `worktree` を書いた Node は、正本の例の 2 つ（`full-cycle-development.yml:579`、`full-cycle-development.yml:1116`、どちらも `isolated`）だけである。`workflows/*.yml` と `workflows/examples/` を `grep` で `worktree:` を、`workflows/lua/` を `r.worktree` を検索した。builtin の YAML と Lua の一致は 0 件だった。
- `r.provider` は builtin の Lua の 5 ファイル（`workflows/lua/` の `bugfix.lua`、`development.lua`、`review-fix.lua`、`review.lua`、`simple.lua`）にある。`workflows/` を `grep` で `r.provider` を検索した。

## 名前の規則

- 配線、`env`、`items`、テンプレートの field path は、各段の先頭が ASCII 英数字、以降が ASCII 英数字、`-`、`_` である（`server/src/domain/workflow/value_objects/field_path.rs:23-41`、`field_path.rs:104-113`）。
- `when.on` と `switch.on` の field path は、空の段と前後の空白だけを拒否し、文字の種類を限らない（`field_path.rs:43-59`、`routing.rs:788-794`）。
- Contract 名は、先頭が ASCII 英数字、以降が ASCII 英数字、`-`、`_` でなければならない（`validation.rs:1318-1324`）。Contract の property 名には、文字の規則が無い（`validation.rs:1361-1367`）。
- Node 名に使えない語は 14 個で、kind の名前と field の名前である（`definition.rs:13-29`）。input の名前に使えない語は `request` と `items` で、Node 名とは別の検査が照らす（`validation.rs:1208-1221`）。

## Session に渡すファイルとテンプレート

- Session は、`facets` の `policy`、`knowledge`、`instruction` の欄にファイルのパスを書く。`policy` と `instruction` は 1 つ、`knowledge` は複数書ける（`schema.rs:300-315`、`definition.rs:373-378`）。
- `facets` にパスを 1 つも書かない Session は、`WFR900` になる（`validation.rs:1521-1529`、`validation.rs:496`）。
- サーバは、3 種類のファイルの本文を policy、knowledge、instruction の順につなぎ、input の値と提出の手順を足して、最初の指示として provider の起動の引数に渡す（`server/src/domain/workflow/services/prompt_composition.rs:19-42`、`prompt_composition.rs:219-237`、`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:252-254`）。
- サーバが provider に渡す起動の引数に、system prompt を指定するものは無い（`launch_spec.rs:209-256`）。`server/src` と `clients/cli/src` を `append-system-prompt`、`developer_instructions`、`system-prompt` で検索し、一致は 0 件だった。
- 会話を引き継いだ Session の 2 回目以降の呼び出しには、ファイルの本文を付けず、input の値と提出の手順だけを送る（`prompt_composition.rs:281-293`）。
- テンプレート `{{ }}` は、Command の `command` と、Session に渡すファイルの本文に、input の値を埋め込む（`prompt_composition.rs:105-116`、`server/src/domain/workflow/entities/workflow_execution/progress.rs:767-770`、`prompt_composition.rs:231-234`）。Command では shell quoting を行わない（`docs/glossary/WORKFLOW.md:289`）。
- `{{ }}` を使うのは、正本の例の Command 2 か所（`workflows/examples/full-cycle-development.yml:320`、`full-cycle-development.yml:357`）と、`workflows/facets/instructions/` の 12 ファイルである。builtin の定義の Command には無い。`workflows/` を `grep` で検索した。
- facet という語は、次の場所に出る。YAML と Lua の field `facets`、Diagnostic の code `FAC000` から `FAC003` と `WFR900` の文言、proto の message と field（`proto/releash/client/v1/client.proto:503-532`、`client.proto:847-851`、`client.proto:1451-1462`）、CLI の `releash workflow diagnostics` の出力の行（`clients/cli/src/commands.rs:296-298`、`commands.rs:337-341`）、Settings の画面の「Facet」の一覧と詳細（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift:45-54`、`WorkflowsSettingsView.swift:79-94`、`WorkflowsSettingsView.swift:183-233`）である。
- Settings の画面の「Facet」の一覧は、policy、knowledge、instruction の種類を選んで表示する（`WorkflowsSettingsView.swift:49-54`）。ファイルの詳細は、パス、種類、層、本文、Diagnostic、参照元を出す。「外部エディタで開く」は、リポジトリの層と利用者の層のファイルにだけ出て、builtin のファイルには出ない（`WorkflowsSettingsView.swift:193-197`、`server/src/domain/workflow/value_objects/source.rs:229-234`）。
- Session に渡すファイルの検査は 3 つある。パスの書き方の誤り（空、`./` か `../` で始まる、`/` で区切った要素のどれかが `..` である、絶対パス）は `FAC001` の Error になる。`a..b` のように、要素の一部に `..` を含むだけのパスは受け付ける（`server/src/domain/workflow/value_objects/facet.rs:55-65`、`server/src/domain/workflow/value_objects/facet_test.rs:33-39`）。書き方の合うパスのファイルがどの層にも無いと、`FAC002` の Error になる。書き方の合わないパスは、ファイルを探さずに `FAC001` だけになる（`server/src/domain/workflow/entities/workflow_definition.rs:143-171`）。builtin のファイルは `FAC000` の Info になる（`docs/guide/workflow/common.md:263-265`、`server/src/domain/workflow/services/diagnosis.rs:109-115`）。
- `releash workflow diagnostics` は、どの層にも無いファイルを、ファイルごとの行に出さず、Diagnostic の対象にだけ出す（`server/src/domain/workflow/services/facet_loading.rs:243-258`、`server/src/domain/workflow/entities/workflow_definition.rs:157-171`、`clients/cli/src/commands.rs:296-302`、`commands.rs:337-341`）。
- `error` の Diagnostic が 1 つでもある定義は起動できない（`docs/guide/workflow/common.md:198`）。

## provider の system prompt

- 手元の `claude --help` には `--append-system-prompt <prompt>` があり、説明は「Add text to the end of the default system prompt」である。`--system-prompt-snapshot` の説明には、既定では、会話の最初の要求で system prompt を記録し、以後の要求と resume ではその記録を送ると書かれている。後の起動で別の文言を渡しても、会話が compact されるまでは記録のほうを送る、とも書かれている。
- 手元の `codex --help` には `-c, --config <key=value>` があり、説明は「Deprecated. Override a legacy configuration key.」である。system prompt を足す専用の引数は、ヘルプに無い。
- 手元の Codex の本体のバイナリを `strings` で調べ、`developer_instructions` と `base_instructions` の文字列があることを確かめた。
- openai/codex の main のソースでは、設定 `developer_instructions` の説明は「Developer instructions override injected as a separate message.」である（`codex-rs/core/src/config/mod.rs`）。Codex は、この文言を役割が `developer` のメッセージにする（`codex-rs/core/src/context/developer_instructions.rs`）。system prompt には入れない。
- 同じソースで、Codex の system prompt を変える設定は `model_instructions_file` と `instructions` である。どちらも、組み込みの system prompt を丸ごと置き換える。system prompt に文言を足す設定は、`codex-rs/core/src/config/mod.rs` の system prompt の組み立てには無い。
- 同じソースで、Codex は、会話を引き継ぐと、記録した履歴から会話を作り直す（`codex-rs/core/src/session/mod.rs`）。最初の起動で入れた developer のメッセージは、履歴に残る。会話を引き継ぐ起動で別の文言を渡したときに、その文言が反映されるかは、確かめていない。
- 読んだ Codex のソースは main のもので、手元の codex-cli 0.180.0 のものではない。
- Claude と Codex のどちらも、対話の起動と、会話を引き継いだ起動で、指定した文言が provider に届くことを、実際に起動しては確かめていない。

# Scope / Non-goals

## Scope

- YAML と Lua の workflow 定義構文。
- 定義の検査と Diagnostic。
- Sequence の辺の進行、Fanout の要素ごとの子の実行と Artifact、承認、隔離、Session に渡すファイルの送り方、Command の起動。
- Session に渡すファイルを表す proto の message と field、`releash workflow diagnostics` の出力、Settings の Workflows の画面の表示。
- builtin の定義、正本の例、`workflows/facets/` のファイルの本文。
- `docs/glossary/WORKFLOW.md`、`docs/guide/workflow/`、`docs/glossary/DOMAIN.md`。

## Non-goals

- Session への input の値の渡し方のうち、`prompts` のファイル以外のもの。#2309 が変えないと決めた。
- Session の `lifetime` で会話を引き継ぐ範囲。#2292 が扱う。

# Requirements

## Sequence の辺

- R-001: Sequence は、常に children の先頭の子から始まる。開始する子を指定する書き方は無い。
- R-002: Sequence の子は、子の field `next` に書いた先へ進む。`next` は必須である。`next` に書けるのは、Node、`exit`、boolean の分岐、enum の分岐の 4 形である。
- R-003: 行き先を書く所（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）には、同じ Sequence の子の Node、どの Sequence と Fanout の子でもない Node、`exit` を書ける。別の Sequence か Fanout の子の Node は書けない。Lua は `exit` を `r.exit` と書く。`exit` へ進むと Sequence は終わり、その Sequence の Node は完了する。
- R-004: boolean の分岐は `{ check, pass, fail }` で書く。`check` の指す boolean が true なら `pass` へ進む。false か、値が無ければ `fail` へ進む。
- R-005: enum の分岐は `{ match, cases, default }` で書く。`match` の指す enum の値に合う case があれば、その case の行き先へ進む。どの case にも当たらないか、値が無ければ `default` へ進む。`default` は、case が enum の値を網羅していても必須である。
- R-006: `check` と `match` は、配線と同じ `<Node>.<field>` の形で書き、その子の Node の Artifact だけを指せる。`check` に書けるのは、boolean の field を 1 つ指す参照だけである。
- R-007: `loop_guard` は、Sequence の子の field として `max_iterations` と `on_exhausted` を書く。子の開始の回数が `max_iterations` に達していると、その子の代わりに `on_exhausted` の行き先へ進む。`loop_guard` は任意で、辺がループを作る Sequence でも書かなくてよい。
- R-042: どの Sequence と Fanout の子でもない Node を行き先にすると、進行はその Node を、その Sequence の中で動かす。その Node は children の要素を持たないので、`inputs`、`next`、`loop_guard` を持たない。その Node が完了すると Sequence は終わり、その Sequence の Node は完了する。行き先が、その Sequence 自身か、その Sequence を含む Sequence のときは、その Sequence の中で、行き先の Sequence がもう一度始まる。`loop_guard` の回数は Sequence の実行ごとに数えるので、中で始まった実行は 0 から数える。この繰り返しを止めるのは、`exit` へ進む分岐である。同じ Node を、複数の Sequence から行き先にできる。`each` を書いた Fanout の子の下にある Sequence からも、行き先にできる。
- R-044: 動かす子が 0 件の Fanout（`each` を書いた子しか無く、どの配列も空の Fanout）は、`approval: true` でなければ、Session も Command も人の承認も待たずに完了する。Session も Command も始まらないまま、この待たない完了が 1,000 回続いた後に、動かす子が 0 件の Fanout がもう 1 つ待たずに完了しようとすると、進行は失敗する。Session か Command が 1 つ始まると、回数は 0 に戻る。`approval: true` の Fanout は、承認を待って完了するので、この回数に数えない。`loop_guard` の無いループと、行き先による繰り返し（R-042）が、Session も Command も動かさずに回り続けるのを、サーバが止めるためである。この上限は定義の検査ではなく、こういうループを書いた定義は Error にならない。失敗した進行が始めた Node と完了は、保存されない。失敗の扱いは、進行のほかの失敗（`each` の指す値が配列でないとき など）と同じで、この変更で変えない。たとえば、進行のきっかけが Command の結果なら、その Command の Node が失敗になる。Session の提出なら、提出がエラーで拒まれ、Session は動いたまま残る。承認なら、承認がエラーで拒まれ、Node は承認待ちのまま残る。隔離した Fanout か Sequence の準備なら、その Node が失敗になる。

## children の要素

- R-008: YAML の `children` の要素は、カタログ参照の文字列と、カタログ参照に子の field を付けた map の 2 形式である。Node は `nodes` の直下に書く。子の field を 1 つも持たない map は、文字列の形と同じ意味になる。

## Fanout の要素ごとの子

- R-009: 要素ごとに子を動かす指定は、Fanout の子の field `each` に書く。`each` が指せるのは、Fanout 自身の input か、その field の配列だけである。`each` を書いた子は、配列の要素の数だけ動く。
- R-010: `each` を書いた子は、その回の要素を供給元 `item` で受け取る。Lua は `r.item` と書く。`item` は、`each` を書いた子の `inputs` にだけ書ける。
- R-011: 1 つの Fanout に、`each` を書いた子と書かない子を混ぜられる。`each` を書かない子は、1 回動く。Fanout の kind block に書くのは `children` だけである。
- R-012: Fanout の Artifact は、子の Artifact を、`each` の有無によらず子の名前をキーにして持つ。`each` を書いた子は、その下に、0 から始まる要素の番号をキーにして、回ごとの Artifact を並べる。値は `<fanout>.<子の名前>.<field>` と `<fanout>.<子の名前>.<要素の番号>.<field>` で引ける。Fanout 自身が `isolated: true` のときの予約キー `worktree`（R-015）は、子の名前のキーと同じ階層に入る。
- R-013: 子の input は、Sequence の子でも Fanout の子でも、`inputs` で配線する。input が 1 つなら `inputs` を省略できる例外は無い。

## Node の扱いと Command の設定

- R-014: 承認は、Node の共通 field `approval` で求める。Session、Command、Sequence、Fanout のどれにも書ける。値は `true` か `false` で、省略は `false` と同じである。`true` を書いた Node は、本来の完了条件を満たした後に承認を待ち、人が承認すると完了する。`false` の Node は、承認を待たずに完了する。
- R-015: 隔離は、Node の共通 field `isolated` で指定する。Session、Command、Sequence、Fanout のどれにも書ける。値は `true` か `false` で、省略は `false` と同じである。`true` を書いた Node は、今の `worktree: isolated` と同じく新しい worktree で動き、Artifact に予約キー `worktree` を持つ。`false` の Node は、親の worktree で動く。
- R-016: YAML の Command は kind block `command` を持ち、コマンドの文字列を `run` に、環境変数を `env` に、kind block の中で書く。`input`、`artifact`、`approval`、`isolated` は、kind block の外に書く。
- R-017: YAML と Lua は、同じものを同じ名前で書く。Lua は、辺と `loop_guard` を `r.child` の `next` と `loop_guard` に、要素ごとの指定を `r.child` の `each` に、コマンドの文字列を `r.command` の `run` に、YAML と同じ名前の table と値で書く。
- R-018: Lua は、決まった候補から選ぶ値を YAML と同じ値で書く。Session の `provider` は文字列 `"claude"` か `"codex"` で、`approval` と `isolated` は `true` か `false` である。

## 名前の規則

- R-019: Contract の property 名は、Contract 名と同じ識別子の規則に従う。field path の各段も同じ規則に従う。規則に合う property 名は、配線、`env`、`each`、`check`、`match` のどこからも同じ書き方で引ける。
- R-020: 次の語は、Node 名に使えない。kind の名前（`command`、`session`、`fanout`、`sequence`）、Node の共通 field の名前（`input`、`artifact`、`approval`、`isolated`）、`children` と children の要素の field の名前（`inputs`、`next`、`loop_guard`、`each`）、`exit`、`request`、`worktree`。`request` は、起動時の依頼文を指す供給元の名前で、配線の `request` は常に依頼文を指すので、今と同じく Node 名に使えない。`worktree` は、隔離した Node の Artifact の予約キーで、Sequence と Fanout の Artifact では子の名前と同じ階層に入るので、今と同じく Node 名に使えない。kind block の中と、`next`、`loop_guard`、`prompts` の中にだけ書く field の名前（`run`、`env`、`check`、`default`、`system` など）は、Node 名に使える。`request` と `item` は、input の名前に使えない。

## Session に渡すファイル

- R-021: Command の `run` と、`prompts` に書いたファイルの本文にある `{{ }}` は、値に置き換わらず、書いたとおりの文字列として渡る。Command は `env` で input の値を受け取る。
- R-022: Session は、渡すファイルを field `prompts` の `system` と `user` に書く。どちらもファイルのパスのリストで、複数書け、省略できる。Lua は `prompts = { system = { ... }, user = { ... } }` と書く。`system` も `user` も無い Session は誤りではなく、input の値と提出の手順だけが最初の指示として届く。
- R-023: `system` に書いたファイルの本文は、書いた順につながって、Claude の Session では system prompt の末尾に入り、Codex の Session では developer の役割の独立したメッセージとして入る。Codex には system prompt に文言を足す手段が無く、置き換えると組み込みの指示が消えるからである。会話を引き継いで provider を起動し直した Session でも、サーバは同じ本文を provider に渡す。
- R-024: `user` に書いたファイルの本文は、書いた順につながって、最初の指示の本文になる。最初の指示は、その本文、input の値、提出の手順の順で、`system` にだけ書いたファイルの本文を含まない。`user` に書いたファイルの本文は、会話を引き継いだ 2 回目以降の呼び出しの指示には入らない。
- R-025: facet という語は、定義の構文、Diagnostic の code と文言、proto、CLI の出力、画面の表示に無い。`prompts` に書いたパスの中のフォルダの名前（例: `facets/policies/coding.md`）は、この対象にしない。利用者が定義に書いた field の名前を写した Diagnostic の文言（例: `facets` を書いた定義の `unknown field 'facets'`）も、この対象にしない。
- R-026: Settings の Workflows の画面は、「表示」の切り替えを「定義」と「Prompts」にし、「Prompts」の種類の切り替えを `system` と `user` にする。定義の詳細の Session の行は、`system: <パス>` と `user: <パス>` を出す。ファイルの一覧、詳細（パス、種類、層、本文、Diagnostic）、参照元は残る。「外部エディタで開く」は、今と同じく、リポジトリの層と利用者の層のファイルにだけ出る。
- R-027: `releash workflow diagnostics` は、参照されたファイルごとの行を `prompt <system か user> <層>:<パス>` と出し、Diagnostic の対象を `prompt=<system か user>/<パス>` と出す。どの層にも無いファイルは、今と同じく、ファイルごとの行に出ず、Diagnostic の対象にだけ出る。

## 誤りの検出

- R-028: 次を書いた定義は、未知の field の Diagnostic になる。Sequence の `entry`、children の中の Node の定義、`rules`、Fanout の子の `next` と `loop_guard`、Fanout の kind block の `items`、Sequence の子の `each`、`completion`、`worktree`、YAML の Command の kind block の外の `env`、Lua の `r.command` の `command`、Sequence と Fanout の `artifact`、`facets`。
- R-029: 次を書いた定義は、必須の field が無い Diagnostic になる。`next` を書かない Sequence の子、`default` を書かない enum の分岐。
- R-030: 次を書いた定義は、値の形が違う Diagnostic になる。`check` に `and` か `or` の map、`each` に配列そのもの、`approval` と `isolated` に boolean 以外、YAML の Command の `command` に文字列、`provider` に候補に無い値。
- R-031: 次を書いた定義は、解決できない参照の Diagnostic になる。`check` と `match` に、その子の Node の Artifact 以外を指す参照。`each` に、Fanout 自身の input 以外を指す参照。`each` を書いていない子の `inputs` の `item`。行き先に、`nodes` に無い名前か、別の Sequence か Fanout の子の Node。参照の指す先の型が、書いた場所に合わない定義も、解決できない参照の Diagnostic になる。`check` の指す field が boolean でない定義、`match` の指す field が enum でない定義、`cases` のキーがその enum の値に無い定義、`each` の指す input の Contract が決める型が配列でない定義である。Contract を書いていない input を指す `each` の型は、確かめない。配線の供給元の型が、配線先の input の Contract と合うかも、`item` のほかは確かめない。
- R-032: 子が宣言した input に配線が無い定義は、配線の無い input の Diagnostic になる。`each` を書いた子にも例外は無い。どの Sequence と Fanout の子でもない行き先の Node は、配線を書く children の要素を持たないので、input を宣言すると、同じ Diagnostic になる。
- R-033: Contract 名、Contract の property 名、field path の各段が識別子の規則に合わない定義は、どの場所の名前でも、識別子の規則に合わない Diagnostic になる。R-020 の語を Node 名か input の名前に使った定義は、予約語を使った Diagnostic になる。
- R-034: この ISSUE で変えた構文の誤りを報告する Diagnostic は、R-028 から R-033 の種類と、R-036 の Lua の評価の誤りだけである。どれも Error で、Error のある定義は起動できない。R-028 から R-033 の同じ種類の誤りは、書いた構文によらず同じ code になる。`completion`、`rules`、`switch`、`items`、`facets` の構文ごとの専用の Diagnostic は無い。
- R-035: 今ある次の検査は残り、型、参照の解決、名前の規則のどれかの Diagnostic として Error になる。`main` から、children と行き先を辿って到達できない Node は、参照の解決の誤りになる。Sequence の先頭の子から `next` と `on_exhausted` を辿って届かない子と、`loop_guard` の無いループは、誤りにしない。1 未満の `max_iterations` は、値の形の誤りになる。同じ Sequence か Fanout に同じ Node を複数回置いた定義は、名前の規則の誤りになる。同じ Node を複数の Sequence か Fanout の子にした定義、`main` を子にした定義、children を通じて自分自身を含む Sequence か Fanout は、参照の解決の誤りになる。行き先を通じて自分自身を含む Sequence（`main` の中の子が `main` を行き先にした定義と、どの子でもない Sequence の中の子がその Sequence を行き先にした定義）は、誤りにしない。`prompts` に書いたパスの書き方の誤り（空、`./` か `../` で始まる、`/` で区切った要素のどれかが `..` である、絶対パス）は、値の形の誤りになる。書き方の合うパスのファイルがどの層にも無い定義は、参照の解決の誤りになる。builtin のファイルを知らせる Info の Diagnostic も残る。
- R-036: Lua で `r.all`、`r.any`、`r.next`、`r.when`、`r.switch`、`r.loop_guard`、`r.items`、`r.completion`、`r.worktree`、`r.provider` を使った定義は、Lua の評価の誤りになる。
- R-037: YAML と Lua で同じ誤りは、同じ `code`、`stage`、`message` の Diagnostic になる。
- R-038: 旧形式と互換の別名は受け付けない。削った書き方と名前を変える前の書き方は、新しい書き方として読まれず、R-028 から R-033 か R-036 の誤りになる。

## 変更前に開いた単独 Session

- R-043: 変更前に開いた、終わっていない単独 Session は、変更後も読み込める。Node の表と Workspace の一覧に、読み込めない実行の行ではなく Session の行として出る。利用者は、変更前と同じく、その Session の Terminal を開いて会話を続けられる。

## 定義と文書

- R-039: builtin の定義と正本の例は、変更後の構文で書かれ、`releash workflow diagnostics` が Error を報告しない。
- R-040: builtin の定義と正本の例は、今 `policy` に書いているファイルを `system` に、`knowledge` と `instruction` に書いているファイルをこの順で `user` に書く。それらのファイルの本文は `{{ }}` を使わず、input をパラメータ名で指す。
- R-041: `docs/glossary/WORKFLOW.md`、`docs/guide/workflow/`、`docs/glossary/DOMAIN.md` は、変更後の構文と語だけを説明する。

# Assumptions

- 利用者の層とリポジトリの層にある、変更前の書き方の定義は、利用者が書き換えるまで Error になり、起動できない。#2309 が、移行のための分岐や変換を足さないと決めた。
- 変更前に workflow 定義から始めた WorkflowExecution は、変更後に読み込めない実行木になる。サーバが開始のときに保存した定義が、変更前の形だからである。単独 Session の実行木は、この対象にしない（R-043）。読み込めない実行木の扱いは、#1914 の定め（`docs/specs/issues-1914/requirements.md` の R-002 から R-011）のままである。保存した定義を変更後の形に読み替える処理は足さない。

# Invariants

- Session への input の値の渡し方のうち、`prompts` のファイル以外のものは変えない。範囲は、最初の指示と、会話を引き継いだ呼び出しの指示の、input の値と提出の手順である。#2309 が決めた。
- ファイルを置くフォルダの名前は、ファイルの扱いに関わらない。範囲は、`prompts` に書くすべてのパスである。#2309 が決めた。
- 隔離した Node の Artifact の予約キー `worktree` を残す。範囲は、`isolated: true` を書いたすべての Node である。#2309 が決めた。
- `main` からの到達性、Node の重複と共有、包含の検査を削らない。範囲は、R-035 に挙げた検査の全部である。この開発の中で、人が、これらは型、参照の解決、名前の規則に含まれると決めた。

# Risks

- Claude の Session を対話で起動するときと、会話を引き継いで起動し直すときに、指定した文言が system prompt に入るかは、実際に起動しては確かめていない。確かめたのは、手元の `claude --help` の記述だけである。入らないと、R-023 を満たせない。
- Codex の Session に、指定した文言が developer の役割のメッセージとして届くかは、実際に起動しては確かめていない。確かめたのは、openai/codex の main のソースだけで、手元の codex-cli 0.180.0 が同じ動きをするかは確かめていない。届かないと、R-023 を満たせない。
- 動かす子が 0 件の Fanout の完了と次の開始は、1 つの呼び出しの中で続く。この繰り返しが 1,000 回続いても daemon のスタックが尽きないことは、確かめていない。尽きると、R-044 の上限に達する前に daemon が落ちる。
- 手元の `codex --help` は、`-c` を「Deprecated」と書いている。Codex が `-c` を無くすと、`developer_instructions` を渡す別の手段が要る。
