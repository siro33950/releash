use clap::Subcommand;
#[derive(Subcommand, Debug)]
pub enum ReviewSubcommand {
    /// review Thread 一覧を表示する。
    List {
        #[arg(long)]
        session_id: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        state: Option<String>,
        #[arg(long, requires = "session_id")]
        author: Option<String>,
        #[arg(long, requires = "session_id")]
        unread: Option<String>,
        #[arg(long = "thread-id")]
        thread_id: Vec<String>,
        /// メタ情報で絞り込む。キーと値の組を JSON のオブジェクトで書く。
        /// 指定した全部のキーを持ち、その値の型と値が一致する Thread だけを表示する。
        #[arg(long)]
        metadata: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// review Thread 詳細を表示する。
    Get {
        thread_id: String,
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        json: bool,
    },
    /// 初回 Comment とともに review Thread を作成する。
    Create {
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        content: String,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        line: Option<u32>,
        #[arg(long)]
        end_line: Option<u32>,
        /// 立てる Thread に書くメタ情報。キーと値の組を JSON のオブジェクトで書く。
        /// 値は文字列、真偽値、整数。
        #[arg(long)]
        metadata: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// open Thread に Comment を追記する。
    Comment {
        thread_id: String,
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        content: String,
        /// Thread に書くメタ情報。キーと値の組を JSON のオブジェクトで書く。
        /// 値は文字列、真偽値、整数。書いたキーの値だけが変わる。
        #[arg(long)]
        metadata: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// `--session-id` の Session の Agent として open Thread を resolve する。Thread の作成者でなくてもよい。
    Resolve {
        thread_id: String,
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        outcome: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        json: bool,
    },
    /// Thread 履歴を表示する。
    History {
        thread_id: String,
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        json: bool,
    },
}
