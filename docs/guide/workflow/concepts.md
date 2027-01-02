# Workflow の概念

この文書は、Releash の workflow を書く人に向けて、定義に書く要素がそれぞれ何を意味し、実行時にどう振る舞うかを説明します。書き方は [YAML リファレンス](./yaml.md) と [Lua リファレンス](./lua.md)、両方に共通する規則と一覧は [共通リファレンス](./common.md) を参照してください。

## workflow

workflow は、AI agent の作業と shell command を組み合わせた手順の定義です。

- 定義は YAML か Lua で書き、ファイルとして置きます。拡張子を除いたファイル名が workflow の名前になります。YAML と Lua は同じ定義になり、どちらで書いても実行時の振る舞いは変わりません。
- 定義は、手順の部品である Node の集まりです。実行は `main` という名前の Node から始まります。
- 定義は、worktree を選んで起動したときに実行されます。起動時には依頼文（request）を入力でき、定義の中から参照できます。
- 定義に誤りがあると Diagnostic が出ます。`error` の Diagnostic が一つでもある定義は起動できません。

## Node

Node には4つの種類があります。

| 種類 | 何をするか | いつ完了するか | Artifact |
| --- | --- | --- | --- |
| Session | provider CLI（claude / codex）を起動し、agent に作業させる | agent が成果を提出し、応答を終えたとき | 宣言した Contract の object |
| Command | shell command を一度実行する | command が終了したとき | 標準の結果 field と、宣言した Contract の object |
| Sequence | 子の Node を順番に実行する | 最後まで進んだとき | 通った子の Artifact を集めた object |
| Fanout | 子の Node を並列に実行する | すべての子が終わったとき | 子の Artifact を集めた object |

- Sequence と Fanout の子には、4種類どれでも置けます。Sequence の中に Fanout を置くように、入れ子にできます。
- 同じ Node を複数の Sequence や Fanout の子にできます。呼び出すたびに、その置き場所の `children` の要素に書いた指定に従って動きます。親ごとに、その親が呼び出した子の Artifact を集めます。

## Artifact

Artifact は、Node が完了したときに残す JSON object です。後続の Node はこれを input として受け取り、分岐の条件にも使います。

### Session の Artifact

Session に Contract を宣言すると、agent はその Contract に合う JSON を提出しなければ完了できません。

```json
{ "title": "ログイン画面を直す", "steps": ["原因を調べる", "修正する"], "risk": "low" }
```

Contract を宣言しない Session は Artifact を持ちません。ただし、別の worktree に隔離した場合は `worktree` だけを持つ Artifact になります。

### Command の Artifact

Command の Artifact には、宣言しなくても次の field が入ります。

| field | 型 | 内容 |
| --- | --- | --- |
| `ok` | boolean | 終了コードが 0 で、Contract を宣言した場合は stdout がそれに合ったときに true |
| `exit_code` | integer | 終了コード |
| `stdout` | string | 標準出力。100KB を超えると切り詰めて `... (truncated)` を付ける |
| `stderr` | string | 標準エラー出力。切り詰めは `stdout` と同じ |
| `duration` | integer | 実行時間（ミリ秒） |

Command に Contract を宣言すると、stdout 全体を JSON として読み、Contract に合えばその field を上の field と同じ object に加えます。

```json
{ "count": 3, "ok": true, "exit_code": 0, "stdout": "{\"count\": 3}", "stderr": "", "duration": 12 }
```

- 終了コードが 0 以外、または stdout が Contract に合わない場合、Command は `ok: false` で完了します。Node の失敗にはなりません。
- command を起動できなかった場合は、新しい attempt で最大 4 回、自動で起動し直します。使い切った Node は実行中のまま、プロセス無しで利用者の Retry を待ちます。

### Sequence の Artifact

Sequence の Artifact は、通った子の Artifact を、子の名前をキーにして集めた object です。

```json
{ "make_plan": { "title": "...", "steps": ["..."], "risk": "low" }, "count_steps": { "count": 3, "ok": true, "exit_code": 0, "stdout": "...", "stderr": "", "duration": 12 } }
```

- 通らなかった子と、Artifact を持たない子はキーに現れません。
- ループで同じ子を何度も通った場合は、最後の Artifact が残ります。

### Fanout の Artifact

Fanout の Artifact は、子の Artifact を、子の名前をキーにして集めた object です。

```json
{ "lint": { "ok": true, "exit_code": 0, "stdout": "", "stderr": "", "duration": 900 }, "test": { "ok": false, "exit_code": 1, "stdout": "", "stderr": "...", "duration": 4200 } }
```

- 配列の要素ごとに動かす子のキーの値は、0 から始まる要素の番号をキーにして、回ごとの Artifact を集めた object です。

```json
{ "review_one": { "0": { "approved": true }, "1": { "approved": false } } }
```

- Artifact を持たない子のキーは残り、値が `null` になります。
- 配列が空で一度も動かなかった子のキーの値は、空の object になります。

## Contract

Contract は Artifact と input の型です。JSON の object・array・string・boolean・integer・number を、必須の field と string の列挙値付きで表します。

- Session と Command の Artifact の Contract は object にします。
- 分岐の条件に使う field は、Contract に宣言します。必須の field でなくてもかまいません。
- `worktree` と、Command の標準の結果 field（`ok` など）は Releash が加える field なので、Contract に宣言できません。

## input と配線

Node は、受け取るパラメータを input として宣言します。値は、その Node を子に持つ Sequence / Fanout の側で、どこから渡すかを配線します。

- Session に渡すファイルの本文と、Command の環境変数の指定は、パラメータ名だけを参照します。値の出どころは配線にだけ書きます。同じ Node を別の場所で使っても、これらを変える必要はありません。
- input には型を付けられます。型を付けると、渡す値と参照する field が、定義を読み込むときに検査されます。

配線で値の出どころにできるもの（供給元）は次のとおりです。

| 供給元 | 値 |
| --- | --- |
| request | 起動時に入力した依頼文（string） |
| 兄弟の Node | 同じ Sequence の中で先に実行された Node の Artifact |
| 兄弟の Node の field | その Artifact の field。`.` で区切って何段でも辿れる |
| 親のパラメータ | 親の Sequence / Fanout 自身が受け取った input |
| item | その回の要素（配列の要素ごとに動かす Fanout の子だけ） |

- Fanout の子は並列に動くので、兄弟の Artifact を受け取れません。外の値は親の input を経由して渡します。
- Sequence や Fanout の Artifact の中も、`<Sequence>.<子>.<field>` や `<Fanout>.<子>.<field>` のように辿れます。配列の要素ごとに動かす子の Artifact は、`<Fanout>.<子>.<要素の番号>.<field>` で辿ります。

## 進行と分岐

Sequence は、先頭の子から始まり、子ごとに書いた行き先へ進みます。

- 子ごとに、次にどこへ進むかを必ず書きます。並べた順に次の子へ進む場合も、行き先を書きます。
- 行き先には、同じ Sequence の子か、Sequence の終了（`exit`）を指定します。

| 指定 | 振る舞い |
| --- | --- |
| 無条件 | 常に指定した Node へ進む |
| 真偽 | その子の Artifact の boolean field が true なら一方、false ならもう一方へ進む |
| 列挙 | その子の Artifact の string field の値ごとに進む先を決める。どの値にも当たらないときの行き先も書く |
| 回数制限 | この子へ進もうとしたとき、すでに上限の回数だけ実行していたら、代わりに指定した行き先へ進む |
| 終了 | Sequence を終える |

- 条件に使う field が Artifact に無い場合、真偽の条件は false のときの行き先へ進みます。列挙の条件は、どの値にも当たらないときの行き先へ進みます。
- 前の子へ戻ってループを作る場合は、ループの中の子に回数制限を書けます。回数制限は任意です。
- 比較や計算の式は書けません。分岐に使う boolean や列挙値は、Session か Command の Artifact として作ります。

## 並列

Fanout は、子を並列に実行します。

- 子を並べるだけの場合、並べた Node がそれぞれ一度ずつ動きます。
- 子に配列を指定すると、その子は要素の数だけ動き、各要素を input に受け取ります。配列には、Fanout 自身が受け取った input か、その field を指定します。
- 一つの Fanout に、一度だけ動く子と、要素ごとに動く子を混ぜられます。

## 完了

Node の完了条件は種類ごとに決まっています（[Node](#node) の表）。Session の完了は次のとおりです。

- agent は、作業を終えたら提出コマンドを実行して成果を提出し、応答を終えます。この2つが揃うと Session は完了します。順番は問いません。
- 提出コマンドの使い方は、Releash が agent への指示の末尾に書き加えます。定義や Session に渡すファイルに書く必要はありません。
- Contract を宣言した Session では、Contract に合う成果を含む提出だけが受け付けられます。

完了には、承認を加えられます。

### 承認

Sequence や Fanout の子の要素に `approval: true` を書くと、その呼び出しは完了条件を満たした後に承認を待ち、人が承認すると完了します。4 種類のどの Node を置く場合も指定できます。

## 起動の失敗と利用者の操作

Session / Command の起動に失敗すると、1、2、4、8 秒の間隔で最大 4 回、新しい attempt を作って起動し直します。使い切った Node は実行中のまま利用者の操作を待ちます。プロセスが居るかは Node の状態とは別に表示され、プロセスが居ない Node は介入待ちとして分類されます。Session の異常終了も Node の失敗状態にはしません。

Command が 0 以外で終了した場合は、`ok: false` の Artifact を出して完了します。次の操作は workflow 定義の分岐で決めます。

| 操作 | 対象と振る舞い |
| --- | --- |
| アーカイブ | 実行木を一覧から History に移す。Session や Command のプロセスがあれば、確認してから止める。アーカイブ中は次の Node へ進まない |
| 復元 | History から実行木を一覧に戻す。アーカイブで止まった Session は、復元後に Node の表の行から Terminal を開くと、サーバが同じ会話で再開する |
| Terminal を開く | プロセスがない Session では、サーバが同じ会話でプロセスを起こす。完了した Node でも会話を再開できる。会話の記録か作業場所がなければ、実行中の実行木の未完了 Node に限り、新しい attempt で最初の指示を送る。親や実行木の worktree が必要な場合は、そのフォルダを戻してから開く |
| Retry | プロセスがない未完了の Command Node と、今回の呼び出しで Session を用意も引き継ぎもしておらず、プロセスもない未完了の Session Node を、新しい attempt で起動する。実行 worktree のフォルダが必要。専用の隔離 worktree を持つ Session は、そのフォルダがなくても Retry できる |
| Approve | 承認待ちの Node を完了させる |

サーバは同じ会話を再開するとき、会話の続きを促す指示を自動では送りません。
Submit と provider Stop の片方だけ届いていることは Retry の理由になりません。

## worktree

実行は起動時に選んだ worktree で始まります。Sequence や Fanout の子の要素に `isolated: true` を書くと、その呼び出し専用の worktree を作れます。

| 指定 | 振る舞い |
| --- | --- |
| 隔離しない（既定） | 親の Node と同じ worktree で動く |
| 隔離する | 実行のたびに、親の worktree の HEAD から新しい branch と worktree を作って動く |

- 隔離した Node の Artifact には、`worktree` として `branch` と `path` が入ります。後続の Node はこれを参照できます。
- Sequence や Fanout の呼び出しを隔離すると、その子も同じ worktree で動きます。子の要素にも `isolated: true` を書くと、その worktree から子の呼び出しごとに新しい worktree を作ります。
- 隔離した worktree の成果を元の worktree へ統合する処理は、Releash は行いません。worktree と branch も削除しません。統合は人か後続の Node が git で行います。

## Session に渡すファイルと指示

Session の agent に渡す文章は、Markdown のファイルに書きます。定義からは、ファイルのパスで参照します。ファイルの扱いは、Session のどちらの欄にパスを書いたかで決まります。

| 欄 | 本文の扱い | 一つの Session に書ける数 |
| --- | --- | --- |
| system | 最初の指示とは別に provider へ渡す | 複数 |
| user | 最初の指示の本文にする | 複数 |

Session を起動すると、次の順に空行で区切って連結した一つの文章が、最初の指示として agent に渡ります。

1. user のファイルの本文（書いた順）
2. input の値（パラメータごとの見出しと JSON）
3. 提出する成果の形の説明（Contract を宣言した場合）
4. 提出コマンドの使い方

- 2 以降は Releash が書き加えます。
- system のファイルの本文は、書いた順に空行で区切って連結し、最初の指示とは別に provider へ渡します。Claude では system prompt の末尾に足し、Codex では developer の役割のメッセージにします。会話を引き継いで provider を起動し直すときも渡します。
- ファイルの本文は、書いたとおりに渡ります。本文は input をパラメータ名で指し、値は 2 として渡ります。
- どちらの欄も書かない Session には、2 以降だけが渡ります。

## 次に読むもの

- [YAML リファレンス](./yaml.md)
- [Lua リファレンス](./lua.md)
- [共通リファレンス](./common.md): 置き場所、名前の規則、Diagnostic のコード、Lua 補完ファイル
