use std::path::Path;

use crate::domain::child_process_environment::CliSearchPath;
use crate::infrastructure::platform::path_aliases::PathAliases;

pub(crate) fn prepare_cli_search_path(data_dir: &Path) -> std::io::Result<CliSearchPath> {
    let aliases = PathAliases::from_runtime(data_dir.to_owned())?;
    let directory = aliases.ensure_wrappers()?;
    Ok(CliSearchPath::new(
        &directory,
        std::env::var("PATH").ok().as_deref(),
    ))
}
