3. **Verify Fix**
   - Test passes now?
   - No other tests broken?
   - Issue actually resolved?

4. **If Fix Doesn't Work**
   - STOP
   - Count: How many fixes have you tried?
   - If < 3 and the hypothesis is in doubt: Return to Phase 1, re-analyze with new information
   - **If ≥ 3: STOP and question the architecture**
   - DON'T attempt Fix #4 without architectural discussion

変更した機能のテストとリポジトリが定める検査を実行する。
回帰テストがある場合は、修正前に失敗したテストを同じ条件で実行し、成功を確認する。
実行したコマンド、結果、未検証の範囲を報告する。

コードとテストは変更しない。原因の仮説が誤っているか不明なら result は investigate とし、再調査に戻す。summary に根拠と未解決の指摘を記載する。result は要件を満たせば pass、実装修正が必要なら fix、検証不能なら blocked とする。
