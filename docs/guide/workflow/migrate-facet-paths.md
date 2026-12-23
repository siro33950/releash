# workflow 名と facet の参照をファイル名とパスに移行する

この手順は、workflow 名を定義内の `name` で指定している場合や、facet をキーで参照している場合に使います。
[配置と定義の例](./common.md#配置と定義の例) では、YAML と Lua の両方で移行後のファイル構成を確認できます。

## 定義の変更

1. 起動に使う名前に合わせて、定義ファイルの名前を変更します。たとえば `review-diff` として起動する YAML のファイル名は `review-diff.yml` です。
2. 次の表に従って、workflow 名と facet の参照を書き換えます。

| 形式 | 書き換える箇所 | 書き換えた後 |
| --- | --- | --- |
| YAML | 最上位の `name` と `builtin` | 行を消す |
| YAML | `policy: reviewing` のようなキー | `policy: facets/policies/reviewing.md` のようなパス。`knowledge` と `instruction` も同じ |
| Lua | `r.workflow{}` の `name` と `builtin` | 両方のフィールドを削除する |
| Lua | `local f = require("facets")` | 行を消す |
| Lua | `f.policy.reporting` のような値 | `"facets/policies/reporting.md"` のような文字列。`knowledge` は文字列のリスト |

Node と Contract の `name`（`r.session{ name = ... }` など）は、そのまま残します。

## facet の配置

パスは、参照する facet のファイルがある場所で決まります。

| facet のファイル | 書くパス |
| --- | --- |
| workflows ディレクトリの `facets/policies/mine.md` | `facets/policies/mine.md` |
| workflows ディレクトリの `policies/mine.md` | `policies/mine.md`。ファイルを動かす必要はない |
| builtin の policy `reviewing` | `facets/policies/reviewing.md`。builtin の facet は `facets/policies/`、`facets/knowledge/`、`facets/instructions/` にある |

builtin の facet を差し替えるために `policies/coding.md` を置いていた場合は、`facets/policies/coding.md` へ移します。builtin とパスが違うファイルは、builtin の代わりに使われません。

## 移行後の確認

`releash workflow diagnostics` を実行し、変更した定義にエラーがないことを確認します。
一覧から workflow を選び、詳細で定義と facet の参照先を確認してから起動します。
