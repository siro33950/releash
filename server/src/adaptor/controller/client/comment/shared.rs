use super::commands;
use crate::adaptor::controller::client::{convert, optional, required};
use crate::adaptor::controller::client::{invalid_request, outcome, ClientCommandDispatch};
use crate::adaptor::presenter::client as wire;

pub(crate) fn register_shared(
    router: &mut ClientCommandDispatch,
    deps: &crate::adaptor::controller::client::ClientDependencies,
) {
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.session_review_usecase.clone();
        router.register_domain(
            &["create_session_review_thread"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::CreateSessionReviewThread(args) = command
                    else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        let session_id: String = convert(required(args.session_id, "sessionId")?)?;
                        let target = crate::domain::comment::Target {
                            file_path: optional(args.file_path)?,
                            line_number: optional(args.line_number)?,
                            end_line: optional(args.end_line)?,
                            side: None,
                            end_side: None,
                        };
                        let content = convert(required(args.content, "content")?)?;
                        let metadata = parse_metadata(args.metadata.as_deref())?;
                        outcome(
                            commands::create_session_review_thread_shared(
                                data_dir, &usecase, session_id, target, content, metadata,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::CreateSessionReviewThread(
                        result,
                    ))
                })
            }),
        );
    }
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.session_review_usecase.clone();
        router.register_domain(
            &["append_session_review_comment"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::AppendSessionReviewComment(args) = command
                    else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        let session_id: String = convert(required(args.session_id, "sessionId")?)?;
                        let thread_id = convert(required(args.thread_id, "threadId")?)?;
                        let content = convert(required(args.content, "content")?)?;
                        let metadata = parse_metadata(args.metadata.as_deref())?;
                        outcome(
                            commands::append_session_review_comment_shared(
                                data_dir, &usecase, session_id, thread_id, content, metadata,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::AppendSessionReviewComment(
                        result,
                    ))
                })
            }),
        );
    }
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.session_review_usecase.clone();
        router.register_domain(
            &["resolve_session_review_thread"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::ResolveSessionReviewThread(args) = command
                    else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        outcome(
                            commands::resolve_session_review_thread_shared(
                                data_dir,
                                &usecase,
                                convert(required(args.session_id, "sessionId")?)?,
                                convert(required(args.thread_id, "threadId")?)?,
                                convert(required(args.outcome, "outcome")?)?,
                                convert(required(args.summary, "summary")?)?,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::ResolveSessionReviewThread(
                        result,
                    ))
                })
            }),
        );
    }
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.review_comment_usecase.clone();
        router.register_domain(
            &["create_review_thread"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::CreateReviewThread(args) = command else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        outcome(
                            commands::create_review_thread_shared(
                                data_dir,
                                &usecase,
                                (
                                    convert(required(args.worktree_name, "worktreeName")?)?,
                                    crate::domain::comment::Author::human(),
                                ),
                                crate::domain::comment::Target {
                                    file_path: optional(args.file_path)?,
                                    line_number: optional(args.line_number)?,
                                    end_line: optional(args.end_line)?,
                                    side: optional(args.side)?,
                                    end_side: optional(args.end_side)?,
                                },
                                convert(required(args.content, "content")?)?,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::CreateReviewThread(result))
                })
            }),
        );
    }
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.review_comment_usecase.clone();
        router.register_domain(
            &["append_review_comment"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::AppendReviewComment(args) = command else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        outcome(
                            commands::append_review_comment_shared(
                                data_dir,
                                &usecase,
                                (
                                    convert(required(args.worktree_name, "worktreeName")?)?,
                                    crate::domain::comment::Author::human(),
                                ),
                                convert(required(args.thread_id, "threadId")?)?,
                                convert(required(args.content, "content")?)?,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::AppendReviewComment(result))
                })
            }),
        );
    }
    {
        let data_dir = deps.data_dir.clone();
        let usecase = deps.review_comment_usecase.clone();
        router.register_domain(
            &["resolve_review_thread"],
            Box::new(move |command| {
                let usecase = usecase.clone();
                let data_dir = data_dir.clone();
                Box::pin(async move {
                    let wire::command_request::Command::ResolveReviewThread(args) = command else {
                        return Err(invalid_request("Mismatched command"));
                    };
                    let result = async move {
                        let usecase = usecase
                            .ok_or_else(|| invalid_request("Command dependency unavailable"))?;
                        let data_dir = data_dir.map_err(wire::CommandFailure::from)?;
                        outcome(
                            commands::resolve_review_thread_shared(
                                data_dir,
                                &usecase,
                                (
                                    convert(required(args.worktree_name, "worktreeName")?)?,
                                    crate::domain::comment::Author::human(),
                                ),
                                convert(required(args.thread_id, "threadId")?)?,
                                convert(required(args.outcome, "outcome")?)?,
                                convert(required(args.summary, "summary")?)?,
                            )
                            .await,
                        )
                    }
                    .await?;
                    Ok(wire::command_result::Command::ResolveReviewThread(result))
                })
            }),
        );
    }
}

fn parse_metadata(
    raw: Option<&str>,
) -> Result<crate::domain::comment::Metadata, wire::CommandFailure> {
    let Some(raw) = raw else {
        return Ok(Default::default());
    };
    crate::adaptor::presenter::comment::parse_metadata(raw).map_err(|_| {
        invalid_request(
            "Expected metadata object with string, boolean or signed 64-bit integer values",
        )
    })
}

#[cfg(test)]
#[path = "shared_test.rs"]
mod shared_tests;
