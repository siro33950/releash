# Context

- `goal` は空だった。worktree のブランチが `feat/issues/1686` なので、入力文書を #1686 とした。
- 入力文書は [#1686「[09] 定義と facet を 3 層から解決し、リポジトリ側の層は信用を確認してから読む」](https://github.com/siro33950/releash/issues/1686) である。
- #1686 は、[マイルストーン #91](https://github.com/siro33950/releash/milestone/91) の方針 3、6、7、12 と、方針 10 のうち補完用の辞書の置き場所を実現する。
- #1686 は、#1844（[08]）の後に入れる。#1844 は main に入っている（5922f9266）。
- マイルストーン #91 は、リポジトリ側の層と信用の確認を同じ変更で入れると定めている（「画面との関係」）。
- マイルストーン #91 の方針 4 は、builtin を読み取り専用とし、builtin に「外部エディタで開く」操作を出さないと定めている。
- 実行は、開始時に読んだ定義と facet の本文を最後まで使う（`docs/specs/issues-1844/requirements.md` の R-001、R-002）。
- この文書の「層」は、サーバが workflow 定義と facet のファイルを探すディレクトリを指す。層は次の 3 つである。
  - 「リポジトリの層」: 対象の worktree の直下の `.releash/`。
  - 「利用者の層」: `~/.releash`。環境変数 `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動したときは、指定したディレクトリ。
  - 「builtin」: Releash に同梱されていて、利用者がファイルを置かなくても使える workflow 定義と facet。
- この文書の「層の並び」は、サーバが、対象の worktree について定義、部品、facet を探す層を、探す順に並べたものを指す。信用したリポジトリの worktree を対象にしたときは、リポジトリの層、利用者の層、builtin である。信用していないリポジトリの worktree を対象にしたときと、worktree を対象にしないときは、利用者の層、builtin である。
- この文書の「近い層」は、層の並びで先にあるほうを指す。
- この文書の「隠れる」は、同じ名前の定義か同じパスの facet が複数の層にあり、近い層のものが使われて、ほかの層のものが使われないことを指す。
- この文書の「今の置き場所」は、この変更の前にサーバが利用者の定義と facet を読むディレクトリ `~/Library/Application Support/releash/workflows/` を指す。
- この文書の「部品」は、層のサブフォルダにあり、Lua の定義が `require` で読む `.lua` を指す。
- この文書の「facet のパス」は、層の直下を起点とする相対パスを指す。`facets/policies/coding.md` が例である。
- この文書の「リポジトリ」は、利用者が Releash に登録した Repository と、その worktree の全体を指す。
- この文書の「信用」は、利用者が、あるリポジトリの層の定義と facet をサーバが読んで使うことを認めた状態を指す。
- この文書の「一覧」と「詳細」は、設定画面の、workflow 定義と facet の一覧と詳細を指す。
- この文書の「起動メニュー」は、Swift.app で、worktree を対象に workflow の名前を選んで実行を始めるメニューを指す。
- この文書の「起動」は、利用者が起動メニューで workflow を名前で選んで実行を始めることを指す。
- この文書の「診断」は、利用者が `releash workflow diagnostics` か設定画面で、workflow 定義と facet の Diagnostic を得ることを指す。
- この文書の「補完用の辞書」は、Lua の定義を LuaLS で補完するために Releash が作る `releash.lua` を指す。

# Outcome

対象者は、workflow 定義をコードと同じリポジトリで管理したい利用者と、他人が定義を置いたリポジトリを Releash で開く利用者である。

現在は、定義と facet を置ける場所が、利用者ごとに 1 つのディレクトリと builtin だけである。
定義は、どの worktree で起動しても同じものが使われる。
利用者は、定義をブランチごとに変えること、PR でレビューすること、リポジトリを通じてチームで共有することができない。

変更後は、利用者は、定義と facet をリポジトリの `.releash/` に置ける。
対象の worktree の `.releash/`、`~/.releash`、builtin の順で、近い層の定義と facet が使われる。
利用者は、起動する前に、その worktree でどの層のどのファイルが使われ、どれが隠れたかを、設定画面と CLI で確かめられる。

リポジトリの層の定義は、任意のコマンドの実行と、権限を確認しないエージェントの起動を含みうる。
サーバは、利用者が信用したリポジトリに限って、リポジトリの層を読む。
利用者が clone しただけのリポジトリの定義が、利用者のいつもの名前の定義を隠して動くことは無い。

# Current Behavior

2026-12-25 に、main の b29da0280 のコードと文書を読んで確認した。
サーバとアプリを起動して再現することはしていない。

この節は、`server/src` の下の file を `server/src` からの相対パスで書く。ほかの file はリポジトリの直下からのパスで書く。

## 層と解決

- 定義と facet の出所は、利用者の定義ディレクトリと builtin の 2 つである（`domain/workflow/value_objects/source.rs` 10 行から 15 行、64 行から 69 行）。並びは、利用者の定義ディレクトリ、builtin の順である（同じ file の 94 行から 107 行）。
- サーバは、出所の並びを起動時に作る（`adaptor/controller/daemon.rs` 468 行から 480 行、`adaptor/controller/wiring.rs` 247 行、361 行、296 行から 304 行）。並びは、すべての worktree で共通である。
- 利用者の定義ディレクトリの既定は、OS の設定用ディレクトリの下の `releash/workflows` である（`adaptor/gateway/workflow/storage.rs` 3 行から 8 行）。macOS では `~/Library/Application Support/releash/workflows` になる（`docs/guide/workflow/common.md` 10 行）。`RELEASH_WORKFLOWS_DIR` に空でない値があれば、そのディレクトリを使う（`infrastructure/platform/data_dir.rs` 72 行から 79 行）。
- 同じ名前の定義が 2 つの出所にあると、利用者の定義ディレクトリの定義が使われ、builtin の定義は隠れる（`domain/workflow/value_objects/catalog.rs` 130 行から 131 行、152 行から 164 行）。
- facet のパスは、利用者の定義ディレクトリ、builtin の順に探す（`adaptor/gateway/workflow/facet_repository.rs` 16 行から 40 行、`docs/glossary/WORKFLOW.md` 35 行）。
- 一覧、詳細、起動メニューに出す名前の一覧、アプリの診断は、起動時に作った出所の並びを使う（`usecase/workflow/mod.rs` 129 行から 146 行、215 行から 232 行、238 行から 245 行、286 行から 296 行）。
- これらを画面に届ける購読の対象は、`workflows`、`workflow-names`、`workflow`、`facets`、`facet`、`diagnostics` である。どれも、worktree を渡す引数を持たない（`adaptor/presenter/state_subscription_target.rs` 202 行から 207 行）。
- 起動の要求は、worktree のパスを受け取る（`proto/client.proto` 1638 行から 1642 行）。サーバは、その worktree が、登録した Repository の worktree であることを確かめる（`adaptor/gateway/workflow/worktree_gateway.rs` 48 行から 91 行）。定義と facet は、worktree に関わらず、起動時に作った出所の並びから探す（`usecase/workflow/command/start_execution.rs` 83 行から 95 行）。
- 定義と facet の購読は、利用者の定義ディレクトリのファイルの変更で、内容を配信し直す。監視するのは、このディレクトリだけである（`usecase/state_subscription/target.rs` 159 行から 169 行）。
- 定義になるのは、出所の直下にある `.yml` と `.lua` だけである（`adaptor/gateway/workflow/definition_repository.rs` 39 行から 49 行、`domain/workflow/value_objects/catalog.rs` 135 行から 145 行）。サブフォルダは、名前に関わらず読まない。
- Lua の `require` は、その定義がある出所のディレクトリの中だけを探す（`adaptor/gateway/workflow/definition_repository.rs` 95 行から 100 行、`infrastructure/lua/evaluator.rs` 408 行から 437 行）。別の出所は探さない。
- `require` のモジュール名は、`.` で区切った各要素が ASCII 英数字、`_`、`-` だけでなければならない（`infrastructure/lua/evaluator.rs` 409 行から 419 行）。名前が `.` で始まるフォルダの中の `.lua` は、`require` に書けない。名前が `.` で始まるフォルダを除外する専用の処理は無い。
- facet のパスが受け付けないのは、空の指定、`./` で始まる指定、`/` で始まる指定、`..` の要素を含む指定である（`domain/workflow/value_objects/facet.rs` 55 行から 66 行）。名前が `.` で始まるフォルダを含むパスは受け付ける。

## 隠れた定義と facet の表示

- API は、隠れた定義に、優先された定義のファイルの並びを付ける。説明は「隠れた builtin の定義で、優先された利用者の定義ディレクトリの定義のファイル」である（`proto/client.proto` 393 行から 394 行、1397 行から 1398 行）。
- API は、使われる facet に、隠れたファイルを 1 件だけ付ける。説明は「この Facet に隠れた、同じパスの builtin のファイル」である（`proto/client.proto` 406 行から 407 行、1326 行から 1327 行）。サーバは、見つかったファイルの 2 番目だけを隠れたファイルとして返す（`domain/workflow/services/facet_loading.rs` 151 行から 156 行）。
- 出所の値は、`user` と `builtin` の 2 つである（`proto/client.proto` 357 行から 364 行）。
- 設定画面の一覧は、隠れた定義の行に「優先: <ファイル名>」と表示する。優先されたファイルの出所は表示しない（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift` 51 行）。
- 設定画面の一覧は、使われる facet の行に「builtin の <パス> より優先」と表示する（同じ file の 71 行）。隠れた側を builtin と決めた文言である。

## 画面と CLI

- 定義と facet の一覧、詳細、診断を表示する画面は、設定画面の「Workflows」だけである（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift`）。この画面で選べるのは、定義と facet の切り替え（28 行）と、facet の種類（35 行）である。worktree を選ぶ操作は無い。
- 起動メニューは、購読 `workflow-names` で届いた名前を並べる（`clients/macos/Sources/PaneOpenMenu.swift` 52 行から 58 行、`clients/macos/Sources/AppModel.swift` 163 行から 166 行）。この購読は引数を持たず、どの worktree のメニューにも同じ名前が出る。
- 「外部エディタで開く」は、利用者の定義ディレクトリのファイルが使われる定義と facet の詳細にだけ出る（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift` 120 行から 124 行、162 行から 166 行、`domain/workflow/value_objects/source.rs` 144 行から 147 行）。
- 「定義のフォルダを外部エディタで開く」は、利用者の定義ディレクトリを開く（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift` 83 行から 87 行、`usecase/workflow/definition.rs` 54 行から 64 行）。
- `releash workflow diagnostics` が受け付ける固有の引数は、`--dir <PATH>` と `--json` である（`clients/cli/src/workflow.rs` 12 行から 19 行）。worktree を指定する引数は無い。
- `--dir` を付けない診断は、サーバが使う出所の並びを診断する。`--dir` を付けた診断は、利用者の定義ディレクトリを、指定したディレクトリに差し替える。builtin は並びに残り、builtin の定義は診断の対象にならない（`domain/workflow/value_objects/diagnostic.rs` 44 行から 57 行）。
- worktree の `.releash/` を `--dir` に指定すると、利用者の定義ディレクトリは並びから外れる。そこにある部品と facet は見つからない。
- `--dir` のヘルプは、「Facet base は facets/ があればそこを、無ければこの directory を使う」と書いている（`clients/cli/src/workflow.rs` 13 行）。サーバは、指定したディレクトリをそのまま起点にする（`domain/workflow/value_objects/source.rs` 82 行から 88 行）。`docs/guide/cli.md` の 94 行は、「Facet の path は `<PATH>`、builtin の順に探す」と書いている。ヘルプの文は、#1843 で無くした規則の説明である。
- CLI には、workflow を起動するサブコマンドが無い（`clients/cli/src/workflow.rs` 4 行から 31 行）。workflow を起動する要求を送るのは Swift.app だけである（`clients/macos/Sources/AppModel.swift` 816 行から 824 行）。
- hook の入口（`releash hook`）は、provider の信号と使用量をサーバへ送る。定義を名前で探す呼び出しはしない（`clients/cli/src/lib.rs` 63 行から 71 行）。サーバが定義の一覧を読む箇所は、起動、「外部エディタで開く」、一覧、詳細、名前の一覧、診断の 7 か所で、hook の受信の処理には無い（`grep -rn '\.catalog(' server/src` で確認した）。

## 補完

- サーバは起動時に、利用者の定義ディレクトリを作り、その中に `.releash/releash.lua` を書く。内容が同じなら書かない。`.luarc.json` は、無いときだけ書く（`adaptor/gateway/workflow/lua/stubs.rs` 109 行から 129 行、`adaptor/controller/daemon.rs` 481 行から 483 行）。
- Releash が書く `.luarc.json` は、`workspace.library` に `.releash` を指定する（`adaptor/gateway/workflow/lua/stubs.rs` 101 行から 107 行）。
- この Mac の今の置き場所には、`.luarc.json` と `.releash/` がある。`.releash/` には、`releash.lua` のほかに、`facets.lua` と `facets/` がある（`ls -la` で確認した）。今のサーバが `.releash/` に書くのは `releash.lua` だけである。
- この Mac の今の置き場所で、`.releash/` の外にあって `.releash` の語を含むファイルは、`.luarc.json` だけである（`grep -rln "\.releash" --exclude-dir=.releash` の出力が、このファイルの 1 件）。`.luarc.json` は、`workspace.library` で `.releash` を参照する。定義、部品、facet のファイルは、`.releash/` の中のファイルを参照していない。
- LuaLS は、`workspace.library` のパスの先頭の `~` を、環境変数 `HOME` の値に置き換える。公式のリポジトリの `script/utility.lua` の `expandPath` と、それを呼ぶ `script/files.lua` の `normalize` で確かめた。`changelog.md` の 2.3.1 は「path in config supports `~/xxxx`」と書いている。公式の wiki の `workspace.library` の説明には、`~` の記載が無い。
- LuaLS は、`workspace.library` の相対パスを、エディタで開いたフォルダを起点にして解決する（`script/workspace/workspace.lua` の `getAbsolutePath`）。

## 信用

- リポジトリを信用したかどうかの記録と判定は、サーバ、proto、CLI、Swift.app のどこにも無い。`trust`、`allowlist`、`信用`、`信頼` を、`server/src`、`proto`、`clients/cli/src`、`clients/macos` で検索して確かめた。該当したのは、Codex の hook の警告（`requires_hook_trust`）と SQLite の設定（`trusted_schema`）だけである。
- Releash が持つリポジトリの記録は、利用者が登録した Repository のパスである（`domain/app_config/entities/app_config.rs` 14 行）。設定画面の「Repositories」は、登録した Repository ごとの設定を表示する（`clients/macos/Sources/Settings/RepositoriesSettingsView.swift`）。

## 置き場所の移行

- この Mac に `~/.releash` は無い（`ls -la ~/.releash` で確認した）。
- 利用者の定義ディレクトリを別の場所へ移す処理は無い。サーバが利用者の定義ディレクトリを作るのは、起動時の補完用のファイルの生成と、「定義のフォルダを外部エディタで開く」のときである（`adaptor/gateway/workflow/lua/stubs.rs` 110 行、`adaptor/gateway/workflow/directory_service.rs` 19 行から 24 行）。
- サーバを別のプロセスで起動するテストのうち、`RELEASH_WORKFLOWS_DIR` を指定するのは、`clients/macos/UITests/Fixture.swift`（52 行）、`clients/cli/behavior/server_test.rs`（328 行）、`clients/cli/tests/data_home_acceptance_test.rs`（30 行）、`server/tests/workflow_identity_acceptance.rs`（63 行）である。`server/tests/daemon_smoke.rs` は、`RELEASH_WORKFLOWS_DIR` を指定せず、`HOME` を一時ディレクトリにする（294 行、417 行、449 行）。

## 文書

- `docs/glossary/WORKFLOW.md` の「定義ファイル」（22 行から 38 行）は、出所を 2 つとして、名前の規則と facet の探す順を定めている。536 行は、`require` が workflows ディレクトリ配下だけを探すことと、`.releash/releash.lua` と `.luarc.json` が補完用の生成物であることを書いている。
- `docs/guide/workflow/common.md` は、置き場所を `~/Library/Application Support/releash/workflows/` と書いている（6 行から 23 行）。補完用のファイルを `.releash/releash.lua` と `.luarc.json` と書いている（255 行から 266 行）。
- `docs/guide/cli.md` の `releash workflow diagnostics` の節（86 行から 117 行）は、`<origin>` を `user` か `builtin` と書いている。

## 確認していないこと

- サーバとアプリを起動して、一覧、詳細、起動、診断の表示を見ること。
- LuaLS を動かして、`workspace.library` の `~` で始まるパスの辞書が補完に使われるのを見ること。この Mac に `lua-language-server` は入っていない（`which lua-language-server` で確認した）。
- サーバを別のプロセスで起動するテストの全部について、`HOME` か `RELEASH_WORKFLOWS_DIR` を差し替えているかを確かめること。確かめたのは、上の「置き場所の移行」に挙げた 5 つの file である。

# Scope / Non-goals

## Scope

- 定義と facet を、リポジトリの層、利用者の層、builtin の 3 つの層から探すこと。
- 一覧、詳細、起動、診断、起動メニューが、対象の worktree から決まる同じ層の並びを使うこと。
- Lua の `require` と facet の参照が、どの層の定義からも、全部の層を同じ順で探すこと。
- 隠れた定義と facet の表示を、3 つの層に合わせること。
- リポジトリの信用の確認、記録、取り消し。
- 設定画面で worktree を選べるようにすること。`releash workflow diagnostics` で worktree を指定できるようにすること。`--dir` のヘルプを今の規則に直すこと。
- 利用者の定義の置き場所を `~/.releash` に移すこと。
- 補完用の辞書の置き場所を、利用者の層の `.types/` に変えること。
- `docs/glossary/WORKFLOW.md`、`docs/guide/workflow/`、`docs/guide/cli.md` の書き換え。

## Non-goals

- 定義の書き方の変更。マイルストーン #91 が「対応範囲の外」としている（#1749、#1720、#1753、#1676、#1623、#1486）。
- リポジトリの `.releash/` に、補完用のファイルを Releash が作ること。#1686 は、リポジトリの中に Releash から何も書き込まないと定めている。
- `releash workflow diagnostics --dir` が対象にする範囲の変更。#1686 は、`--dir` を、任意のディレクトリを単独で診断する用途として残すと定めている。
- `docs/specs/` にある過去の spec の書き換え。過去の spec は、その時点の記録として残す。

# Requirements

## 層と解決

- R-001: 同じ名前の定義が複数の層にあるとき、その名前の詳細と起動は、対象の worktree の層の並びで最も近い層の定義を使う。信用したリポジトリの worktree では、リポジトリの層、利用者の層、builtin の順である。
- R-002: 近い層の定義に誤りがあるとき、同じ名前の遠い層の定義は使われない。その名前は、近い層の定義の誤りを示して、起動できない。同じ層の直下に同じ名前の `.yml` と `.lua` があるときは、どの層でも、2 つのファイルのそれぞれが `WFS006` になり、その名前は起動できない。
- R-003: facet のパスは、対象の worktree の層の並びの順に探され、最も近い層のファイルの本文が使われる。参照を書いた定義がどの層にあっても、同じ順で探される。builtin の定義が参照する facet のパスと同じパスのファイルを、信用したリポジトリの worktree の `.releash/` に置くと、その worktree では、`.releash/` の本文が使われる。
- R-004: Lua の `require` は、対象の worktree の層の並びの順に部品を探し、最も近い層の部品を読む。`require` を書いた定義か部品がどの層にあっても、同じ順で探す。信用したリポジトリの worktree では、リポジトリの層の定義は、利用者の層か builtin にだけある部品を読める。
- R-005: 層の直下にある `.yml` と `.lua` だけが定義である。層のサブフォルダにある `.lua` は部品である。名前が `.` で始まるフォルダの中のファイルは、定義としても部品としても扱われない。利用者の層の `.types/releash.lua` は、一覧に出ず、`require` で読めない。
- R-036: Lua の `require` は、今と同じに、層の直下の `.lua` も読む。`require("checks")` は、層の並びの順に各層の直下の `checks.lua` を探し、最も近い層のファイルを読む。`require` で読まれる層の直下の `.lua` は、定義でもあり、一覧に出る。
- R-006: 一覧、詳細、起動、診断、起動メニューは、対象の worktree のリポジトリの層を使う。2 つの worktree の `.releash/` の中身が違うとき、それぞれの worktree を対象にした一覧、詳細、起動、診断、起動メニューは、その worktree の `.releash/` の定義と facet を使う。
- R-007: 同じ worktree を対象にした一覧、詳細、起動、診断は、同じ名前の定義と同じパスの facet について、同じ層の同じファイルを指す。誤りのある定義について示す Diagnostic の `code`、`message`、対象のファイルは一致する。
- R-008: 設定画面で worktree を選んでいる間に、その worktree の `.releash/` か利用者の層のファイルが変わると、一覧、詳細、診断は、変わった後の内容になる。ブランチの切り替えで `.releash/` の中身が変わったときも同じである。起動メニューも、変わった後の名前を出す。
- R-009: 一覧と診断の結果は、定義と facet のそれぞれについて、どの層のどのファイルかを示す。隠れた定義と facet は、隠れた側のそれぞれについて、その層とファイル、優先された側の層とファイルを示す。同じ名前の定義が 3 つの層の全部にあるときは、利用者の層の定義と builtin の定義の両方が、隠れたものとして示される。
- R-010: リポジトリの層か利用者の層のファイルが使われる定義と facet の詳細には、「外部エディタで開く」が表示され、そのファイルが開く。builtin のファイルが使われる定義と facet の詳細には、表示されない。

## リポジトリの信用

- R-011: 利用者が信用していないリポジトリの `.releash/` の定義、部品、facet は、その worktree を対象にした一覧、詳細、診断、起動メニューに現れず、`require` と facet の参照で読まれない。その `.releash/` にある名前を指定して起動しても、`.releash/` の定義は使われない。その間、その worktree では、利用者の層と builtin の定義、部品、facet が使われる。信用するかを利用者がまだ決めていないリポジトリも、信用していないリポジトリとして扱われる。
- R-012: 信用するかを利用者がまだ決めていないリポジトリで、`.releash/` がある worktree を、利用者が Swift.app で選ぶと、Swift.app は、そのリポジトリの定義を信用するかを尋ねる。設定画面で worktree を選んだときも同じである。確認は、対象のリポジトリと、その定義がコマンドを利用者の権限で実行しうることを示す。`.releash/` が無い worktree では尋ねない。
- R-013: 信用の単位はリポジトリである。利用者があるリポジトリを信用すると、そのリポジトリのすべての worktree で、それぞれの `.releash/` の定義と facet が使えるようになる。後から作った worktree も同じである。
- R-014: 利用者が確認を断ると、Releash は断ったことを記録する。そのリポジトリは信用していないままになり、Releash は、そのリポジトリについて確認を尋ね直さない。
- R-015: 信用したリポジトリは、利用者が取り消すまで、信用したままである。`.releash/` のファイルを書き換えた後も、ブランチを切り替えた後も、サーバを再起動した後も、Releash は確認を求め直さない。
- R-016: 設定画面の「Repositories」の、リポジトリごとの設定は、そのリポジトリを信用しているかどうかを示す。利用者は、そこで、信用していないリポジトリを信用でき、信用したリポジトリの信用を取り消せる。取り消すと、そのリポジトリのすべての worktree で、R-011 の状態に戻る。取り消す前に始めた実行は、開始時に読んだ定義と facet の本文で、そのまま進む。
- R-017: 信用の記録は、リポジトリの中に作られない。Releash は、信用の確認、記録、取り消しで、リポジトリの中のファイルを作らず、書き換えない。
- R-018: あるリポジトリを信用しているかどうかの結果は、設定画面、起動メニュー、起動、`releash workflow diagnostics` で同じである。
- R-019: 信用したリポジトリの定義は、Session の `permission: bypass` を含んでいても、そのまま使われる。Releash は、起動のときに追加の確認を求めない。
- R-039: 同じリポジトリを、実体のパスと、シンボリックリンクを通るパスの 2 つで登録したとき、Releash は、今と同じに、2 つを別のリポジトリとして扱い、信用も登録ごとに記録する。そのリポジトリの worktree は、今と同じに、先に登録した方のリポジトリの worktree として扱われ、その worktree の `.releash/` を読むかは、先に登録した方の信用で決まる。

## 画面と CLI

- R-020: 起動メニューは、その worktree の層の並びで使える定義の名前を出す。信用したリポジトリの worktree のメニューには、その worktree の `.releash/` の定義の名前が出る。ある worktree の `.releash/` にだけある名前は、層の並びのどの層にもその名前の定義が無い worktree のメニューには出ない。
- R-021: 設定画面で、利用者は worktree を選べる。選ぶと、設定画面は、その worktree で使われる定義と facet の一覧、詳細、診断を表示する。選んでいないとき、設定画面は、利用者の層と builtin だけの一覧、詳細、診断を表示する。
- R-022: 信用していないリポジトリの、`.releash/` がある worktree を対象にしたとき、設定画面と `releash workflow diagnostics` の出力は、そのリポジトリを信用していないので `.releash/` を読んでいないことを示す。
- R-023: `releash workflow diagnostics --worktree <PATH>` は、指定した worktree を対象に診断する。結果は、設定画面で同じ worktree を選んだときの診断と同じである。`<PATH>` が、登録した Repository の worktree でないときは、診断せずに失敗する。
- R-024: 引数の無い `releash workflow diagnostics` の結果は、設定画面で worktree を選んでいないときの診断と同じである。
- R-025: `releash workflow diagnostics --dir <PATH>` は、今と同じに、指定したディレクトリの定義と、そこから参照する facet を診断する。`--dir` のヘルプは、指定したディレクトリの直下を facet のパスの起点にすることを述べ、`facets/` を起点にする説明を持たない。`--dir` と `--worktree` を同時に指定すると、引数の誤りで失敗する。
- R-037: `--dir` の診断でも、Lua の `require` と facet の参照は、指定したディレクトリ、builtin の順に探す。指定したディレクトリに無く、builtin にある部品を `require` する定義に、`require` の誤り（`WFS011`）は出ない。
- R-035: 一覧の「実行中」は、今と同じ規則で付く。同じ名前の workflow の実行がどれかの worktree で続いているとき、その名前で使われる定義に付く。設定画面で worktree を選んでいるときも、ほかの worktree で続いている実行を含めて決まる。隠れた定義には付かない。

## 利用者の定義の移行

- R-026: `~/.releash` が無く、今の置き場所があり、`RELEASH_WORKFLOWS_DIR` を指定していない状態でサーバを起動すると、今の置き場所のディレクトリが、直下の `.releash/` を除いて、中身ごと `~/.releash` に移る。移った定義、部品、facet は、同じ名前と同じパスで、引き続き使える。今の置き場所の直下にあった `.releash/`（この変更の前の Releash が補完用のファイルを作ったフォルダ）は、中のファイルを含めて、移した先に残らない。このフォルダの中のファイルを facet のパスで参照していた定義は、移行の後、そのパスのファイルが層の並びのどの層にも無ければ、facet が見つからない誤り（`FAC002`）になる。
- R-038: 移行は、シンボリックリンクのリンク先を書き換えない。今の置き場所の中のファイルを絶対パスで指すリンクは、移行で今の置き場所のディレクトリが消えると、リンク先が無くなる。そのリンクが定義のファイルなら、その定義は、読み込みの誤り（`WFS001`）になる。今の置き場所の中のファイルを相対パスで指すリンクは、移行の後も、同じファイルを指す。
- R-040: 移行で作られた `~/.releash` のディレクトリは、サーバを動かす利用者だけが読み書きできる。今の置き場所のディレクトリの権限は、ほかの利用者に読み書きを許していても、書き込みを禁じていても、引き継がない。移ったファイルとフォルダの権限は、移す前と同じである。
- R-041: 中身を `~/.releash` に移した後に、今の置き場所のディレクトリを消せなかったとき、サーバは起動し、`~/.releash` を利用者の層として使う。移った定義、部品、facet は使える。今の置き場所のディレクトリは残り、サーバは、残っていることをログに出す。残ったファイルを絶対パスで指すシンボリックリンクは、そのファイルを指し続けるので、R-038 の読み込みの誤りにならない。次の起動からは、R-027 のとおりに扱う。
- R-027: `~/.releash` が既にあり、`RELEASH_WORKFLOWS_DIR` を指定していない状態でサーバを起動しても、`~/.releash` と今の置き場所の定義と facet のファイルは、どれも変わらない。サーバは、今の置き場所を読まず、`~/.releash` を利用者の層として使う。今の置き場所が残っているときは、残っていることをログに出す。
- R-028: `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動すると、`~/.releash` があっても無くても、指定したディレクトリが利用者の層になる。このとき、今の置き場所のファイルは移らない。指定したディレクトリが `~/.releash` と別のとき、`~/.releash` は、無ければ作られず、あれば読まれず、変わらない。

## Lua の補完

- R-029: サーバは起動時に、補完用の辞書を、利用者の層の `.types/` に作る。Releash が作る補完用の辞書は、ほかの場所に作られない。
- R-030: サーバは起動時に、利用者の層の `.luarc.json` を、無いときと、Releash が作った内容のままのときに書く。この変更の前の Releash が作った内容のままの `.luarc.json` も、書く対象である。書いた `.luarc.json` は、`.types/` の辞書を参照する。利用者が書き換えた `.luarc.json` は、変わらない。
- R-031: Releash は、利用者の層のディレクトリの外に、補完用の辞書も `.luarc.json` も作らない。サーバがリポジトリの層を読んでも、その worktree の中に、これらのファイルは作られない。`RELEASH_WORKFLOWS_DIR` に worktree の中のディレクトリを指定したときは、指定したディレクトリが利用者の層なので、R-029 と R-030 のとおり、そこに作られる。

## 文書

- R-032: `docs/glossary/WORKFLOW.md` は、次を述べる。3 つの層と探す順。同じ名前の定義と同じパスの facet で近い層が勝つこと。近い層の定義に誤りがあっても遠い層の定義で代用しないこと。`require` と facet の参照が全部の層を同じ順で探すこと。名前が `.` で始まるフォルダを定義と部品を探す対象から外すこと。リポジトリの層を、信用したリポジトリに限って読むこと。信用の単位がリポジトリであること。
- R-033: `docs/guide/workflow/` は、次を述べる。3 つの層の置き場所。今の置き場所から `~/.releash` への移行と、`~/.releash` が既にあるときに利用者が行うこと。リポジトリの信用の確認と取り消しの操作。リポジトリの `.releash/` で Lua の補完を使う方法。
- R-034: `docs/guide/cli.md` は、`releash workflow diagnostics` の `--worktree` と、出力が示す 3 つの層を述べる。

# Assumptions

なし

# Invariants

- 信用の確認が無い状態で、リポジトリの層は有効にならない。範囲は、main に入る変更の単位である。リポジトリの層と信用の確認は、同じ変更で入れる。理由は、確認なしでリポジトリの層を読むと、clone したリポジトリの定義が利用者の同名の定義を隠し、他人が書いたコマンドが利用者の権限で動くためである（#1686 の「現状」の「信用」、マイルストーン #91 の「画面との関係」）。
- 信用したかどうかの判定は、サーバが行う。範囲は、リポジトリの層を読むすべての入口（設定画面、起動メニュー、起動、CLI）である。理由は、入口によって結果が変わると、信用していないリポジトリの定義が、ある入口から使われうるためである（#1686 の「対応案」）。
- Lua の評価環境は、外部 I/O を持たず、メモリ量と命令数に上限がある。範囲は、`require` が全部の層を探すようになった後の、定義と部品の評価である。理由は、`AGENTS.md` の「セキュリティ」が、この上限を緩めないと定めているためである。

# Risks

- LuaLS が `workspace.library` の `~` で始まるパスを展開することは、公式のソースと changelog で確かめたが、公式の文書に記載が無く、実機で確かめていない。展開されない版があると、利用者ガイドが示す、リポジトリの `.releash/` で補完を使う方法（R-033）が動かない。
- サーバを別のプロセスで起動するテストに、`HOME` も `RELEASH_WORKFLOWS_DIR` も差し替えないものがあると、そのテストの実行で、開発者の今の置き場所のディレクトリが `~/.releash` に移る（R-026）。該当するテストがあるかは、確かめていない。
