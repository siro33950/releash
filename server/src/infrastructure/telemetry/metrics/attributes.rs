pub(crate) const KEY_OPERATION: &str = "releash.operation";
pub(crate) const KEY_STATUS: &str = "releash.status";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpStatus {
    Success,
    Failure,
}

impl OpStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HotPathMetric {
    GitStatusScan,
}

impl HotPathMetric {
    pub(crate) fn operation(self) -> &'static str {
        match self {
            Self::GitStatusScan => "git.status_scan",
        }
    }

    pub(crate) fn span_name(self) -> &'static str {
        match self {
            Self::GitStatusScan => "Git status scan",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupMetric {
    FirstRepoSnapshotReady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalLaunchMetric {
    CommandIngress,
    AvailabilityAndLock,
    DurableCreateCommit,
    LaunchFileMaterialize,
    CheckpointLookup,
    ChildEnvironment,
    PtyOpenAndSpawn,
    OutputReaderReady,
    FirstProviderByte,
    HookIngress,
}

impl TerminalLaunchMetric {
    pub(crate) fn operation(self) -> &'static str {
        match self {
            Self::CommandIngress => "terminal.launch.command_ingress",
            Self::AvailabilityAndLock => "terminal.launch.availability_and_lock",
            Self::DurableCreateCommit => "terminal.launch.durable_create_commit",
            Self::LaunchFileMaterialize => "terminal.launch.launch_file_materialize",
            Self::CheckpointLookup => "terminal.launch.checkpoint_lookup",
            Self::ChildEnvironment => "terminal.launch.child_environment",
            Self::PtyOpenAndSpawn => "terminal.launch.pty_open_and_spawn",
            Self::OutputReaderReady => "terminal.launch.output_reader_ready",
            Self::FirstProviderByte => "terminal.launch.first_provider_byte",
            Self::HookIngress => "terminal.launch.hook_ingress",
        }
    }
}

impl StartupMetric {
    pub(crate) fn operation(self) -> &'static str {
        match self {
            Self::FirstRepoSnapshotReady => "startup.first_repo_snapshot_ready",
        }
    }
}

#[cfg(test)]
#[path = "attributes_test.rs"]
mod attributes_tests;
