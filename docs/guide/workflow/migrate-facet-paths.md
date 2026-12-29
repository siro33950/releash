# workflow 名とキーによる参照をファイル名とパスに移行する

この手順は、workflow 名を定義内の `name` で指定している場合や、Session に渡すファイルを `policy: reviewing` のようなキーで参照している場合に使います。
この手順が扱うのは、workflow 名とファイルの参照だけです。ほかの field は、[YAML リファレンス](./yaml.md) と [Lua リファレンス](./lua.md) の書き方に合わせて書き換えます。
[配置と定義の例](./common.md#配置と定義の例) では、YAML と Lua の両方で移行後のファイル構成を確認できます。

## 定義の変更

1. 起動に使う名前に合わせて、定義ファイルの名前を変更します。たとえば `review-diff` として起動する YAML のファイル名は `review-diff.yml` です。
2. 次の表に従って、workflow 名とファイルの参照を書き換えます。

| 形式 | 書き換える箇所 | 書き換えた後 |
| --- | --- | --- |
| YAML | 最上位の `name` と `builtin` | 行を消す |
| YAML | `facets` の `policy: reviewing` のようなキー | `prompts` の `system` に、`facets/policies/reviewing.md` のようなパスを書く。`knowledge` と `instruction` のキーは、この順で `prompts` の `user` にパスを書く。`facets` の欄は消す |
| Lua | `r.workflow{}` の `name` と `builtin` | 両方のフィールドを削除する |
| Lua | `local f = require("facets")` | 行を消す |
| Lua | `facets` の `f.policy.reporting` のような値 | `prompts` の `system` に、`"facets/policies/reporting.md"` のような文字列を書く。`knowledge` と `instruction` の値は、この順で `prompts` の `user` に文字列で書く。`facets` の項目は消す |

Node と Contract の `name`（`r.session{ name = ... }` など）は、そのまま残します。

## ファイルの配置

パスは、参照するファイルがある場所で決まります。

| ファイル | 書くパス |
| --- | --- |
| 利用者の層の `facets/policies/mine.md` | `facets/policies/mine.md` |
| 利用者の層の `policies/mine.md` | `policies/mine.md`。ファイルを動かす必要はない |
| builtin の `reviewing` | `facets/policies/reviewing.md`。builtin のファイルは `facets/policies/`、`facets/knowledge/`、`facets/instructions/` にある |

builtin のファイルを差し替えるために `policies/coding.md` を置いていた場合は、`facets/policies/coding.md` へ移します。builtin とパスが違うファイルは、builtin の代わりに使われません。

## 移行後の確認

`releash workflow diagnostics` を実行し、変更した定義にエラーがないことを確認します。
一覧から workflow を選び、詳細で定義と `prompts` のファイルの参照先を確認してから起動します。
