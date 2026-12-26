use crate::domain::workflow::{
    UserLayerCandidates, UserLayerMigrationService, UserLayerPlacement, WorkflowError,
};
use std::fs;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub struct UserLayerMigration;

impl UserLayerMigrationService for UserLayerMigration {
    fn candidates(&self) -> Result<UserLayerCandidates, WorkflowError> {
        candidates()
            .map_err(|e| WorkflowError::technical(format!("locate workflow directory: {e}")))
    }
    fn apply(&self, placement: UserLayerPlacement) -> Result<UserLayerPlacement, WorkflowError> {
        let Some(source) = placement.migrate_from() else {
            return Ok(placement);
        };
        let home = placement.directory().path();
        let legacy = migrate(source, &placement).map_err(|error| {
            WorkflowError::technical(format!(
                "migrate {} to {}: {error}",
                source.display(),
                home.display()
            ))
        })?;
        Ok(UserLayerPlacement::decide(
            UserLayerCandidates::Unspecified {
                home: home.to_path_buf(),
                home_exists: true,
                legacy,
            },
        ))
    }
}

fn candidates() -> std::io::Result<UserLayerCandidates> {
    if let Some(path) = crate::infrastructure::platform::data_dir::specified_workflows_dir()? {
        return Ok(UserLayerCandidates::Specified(path));
    }
    let home = dirs::home_dir()
        .ok_or_else(|| std::io::Error::other("home directory unavailable"))?
        .join(".releash");
    let legacy = dirs::config_dir().map(|dir| dir.join("releash/workflows"));
    let legacy = match legacy {
        Some(path) if path.try_exists()? => Some(path),
        _ => None,
    };
    Ok(UserLayerCandidates::Unspecified {
        home_exists: home.try_exists()?,
        home,
        legacy,
    })
}

fn migrate(source: &Path, placement: &UserLayerPlacement) -> std::io::Result<Option<PathBuf>> {
    let destination = placement.directory().path();
    if !source.is_dir() || destination.symlink_metadata().is_ok() {
        return Err(std::io::Error::other(
            "expected a directory and an unused destination",
        ));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| std::io::Error::other("missing home directory"))?;
    let staging = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let prepared = staging.path().join("workflows");
    fs::create_dir(&prepared)?;
    if staging
        .path()
        .canonicalize()?
        .starts_with(source.canonicalize()?)
    {
        return Err(std::io::Error::other(
            "destination is inside legacy workflows",
        ));
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if placement.carries_over(&entry.file_name()) {
            copy_entry(&entry.path(), &prepared.join(entry.file_name()))?;
        }
    }
    fs::set_permissions(&prepared, fs::Permissions::from_mode(0o700))?;
    fs::rename(&prepared, destination)?;
    Ok(fs::remove_dir_all(source).err().map(|error| {
        log::warn!(
            "Failed to remove previous workflows directory {}: {error}",
            source.display()
        );
        source.to_path_buf()
    }))
}

fn copy_entry(source: &Path, destination: &Path) -> std::io::Result<()> {
    let metadata = source.symlink_metadata()?;
    if metadata.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(source)?, destination)
    } else if metadata.is_file() {
        match fs::copy(source, destination) {
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                fs::hard_link(source, destination)
            }
            result => result.map(|_| ()),
        }
    } else if metadata.file_type().is_fifo() {
        fs::hard_link(source, destination)
    } else if metadata.is_dir() {
        fs::create_dir(destination)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            copy_entry(&child.path(), &destination.join(child.file_name()))?;
        }
        fs::set_permissions(destination, metadata.permissions())
    } else {
        Err(std::io::Error::other(format!(
            "unsupported workflow entry: {}",
            source.display()
        )))
    }
}

pub fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}
