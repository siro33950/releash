# Context

- 入力文書は [#2181「singleton の Session のプロセスを Node の完了で止める」](https://github.com/siro33950/releash/issues/2181) である。
- #2181 は、[#1916](https://github.com/siro33950/releash/issues/1916) が定めた `lifetime: singleton` の Session の振る舞いのうち、プロセスを止める時機を変える。#1916 は main に入っている。#1916 の要求は `docs/specs/issues-1916/requirements.md` にある。この文書で「#1916 の R-007」のように書いた項目は、その文書の項目を指す。
- #2173 の R-011 は、サーバが Session のプロセスを止める時機を定めた。Session の Node が完了したとき、その実行が新しい attempt に置き換えられたとき、実行木がアーカイブされたときである。#2173 の要求は `docs/specs/issues-2173/requirements.md` にある。
- #1916 の R-007 は、`singleton` の Session を #2173 の R-011 の例外にした。`singleton` の Session のプロセスは、Node の完了では止まらず、実行木の完了とアーカイブで止まる。#2181 は、#1916 の R-007 を、この文書の R-001 と R-002 で置き換える。
- #1916 の R-021 により、`singleton` の Session の呼び出しの Node が完了するのは、Session が提出をした応答を終えたときである。#2181 は、この時機に触れていない。
- #1916 の R-016 により、利用者は、完了した Node の Session の Terminal を開いて、プロセスを起こせる。そのため、Node が完了した後の Session にも、プロセスが居ることがある。
- この文書の「呼び出し」は、実行木が Session の定義を 1 回実行することを指す。呼び出しごとに、Node の実行が 1 つできる。
- この文書の「会話」は、provider CLI が持つ会話を指す。「同じ会話が続く」は、provider が、前の呼び出しのやり取りを保ったまま、次の入力を受け取ることを指す。
- この文書の「プロセス」は、provider CLI のプロセスを指す。
- この文書の「作業場所」は、Session が動く worktree を指す。
- この文書の「facet の指示」は、Releash が Session に送る指示のうち、定義の `facets` に書いた facet から組み立てた部分を指す。
- この文書の「提出の手順」は、Releash が Session に送る指示のうち、「完了時の必須アクション」の部分を指す。
- この文書の「Terminal を開く」は、利用者が Node の表の行から、その Session のタブを開くことを指す。

# Outcome

対象者は、`lifetime: singleton` の Session を持つ workflow 定義を動かす利用者である。

現在は、`singleton` の Session のプロセスが、Node が完了した後も、実行木が完了するかアーカイブされるまで残る。
Session をすべて `singleton` にした workflow では、呼ばれた Session の数だけプロセスが残る。
21 個の Session を持つ定義では、最大で 21 個のプロセスが残る。

変更後は、`singleton` の Session のプロセスも、Node が完了すると止まる。
workflow が進む間にサーバが残すプロセスは、完了していない Node の Session の分だけになる。
同じ定義が再び呼ばれると、利用者が操作しなくても、同じ会話が続く。

# Current Behavior

2026-12-17 に確認した。
実行して確かめた挙動と、コードから読み取った挙動を、節を分けて書く。
コードは main の 6dd2ff621 を読んだ。
止める Session を決めるコードの位置は、#2181 の「現状」にある。

## 実行して確かめた挙動

Releash 0.5.13 で動いている workflow の、`lifetime = "singleton"` の Session で確かめた。

- `singleton` の Session の Node が完了しても、その Session のプロセスは止まらない。
- プロセスが居る `singleton` の Session が再び呼ばれると、今回の入力の値と、今回の呼び出しへの提出の手順が、そのプロセスの同じ会話に届く。facet の指示は届かない。

### 再現手順

1. Sequence の children に `lifetime = "singleton"` の Session `spec` と、その後に実行される Command と Session を持ち、最後の Node の `rules` が `spec` へ戻る workflow を開始する。
2. `spec` の 1 回目の呼び出しで、Session が提出して応答を終える。
3. 後の Node が実行され、辺が `spec` を指して、`spec` が再び呼ばれるのを待つ。
4. `spec` のプロセスの起動時刻を見る。

### 実際の出力

手順 2 の提出の出力である。

```text
submitted: node_execution_id=0f1d4236-3895-473a-b12f-1f1461a2258f type=v6_spec
```

手順 3 で、後の Node の結果と、別の呼び出しを指す提出の手順（`--node-execution 20da0031-6e38-4d62-871a-b41d4a61c910`）が、同じ会話に届いた。
facet の指示は届かなかった。

手順 4 の出力である。
13:29:03 に `ps -o pid=,lstart=,comm=` で、`spec` の provider のプロセスを見た。

```text
67411 Thu Dec 17 13:21:39 2026     /Users/siro33950/.local/bin/claude
```

プロセスは、1 回目の呼び出しを始めた 13:21:39 に起動したものである。
1 回目の呼び出しの Node が完了した後も、同じプロセスが動いている。

## コードから読み取った挙動

実行して確かめてはいない。

- 実行木が完了すると、その実行木の `singleton` の Session のプロセスが止まる。Node が完了した後に利用者が Terminal を開いて起こしたプロセスも、このときに止まる。
- 利用者が実行木をアーカイブすると、その実行木の Session のプロセスが、`lifetime` によらず止まる。
- `transient` の Session と `lifetime` を書かない Session のプロセスは、Node が完了したときに止まる。実行木の完了では止まらない。Node が完了した後に利用者が Terminal を開いて起こしたプロセスは、実行木が完了しても残る。
- プロセスが居ない `singleton` の Session が再び呼ばれると、provider の会話の記録と作業場所があれば、同じ会話でプロセスが起き、今回の入力の値と提出の手順が届く。利用者の操作は要らない。provider の会話が記録されていなければ、Session は新しい会話で始まる。
- プロセスが居る `singleton` の Session が再び呼ばれると、provider の会話が記録される前でも、同じ会話が続く。

## 文書

- `docs/glossary/DOMAIN.md` の 126 行目は、プロセスを止める時機を次のとおりに書いている。「サーバは Node の完了時にはこのプロセスを止めず、実行木の完了時かアーカイブ時に止める。`transient` では呼び出しごとに会話を始め、Node の完了時にプロセスを止める。」
- `docs/glossary/WORKFLOW.md` と `docs/guide/workflow/` には、`singleton` の Session のプロセスを止める時機の記述が無い。`singleton`、「実行木の完了」、「Node の完了」の語を `grep` で検索し、当たった行を読んで確かめた。

# Scope / Non-goals

## Scope

- サーバが `lifetime: singleton` の Session のプロセスを止める時機。
- `docs/glossary/DOMAIN.md`、`docs/glossary/WORKFLOW.md`、`docs/guide/workflow/` の、プロセスを止める時機の記述。

## Non-goals

- `singleton` の Session の会話と作業場所を引き継ぐ規則の変更。#2181 が、#1916 の R-004 から R-006、R-008 から R-013 を変えないと定めている。

# Requirements

- R-001: `lifetime: singleton` の Session の Node が完了すると、その Session のプロセスが止まる。後に実行される Node が残っているときも、止まる。
- R-002: 実行木が完了しても、Session のプロセスは止まらない。Node が完了した後に利用者が Terminal を開いて起こした `singleton` の Session のプロセスは、`transient` の Session のプロセスと同じく、実行木が完了した後も残る。利用者が実行木をアーカイブすると、今までどおり、`singleton` の Session のプロセスも止まる。
- R-003: プロセスが止まった `singleton` の Session が、同じ実行木の中で再び呼ばれると、利用者が操作しなくても、同じ会話でプロセスが起きる。Session には、前の呼び出しのやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が届く。facet の指示は届かない。Sequence の辺でその Node に戻ったときと、その Node を child に持つ合成子が再び実行されたときの、どちらでも同じである。前の呼び出しの Node が完了した直後に再び呼ばれたときも、同じである。
- R-004: `singleton` の Session の会話と作業場所の引き継ぎは、今までどおりである。#1916 の R-004 から R-006、R-008 から R-013 が定める結果は、変わらない。
- R-005: `lifetime` を書かない Session と、`transient` の Session は、今までどおりに動く。呼び出しのたびに、新しい会話で始まり、facet の指示が届く。Node が完了すると、プロセスが止まる。

# Assumptions

なし

# Invariants

- `singleton` の Session の会話と作業場所を引き継ぐ規則を保つ。範囲は、#1916 の R-004 から R-006、R-008 から R-013 である。#2181 が変えるのは、プロセスを止める時機だけだからである。プロセスが居ない `singleton` の Session が再び呼ばれると、サーバが同じ会話でプロセスを起こすので、プロセスを残しても残さなくても、会話は同じく続く。

# Risks

- Session の Node が完了する時点で、provider の会話が記録済みであることは、確かめていない。今は、プロセスが居れば、会話が記録される前でも、同じ会話が続く。変更後は、会話が記録される前に Node が完了してプロセスが止まると、その Session は、再び呼ばれたときに新しい会話で始まり、R-003 を満たせない。
- claude と codex の CLI が、会話を再開する起動で渡した model と権限の指定どおりに動くことは、#1916 の Risks に、ヘルプの表示でしか確かめていない事項として残っている。変更後は、プロセスが止まった `singleton` の Session の 2 回目以降の呼び出しが、どれも会話を再開する起動を通る。指定が効かない provider があると、その provider の Session は R-004 を満たせない。
