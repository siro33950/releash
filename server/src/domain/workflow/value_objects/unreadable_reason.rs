/// 保存された内容が原因で、今の版が実行木を読み込めない理由。
///
/// `fact_type` は、復元できなかった事実の種類の名前である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnreadableReason {
    /// 今の版が知らない種類の事実がある。
    UnknownFactType { fact_type: String },
    /// 事実の中身の形が、今の版と合わない。
    FactShapeMismatch { fact_type: String },
    /// 終わっていない実行木で、開始時に記録した workflow 定義を今の版で読めない。
    /// 復元できなかった事実は、実行木の最初の事実である。
    DefinitionUnreadable { fact_type: String },
    /// 事実は 1 件ずつ復元できるが、その並びから実行木の状態を導けない。
    StateUnderivable,
}
