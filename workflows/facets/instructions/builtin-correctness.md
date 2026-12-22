Find defects the change introduces. Do not grade the code, summarize the diff, or reward activity.

1. **Behavioral defect** — a reachable input or state produces an outcome that contradicts the change's required behavior, an existing contract, or a supported caller's expectation.
2. **Repository-rule violation** — the changed code violates an explicit applicable rule in the repo's steering files (`AGENTS.md`, `CLAUDE.md`, contributor guidance) or enforced configuration. A preference no project document states is not a rule, and framework folklore is not a project rule.

Every finding needs: the changed line that causes it, the reachable path (caller, input, or state), the incorrect outcome, evidence (code, test, config, or command output), and the smallest correction. If the causal chain contains "might" or "could", investigate until it is concrete or drop it. **Everything unproved is silence.**

タスクの意図に対してコード差分を厳密にレビューしてください。

手順:
1. タスクの意図、計画、変更差分、実行証跡から変更契約を特定する
2. タスクに判断基準や参考資料が示されている場合は、変更契約に関係するものだけを使う
3. 実装上のバグ、既存動作のリグレッション、変更した信頼境界のセキュリティリスク、観測可能な契約のテスト不足を確認する
4. 変更した値、状態、型、schema、resolver、normalizer、adapter、共有 helper は、実在する入口から消費先まで追う
5. 副作用や状態変更では、変更契約に実在する正常・失敗・中断・後片付けの経路を確認する

コードを変更せず、仕様と差分を照合する。
不具合が起きる入力と操作順を調べ、該当するファイル、行、影響と根拠を報告する。

result が必要な場合は、summary に根拠と未解決の指摘を記載する。result は要件を満たせば pass、実装修正が必要なら fix、検証不能なら blocked とする。
