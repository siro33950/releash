use crate::domain::workflow::{
    services::prompt_loading::{prompt_diagnostic, prompt_references, MissingPromptReference},
    value_objects::diagnostic::Severity,
    DefinitionErrorKind, DefinitionOrigin, DiagnosticKind, PromptPath,
};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::domain::workflow::services::prompt_loading::ResolvedPrompts;
use crate::domain::workflow::value_objects::diagnostic::{DiagnosticItem, DiagnosticSpan};
use crate::domain::workflow::{
    CatalogEntry, DefinitionFile, WorkflowDefinitionContent, WorkflowError,
    WorkflowExecutionSummary,
};

/// 定義ファイル 1 つを解釈した結果。
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedDefinition {
    /// 解釈と検査で Error の Diagnostic が出なかった。
    Valid {
        /// 解釈した内容。`name` は、目録の名前（拡張子を除いたファイル名）である。
        content: WorkflowDefinitionContent,
        /// Node の名前ごとの、定義ファイルの中の位置。
        node_spans: HashMap<String, DiagnosticSpan>,
    },
    /// ファイルを読めなかった、または解釈か検査で Error の Diagnostic が出た。
    /// その Diagnostic を持つ。`prompts` のファイルについての Diagnostic は含まない。
    Invalid(Vec<DiagnosticItem>),
}

/// 名前と層で識別され、目録の 1 件と解釈した結果を所有する workflow 定義。
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowDefinition {
    entry: CatalogEntry,
    content: Result<WorkflowDefinitionContent, WorkflowError>,
    diagnostics: Vec<DiagnosticItem>,
    node_spans: HashMap<String, DiagnosticSpan>,
}

impl WorkflowDefinition {
    /// 目録の 1 件 `entry` を、定義ファイルを解釈する `parse` で復元する。
    ///
    /// 解釈するファイルがある定義でだけ、そのファイルを渡して `parse` を 1 回呼ぶ。
    /// 解釈するファイルが無い定義（名前の規則に合わない、同じ層の直下で重複している）では
    /// `parse` を呼ばない。そのときの内容は、`entry.diagnostics()` を持つ
    /// `WorkflowError::Diagnostics` の失敗になる。
    ///
    /// 内容は、`ParsedDefinition::Valid` なら解釈した内容、`Invalid` ならその Diagnostic を持つ
    /// `WorkflowError::Diagnostics` の失敗である。`Invalid` の Diagnostic には、対象の workflow 名と
    /// 対象のファイルを入れる。内容の失敗は、どれも `WorkflowError::Diagnostics` である。
    pub fn restore(
        entry: CatalogEntry,
        parse: impl FnOnce(&DefinitionFile) -> ParsedDefinition,
    ) -> Self {
        let mut diagnostics = entry.diagnostics();
        let mut node_spans = HashMap::new();
        let content = match entry.readable_file().map(parse) {
            None => Err(WorkflowError::Diagnostics(diagnostics.clone())),
            Some(ParsedDefinition::Valid {
                content,
                node_spans: spans,
            }) => {
                node_spans = spans;
                Ok(content)
            }
            Some(ParsedDefinition::Invalid(mut items)) => {
                for item in &mut items {
                    item.workflow_name = Some(entry.name().into());
                    item.file = Some(entry.files()[0].file().clone());
                }
                diagnostics = items;
                Err(WorkflowError::Diagnostics(diagnostics.clone()))
            }
        };
        Self {
            entry,
            content,
            diagnostics,
            node_spans,
        }
    }

    /// 目録の 1 件を返す。名前、層、ファイル、隠れているかを持つ。
    pub fn entry(&self) -> &CatalogEntry {
        &self.entry
    }

    /// 解釈した内容、または解釈できなかった理由を返す。
    pub fn content(&self) -> Result<&WorkflowDefinitionContent, &WorkflowError> {
        self.content.as_ref()
    }

    /// この定義の Diagnostic を全件返す。一覧、詳細、起動、診断は、どれもこの結果を使う。
    ///
    /// 次の順に並べる。どの Diagnostic も、対象の workflow 名と対象のファイルを持つ。
    ///
    /// 1. `CatalogEntry::diagnostics` の Diagnostic
    /// 2. builtin の定義では、`DiagnosticKind::BuiltinWorkflow` の知らせ（`ビルトインワークフロー '<名前>'`）
    /// 3. `ParsedDefinition::Invalid` の Diagnostic。ファイルを読めなかった定義では、Repository が作る
    ///    `DiagnosticKind::Syntax` の Error 1 件である
    /// 4. Session の `prompts` の指定ごとの Diagnostic。位置は、その Node の定義ファイルの中の位置である。
    ///    - 書き方に合わない指定（`PromptPath::new` の失敗）は、値の形の誤り（`DefinitionErrorKind::InvalidValue`）。
    ///      message は `InvalidPromptPath` が決める。ファイルは探さない
    ///    - 使われるファイルがどの層にも無いパスは、解決できない参照（`DefinitionErrorKind::UnresolvedReference`）。
    ///      message は `MissingPromptReference` が決める
    ///
    ///    ファイルの本文は検査しない。`prompts` を書かない Session に、Diagnostic は無い。
    pub fn diagnostics(&self, prompts: &ResolvedPrompts) -> Vec<DiagnosticItem> {
        let mut items = self.diagnostics.clone();
        let name = self.entry.name();
        let file = self.entry.files()[0].file();
        if self.entry.origin() == DefinitionOrigin::Builtin {
            let info = DiagnosticItem {
                workflow_name: Some(name.into()),
                file: Some(file.clone()),
                ..DiagnosticItem::new(
                    DiagnosticKind::BuiltinWorkflow,
                    format!("ビルトインワークフロー '{name}'"),
                )
            };
            items.insert(
                if self.entry.readable_file().is_some() {
                    0
                } else {
                    items.len()
                },
                info,
            );
        }
        let Ok(content) = self.content() else {
            return items;
        };
        for (node, kind, spec) in prompt_references(content) {
            let mut add = |mut item: DiagnosticItem| {
                item.span = self.node_spans.get(node).cloned();
                item.file = Some(file.clone());
                items.push(item);
            };
            let path = match PromptPath::new(spec) {
                Ok(path) => path,
                Err(error) => {
                    add(prompt_diagnostic(
                        name,
                        node,
                        kind,
                        spec,
                        DefinitionErrorKind::InvalidValue.into(),
                        error.to_string(),
                    ));
                    continue;
                }
            };
            if prompts.used(&path).is_none() {
                let error = MissingPromptReference {
                    node: node.into(),
                    kind,
                    path,
                };
                add(prompt_diagnostic(
                    name,
                    node,
                    kind,
                    spec,
                    DefinitionErrorKind::UnresolvedReference.into(),
                    error.to_string(),
                ));
            }
        }
        items
    }

    /// 起動に使う内容を返す。
    ///
    /// [`Self::diagnostics`] に Error が 1 件でもあれば、その Error の Diagnostic を全件持つ
    /// `WorkflowError::Diagnostics` で失敗する。ファイルを読めなかった定義の Error も、この Error に入る。
    pub fn startable_content(
        &self,
        prompts: &ResolvedPrompts,
    ) -> Result<&WorkflowDefinitionContent, WorkflowError> {
        let content = self.content().map_err(Clone::clone)?;
        let errors: Vec<_> = self
            .diagnostics(prompts)
            .into_iter()
            .filter(|item| item.severity() == Severity::Error)
            .collect();
        if errors.is_empty() {
            Ok(content)
        } else {
            Err(WorkflowError::Diagnostics(errors))
        }
    }

    /// 外部エディタに渡す、層のディレクトリとファイルを返す。リポジトリの層と利用者の層の定義で返す。
    ///
    /// 定義の詳細が client に伝える「外部エディタで開けるか」は、これが成功するかである。
    /// client は、層の種類や重複から、開けるかを決めない。
    ///
    /// - builtin の定義は、`WorkflowError::Validation`（`ビルトインワークフローは外部エディタで開けません`）で拒否する。
    /// - 名前が重複している定義は、どのファイルも返さず、重複の Diagnostic を持つ
    ///   `WorkflowError::Diagnostics` で拒否する。
    pub fn editor_paths(&self) -> Result<[PathBuf; 2], WorkflowError> {
        let [file] = self.entry.files() else {
            return Err(WorkflowError::Diagnostics(self.entry.diagnostics()));
        };
        file.file().editor_paths().ok_or_else(|| {
            WorkflowError::validation("ビルトインワークフローは外部エディタで開けません")
        })
    }

    /// この定義と同じ名前の workflow の実行が続いているかを、続いている実行 `running` から決める。
    ///
    /// 隠れていない定義で、名前が同じ実行が `running` にあるときに真。隠れた定義は偽である。
    /// `running` は、全部の worktree で続いている実行である。実行の worktree は見ないので、
    /// worktree を対象にした目録の定義でも、ほかの worktree で続いている同じ名前の実行で真になる。
    pub fn is_running(&self, running: &[WorkflowExecutionSummary]) -> bool {
        self.entry.hidden_by().is_empty()
            && running
                .iter()
                .any(|execution| execution.workflow_name == self.entry.name())
    }
}

#[cfg(test)]
#[path = "workflow_definition_test.rs"]
mod workflow_definition_tests;
