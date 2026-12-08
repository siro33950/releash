use std::collections::BTreeMap;

/// workflow の中を流れる値。
///
/// Artifact の値、Fanout の item、`inputs` に束縛した値、実行木の開始時の request を表す。
/// 保存する形・通信の形との変換は adaptor が行う。
/// 値を文字として渡すときの形は workflow の規則としてこの型が持つ。
#[derive(Debug, Clone, PartialEq)]
pub enum WorkflowValue {
    Null,
    Boolean(bool),
    /// 整数。
    Integer(WorkflowInteger),
    /// 有限の浮動小数点数。
    Number(FiniteNumber),
    String(String),
    List(Vec<WorkflowValue>),
    Object(BTreeMap<String, WorkflowValue>),
}

/// i64 か u64 に収まる整数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowInteger(i128);

impl From<i64> for WorkflowInteger {
    fn from(value: i64) -> Self {
        Self(i128::from(value))
    }
}

impl From<u64> for WorkflowInteger {
    fn from(value: u64) -> Self {
        Self(i128::from(value))
    }
}

impl WorkflowInteger {
    /// i64 に収まるときの値。収まらないときは `None`。
    pub fn as_i64(self) -> Option<i64> {
        self.0.try_into().ok()
    }

    /// 負でないときの値。負のときは `None`。
    pub fn as_u64(self) -> Option<u64> {
        self.0.try_into().ok()
    }
}

/// 有限の浮動小数点数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FiniteNumber(f64);

impl FiniteNumber {
    /// 有限の値から作る。NaN と無限大からは作れず `None` になる。
    pub fn new(value: f64) -> Option<Self> {
        value.is_finite().then_some(Self(value))
    }

    /// 値。
    pub fn get(self) -> f64 {
        self.0
    }
}

impl WorkflowValue {
    fn json_text(&self, depth: Option<usize>) -> String {
        fn quoted(text: &str) -> String {
            use std::fmt::Write;
            let mut out = String::from("\"");
            for c in text.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    '\u{8}' => out.push_str("\\b"),
                    '\u{c}' => out.push_str("\\f"),
                    c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
        let child = depth.map(|n| n + 1);
        fn collection(
            open: char,
            close: char,
            entries: impl Iterator<Item = String>,
            depth: Option<usize>,
        ) -> String {
            let mut result = open.to_string();
            for (index, value) in entries.enumerate() {
                if index > 0 {
                    result.push(',');
                }
                if let Some(n) = depth {
                    result.push('\n');
                    result.push_str(&"  ".repeat(n + 1));
                }
                result.push_str(&value);
            }
            if let Some(n) = depth.filter(|_| result.len() > 1) {
                result.push('\n');
                result.push_str(&"  ".repeat(n));
            }
            result.push(close);
            result
        }
        match self {
            Self::Null => "null".into(),
            Self::Boolean(b) => b.to_string(),
            Self::Integer(n) => n.0.to_string(),
            Self::Number(n) => format!("{:?}", n.get()),
            Self::String(s) => quoted(s),
            Self::List(items) => {
                collection('[', ']', items.iter().map(|v| v.json_text(child)), depth)
            }
            Self::Object(fields) => collection(
                '{',
                '}',
                fields.iter().map(|(k, v)| {
                    let separator = if depth.is_some() { ": " } else { ":" };
                    format!("{}{separator}{}", quoted(k), v.json_text(child))
                }),
                depth,
            ),
        }
    }

    /// field を持たない Object。
    pub fn empty_object() -> Self {
        Self::Object(BTreeMap::new())
    }

    /// Object の field `field` の値。Object でないとき、field が無いときは `None`。
    pub fn get(&self, field: &str) -> Option<&WorkflowValue> {
        self.as_object()?.get(field)
    }

    /// String の中身。String でないときは `None`。
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Boolean の中身。Boolean でないときは `None`。
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            _ => None,
        }
    }

    /// i64 に収まる整数の値。整数でないとき、i64 に収まらないときは `None`。
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => value.as_i64(),
            _ => None,
        }
    }

    /// u64 に収まる整数の値。整数でないとき、負のときは `None`。
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Integer(value) => value.as_u64(),
            _ => None,
        }
    }

    /// 整数か。`Integer` が整数である。
    pub fn is_integer(&self) -> bool {
        matches!(self, Self::Integer(_))
    }

    /// 数か。整数と `Number` が数である。
    pub fn is_number(&self) -> bool {
        matches!(self, Self::Integer(_) | Self::Number(_))
    }

    /// List の要素。List でないときは `None`。
    pub fn as_list(&self) -> Option<&[WorkflowValue]> {
        match self {
            Self::List(value) => Some(value),
            _ => None,
        }
    }

    /// Object の field。Object でないときは `None`。
    pub fn as_object(&self) -> Option<&BTreeMap<String, WorkflowValue>> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }

    /// field `name` を `value` にした新しい Object。
    ///
    /// 同じ名前の field があれば値を差し替え、無ければ加える。元の値は変えない。
    /// Object でないときは `None`。
    pub fn with_field(&self, name: &str, value: WorkflowValue) -> Option<WorkflowValue> {
        let mut fields = self.as_object()?.clone();
        fields.insert(name.into(), value);
        Some(Self::Object(fields))
    }

    /// compact JSON テキスト。
    ///
    /// String は引用符で囲み、`"`・`\`・制御文字を JSON の規則でエスケープする。ASCII 以外の文字はエスケープしない。
    /// Object の field は名前の昇順に並べる。空白と改行は入れない。
    pub fn to_compact_json_text(&self) -> String {
        self.json_text(None)
    }

    /// 字下げした JSON テキスト。
    ///
    /// 文字のエスケープと field の並びは `to_compact_json_text` と同じである。
    /// List の要素と Object の field を 1 行ずつ、深さごとに空白 2 つで字下げして書き、
    /// field の名前と値の間は `": "` にする。空の List は `[]`、空の Object は `{}` と書く。
    /// Session に渡す入力パラメータのブロックがこの形で値を渡す。
    pub fn to_pretty_json_text(&self) -> String {
        self.json_text(Some(0))
    }

    /// 参照した値を文字として渡すときの形。
    ///
    /// String は引用符を付けずに中身をそのまま、それ以外は `to_compact_json_text` の compact JSON テキストにする。
    /// Command の `env` とテンプレート `{{ }}` がこの形で値を渡す。
    pub fn to_reference_text(&self) -> String {
        match self {
            WorkflowValue::String(value) => value.clone(),
            value => value.to_compact_json_text(),
        }
    }
}

#[cfg(test)]
#[path = "workflow_value_test.rs"]
mod workflow_value_tests;
