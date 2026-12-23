use std::path::PathBuf;

use super::storage;
use crate::domain::workflow::{
    value_objects::diagnostic::{DiagnosticItem, DiagnosticStage, Severity},
    CatalogEntry, DefinitionFile, DefinitionOrigins, ParsedDefinition, WorkflowCatalog,
    WorkflowDefinition, WorkflowDefinitionRepository, WorkflowError, WorkflowSourceFormat,
};

#[derive(Debug, Clone, Default)]
pub struct WorkflowDefinitionFileRepository;

impl WorkflowDefinitionFileRepository {
    pub(crate) fn default_workflows_dir() -> PathBuf {
        storage::workflows_dir()
    }
}

#[async_trait::async_trait]
impl WorkflowDefinitionRepository for WorkflowDefinitionFileRepository {
    async fn catalog(&self, origins: &DefinitionOrigins) -> Result<WorkflowCatalog, WorkflowError> {
        let dirs: [crate::domain::workflow::OriginDirectory; 2] = origins.directories();
        crate::common::operation_context::spawn_blocking(move || {
            let mut files = Vec::new();
            for dir in dirs {
                let entries = match std::fs::read_dir(dir.path()) {
                    Ok(entries) => entries,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if dir.must_exist() {
                            return Err(WorkflowError::NotFound(format!(
                                "directory does not exist: {}",
                                dir.path().display()
                            )));
                        }
                        continue;
                    }
                    Err(error) => return Err(io_error(error)),
                };
                for entry in entries {
                    let entry = entry.map_err(io_error)?;
                    let Some(file) = entry.file_name().to_str().and_then(|name| dir.child(name))
                    else {
                        continue;
                    };
                    if std::fs::metadata(entry.path()).is_ok_and(|metadata| !metadata.is_file()) {
                        continue;
                    }
                    files.push(file);
                }
            }
            Ok(WorkflowCatalog::new(files))
        })
        .await
        .map_err(|error| WorkflowError::technical(error.to_string()))?
    }

    async fn get(&self, entry: &CatalogEntry) -> Result<WorkflowDefinition, WorkflowError> {
        let entry = entry.clone();
        crate::common::operation_context::spawn_blocking(move || {
            let name = entry.name().to_owned();
            WorkflowDefinition::restore(entry, |file| parse(file, &name))
        })
        .await
        .map_err(|error| WorkflowError::technical(error.to_string()))
    }
}

fn io_error(error: std::io::Error) -> WorkflowError {
    WorkflowError::technical(error.to_string())
}

fn parse(file: &DefinitionFile, name: &str) -> ParsedDefinition {
    let path = file.file().location();
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            return ParsedDefinition::Invalid(vec![DiagnosticItem {
                code: "WFS001".into(),
                severity: Severity::Error,
                stage: DiagnosticStage::ParseShape,
                span: None,
                message: format!("ワークフロー '{name}' の読み込みに失敗: {error}"),
                workflow_name: None,
                node_name: None,
                facet: None,
                field: None,
                file: None,
            }])
        }
    };
    let result = match file.format() {
        WorkflowSourceFormat::Yaml => {
            super::diagnostics::diagnose_workflow_source(&source, Some(name))
        }
        WorkflowSourceFormat::Lua => super::diagnostics::diagnose_lua_workflow_source(
            file.file().relative_path(),
            &source,
            path.parent().expect("definition directory"),
            Some(name),
        ),
    };
    if result.has_errors() {
        return ParsedDefinition::Invalid(result.diagnostics);
    }
    match result.workflow {
        Some(content) => ParsedDefinition::Valid {
            content,
            node_spans: result.node_spans,
        },
        _ => ParsedDefinition::Invalid(result.diagnostics),
    }
}
