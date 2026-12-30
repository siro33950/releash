use crate::domain::workflow::{
    DefinitionOrigin, DefinitionOrigins, OriginFile, PromptFile, PromptFileRepository, PromptPath,
    WorkflowError,
};

#[derive(Debug, Clone, Default)]
pub struct WorkflowPromptFileRepository;

#[async_trait::async_trait]
impl PromptFileRepository for WorkflowPromptFileRepository {
    async fn locate(
        &self,
        origins: &DefinitionOrigins,
        path: &PromptPath,
    ) -> Result<std::collections::BTreeSet<DefinitionOrigin>, WorkflowError> {
        let dirs = origins.directories();
        let path = path.clone();
        crate::common::operation_context::spawn_blocking(move || {
            let mut found = std::collections::BTreeSet::new();
            for dir in dirs {
                let file = dir.prompt(&path);
                match std::fs::metadata(file.location()) {
                    Ok(metadata) if metadata.is_file() => {
                        found.insert(dir.origin());
                    }
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) => {}
                    Err(error) => {
                        return Err(WorkflowError::technical(format!(
                            "failed to locate prompt {}: {error}",
                            file.location().display()
                        )))
                    }
                }
            }
            Ok(found)
        })
        .await
        .map_err(|error| WorkflowError::technical(error.to_string()))?
    }

    async fn get(&self, file: &OriginFile) -> Result<PromptFile, WorkflowError> {
        let file = file.clone();
        crate::common::operation_context::spawn_blocking(move || {
            let location = file.location();
            let read_error = |error: std::io::Error| {
                WorkflowError::technical(format!(
                    "failed to read prompt {}: {error}",
                    location.display()
                ))
            };
            let directory = file.directory().canonicalize().map_err(read_error)?;
            let canonical = location.canonicalize().map_err(read_error)?;
            if !canonical.starts_with(&directory) {
                return Err(WorkflowError::technical(format!(
                    "prompt outside workflow directory: {}",
                    location.display()
                )));
            }
            let content = std::fs::read_to_string(&canonical).map_err(read_error)?;
            Ok(PromptFile::restore(file, content))
        })
        .await
        .map_err(|error| WorkflowError::technical(error.to_string()))?
    }
}
