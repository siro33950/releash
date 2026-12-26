use crate::domain::workflow::{
    value_objects::diagnostic::{DiagnosticItem, DiagnosticStage, Severity},
    CatalogEntry, DefinitionFile, DefinitionOrigins, ParsedDefinition, WorkflowCatalog,
    WorkflowDefinition, WorkflowDefinitionRepository, WorkflowError, WorkflowSourceFormat,
};

#[derive(Debug, Clone, Default)]
pub struct WorkflowDefinitionFileRepository;

#[async_trait::async_trait]
impl WorkflowDefinitionRepository for WorkflowDefinitionFileRepository {
    async fn catalog(&self, origins: &DefinitionOrigins) -> Result<WorkflowCatalog, WorkflowError> {
        let dirs: Vec<crate::domain::workflow::OriginDirectory> = origins.directories();
        crate::common::operation_context::spawn_blocking(move || {
            let mut files = Vec::new();
            for dir in dirs {
                let entries = match std::fs::read_dir(dir.path()) {
                    Ok(entries) => entries,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::NotFound
                            || (error.kind() == std::io::ErrorKind::NotADirectory
                                && dir.non_directory_is_absent()) =>
                    {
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

    async fn get(
        &self,
        origins: &DefinitionOrigins,
        entry: &CatalogEntry,
    ) -> Result<WorkflowDefinition, WorkflowError> {
        let origins = origins.clone();
        let entry = entry.clone();
        crate::common::operation_context::spawn_blocking(move || {
            let name = entry.name().to_owned();
            WorkflowDefinition::restore(entry, |file| parse(file, &name, &origins))
        })
        .await
        .map_err(|error| WorkflowError::technical(error.to_string()))
    }
}

fn io_error(error: std::io::Error) -> WorkflowError {
    WorkflowError::technical(error.to_string())
}

fn parse(file: &DefinitionFile, name: &str, origins: &DefinitionOrigins) -> ParsedDefinition {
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
        WorkflowSourceFormat::Lua => super::diagnostics::diagnose_layered_lua_workflow_source(
            origins,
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
