use std::fs::File;
use std::io;

use crate::common::operation_context::{OperationContext, OperationStopped};

pub enum LockError {
    Io(io::Error),
    Stopped(OperationStopped),
}

fn try_exclusive(file: &File, context: &OperationContext) -> Result<bool, LockError> {
    context
        .check(context.sync_now())
        .map_err(LockError::Stopped)?;
    match fs2::FileExt::try_lock_exclusive(file) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(error) => Err(LockError::Io(error)),
    }
}

pub fn exclusive(file: &File) -> Result<(), LockError> {
    let context = crate::common::operation_context::current();
    while !try_exclusive(file, &context)? {
        #[cfg(feature = "test-support")]
        context.lock_wait_started();
        crate::common::operation_context::sleep(
            &context,
            crate::common::retry::RetryBackoff::POLL.delay(1, 1.0),
        )
        .map_err(LockError::Stopped)?;
    }
    Ok(())
}

pub async fn exclusive_async(file: &File) -> Result<(), LockError> {
    let context = crate::common::operation_context::current();
    while !try_exclusive(file, &context)? {
        crate::common::operation_context::wait(
            &context,
            tokio::time::sleep(crate::common::retry::RetryBackoff::POLL.delay(1, 1.0)),
        )
        .await
        .map_err(LockError::Stopped)?;
    }
    Ok(())
}

fn open(path: &std::path::Path) -> Result<File, LockError> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(LockError::Io)
}

pub fn acquire(path: &std::path::Path) -> Result<File, LockError> {
    let file = open(path)?;
    exclusive(&file)?;
    Ok(file)
}
