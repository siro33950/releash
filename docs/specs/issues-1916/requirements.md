# Context

- 入力文書は [#1916「[04] Session の会話を、同じ定義の呼び出しの間で再利用できるようにする」](https://github.com/siro33950/releash/issues/1916) である。
- #1916 は、マイルストーン #91 の方針 16 から 19 を実現する。
- #1916 は、#1914（[01]）、#2173（[02]）、#1915（[03]）の後に入れる。3 つとも main に入っている。
- この文書の「定義」は、workflow 定義の中の Node 1 つの定義を指す。#1915 が、定義を ID で識別するようにした。
- この文書の「呼び出し」は、実行木が Session の定義を 1 回実行することを指す。呼び出しごとに、Node の実行が 1 つできる。Sequence の辺で同じ Node に戻ると、次の呼び出しになる。
- この文書の「会話」は、provider CLI が持つ会話を指す。「同じ会話が続く」は、provider が、前の呼び出しのやり取りを保ったまま、次の入力を受け取ることを指す。
- この文書の「プロセス」は、provider CLI のプロセスを指す。
- この文書の「作業場所」は、Session が動く worktree を指す。
- この文書の「facet の指示」は、Releash が Session に送る指示のうち、定義の `facets` に書いた facet から組み立てた部分を指す。
- この文書の「提出の手順」は、Releash が Session に送る指示のうち、「完了時の必須アクション」の部分を指す。提出先の Node の実行を指定した `releash workflow output submit` のコマンドを含む。
- #1915 により、`items` のある Fanout の下の Node は、Fanout の実行 1 回ごとに、item ごとの別の定義になる。Fanout が再び実行されると、その下の Node は新しい定義になる。
- #2173 の R-011 は、サーバが Session のプロセスを止める時機を定めた。#2173 は、`lifetime: singleton` の Session のプロセスを止める時機を、#1916 に委ねた。
- #1916 の「resume のときも、定義の model と permission を渡す」は、対象の Session を限っていない。利用者は 2026-12-09 に、プロセスが居ない Session が同じ会話で再開する場面のすべてを対象にすると決めた。`lifetime` を書かない Session を利用者が Resume する場面を含む。
- 利用者は 2026-12-09 に、Session の Resume の操作を無くし、プロセスが居ない Session をサーバが起こす変更を、#1916 に入れると決めた。workflow に属さない単独の Session も、この変更の対象である。
- Resume の操作を無くすと、Session の起動に一度も成功していない Node を利用者が進める操作が無くなる。この Node には Session が無く、開く Terminal が無いからである。今は、利用者がこの Node を Resume すると、新しい attempt ができる。利用者は 2026-12-14 に、この Node でも新しい attempt を作れるままにすると決めた。利用者に示した入口は、行の Terminal を開く操作だった。Session が無い行は、Session の起動の途中にも出るので、行を開いたことを新しい attempt の合図にできない。そのため、入口は Command と同じ Retry にした（R-022）。利用者は 2026-12-14 に、入口を Retry にすることを了承した。
- この文書の「Terminal を開く」は、利用者が Node の表の行から、その Session のタブを開くことを指す。
- この文書の「色」は、#1958 が定めた行の表示状態を指す。黄（人の番）、青（システムの番）、緑（誰の番でもない）の 3 つである。#1958 により、Session と Node がそれぞれ色を出し、行の色は、Node が出す色、Session が出す色、子の行の色のうち、最も重いもの（黄、青、緑の順）になる。
- #2173 の R-004 は、復元した実行木の Session を、利用者が Resume すると定めた。#1958 の R-005 は、単独の Session の行が、プロセスが消えた後に緑になると定めた。#1916 は、この 2 つを R-015 から R-018 で置き換える。

# Outcome

対象者は、workflow 定義を書いて動かす利用者である。

現在は、Sequence の辺で同じ Session の Node に戻ると、Session は新しい会話で始まる。
計画担当、実装担当、レビュー担当の往復を Sequence の辺で書くと、それぞれの担当は、戻るたびに前のやり取りを失う。

変更後は、利用者が Session の定義に `lifetime: singleton` と書くと、その定義の Session は、実行木の中で何度呼ばれても、同じ会話と作業場所を使い続ける。
利用者は、担当が前のやり取りを保ったまま往復する workflow を、Sequence の辺で書ける。

現在は、プロセスが居ない Session を使うには、利用者が Resume する。

変更後は、利用者は Resume しない。
利用者が Terminal を開くか、workflow が Session に入力を渡すと、サーバが同じ会話でプロセスを起こす。

# Current Behavior

2026-12-09 に、main の 9b997b9c4 のコードを読んで確認した。
サーバとアプリを起動して再現することはしていない。
この節に書いた挙動は、コードから読み取ったものである。
#1916 の「現状」が挙げる項目のコードの位置は、#1916 にある。

## 会話とプロセス

- Session の Node は、呼び出しのたびに、新しい会話で始まる。Sequence の辺で同じ Node に戻ったときも、起動のやり直しで新しい attempt になったときも同じである。
- Session の Node が完了すると、サーバはその Session のプロセスを止める。
- 動いている Session に、Releash が後から入力を届けるのは、delegate の child の結果を返すときだけである。

## 作業場所

- `worktree: isolated` の Node は、attempt ごとに、新しい worktree で動く。Sequence の辺で同じ Node に戻ると、前の呼び出しとは別の worktree になる。

## Session に届く指示

- 呼び出しのたびに、facet の指示、入力の値、提出の手順のすべてが、新しい会話に届く。

## 提出と Stop

- Session が提出の手順どおりに提出すると、その呼び出しの Node が完了し、実行木が次の Node へ進む。
- Session が提出せずに応答を終えると、その呼び出しの行が、介入待ちとして出る。

## Node の表

- Sequence の辺で同じ Node に戻ると、Node の表に、呼び出しごとの行が並ぶ。それぞれの行は、別の会話を持つ。行の Terminal と Resume は、その行の会話を対象にする。

## Resume

- プロセスが居ない Session を利用者が Resume すると、会話と作業場所が残っていれば、同じ会話が再開する。
- Resume の後、provider は、定義の `model` と `permission` ではなく、既定の model と既定の権限で動く。`permission: bypass` と書いた Session も、Resume の後は、既定の権限で動く。
- プロセスが居ない Session の行と、その Session のタブには、Resume の操作が出る。
- サーバの再起動でプロセスが居なくなった Session は、利用者が Terminal を開くと、同じ会話で再開する。
- プロセスが終了した Session と、サーバがプロセスを止めた Session は、利用者が Terminal を開いても再開しない。タブには、Session が停止していることと、Resume の操作が出る。
- provider の会話が記録されていない Session と、worktree が無くなっている Session は、同じ会話で再開できない。利用者がその Session を Resume すると、実行木が進んでいて、その Node が完了していなければ、新しい attempt ができ、新しい会話に、facet の指示、入力の値、提出の手順が届く。それ以外の場合、Resume は失敗する。
- サーバは、起動したときに、Session のプロセスを起こさない。

## プロセスが居ない Session の色

- agent の作業を待っている Node は、Session のプロセスが居ないと、黄を出す。その行は黄になる。プロセスが居なくなる前の色は問わない。
- 完了した Node の Session のプロセスが居ないと、その行は緑になる。単独の Session も同じである。プロセスが居なくなる前の色は問わない。

## `lifetime`

- Session の定義に `lifetime` を書くと、未知の field として、Error の Diagnostic になる。

## provider CLI の起動オプション

- claude と codex の CLI は、会話を再開する起動のときに、model と権限の指定を受け付ける。2026-12-09 に、`claude --help` と `codex resume --help` の表示で確認した。会話を再開して、指定どおりに動くことを見てはいない。

## 再現手順

コードから読み取った手順である。
実行はしていない。
そのため、実際の出力は得ていない。

1. Sequence の children に Session の `plan` と `review` を持ち、`review` の `rules` が `plan` へ戻る workflow を開始する。
2. `plan` が提出し、`review` が提出して、辺が `plan` を指すのを待つ。
3. Node の表で、2 回目の `plan` の行の Terminal を開く。

コードからは、手順 2 の途中で、`plan` が提出した後に、`plan` のプロセスが止まると読める。
手順 3 では、1 回目のやり取りを含まない新しい会話に、facet の指示が届いていると読める。

## 確認していないこと

- この節の挙動を、サーバとアプリを起動して画面で見ること。
- claude と codex の CLI が、会話を再開する起動で渡した model と権限の指定どおりに動くこと。

# Scope / Non-goals

## Scope

- Session の定義の `lifetime`（YAML と Lua）。
- `lifetime: singleton` の Session の会話、作業場所、プロセス、届く指示、提出と Stop の扱い。
- Node の表での、`lifetime: singleton` の Session の Terminal の対象。
- プロセスが居ない Session が同じ会話で再開するときの、model と権限。
- Session の Resume の操作の廃止。Node の表の行、Session のタブ、API が対象である。
- プロセスが居ない Session のプロセスを、サーバが起こす時機。
- プロセスが居なくなった Session の色。
- 同じ会話で再開できない Session の扱い。
- `docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` への規則の記載。
- `docs/guide/workflow/` への `lifetime` の書き方の記載。ガイドには、計画担当、実装担当、レビュー担当が Sequence の辺で往復する workflow 定義の例を載せる。

## Non-goals

- delegate の廃止。#1917 が行う。
- 実行木をまたいだ会話の再利用。`lifetime: singleton` の会話は、実行木ごとに別である。
- 1 つの会話を、別の定義の Session と共有すること。会話は定義ごとに別である。
- workflow に属さない単独の Session に、`lifetime` を持たせること。単独の Session は、R-015 から R-019 だけが対象である。
- Node の表の行の並びの変更。呼び出しごとの行が並ぶことは、今と同じである。

# Requirements

- R-001: 利用者は、Session の定義に `lifetime` を書ける。値は `transient` と `singleton` である。YAML では、`session:` のブロックの中に `lifetime: singleton` と書く。Lua では、`r.session` の引数に `lifetime = "singleton"` と書く。`lifetime` を省略した Session は、`transient` と書いた Session と同じに動く。
- R-002: `lifetime` に `transient` と `singleton` 以外の値を書くと、YAML と Lua のどちらでも、Error の Diagnostic が出る。
- R-003: `lifetime` を書かない Session と、`transient` の Session は、今までどおりに動く。呼び出しのたびに、新しい会話で始まり、facet の指示が届く。Node が完了すると、プロセスが止まる。
- R-004: `singleton` の Session が、同じ実行木の中で再び呼ばれると、前の呼び出しと同じ会話が続く。Sequence の辺でその Node に戻ったときと、その Node を child に持つ合成子が再び実行されたときの、どちらでも同じである。
- R-005: `singleton` の Session は、再び呼ばれたときも、最初の呼び出しと同じ作業場所で動く。`worktree: isolated` の Session も、最初の呼び出しで作られた worktree で動く。プロセスが居ない Session が再び呼ばれたときに、その worktree が無くなっていれば、サーバはプロセスを起こせず、今回の呼び出しは進まない。利用者が今回の呼び出しの行の Terminal を開くと、R-019 のとおり、新しい attempt ができる。
- R-006: `singleton` の Session の 2 回目以降の呼び出しで、Session に届くのは、今回の入力の値と、今回の呼び出しへの提出の手順である。facet の指示は、その会話の最初の呼び出しでだけ届く。
- R-007: `singleton` の Session のプロセスは、その Node が完了しても止まらない。プロセスが止まるのは、実行木が完了したときと、実行木がアーカイブされたときである。
- R-008: `singleton` の Session が再び呼ばれたときにプロセスが居れば、今回の入力は、そのプロセスに届く。プロセスが居なければ、サーバが同じ会話でプロセスを起こし、今回の入力が届く。利用者の操作は要らない。
- R-009: `singleton` の Session の起動がやり直されるときも、同じ会話が続く。provider の会話が記録されていない場合は、Session は新しい会話で始まり、最初の呼び出しと同じく、facet の指示、入力の値、提出の手順が届く。
- R-010: `singleton` の Session の 2 回目以降の呼び出しで、Session が今回の提出の手順どおりに提出すると、今回の呼び出しの Node が完了し、実行木が次の Node へ進む。前の呼び出しの Artifact は変わらない。Session が提出せずに応答を終えると、今回の呼び出しの行が、介入待ちとして出る。
- R-011: Node の表には、`singleton` の Session も、今と同じく、呼び出しごとの行が出る。同じ定義の呼び出しの行は、どれも同じ 1 つの会話とプロセスを対象にする。利用者がどの行の Terminal を開いても、同じ会話が出る。プロセスが居ないときに、利用者がどの行の Terminal を開いても、同じ会話でプロセスが起き、プロセスは 1 つである。 R-009 と R-019 のとおりに Session が新しい会話で始まった後は、それより前の呼び出しの行も、新しい会話を対象にする。
- R-012: サーバが、プロセスが居ない Session を同じ会話で起こすとき、provider は、定義の `model` と `permission` で動く。`singleton` の Session が再び呼ばれたときと、利用者が Terminal を開いたときの、どちらでも同じである。`lifetime` を書かない Session と `transient` の Session でも同じである。
- R-013: `items` のある Fanout の下の `singleton` の Session は、item ごとに別の会話を持つ。Fanout が再び実行されると、その下の `singleton` の Session は、新しい会話で始まる。
- R-014: delegate を使う workflow 定義は、今までどおりに動く。
- R-015: Session の Resume の操作は無い。Node の表の行にも、Session のタブにも、Resume は出ない。
- R-016: 利用者が、プロセスが居ない Session の Terminal を開くと、サーバが同じ会話でプロセスを起こす。Terminal には前のやり取りが出て、利用者は入力できる。プロセスが居ない理由は問わない。サーバの再起動で居なくなったとき、プロセスが終了したとき、Node の完了や実行木の完了でサーバが止めたときの、どれでも同じである。workflow の Session でも、単独の Session でも同じである。アーカイブされた実行木の Session は、対象ではない。
- R-017: サーバが、プロセスが居ない Session のプロセスを起こすのは、利用者が Terminal を開いたときと、workflow が Session に入力を渡すときだけである。workflow が入力を渡すのは、`singleton` の Session が再び呼ばれたときと、delegate の child の結果を返すときである。サーバは、プロセスが居なくなったことだけを理由には、プロセスを起こさない。サーバが起動したときも同じである。
- R-018: Session のプロセスが居なくなると、その Session が出す色は、居なくなる前に出していた色で決まる。緑は、緑のままである。青は、黄になる。黄は、黄のままである。サーバがプロセスを起こした後も、Session が次に動くまで、Session はこの色を出す。workflow の Session でも、単独の Session でも同じである。
- R-019: 利用者が Terminal を開いたときに、サーバが同じ会話でプロセスを起こせない場合がある。provider の会話が記録されていないときと、Session の worktree が無くなっているときである。この場合、実行木が進んでいて、その Node が完了していなければ、サーバは新しい attempt を作る。Session は新しい会話で始まり、facet の指示、入力の値、提出の手順が届く。ただし、Session が `worktree: isolated` を持たず、親や実行木の worktree で動いていて、その worktree が無くなっているとき、サーバは新しい attempt を作らない。新しい attempt も同じ worktree で動くからである。新しい attempt を作らない場合、Terminal に、会話を再開できないことが出る。利用者が worktree を戻してから Terminal を開くと、サーバは、そのときの会話の記録と worktree の有無で、起こし方を決め直す。provider の会話が記録されていない単独の Session は、今と同じく、利用者が Terminal を開いたときに取り除かれる。
- R-020: `singleton` の Session が再び呼ばれ、サーバが今回の入力を受け付ける前に止まった場合、サーバは、次に起動したときに、今回の入力を届ける。利用者の操作は要らない。サーバは、今回の入力を受け付けたことを記録してから、Session に書き込む。受け付けた直後にサーバが止まった場合、今回の入力は届かず、今回の呼び出しの行は黄になる。delegate の child の結果を返すときと同じである。
- R-021: `singleton` の Session の呼び出しの Node が完了するのは、Session が提出をした応答を終えたときである。提出せずに応答を終えた後で提出したときも、提出をした応答が終わるまで、その呼び出しの Node は完了しない。提出より前に終わった応答は、完了に数えない。`lifetime` を書かない Session と `transient` の Session は、今までどおりである。
- R-022: 今回の呼び出しの Session がまだ無い Node は、利用者が Retry できる。対象は、サーバが今回の呼び出しのために用意した Session も、引き継いだ Session も無く、プロセスも居ない、完了していない Node である。`singleton` の Session が再び呼ばれて新しい会話で始まるとき、今回の呼び出しの Session が起動するまで、その行の Terminal には前の呼び出しの Session が出る。この行も対象である。利用者が Retry すると、サーバは新しい attempt を作る。Session は新しい会話で始まり、facet の指示、入力の値、提出の手順が届く。Session が `worktree: isolated` を持たず、親や実行木の worktree で動いていて、その worktree が無くなっているときは、Command と同じく、サーバは Retry を受け付けない。今回の呼び出しの Session がある Node は、今と同じく、Retry できない。Node の詳細の Retry は、今と同じく、押せない状態で出る。サーバが Session を用意した後で、プロセスの起動に失敗した Node も、これに当たる。その行には用意した Session が出るので、利用者がその行の Terminal を開くと、R-019 のとおり、新しい attempt ができる。

# Assumptions

- 同じ定義の Session が、1 つの実行木の中で同時に 2 つ呼ばれることは無い。#1915 は、1 つの定義を複数の実行が同時に指さないことを、#1916 の前提として書いている。

# Invariants

なし

# Risks

- claude と codex の CLI が、会話を再開する起動で渡した model と権限の指定どおりに動くことは、ヘルプの表示でしか確かめていない。指定が効かない provider があると、その provider の Session は R-012 を満たせない。
