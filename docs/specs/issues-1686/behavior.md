## B-001: 3 つの層にある同じ名前の定義

GIVEN 信用したリポジトリの worktree の `.releash/`、利用者の層、builtin のそれぞれの直下に、誤りの無い `simple.yml` がある
WHEN 利用者が、その worktree を対象に、`simple` の詳細を開き、`simple` を起動する
THEN 詳細は、`.releash/` の `simple.yml` の定義を示す
AND `.releash/` の `simple.yml` の定義で実行が始まる

## B-002: リポジトリの層に無い名前の定義

GIVEN 信用したリポジトリの worktree の `.releash/` に `simple` の定義が無い
AND 利用者の層と builtin のそれぞれの直下に、誤りの無い `simple.yml` がある
WHEN 利用者が、その worktree を対象に、`simple` を起動する
THEN 利用者の層の `simple.yml` の定義で実行が始まる

## B-003: 近い層の、誤りのある定義

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、誤りのある `simple.yml` がある
AND 利用者の層の直下に、誤りの無い `simple.yml` がある
WHEN 利用者が、その worktree を対象に、`simple` を起動する
THEN 起動は、`.releash/` の `simple.yml` の誤りを示して失敗する
AND 利用者の層と builtin の `simple` の定義で実行は始まらない

## B-004: リポジトリの層の中の、同じ名前の定義

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`foo.yml` と `foo.lua` がある
WHEN 利用者が、その worktree を対象に診断し、`foo` を起動する
THEN 診断は、2 つのファイルのそれぞれに `WFS006` の Error の Diagnostic を出す
AND `foo` は起動できない

## B-005: 3 つの層にある同じパスの facet

GIVEN 信用したリポジトリの worktree の `.releash/`、利用者の層、builtin のそれぞれに、本文の違う `facets/policies/coding.md` がある
AND 利用者の層の定義 `uses-coding.yml` の Session が、`facets/policies/coding.md` を参照する
WHEN 利用者が、その worktree を対象に、`uses-coding` を起動する
THEN その Session が受け取る最初の指示は、`.releash/` の `facets/policies/coding.md` の本文を含む

## B-006: builtin の定義が参照する facet の差し替え

GIVEN builtin の定義 `simple` が参照する facet と同じパスのファイルが、信用したリポジトリの worktree の `.releash/` にある
AND 同じパスのファイルが、利用者の層に無い
WHEN 利用者が、その worktree を対象に、`simple` を起動する
THEN その facet を使う Session が受け取る最初の指示は、`.releash/` のファイルの本文を含む

## B-007: 別の層にある部品

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`require("parts.helper")` を書いた誤りの無い `flow.lua` がある
AND `parts/helper.lua` が、利用者の層にあり、`.releash/` に無い
WHEN 利用者が、その worktree を対象に、`flow` を起動する
THEN 利用者の層の `parts/helper.lua` を使った定義で実行が始まる

## B-008: 複数の層にある同じ名前の部品

GIVEN 利用者の層の直下に、`require("parts.helper")` を書いた誤りの無い `flow.lua` がある
AND 中身の違う `parts/helper.lua` が、信用したリポジトリの worktree の `.releash/` と利用者の層の両方にある
WHEN 利用者が、その worktree を対象に、`flow` の詳細を開く
THEN 詳細は、`.releash/` の `parts/helper.lua` を使った定義の Node を示す

## B-009: builtin にだけある部品

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、builtin にだけある部品を `require` する誤りの無い `flow.lua` がある
WHEN 利用者が、その worktree を対象に診断する
THEN `flow` に Error の Diagnostic が出ない

## B-010: サブフォルダと、名前が `.` で始まるフォルダ

GIVEN 信用したリポジトリの worktree の `.releash/` に、`parts/other.yml` と `.hidden/secret.yml` がある
AND 利用者の層に、`.types/releash.lua` と、`require(".types.releash")` を書いた `uses-types.lua` がある
WHEN 利用者が、その worktree を対象に、一覧を開き、診断する
THEN 一覧に `other`、`secret`、`releash` は出ない
AND `uses-types` に、`require` の誤り（`WFS011`）の Error の Diagnostic が出る

## B-011: worktree ごとに違う定義

GIVEN 信用したリポジトリに、worktree X と worktree Y がある
AND X の `.releash/` の直下に `only-x.yml` があり、Y の `.releash/` の直下に `only-y.yml` がある
WHEN 利用者が、X と Y のそれぞれを対象に、一覧と起動メニューを開く
THEN X を対象にした一覧と起動メニューに `only-x` が出て、`only-y` は出ない
AND Y を対象にした一覧と起動メニューに `only-y` が出て、`only-x` は出ない

## B-012: 同じ worktree での一致

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、誤りのある `broken.yml` がある
WHEN 利用者が、その worktree を対象に、一覧と詳細を開き、設定画面と `releash workflow diagnostics --worktree` で診断し、`broken` を起動する
THEN 一覧、詳細、2 つの診断は、`broken` のファイルとして、`.releash/` の `broken.yml` を示す
AND 詳細、2 つの診断、起動の失敗が示す Diagnostic の `code` と `message` は一致する

## B-013: ファイルの変更への追従

GIVEN 利用者が、設定画面で、信用したリポジトリの worktree を選んで、一覧を開いている
WHEN 利用者が、その worktree の `.releash/` の直下に、誤りの無い `added.yml` を置く
THEN 一覧に `added` が出る
AND その worktree の起動メニューに `added` が出る

## B-014: ブランチの切り替えへの追従

GIVEN 信用したリポジトリの worktree で、今のブランチの `.releash/` に `on-a.yml` があり、別のブランチの `.releash/` に `on-b.yml` がある
AND 利用者が、設定画面でその worktree を選んで、一覧を開いている
WHEN 利用者が、その worktree を別のブランチに切り替える
THEN 一覧に `on-b` が出て、`on-a` は出なくなる

## B-015: 隠れた定義の表示

GIVEN 信用したリポジトリの worktree の `.releash/`、利用者の層、builtin のそれぞれの直下に、`simple.yml` がある
WHEN 利用者が、その worktree を対象に、一覧を開き、診断する
THEN 一覧と診断の結果は、使われる `simple` の層として、リポジトリの層とそのファイルを示す
AND 一覧と診断の結果は、利用者の層の `simple` と builtin の `simple` のそれぞれを、隠れた定義として、その層とファイルとともに示す
AND 隠れた定義のそれぞれについて、優先された定義の層とファイルを示す

## B-016: 隠れた facet の表示

GIVEN 信用したリポジトリの worktree の `.releash/` と利用者の層の両方に、`facets/policies/coding.md` がある
AND その worktree で使われる定義が、`facets/policies/coding.md` を参照する
WHEN 利用者が、その worktree を対象に、facet の一覧を開き、診断する
THEN 一覧と診断の結果は、使われる facet の層として、リポジトリの層とそのファイルを示す
AND 一覧と診断の結果は、利用者の層のファイルを、隠れた facet として、その層とともに示す

## B-017: リポジトリの層と利用者の層のファイルを外部エディタで開く

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に `in-repo.yml` があり、利用者の層の直下に `in-home.yml` がある
WHEN 利用者が、その worktree を対象に、`in-repo` と `in-home` のそれぞれの詳細で「外部エディタで開く」を押す
THEN `in-repo` の詳細からは、`.releash/` の `in-repo.yml` が開く
AND `in-home` の詳細からは、利用者の層の `in-home.yml` が開く

## B-018: builtin のファイルの詳細

GIVEN builtin の `simple` が、どの層にも隠されていない
WHEN 利用者が、`simple` の詳細を開く
THEN 詳細に「外部エディタで開く」は表示されない

## B-019: 信用していないリポジトリの定義と facet

GIVEN 利用者が信用していないリポジトリの worktree の `.releash/` に、`only-repo.yml` と `facets/policies/coding.md` がある
WHEN 利用者が、その worktree を対象に、一覧、facet の一覧、起動メニューを開き、診断する
THEN 一覧、起動メニュー、診断の結果に、`only-repo` は出ない
AND facet の一覧と診断の結果に、`.releash/` の `facets/policies/coding.md` は出ない

## B-020: 信用していないリポジトリの定義と同じ名前の起動

GIVEN 利用者が信用していないリポジトリの worktree の `.releash/` の直下に、`simple.yml` がある
AND 利用者の層の直下に、誤りの無い `simple.yml` がある
WHEN 利用者が、その worktree を対象に、`simple` を起動する
THEN 利用者の層の `simple.yml` の定義で実行が始まる

## B-021: 決めていないリポジトリの扱い

GIVEN 信用するかを利用者がまだ決めていないリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、`releash workflow diagnostics --worktree` で、その worktree を対象に診断する
THEN 診断の結果に、`only-repo` は出ない

## B-022: 信用の確認

GIVEN 信用するかを利用者がまだ決めていないリポジトリの worktree に、`.releash/` がある
WHEN 利用者が、Swift.app で、その worktree を選ぶ
THEN Swift.app は、そのリポジトリの定義を信用するかを尋ねる
AND 確認は、対象のリポジトリと、その定義がコマンドを利用者の権限で実行しうることを示す

## B-023: 設定画面での信用の確認

GIVEN 信用するかを利用者がまだ決めていないリポジトリの worktree に、`.releash/` がある
WHEN 利用者が、設定画面で、その worktree を選ぶ
THEN Swift.app は、そのリポジトリの定義を信用するかを尋ねる

## B-024: `.releash/` が無い worktree

GIVEN 信用するかを利用者がまだ決めていないリポジトリの worktree に、`.releash/` が無い
WHEN 利用者が、Swift.app で、その worktree を選ぶ
THEN Swift.app は、信用するかを尋ねない

## B-025: 信用したリポジトリのすべての worktree

GIVEN リポジトリに、`.releash/` の直下に `only-x.yml` がある worktree X と、`only-y.yml` がある worktree Y がある
WHEN 利用者が、X を選んで出た確認で信用し、その後に、`.releash/` の直下に `only-z.yml` がある worktree Z を同じリポジトリに作る
THEN X、Y、Z の起動メニューに、それぞれ `only-x`、`only-y`、`only-z` が出る
AND Y と Z を選んでも、Swift.app は信用するかを尋ねない

## B-026: 確認を断る

GIVEN 信用するかを利用者がまだ決めていないリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、その worktree を選んで出た確認を断り、その後に、同じリポジトリの worktree を選び直す
THEN その worktree の起動メニューに、`only-repo` は出ない
AND Swift.app は、信用するかを尋ね直さない

## B-027: 信用したリポジトリの再確認

GIVEN 利用者が信用したリポジトリの worktree がある
WHEN 利用者が、その worktree の `.releash/` の定義を書き換え、サーバを再起動し、その worktree を選ぶ
THEN Swift.app は、信用するかを尋ねない
AND その worktree の起動メニューに、書き換えた後の `.releash/` の定義の名前が出る

## B-028: 設定画面で信用する

GIVEN 利用者が確認を断ったリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、設定画面の「Repositories」で、そのリポジトリの設定を開き、信用する
THEN そのリポジトリの設定は、信用していることを示す
AND その worktree の起動メニューに、`only-repo` が出る

## B-029: 信用を取り消す

GIVEN 利用者が信用したリポジトリの、2 つの worktree の `.releash/` の直下に、それぞれ定義がある
WHEN 利用者が、設定画面の「Repositories」で、そのリポジトリの信用を取り消す
THEN そのリポジトリの設定は、信用していないことを示す
AND 2 つの worktree の一覧と起動メニューに、`.releash/` の定義は出なくなる

## B-030: 取り消す前に始めた実行

GIVEN 利用者が、信用したリポジトリの worktree で、`.releash/` の定義の実行を始めていて、その実行が終わっていない
WHEN 利用者が、そのリポジトリの信用を取り消す
THEN その実行は、開始時に読んだ定義と facet の本文で、続きの Node を起動する

## B-031: 信用の記録の場所

GIVEN 信用するかを利用者がまだ決めていないリポジトリがある
WHEN 利用者が、そのリポジトリを信用し、取り消し、もう一度信用する
THEN そのリポジトリのどの worktree にも、`.git` の中にも、操作の前に無かったファイルは作られない
AND 操作の前からあるファイルの中身は、書き換えられない

## B-032: 入口による結果の一致

GIVEN 利用者が Swift.app で信用したリポジトリ P と、確認を断ったリポジトリ Q があり、それぞれの worktree の `.releash/` の直下に定義がある
WHEN 利用者が、`releash workflow diagnostics --worktree` で、P の worktree と Q の worktree を診断する
THEN P の worktree の診断の結果に、`.releash/` の定義が出る
AND Q の worktree の診断の結果に、`.releash/` の定義は出ない

## B-033: `permission: bypass` を含む定義

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、Session の `permission: bypass` を含む誤りの無い `auto.yml` がある
WHEN 利用者が、その worktree を対象に、`auto` を起動する
THEN Releash は、追加の確認を求めない
AND `auto.yml` の定義で実行が始まる

## B-034: 起動メニューに出る名前

GIVEN 信用したリポジトリの worktree X の `.releash/` の直下に `only-x.yml` があり、利用者の層の直下に `in-home.yml` がある
AND 別のリポジトリの worktree W に、`.releash/` が無い
WHEN 利用者が、X と W のそれぞれの起動メニューを開く
THEN X の起動メニューに、`only-x`、`in-home`、builtin の定義の名前が出る
AND W の起動メニューに、`in-home` と builtin の定義の名前が出て、`only-x` は出ない

## B-035: 設定画面で worktree を選ぶ

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、設定画面で、その worktree を選ぶ
THEN 設定画面の一覧と診断に、`only-repo` が、リポジトリの層の定義として出る
AND `only-repo` の詳細を開ける

## B-036: 設定画面で worktree を選んでいないとき

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、worktree を選ばずに、設定画面の一覧と診断を開く
THEN 一覧と診断に出るのは、利用者の層と builtin の定義と facet だけである
AND `only-repo` は出ない

## B-037: 信用していないリポジトリの worktree を対象にした表示

GIVEN 利用者が信用していないリポジトリの worktree に、`.releash/` がある
WHEN 利用者が、設定画面でその worktree を選び、`releash workflow diagnostics --worktree` でその worktree を診断する
THEN 設定画面は、そのリポジトリを信用していないので `.releash/` を読んでいないことを示す
AND CLI の出力は、同じことを示す

## B-038: worktree を指定した CLI の診断

GIVEN 信用したリポジトリの worktree の `.releash/` に、誤りのある定義と、誤りの無い定義がある
WHEN 利用者が、`releash workflow diagnostics --worktree <その worktree>` を実行し、設定画面で同じ worktree を選んで診断を開く
THEN 2 つの診断は、同じ定義と facet を、同じ層とファイルで示す
AND 2 つの診断が示す Diagnostic は一致する

## B-039: 登録した Repository の worktree でないパス

GIVEN `/tmp/elsewhere` が、登録した Repository の worktree でない
WHEN 利用者が、`releash workflow diagnostics --worktree /tmp/elsewhere` を実行する
THEN コマンドは、診断の結果を出さずに、失敗を示して終わる

## B-040: 引数の無い CLI の診断

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`only-repo.yml` がある
WHEN 利用者が、その worktree のディレクトリで、引数の無い `releash workflow diagnostics` を実行する
THEN 結果は、設定画面で worktree を選んでいないときの診断と同じである
AND 結果に、`only-repo` は出ない

## B-041: ディレクトリを指定した CLI の診断

GIVEN ディレクトリ `d` の直下に、`d` の `facets/policies/own.md` を参照する誤りの無い `flow.yml` がある
WHEN 利用者が、`releash workflow diagnostics --dir d` を実行する
THEN 結果は、`flow` と `facets/policies/own.md` を示し、Error の Diagnostic が無い
AND 結果に、隠れていない builtin の定義は出ない

## B-042: `--dir` のヘルプ

WHEN 利用者が、`releash workflow diagnostics --help` を実行する
THEN `--dir` の説明は、指定したディレクトリの直下を facet のパスの起点にすることを述べる
AND `--dir` の説明に、`facets/` を起点にする記述は無い

## B-043: `--dir` と `--worktree` の同時指定

WHEN 利用者が、`releash workflow diagnostics --dir d --worktree w` を実行する
THEN コマンドは、引数の誤りの終了コード（2）で終わる

## B-044: 今の置き場所からの移行

GIVEN `~/.releash` が無い
AND 今の置き場所に、`flow.yml`、`parts/helper.lua`、`facets/policies/own.md` がある
AND `RELEASH_WORKFLOWS_DIR` を指定していない
WHEN 利用者が、サーバを起動する
THEN `~/.releash` に、`flow.yml`、`parts/helper.lua`、`facets/policies/own.md` がある
AND 今の置き場所のディレクトリは無い
AND 一覧に `flow` が出て、`flow` を起動できる

## B-045: 移行での旧い補完用のフォルダ

GIVEN `~/.releash` が無い
AND 今の置き場所に、この変更の前の Releash が作った `.releash/releash.lua` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずに、サーバを起動する
THEN `~/.releash` の直下に、`.releash/` は無い

## B-046: `~/.releash` が既にあるとき

GIVEN `~/.releash` に `new.yml` があり、今の置き場所に `old.yml` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずに、サーバを起動する
THEN `~/.releash` の `new.yml` と、今の置き場所の `old.yml` は、起動の前と同じ場所に同じ中身である
AND 一覧に `new` が出て、`old` は出ない
AND サーバのログに、今の置き場所が残っていることが出る

## B-047: `RELEASH_WORKFLOWS_DIR` を指定したとき

GIVEN `~/.releash` が無く、今の置き場所に `old.yml` があり、ディレクトリ `w` に `custom.yml` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` に `w` を指定して、サーバを起動する
THEN 一覧に `custom` が出て、`old` は出ない
AND 今の置き場所の `old.yml` は、起動の前と同じ場所にある
AND `~/.releash` は無い

## B-048: 補完用の辞書の場所

GIVEN 利用者の層に、`.types/` が無い
WHEN 利用者が、サーバを起動する
THEN 利用者の層の `.types/` に、補完用の辞書 `releash.lua` がある
AND 利用者の層の、`.types/` のほかの場所に、補完用の辞書は新しく作られない

## B-049: `.luarc.json` を書くとき

GIVEN 利用者の層に `.luarc.json` が無いか、この変更の前の Releash が作った内容のままの `.luarc.json` がある
WHEN 利用者が、サーバを起動する
THEN 利用者の層の `.luarc.json` は、`workspace.library` で `.types` を参照する

## B-050: 利用者が書き換えた `.luarc.json`

GIVEN 利用者の層に、利用者が書き換えた `.luarc.json` がある
WHEN 利用者が、サーバを起動する
THEN その `.luarc.json` の中身は、起動の前と同じである

## B-051: リポジトリの中の補完用のファイル

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、Lua の定義がある
AND 利用者の層が、その worktree の外にある
AND その worktree の中に、補完用の辞書 `releash.lua` と `.luarc.json` が無い
WHEN 利用者が、サーバを起動し、その worktree を対象に、一覧と診断を開く
THEN その worktree の中に、補完用の辞書 `releash.lua` と `.luarc.json` は作られない

## B-052: 用語集の記述

WHEN 読者が `docs/glossary/WORKFLOW.md` の「定義ファイル」を読む
THEN 3 つの層と探す順、近い層が勝つこと、近い層の定義の誤りを遠い層の定義で代用しないことが書いてある
AND `require` と facet の参照が全部の層を同じ順で探すこと、名前が `.` で始まるフォルダを定義と部品を探す対象から外すことが書いてある
AND リポジトリの層を信用したリポジトリに限って読むこと、信用の単位がリポジトリであることが書いてある

## B-053: 利用者ガイドの記述

WHEN 読者が `docs/guide/workflow/` を読む
THEN 3 つの層の置き場所、今の置き場所から `~/.releash` への移行、`~/.releash` が既にあるときに利用者が行うことが書いてある
AND リポジトリの信用の確認と取り消しの操作が書いてある
AND リポジトリの `.releash/` で Lua の補完を使う方法が書いてある

## B-054: CLI のガイドの記述

WHEN 読者が `docs/guide/cli.md` の `releash workflow diagnostics` の節を読む
THEN `--worktree` の説明と、出力が示す 3 つの層の説明が書いてある

## B-055: worktree の中を利用者の層に指定したとき

GIVEN worktree の中のディレクトリ `w` に、`.types/` と `.luarc.json` が無い
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` に `w` を指定して、サーバを起動する
THEN `w` の `.types/` に、補完用の辞書 `releash.lua` がある
AND `w` に、`.types` を参照する `.luarc.json` がある

## B-056: `~/.releash` があり、`RELEASH_WORKFLOWS_DIR` を指定したとき

GIVEN `~/.releash` に `home.yml` があり、`~/.releash` と別のディレクトリ `w` に `custom.yml` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` に `w` を指定して、サーバを起動する
THEN 一覧に `custom` が出て、`home` は出ない
AND `~/.releash` にあるファイルは、起動の前と同じ一覧で、同じ中身である

## B-057: 信用していないリポジトリの部品

GIVEN 利用者の層の直下に、`require("parts.helper")` を書いた誤りの無い `flow.lua` がある
AND 中身の違う `parts/helper.lua` が、利用者が信用していないリポジトリの worktree の `.releash/` と、利用者の層の両方にある
WHEN 利用者が、その worktree を対象に、`flow` を起動する
THEN 利用者の層の `parts/helper.lua` を使った定義で実行が始まる

## B-058: 旧い補完用のフォルダの中を参照する facet

GIVEN `~/.releash` が無い
AND 今の置き場所に、facet のパス `.releash/facets/policies/own.md` を参照する `old-ref.yml` と、そのパスのファイルがある
AND builtin に、そのパスのファイルが無い
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずにサーバを起動し、引数の無い `releash workflow diagnostics` で診断する
THEN `old-ref` に、`FAC002` の Error の Diagnostic が出る

## B-059: worktree を選んだ一覧の「実行中」

GIVEN worktree `x` と `y` のどちらの層の並びにも、名前が `simple` の定義がある
AND `x` で `simple` の実行が続いていて、`y` に `simple` の実行が無い
WHEN 利用者が、設定画面で `y` を選んで一覧を開く
THEN `simple` で使われる定義に「実行中」が付く
AND `simple` の隠れた定義に「実行中」は付かない

## B-060: 層の直下の `.lua` を読む `require`

GIVEN 信用したリポジトリの worktree の `.releash/` の直下に、`require("checks")` を書いた `flow.lua` がある
AND `checks.lua` が、利用者の層の直下にあり、`.releash/` に無い
AND `flow.lua` は、`checks.lua` を読めれば誤りが無い
WHEN 利用者が、その worktree を対象に、一覧を開き、診断する
THEN `flow` に Error の Diagnostic が出ない
AND 一覧に `checks` が出る

## B-061: `--dir` の診断で builtin にある部品

GIVEN ディレクトリ `d` の直下に、builtin にだけある部品を `require` する誤りの無い `flow.lua` がある
WHEN 利用者が、`releash workflow diagnostics --dir d` を実行する
THEN `flow` に Error の Diagnostic が出ない

## B-062: 今の置き場所の中を絶対パスで指すリンクの移行

GIVEN `~/.releash` が無い
AND 今の置き場所に、誤りの無い `parts/source.yml` と、それを絶対パスで指すシンボリックリンク `flow.yml` がある
AND 今の置き場所のディレクトリと、その中のフォルダ `parts/` は、持ち主が書き込める権限である
AND `RELEASH_WORKFLOWS_DIR` を指定していない
WHEN 利用者が、サーバを起動し、引数の無い `releash workflow diagnostics` で診断する
THEN `~/.releash` の `flow.yml` は、移行の前と同じ絶対パスを指すシンボリックリンクである
AND `flow` に、読み込みの誤り（`WFS001`）の Error の Diagnostic が出る

## B-063: 同じリポジトリを 2 つのパスで登録したときの信用

GIVEN リポジトリを、実体のパス、シンボリックリンクを通るパスの順に登録している
AND 利用者は、実体のパスの登録を信用するかを決めておらず、シンボリックリンクを通るパスの登録を信用している
AND そのリポジトリの worktree の `.releash/` に、誤りの無い `flow.yml` がある
WHEN 利用者が、`releash workflow diagnostics --worktree <PATH>` で、その worktree を診断する
THEN 出力に `.releash/` の `flow` が現れない
AND 出力は、リポジトリを信用していないので `.releash/` を読んでいないことを示す

## B-064: 移行で作られた `~/.releash` の権限

GIVEN `~/.releash` が無い
AND 今の置き場所のディレクトリが、ほかの利用者にも読み書きを許す権限で、中に `flow.yml` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずに、サーバを起動する
THEN `~/.releash` のディレクトリは、サーバを動かす利用者だけが読み書きできる権限である
AND `~/.releash` の `flow.yml` の権限は、移す前と同じである

## B-065: 書き込めない権限の置き場所からの移行

GIVEN `~/.releash` が無い
AND 今の置き場所のディレクトリが、持ち主にも書き込みを許さない権限である
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずに、サーバを起動する
THEN `~/.releash` の `.types/` に、補完用の辞書 `releash.lua` がある

## B-066: 移した後に今の置き場所を消せないとき

GIVEN `~/.releash` が無い
AND 今の置き場所に、`flow.yml` と、書き込みを許さない権限のフォルダ `parts/` があり、`parts/` に `helper.lua` がある
WHEN 利用者が、`RELEASH_WORKFLOWS_DIR` を指定せずに、サーバを起動する
THEN サーバは起動し、`~/.releash` に、`flow.yml` と `parts/helper.lua` がある
AND 一覧に `flow` が出る
AND 今の置き場所のディレクトリは残り、サーバのログに、残っていることが出る

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003, B-004 |
| R-003 | B-005, B-006 |
| R-004 | B-007, B-008, B-009 |
| R-005 | B-010 |
| R-006 | B-011 |
| R-007 | B-012 |
| R-008 | B-013, B-014 |
| R-009 | B-015, B-016 |
| R-010 | B-017, B-018 |
| R-011 | B-019, B-020, B-021, B-057 |
| R-012 | B-022, B-023, B-024 |
| R-013 | B-025 |
| R-014 | B-026 |
| R-015 | B-027 |
| R-016 | B-028, B-029, B-030 |
| R-017 | B-031 |
| R-018 | B-032 |
| R-019 | B-033 |
| R-020 | B-034 |
| R-021 | B-035, B-036 |
| R-022 | B-037 |
| R-023 | B-038, B-039 |
| R-024 | B-040 |
| R-025 | B-041, B-042, B-043 |
| R-026 | B-044, B-045, B-058 |
| R-027 | B-046 |
| R-028 | B-047, B-056 |
| R-029 | B-048 |
| R-030 | B-049, B-050 |
| R-031 | B-051, B-055 |
| R-032 | B-052 |
| R-033 | B-053 |
| R-034 | B-054 |
| R-035 | B-059 |
| R-036 | B-060 |
| R-037 | B-061 |
| R-038 | B-062 |
| R-039 | B-063 |
| R-040 | B-064, B-065 |
| R-041 | B-066 |
