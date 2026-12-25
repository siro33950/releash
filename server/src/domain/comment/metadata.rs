use std::collections::BTreeMap;

use super::Error;

/// 1 回の作成または追記で書けるメタ情報の大きさの上限。
const MAX_WRITTEN_METADATA_BYTES: usize = 65_536;

/// Thread のメタ情報の値。
///
/// 文字列、真偽値、整数のどれかで、型ごと保つ。整数の 3 と文字列の `"3"` は別の値である。
/// 入れ子のオブジェクト、配列、小数、null は、この型で表せない。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MetadataValue {
    Text(String),
    Boolean(bool),
    /// 符号付き 64 bit の整数。
    Integer(i64),
}

/// Thread のメタ情報。キーと値の組を 0 個以上持ち、1 つのキーが持つ値は 1 つである。
///
/// Thread が今の状態として持つメタ情報、作成と追記の 1 回の操作で書いたメタ情報、
/// 一覧を絞り込む指定の 3 つを表す。キーの名前と値の意味は検査しない。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Metadata(BTreeMap<String, MetadataValue>);

impl FromIterator<(String, MetadataValue)> for Metadata {
    /// キーと値の組から作る。同じキーの組が複数あるときは、最後の組の値を持つ。
    fn from_iter<I: IntoIterator<Item = (String, MetadataValue)>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}

impl Metadata {
    /// キーと値の組を、キーの昇順で返す。
    pub fn iter(&self) -> impl Iterator<Item = (&str, &MetadataValue)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// 1 回の作成または追記で書くメタ情報として、大きさが上限に収まるかを検査する。
    ///
    /// 大きさは、全部の組の、キーのバイト数と文字列の値のバイト数の合計である。
    /// 真偽値と整数の値は数えない。
    /// 合計が `MAX_WRITTEN_METADATA_BYTES` を超えるときは `Error::InvalidInput` を返す。
    /// Thread が今の状態として持つメタ情報と、一覧を絞り込む指定には、この検査を使わない。
    pub(crate) fn validate_written(&self) -> Result<(), Error> {
        let mut bytes = 0;
        for (key, value) in self.iter() {
            bytes += key.len();
            if let MetadataValue::Text(text) = value {
                bytes += text.len();
            }
            if bytes > MAX_WRITTEN_METADATA_BYTES {
                return Err(Error::InvalidInput(format!(
                    "metadata must be at most {MAX_WRITTEN_METADATA_BYTES} bytes"
                )));
            }
        }
        Ok(())
    }

    /// 今のメタ情報に、1 回の操作で書いたメタ情報を反映した後のメタ情報を返す。
    ///
    /// 今のメタ情報に無いキーは足し、すでにあるキーの値は書いた値に置き換える。
    /// 書かなかったキーの値は変えない。自身と `written` は変えない。
    pub(crate) fn merged(&self, written: &Metadata) -> Metadata {
        let mut merged = self.clone();
        for (key, value) in &written.0 {
            merged.0.insert(key.clone(), value.clone());
        }
        merged
    }

    /// 一覧を絞り込む指定に一致するかを判定する。
    ///
    /// 指定の全部のキーを持ち、その値の型と値が指定と同じときに一致する。
    /// 指定が組を持たないときは、どのメタ情報も一致する。
    pub(crate) fn satisfies(&self, wanted: &Metadata) -> bool {
        wanted
            .iter()
            .all(|(key, value)| self.0.get(key) == Some(value))
    }
}

#[cfg(test)]
#[path = "metadata_test.rs"]
mod metadata_tests;
