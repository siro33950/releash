regression の条件で回帰テストを実行し、関連する動作も確かめる。実装やテストは変更しない。
summary に実行内容と結果を書く。result は解消を確認できたら pass、同じ原因の修正が足りなければ fix、hypothesis を見直す必要があれば investigate、確認できなければ blocked とする。
feedback は fix のときだけ残る不具合と再現条件を、observation は investigate のときだけ仮説に反する観測事実を書く。該当しない欄は空文字にする。
