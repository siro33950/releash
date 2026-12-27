use super::*;

#[test]
fn test_表示失敗_cause設定でstatusと文言を保ち二重に包まない() {
    // Given
    for source in [
        AppError::new("message"),
        AppError::new("message").with_status(connectrpc::ErrorCode::Unavailable),
    ] {
        let kind = source.connect_code();
        // When
        let result = source.with_cause(Some("source failure".into()));
        // Then
        assert_eq!(result.connect_code(), kind);
        assert_eq!(result.cause(), Some("source failure"));
        assert_eq!(result.to_string(), "message");
        let AppError::Presented { error, .. } = result else {
            panic!("expected presented")
        };
        assert!(matches!(*error, AppError::Internal(_)));
    }
}

#[test]
fn test_コード操作の失敗_規則違反と外部のエラーをそのまま表示し文字列で転送する() {
    use crate::domain::code::CodeError;
    // Given
    for (source, message) in [
        (CodeError::Rule("file not staged".into()), "file not staged"),
        (CodeError::External("git2 boom".into()), "git2 boom"),
    ] {
        // When
        let error = AppError::from(CodeUsecaseError::Code(source));
        // Then
        assert_eq!(error.to_string(), message);
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            format!("\"{message}\"")
        );
    }
}

#[test]
fn test_通常のエラー_表示と転送で文言をそのまま返す() {
    // Given
    for message in ["リポジトリパスが設定されていません", "boom"] {
        // When
        let error = AppError::new(message);
        // Then
        assert_eq!(error.to_string(), message);
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            format!("\"{message}\"")
        );
    }
}

#[test]
fn test_コード付きエラー_コードと文言を返し表示には文言だけを使う() {
    // Given
    let err = AppError::coded(
        "STALE_REVIEW_GROUP_TARGET",
        "review group target stale: g:old",
        connectrpc::ErrorCode::Aborted,
    );
    // When
    let json = serde_json::to_value(&err).unwrap();
    // Then
    assert_eq!(json["code"], "STALE_REVIEW_GROUP_TARGET");
    assert_eq!(json["message"], "review group target stale: g:old");
    assert_eq!(err.to_string(), "review group target stale: g:old");
}

mod repository_error_tests {
    use super::*;
    use crate::domain::git::GitError;
    use crate::usecase::repository_error::UsecaseError;

    #[test]
    fn test_リポジトリの失敗_外部のエラーをそのまま表示し文字列で転送する() {
        // Given
        let usecase_err = UsecaseError::Repository(GitError::External("git2 boom".to_string()));
        // When
        let app_err = AppError::from(usecase_err);
        // Then
        assert_eq!(app_err.to_string(), "git2 boom");
        assert_eq!(serde_json::to_string(&app_err).unwrap(), "\"git2 boom\"");
    }

    #[test]
    fn test_commit後失敗_分類と文を保ちcodeを付ける() {
        use crate::adaptor::presenter::connect::ConnectFailure;
        // Given
        for error in [
            UsecaseError::Repository(GitError::rule("rule failed")),
            UsecaseError::Repository(GitError::External("push failed".into())),
        ] {
            let kind = error.connect_code();
            let message = error.to_string();
            // When
            let converted = AppError::from(UsecaseError::after_commit(error));
            // Then
            assert_eq!(converted.connect_code(), kind);
            assert_eq!(converted.to_string(), message);
            assert_eq!(
                serde_json::to_value(converted).unwrap(),
                serde_json::json!({"code": "GIT_COMMIT_FOLLOW_UP_FAILED", "message": message})
            );
        }
    }
}

#[test]
fn test_多段の結果_成功値をそのまま返す() {
    // Given
    let result = Ok(Ok(Ok(String::from("created"))));
    // When
    let actual = AppError::from_layered::<_, AppError, AppError, AppError>(result);
    // Then
    assert_eq!(actual.unwrap(), "created");
}

#[test]
fn test_多段の結果_各段の失敗のコードと文言を保つ() {
    use crate::domain::git::GitError;
    use crate::domain::git_host::{GitHostError, PrCommentError, PullRequestCreationError};
    // Given
    let business = PullRequestCreationError::EmptyTitle;
    let host = GitHostError::External("denied".into());
    let repository = GitError::Rule("missing branch".into());
    let cases = [
        (
            Ok(Ok(Err(business.clone()))),
            AppError::from_failure(business),
        ),
        (Ok(Err(host.clone())), AppError::from_failure(host)),
        (Err(repository.clone()), AppError::from_failure(repository)),
    ];
    for (result, expected) in cases {
        // When
        let actual = AppError::from_layered::<(), _, _, _>(result).unwrap_err();
        // Then
        assert_eq!(actual.connect_code(), expected.connect_code());
        assert_eq!(actual.to_string(), expected.to_string());
    }
    // Given
    let result = Ok(Ok(Err(PrCommentError::Empty)));
    // When
    let actual = AppError::from_layered::<(), _, GitHostError, GitError>(result).unwrap_err();
    // Then
    assert_eq!(
        actual.connect_code(),
        connectrpc::ErrorCode::InvalidArgument
    );
    assert_eq!(actual.to_string(), PrCommentError::Empty.to_string());
}
