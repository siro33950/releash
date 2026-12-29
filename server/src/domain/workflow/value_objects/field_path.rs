#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldPath {
    segments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldPathError {
    EmptyReference,
    InvalidSegment { position: usize, value: String },
}

impl FieldPath {
    pub fn new<I, S>(segments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            segments: segments.into_iter().map(Into::into).collect(),
        }
    }

    /// 参照 `reference`（`<名前>` か `<名前>.<field>...`）を、先頭の名前と field path に分ける。
    ///
    /// 配線、`env`、`each`、`check`、`match` のどの参照も、ここで分ける。段の規則は場所によらず同じで、
    /// 識別子の規則（[`super::NameSite::FieldPathSegment`]）に合わない段があれば失敗する。
    pub fn from_reference(reference: &str) -> Result<(String, Self), FieldPathError> {
        if reference.is_empty() {
            return Err(FieldPathError::EmptyReference);
        }
        let parts = reference.split('.').collect::<Vec<_>>();
        if let Some((position, value)) = parts
            .iter()
            .enumerate()
            .find(|(_, segment)| !is_valid_segment(segment))
        {
            return Err(FieldPathError::InvalidSegment {
                position,
                value: (*value).to_string(),
            });
        }
        let root = parts[0].to_string();
        let field_path = Self::new(parts.into_iter().skip(1));
        Ok((root, field_path))
    }

    pub fn to_reference(&self, root: &str) -> Result<String, FieldPathError> {
        if !is_valid_segment(root) {
            return Err(FieldPathError::InvalidSegment {
                position: 0,
                value: root.to_string(),
            });
        }
        if let Some((position, value)) = self
            .segments
            .iter()
            .enumerate()
            .find(|(_, segment)| !is_valid_segment(segment))
        {
            return Err(FieldPathError::InvalidSegment {
                position: position + 1,
                value: value.clone(),
            });
        }
        if self.segments.is_empty() {
            return Ok(root.to_string());
        }
        Ok(format!("{root}.{}", self.segments.join(".")))
    }

    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn as_string(&self) -> String {
        self.segments.join(".")
    }
}

impl std::fmt::Display for FieldPath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.as_string())
    }
}

/// field path の 1 段に書ける名前かを返す。規則は `NameSite::FieldPathSegment` にある。
pub(crate) fn is_valid_segment(value: &str) -> bool {
    super::NameSite::FieldPathSegment.check(value).is_ok()
}

#[cfg(test)]
#[path = "field_path_test.rs"]
mod field_path_tests;
