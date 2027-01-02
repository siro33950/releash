## B-001: builtin の YAML の定義の Session は全て auto である

GIVEN builtin の `development`、`simple`、`bugfix`、`review`、`review-fix` の YAML の定義がある
WHEN 5 本の定義を読む
THEN 5 本の Session は、全て `permission` が `auto` である

## B-002: builtin の Lua の定義の Session は全て auto である

GIVEN `workflows/lua/` に、builtin の `development`、`simple`、`bugfix`、`review`、`review-fix` の Lua の定義がある
WHEN Releash が 5 本の Lua の定義を評価して、workflow 定義を構築する
THEN 構築した workflow 定義の Session は、全て `permission` が `auto` である

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001、B-002 |
