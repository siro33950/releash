1. **Create Failing Test Case**
   - Simplest possible reproduction
   - Automated test if possible
   - One-off test script if no framework
   - MUST have before fixing

原因の報告を読み、報告された不具合を捕まえる回帰テストを追加する。
実装は変更しない。
テストを実行し、その不具合で失敗したことを確認できた場合だけ、テスト名と実行方法と失敗内容を提出する。

原因と修正方針も summary に含める。再調査後も元の回帰テストの期待値を弱めない。
