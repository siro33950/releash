use crate::domain::workflow::value_objects::diagnostic::DiagnosticItem;
use crate::domain::workflow::{
    DefinitionOrigin, OriginFile, WorkflowDiagnosticsTarget, WorkflowError, WorkflowSourceFormat,
};

/// 層のディレクトリの直下にある workflow 定義のファイル。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionFile {
    file: OriginFile,
    format: WorkflowSourceFormat,
}

impl DefinitionFile {
    /// ファイルを返す。
    pub fn file(&self) -> &OriginFile {
        &self.file
    }

    /// 定義の形式を返す。拡張子が `.yml` なら YAML、`.lua` なら Lua である。
    pub fn format(&self) -> WorkflowSourceFormat {
        self.format
    }
}

/// 目録の 1 件。同じ層の、同じ名前の workflow 定義である。
///
/// 名前は、定義ファイルの拡張子を除いたファイル名である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    name: String,
    /// この名前の定義ファイル。1 つである。同じ層の直下で名前が重複しているときは 2 つである。
    files: Vec<DefinitionFile>,
    /// 近い層に同じ名前の定義があって隠れているとき、優先された定義のファイル。
    /// 優先された定義は、同じ名前の定義がある層のうち、最も近い層の定義である。
    hidden_by: Vec<DefinitionFile>,
}

impl CatalogEntry {
    /// workflow の名前を返す。名前の規則に合わないファイル名も、そのまま返す。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// この定義のファイルがある層を返す。
    pub fn origin(&self) -> DefinitionOrigin {
        self.files[0].file.origin()
    }

    /// この名前の定義ファイルを返す。重複しているときは 2 つ、していないときは 1 つである。
    pub fn files(&self) -> &[DefinitionFile] {
        &self.files
    }

    /// 隠れているとき、優先された定義のファイルを返す。隠れていないときは空。
    ///
    /// 優先された定義は、同じ名前の定義がある層のうち、最も近い層の定義である。
    /// 同じ名前の定義が 3 つの層の全部にあるとき、利用者の層の定義と builtin の定義は、
    /// どちらもリポジトリの層の定義のファイルを返す。
    pub fn hidden_by(&self) -> &[DefinitionFile] {
        &self.hidden_by
    }

    /// 同じ層の直下で、名前が重複しているかを返す。
    pub fn is_duplicated(&self) -> bool {
        self.files.len() > 1
    }

    /// 定義の形式を返す。名前が重複しているときは、形式が 1 つに決まらないので None。
    pub fn format(&self) -> Option<WorkflowSourceFormat> {
        match self.files.as_slice() {
            [file] => Some(file.format),
            _ => None,
        }
    }

    /// ファイルを解釈する前に決まる Diagnostic を返す。
    ///
    /// - 名前が workflow 名の規則に合わないとき（`validation::validate_name` の失敗）、
    ///   そのファイルに、その失敗の code（`WFS006`）と文言の Error
    /// - 同じ層の直下で名前が重複しているとき、2 つのファイルのそれぞれに `WFS006` の Error。
    ///   message は `workflow name '<名前>' is duplicated` である。
    ///
    /// どの Diagnostic も、対象の workflow 名と対象のファイルを持つ。
    pub fn diagnostics(&self) -> Vec<DiagnosticItem> {
        use super::diagnostic::{DiagnosticStage, Severity};
        let mut items = Vec::new();
        for file in &self.files {
            let mut add = |code: &str, message: String| {
                let item = DiagnosticItem {
                    code: code.into(),
                    severity: Severity::Error,
                    stage: DiagnosticStage::ParseShape,
                    span: None,
                    message,
                    workflow_name: Some(self.name.clone()),
                    node_name: None,
                    facet: None,
                    field: Some("name".into()),
                    file: Some(file.file.clone()),
                };
                items.push(item);
            };
            if let Err(error) = crate::domain::workflow::validation::validate_name(&self.name) {
                add(error.diagnostic_code(), error.to_string());
            }
            if self.is_duplicated() {
                add(
                    "WFS006",
                    format!("workflow name '{}' is duplicated", self.name),
                );
            }
        }
        items
    }

    /// 解釈する定義ファイルを返す。
    ///
    /// [`Self::diagnostics`] が Error を返す定義は解釈しないので None。
    pub(in crate::domain::workflow) fn readable_file(&self) -> Option<&DefinitionFile> {
        self.diagnostics().is_empty().then(|| &self.files[0])
    }
}

/// workflow 定義の目録。名前ごとに、使われる定義と隠れた定義を決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowCatalog {
    entries: Vec<CatalogEntry>,
}

impl WorkflowCatalog {
    /// 各層のディレクトリの直下にあるファイル `files` から、目録を作る。
    ///
    /// - 拡張子が `.yml` か `.lua` のファイルだけを定義にする。ほかのファイルは無視する。
    /// - 同じ層で名前が同じ `.yml` と `.lua` は、重複した 1 件にまとめる。
    /// - 同じ名前の定義が複数の層にあるとき、最も近い層（`DefinitionOrigin` の並びで先の層）の定義を
    ///   使われる定義にし、ほかの層の定義を隠れた定義にする。隠れた定義は、どれも、使われる定義のファイルを
    ///   `hidden_by` に持つ。
    /// - 使われる定義に誤りがあるときも、重複しているときも、ほかの層の定義は隠れる。
    pub fn new(files: Vec<OriginFile>) -> Self {
        let mut groups = std::collections::BTreeMap::new();
        for file in files {
            let Some((name, extension)) = file.relative_path().rsplit_once('.') else {
                continue;
            };
            if name.contains('/') {
                continue;
            }
            let format = match extension {
                "yml" => WorkflowSourceFormat::Yaml,
                "lua" => WorkflowSourceFormat::Lua,
                _ => continue,
            };
            groups
                .entry((name.to_owned(), file.origin()))
                .or_insert_with(Vec::new)
                .push(DefinitionFile { file, format });
        }
        let mut entries: Vec<CatalogEntry> = Vec::new();
        for ((name, _), mut files) in groups {
            files.sort_by(|a, b| a.file.relative_path().cmp(b.file.relative_path()));
            let hidden_by = entries
                .last()
                .filter(|entry| entry.name == name)
                .map(|entry| {
                    if entry.hidden_by.is_empty() {
                        entry.files.clone()
                    } else {
                        entry.hidden_by.clone()
                    }
                })
                .unwrap_or_default();
            entries.push(CatalogEntry {
                name,
                files,
                hidden_by,
            });
        }
        Self { entries }
    }

    /// 目録の全件を返す。隠れた定義も含む。
    ///
    /// 名前の昇順に並べ、同じ名前では近い層の定義を先にする。
    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// 隠れていない定義を全件返す。並びは [`Self::entries`] と同じである。
    pub fn used(&self) -> Vec<&CatalogEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.hidden_by.is_empty())
            .collect()
    }

    /// 名前 `name` で使われる定義を返す。隠れた定義は返さない。その名前の定義が無ければ None。
    pub fn find(&self, name: &str) -> Option<&CatalogEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// 名前 `name` で使われる定義を返す。
    ///
    /// その名前の定義が無ければ `WorkflowError::NotFound` で失敗する。
    pub fn get(&self, name: &str) -> Result<&CatalogEntry, WorkflowError> {
        self.find(name)
            .ok_or_else(|| WorkflowError::NotFound(name.into()))
    }

    /// 診断の対象 `target` で、ファイルを解釈して診断する定義を返す。隠れた定義は返さない。
    ///
    /// 層ごとに診断するかは、`WorkflowDiagnosticsTarget::diagnoses` が決める。
    pub fn diagnosed(&self, target: &WorkflowDiagnosticsTarget) -> Vec<&CatalogEntry> {
        self.used()
            .into_iter()
            .filter(|entry| target.diagnoses(entry.origin()))
            .collect()
    }
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod catalog_tests;
