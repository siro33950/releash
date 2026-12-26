use super::*;
use crate::adaptor::controller::client::invalid_request;
use crate::adaptor::controller::client::ClientCommandDispatch;
use crate::adaptor::controller::client::{convert, required};
use crate::adaptor::presenter::client as wire;

pub(crate) fn register_shared(
    router: &mut ClientCommandDispatch,
    deps: &crate::adaptor::controller::client::ClientDependencies,
) {
    {
        let store = deps.workspace_state_store.clone();
        let publisher = router.publisher.clone();
        router.register_domain(
            &["save_repository_group_state"],
            Box::new(move |command| {
                let store = store.clone();
                let publisher = publisher.clone();
                Box::pin(async move {
                    let wire::command_request::Command::SaveRepositoryGroupState(args) = command
                    else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let store =
                        store.ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                    commands::save_repository_group_state_shared(
                        store.as_ref(),
                        publisher.as_ref(),
                        &args.repository_path,
                        args.collapsed,
                    )
                    .await?;
                    Ok(wire::command_result::Command::SaveRepositoryGroupState(
                        wire::SaveRepositoryGroupStateResponse {},
                    ))
                })
            }),
        );
    }
    {
        let store = deps.workspace_state_store.clone();
        let publisher = router.publisher.clone();
        router.register_domain(
            &["save_workspace_state"],
            Box::new(move |command| {
                let store = store.clone();
                let publisher = publisher.clone();
                Box::pin(async move {
                    let wire::command_request::Command::SaveWorkspaceState(args) = command else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let store = store
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let state = required(args.state, "state")?;
                        let expected = wire::stream_version(&required(state.etag.clone(), "etag")?)
                            .map_err(invalid_request)?;
                        let (version, saved) = commands::save_workspace_state_shared(
                            store.as_ref(),
                            publisher.as_ref(),
                            convert(required(args.worktree_name, "worktreeName")?)?,
                            convert(state)?,
                            expected,
                        )
                        .await?;
                        let mut result: wire::WorkspaceStateDto = wire::value(saved)?;
                        result.etag = Some(wire::etag(version));
                        Ok::<_, wire::CommandFailure>(result)
                    }
                    .await?;
                    Ok(wire::command_result::Command::SaveWorkspaceState(
                        wire::SaveWorkspaceStateResponse {
                            state: Some(result),
                        },
                    ))
                })
            }),
        );
    }
}
