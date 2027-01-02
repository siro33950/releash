---
description: Node に値を渡すとき、前の Node の Artifact や Sequence と Fanout の中の値を参照するときに読む。
---

# 値の受け渡し

Node が受け取る値は、その Node の `input` に宣言します。
値の出どころは、その Node を子に置く要素の `inputs` に書きます。
この受け渡しを **配線** と呼びます。

```yaml
nodes:
  main:
    sequence:
      children:
        - review_all:
            next: judge
        - judge:
            inputs:
              reviews: review_all
            next: exit
  judge:
    command:
      run: "printf '%s' \"$REVIEWS\" | jq '{all_lgtm: all(.[].lgtm)}'"
      env:
        REVIEWS: reviews
    input:
      - reviews: review_verdicts
    artifact: judge_result
```

Session に渡すファイルの本文と Command の `env` は、パラメータ名だけを参照します。
供給元の Node 名は、配線にだけ書きます。
そのため、同じ Node を別の親に置いても、Node の宣言は変わりません。

## input を宣言する

| 要素 | 意味 |
| --- | --- |
| `- <名前>` | 型なしのパラメータ |
| `- <名前>: <Contract 名>` | 型付きのパラメータ |

```lua
local task = r.input("task")
local result = r.input("result", summary)
```

型付きのパラメータでは、参照する field があるかを、定義を読み込むときに検査します（[field path](#field-path)）。

## 供給元

`inputs` には、`<パラメータ名>: <供給元>` を書きます。

| 供給元 | 書ける要素 | 値 |
| --- | --- | --- |
| `request` | すべて | 起動時に入力した依頼文（string）。field は無い |
| `<兄弟の Node>` | Sequence の子 | 同じ Sequence の兄弟の Node の Artifact |
| `<兄弟の Node>.<field>...` | Sequence の子 | その Artifact の field |
| `<親のパラメータ>`、`<親のパラメータ>.<field>...` | すべて | 親の Sequence か Fanout 自身の input |
| `item`、`item.<field>...` | `each` を書いた Fanout の子 | その回の要素（[並列](./fanout.md)） |

Lua では、`r.request`、Node の値、`r.input` の値、`r.item` と、それらから `.` で辿った値を渡します。

- Fanout の子は並列に動くので、兄弟の Artifact を受け取れません。外の値は、親の input を経由して一段ずつ渡します。
- 子が宣言した input は、すべて `inputs` で配線します。配線の無い input があると `WFR002` です。input が 1 つだけの子にも、`each` を書いた子にも、例外はありません。
- 配線先は、子が宣言した input でなければなりません。宣言していない名前は `WFR001` です。
- 同じ名前が、兄弟の Node と親のパラメータの両方にあると、どちらか決まらないので `WFR001` です。
- その子自身の Artifact を供給元にした配線は、`WFR001` です。
- 供給元にする Node は、Artifact を持つ Node に限ります。Artifact を持たない Session（`artifact` を宣言せず、`isolated: true` でもない Session）は、供給元にできません。
- `request` と `item` は供給元の名前なので、パラメータ名に使えません（`WFN002`）。

## Sequence と Fanout の中を参照する

Sequence と Fanout の Artifact は、子の名前をキーにした object です（[Artifact と Contract](./artifacts.md)）。
そのため、子の値を `.` で辿って参照できます。

| 参照 | 指す値 |
| --- | --- |
| `<Sequence>.<子>.<field>` | Sequence の子の Artifact の field |
| `<Fanout>.<子>.<field>` | Fanout の、`each` を書かない子の Artifact の field |
| `<Fanout>.<子>.<要素の番号>.<field>` | Fanout の、`each` を書いた子の、その回の Artifact の field |
| `<Sequence>.<Fanout>.<子>.<field>` | 入れ子にした Fanout の子の Artifact の field |

たとえば、Sequence `outer_seq` の子に Fanout `parallel_checks` があり、その子 `check_a` が field `passed` を持つ Artifact を残す場合、`outer_seq.parallel_checks.check_a.passed` で参照できます。
Fanout 全体を渡す場合は、field を付けずに `results: full_review_fanout` のように書きます。

- 辿る各段の子は、Artifact を持つ Node に限ります。
- 要素の番号は、`0` から始まる 10 進の表記だけを解決します。`007`、`+1`、`1.0`、前後に空白を含む番号は解決しません。読み込むときには、実行時に決まる要素の数による番号の上限を検査しません。
- Lua では、要素の番号を `fan.fix_one["0"].ok` のように添字で書きます。

## field path

配線、Command の `env`、`each`、分岐の `check` と `match` で、値を `.` で辿る書き方を **field path** と呼びます。
規則は、書く場所によらず同じです。

- 各段は、[名前](../reference/workflow-language.md#名前) の規則に従います。合わない段は `WFN001` です。
- 前後に空白を含められません。段の数に上限はありません。
- 起点に Contract がある参照は、読み込むときに、各段を object の `properties` に沿って解決します。無い field と、object でない値から field を引く段は `WFR001` です。
- 途中の object の field は、`required` でなくてかまいません。
- array の要素の Contract を経由して、次の段を解決しません。
- 型なしのパラメータを起点にした field path は、読み込むときに検査しません。実行時に、その値を各段に沿って引きます。
- 末端の型は、`check`、`match`、`each` と、`item` を受ける型付きの input で確かめます。配線の供給元の型が配線先の input の Contract と合うかは、`item` のほかは確かめません。

比較、計算、配列の集約の式は書けません。
値を加工する場合は、Command か Session の Artifact として作ります。
