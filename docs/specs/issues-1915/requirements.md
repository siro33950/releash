# Context

- 入力文書は [#1915「[03] workflow 定義を ID で識別する」](https://github.com/siro33950/releash/issues/1915) である。
- #1915 は、マイルストーン #91 の方針 14 と 15 を実現する。マイルストーン #91 の [04]（#1916、Session の会話の再利用）は、定義ごとに会話を持たせる。#1915 は、その前に入れる。
- #1915 は、#1914（[01]）と #2173（[02]）の後に入れる。どちらも main に入っている。
- 過去の記録との互換は持たない。古い形式を今の形式へ読み替える処理は作らない。これはマイルストーン #91 の方針 20 である。
- この文書の「定義」は、workflow 定義の中の Node 1 つの定義（NodeDefinition）を指す。workflow 全体の定義は「workflow 定義」と呼ぶ。
- この文書の「ID」は、定義 1 つを識別する値を指す。実行木の id と、Node の実行（NodeExecution）の id は、別のものである。
- ID の付け方と使い方は、#1915 の「対応案」にある。#1915 は、ID を画面や CLI に出すことを定めていない。この文書の Requirements は、表示名と Artifact の取得で観測できる結果を定める。
- この文書の「item の位置」は、Fanout の `items` の中での要素の順番を指す。0 から始まる。
- この文書の「表示名」は、Releash が Node に付ける名前を指す。利用者が Session の行に付けた名前は、表示名とは別のものである。
- 無名インライン Node は、今も `<合成子名>#<index>` の内部名を持つ。`docs/glossary/WORKFLOW.md` の「children の4形式」が定めている。この内部名は、workflow 定義に付いている名前であり、item の位置を表すものではない。
- この文書の「変更の前の版で開始した実行木」は、#1915 が「ID を持たない過去の実行」と書いているものである。
- 「読み込めない実行木」と「読み込めない実行の行」は、`docs/specs/issues-1914/requirements.md` が定めた語である。

# Outcome

対象者は、workflow 定義を書いて動かす利用者である。

現在は、`items` のある Fanout の下の Node が、どの item の実行でも同じ名前で出る。
利用者は、Node の表でどの行がどの item の実行かを名前から見分けられない。
利用者は、CLI で item を選んで Artifact を取得することもできない。

変更後も、利用者は、今までどおり名前で workflow 定義を書く。
`items` のある Fanout の下の Node は、item ごとに、表示名 `<名前>#<item の位置>` で出る。
利用者は、表示名を指定して、item ごとの Artifact を CLI で取得できる。

# Current Behavior

2026-12-04 に、main の 272f11512 のコードを読んで確認した。
サーバとアプリを起動して再現することはしていない。
この節に書いた画面の表示とエラーの文は、コードから読み取ったものである。
#1915 の「現状」が挙げる項目のコードの位置は、#1915 にある。

## Node の名前の表示

- Node の表の行は、workflow 定義に付いている Node 名を出す。Session の行は、利用者が付けた名前があれば、その名前を出す。
- 利用者が名前を付けなかった無名インライン Node は、`<合成子名>#<index>` の名前で出る。
- `items` のある Fanout の下の Node は、item の数だけ、同じ名前の行として並ぶ。行の名前は、item の位置を含まない。
- Fanout が Sequence の辺で再び実行されると、2 回目の実行の下の Node も、1 回目と同じ名前で出る。
- 画面と CLI に、定義の ID に当たるものは出ない。

## `releash workflow output get`

- `--node` は Node 名を受け取る。
- 実行木の workflow 定義に無い Node 名を渡すと、コマンドは失敗する。エラーの文は「node '<Node 名>' is not defined in workflow execution '<実行木の id>'」である。
- コマンドは、実行木の中から、その Node 名を持つ最後の Artifact を返す。
- `items` のある Fanout の下の Node の名前を渡すと、最後に Artifact を出した item のものが返る。利用者が item を選ぶ手段は無い。

## 過去の実行

- 今の版のサーバが読み込めない実行木は、属する worktree の Node の表と Workspace の一覧に、読み込めない実行の行として出る。#1914 が入れた挙動である。

## 再現手順

コードから読み取った手順である。
実行はしていない。
そのため、実際の出力は得ていない。

1. `items` に 2 件の要素を持つ Fanout と、その child として Artifact を提出する Session の Node `review_one` を持つ workflow を開始する。
2. Node の表を見る。
3. 2 つの `review_one` の Session が提出した後に、次のコマンドを実行する。

```sh
releash workflow output get <実行木の id> --node review_one
```

コードからは、手順 2 で `review_one` という名前の行が 2 つ並ぶと読める。
手順 3 では、後から提出した Session の Artifact が返ると読める。

## 確認していないこと

- この節の挙動を、サーバとアプリを起動して画面とコマンドで見ること。

# Scope / Non-goals

## Scope

- `items` のある Fanout の下の Node の表示名。
- `releash workflow output get` の `--node` が受け付ける名前と、返す Artifact。
- 変更の前の版で開始した実行木の扱い。
- `docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` への規則の記載。

## Non-goals

- 無名インライン Node の内部名 `<合成子名>#<index>` の変更。
- workflow 定義の書き方の変更。利用者は、今までどおり、Node、配線、`rules`、Artifact の参照を名前で書く。
- 変更の前の版で開始した実行木を、今の形式へ読み替えること。
- Session の会話を、同じ定義の呼び出しの間で再利用すること。#1916 が行う。
- delegate の廃止。#1917 が行う。

# Requirements

- R-001: 既存の workflow 定義（builtin と `workflows/examples/` の例）は、書き換えなしで読み込める。
- R-002: 名前で書いた既存の workflow 定義を実行したとき、実行の進み方と Artifact は、変更の前と変わらない。配線、`rules`、`loop_guard` の上限、Sequence と Fanout の Artifact のキーを含む。
- R-003: `items` のある Fanout の下の Node は、item ごとに、表示名 `<名前>#<item の位置>` で Node の表に出る。Fanout の直下の Node、その下の Sequence の中の Node、入れ子の Fanout とその下の Node が、同じ規則の表示名で出る。入れ子の Fanout の下の Node は、外側の Fanout による表示名を名前として、内側の item の位置を後ろに重ねる。外側の item の位置が 1、内側の item の位置が 0 の Node `task` の表示名は、`task#1#0` である。利用者が名前を付けた Session の行は、今と同じく、利用者が付けた名前で出る。その Session の Artifact は、表示名を指定して取得できる。
- R-004: Fanout が再び実行されたときも、その下の Node は、item ごとに、表示名 `<名前>#<item の位置>` で Node の表に出る。表示名は、Fanout の何回目の実行かを含まない。
- R-006: `releash workflow output get` の `--node` は、表示名を受け付ける。コマンドは、その表示名の Node の Artifact を返す。`items` のある Fanout の下に無い Node の表示名は、workflow 定義に付いている名前である。
- R-007: 同じ表示名の Node が実行木に複数あるとき、`releash workflow output get` は、今と同じく、その表示名を持つ最後の Artifact を返す。
- R-008: 変更の前の版で開始した実行木は、読み込めない実行木になる。アーカイブされていないものは、属する worktree の Node の表に、読み込めない実行の行として出る。

# Assumptions

なし

# Invariants

なし

# Risks

なし
