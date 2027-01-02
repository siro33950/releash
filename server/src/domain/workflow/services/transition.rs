//! Pure workflow approval transition decisions.

use crate::domain::workflow::value_objects::CallPlacement;

/// 既定の完了条件（session 二信号 / command exit code / fanout 全子完了）を
/// 満たした node の処遇。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionDisposition {
    Complete,
    RequestApproval,
}

/// 本来の完了条件を満たした呼び出しを、完了にするか、承認待ちにするかを決める。
///
/// `placement` は、その呼び出しの置き場所が決める扱いである。`options` の `approval` が真なら `RequestApproval`、偽なら
/// `Complete` を返す。同じ Node の呼び出しでも、要素に `approval: true` を書いた置き場所の呼び出しだけが
/// 承認待ちになる。Session、Command、Sequence、Fanout のどれでも同じである。
pub fn decide_completion_disposition(placement: CallPlacement) -> CompletionDisposition {
    if placement.options.approval {
        CompletionDisposition::RequestApproval
    } else {
        CompletionDisposition::Complete
    }
}
