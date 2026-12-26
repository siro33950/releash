use releashd::test_support::client_api_acceptance::*;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

struct Fixture {
    _host: ClientApiAcceptanceHost,
    url: String,
    token: Arc<str>,
    repo: tempfile::TempDir,
    _data: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        use releashd::test_support::integration::settings::{AppConfig, ReleashConfig};
        let config = Arc::new(AppConfig::new(ReleashConfig::default(), Default::default()));
        Self::with_branch(Arc::new(GitGateway::new(config))).await
    }

    async fn with_branch(branch: Arc<dyn GitService>) -> Self {
        let data = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let git = git2::Repository::init(repo.path()).unwrap();
        let tree_id = git.index().unwrap().write_tree().unwrap();
        let tree = git.find_tree(tree_id).unwrap();
        let signature = git2::Signature::now("test", "test@example.com").unwrap();
        git.commit(
            Some("refs/heads/ws-branch"),
            &signature,
            &signature,
            "initial",
            &tree,
            &[],
        )
        .unwrap();
        git.set_head("refs/heads/ws-branch").unwrap();
        let host = ClientApiAcceptanceHost::start(data.path(), branch);
        let endpoint = host.endpoint();
        let token = Arc::<str>::from(endpoint.token.clone());
        Self {
            _host: host,
            url: endpoint.url,
            token,
            repo,
            _data: data,
        }
    }

    fn client(&self) -> NativeClient {
        connect_client(&ClientEndpoint {
            url: self.url.clone(),
            token: self.token.to_string(),
        })
    }
    fn args(&self) -> Value {
        json!({"repoPath":self.repo.path().to_str().unwrap()})
    }
}

async fn request(client: &NativeClient, frame: Value) -> Value {
    let result = read_current_branch(client, frame.get("args").cloned().unwrap_or(json!({})))
        .await
        .unwrap();
    json!({"request_id":frame["request_id"],"result":result})
}

#[tokio::test(flavor = "multi_thread")]
async fn test_クライアントconnect_認証と相関を保つ() {
    // Given
    let fixture = Fixture::new().await;
    let response = reqwest::Client::new()
        .post(format!(
            "{}/releash.client.v1.ClientService/UpdateExternalEditor",
            fixture.url
        ))
        .bearer_auth("wrong")
        .header("content-type", "application/proto")
        .body(Vec::new())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 401);
    let client = fixture.client();
    // When
    let response = request(
        &client,
        json!({"request_id":"one","command":"current-branch","args":fixture.args()}),
    )
    .await;
    assert_eq!(response["request_id"], "one");
    assert_eq!(response["result"], "ws-branch");
}

#[tokio::test]
async fn test_クライアント購読_失敗と不正引数の分類と説明を保持する() {
    let fixture = Fixture::new().await;
    let client = fixture.client();
    for (args, expected) in [
        (json!({}), connectrpc::ErrorCode::InvalidArgument),
        (
            json!({"repoPath":"/missing-releash-repository"}),
            connectrpc::ErrorCode::Internal,
        ),
    ] {
        let error = read_current_branch(&client, args).await.unwrap_err();
        assert_eq!(error.code, expected);
        assert!(error
            .message
            .as_ref()
            .is_some_and(|message| !message.is_empty()));
    }
}

#[tokio::test]
async fn test_connect_不正protoを拒否する() {
    let fixture = Fixture::new().await;
    let http = reqwest::Client::new();
    let response = http
        .post(format!(
            "{}/releash.client.v1.ClientService/UpdateExternalEditor",
            fixture.url
        ))
        .bearer_auth(&*fixture.token)
        .header("content-type", "application/proto")
        .body(vec![1u8])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn test_生成client_各protocolで非圧縮とgzipの呼出しと購読ができる() {
    use connectrpc::client::{ClientConfig, HttpClient};
    use connectrpc::{CompressionPolicy, Protocol};

    // Given: exceed the server's compression threshold for streaming responses too.
    let branch = "large-branch".repeat(128);
    let response = branch.clone();
    let fixture =
        Fixture::with_branch(Arc::new(BranchStub(move |_: &str| Ok(response.clone())))).await;
    for (protocol, json) in [
        (Protocol::Connect, false),
        (Protocol::Connect, true),
        (Protocol::Grpc, false),
        (Protocol::GrpcWeb, false),
    ] {
        for gzip in [false, true] {
            let mut config = ClientConfig::new(fixture.url.parse().unwrap())
                .with_protocol(protocol)
                .with_default_header("authorization", format!("Bearer {}", fixture.token));
            if json {
                config = config.json();
            }
            if gzip {
                config = config
                    .compress_requests("gzip")
                    .with_compression_policy(CompressionPolicy::default().with_min_size(0));
            }
            let transport = if matches!(protocol, Protocol::Grpc) {
                HttpClient::plaintext_http2_only()
            } else {
                HttpClient::plaintext()
            };
            let client = rpc::ClientServiceClient::new(transport, config);

            // When / Then: unary and streaming share the same compression settings.
            client
                .get_server_info(rpc::GetServerInfoRequest::default())
                .await
                .unwrap();
            assert_eq!(
                read_current_branch(&client, fixture.args()).await.unwrap(),
                branch
            );
        }
    }
}

struct BranchStub<F>(F);

impl<F> GitService for BranchStub<F>
where
    F: Fn(&str) -> Result<String, GitError> + Send + Sync,
{
    fn worktree_branch(&self, _worktree: &str) -> Result<WorktreeBranch, GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn line_changes(&self, _worktree: &str) -> Result<LineChanges, GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn commit(&self, _worktree: &str, _message: &CommitMessage) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn push(&self, _worktree: &str, _push: Push) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn pull(&self, _worktree: &str) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn fetch(&self, _worktree: &str) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn restore_worktree_files(&self, _worktree: &str, _paths: &[String]) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn trash_files(&self, _worktree: &str, _paths: &[String]) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn continue_operation(
        &self,
        _worktree: &str,
        _continuation: &releashd::test_support::client_api_acceptance::Continuation,
    ) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn abort_operation(&self, _worktree: &str, _operation: &OperationKind) -> Result<(), GitError> {
        panic!("BranchStub does not support source control operations")
    }
    fn origin_url(&self, _repo_path: &str) -> Result<Option<String>, GitError> {
        Ok(None)
    }

    fn current(&self, repo_path: &str) -> Result<String, GitError> {
        (self.0)(repo_path)
    }

    fn list_branches(&self, repo_path: &str) -> Result<Vec<Branch>, GitError> {
        let _ = repo_path;
        Ok(Vec::new())
    }

    fn default_branch(&self, repo_path: &str) -> Result<Option<String>, GitError> {
        let _ = repo_path;
        Ok(None)
    }

    fn create_branch(&self, repo_path: &str, branch_name: &str) -> Result<(), GitError> {
        let _ = (repo_path, branch_name);
        Ok(())
    }
    fn status_scan(
        &self,
        repo_path: &str,
    ) -> Result<releashd::test_support::integration::repository::RepositoryStatusScan, GitError>
    {
        let _ = repo_path;
        Ok(
            releashd::test_support::integration::repository::RepositoryStatusScan {
                status: Vec::new(),
                dirty_count: 0,
            },
        )
    }
    fn main_repo_path(&self, any_path: &str) -> Result<String, GitError> {
        Ok(any_path.into())
    }
    fn find_main_repo_path(&self, any_path: &str) -> Result<Option<String>, GitError> {
        let _ = any_path;
        Ok(None)
    }
    fn list_worktrees(
        &self,
        repo_path: &str,
    ) -> Result<Vec<releashd::test_support::integration::repository::Worktree>, GitError> {
        let _ = repo_path;
        Ok(Vec::new())
    }
    fn create_worktree(
        &self,
        repo_path: &str,
        worktree_path: &str,
        branch: &str,
        create_branch: bool,
        base_branch: Option<&str>,
    ) -> Result<releashd::test_support::integration::repository::Worktree, GitError> {
        let _ = (repo_path, create_branch, base_branch);
        Ok(releashd::test_support::integration::repository::Worktree {
            name: branch.into(),
            path: worktree_path.into(),
            branch: branch.into(),
            is_main: false,
            is_locked: false,
        })
    }
    fn validate_removal(
        &self,
        repo_path: &str,
        worktree_path: &str,
        force: bool,
    ) -> Result<String, GitError> {
        let _ = (repo_path, force);
        Ok(worktree_path.into())
    }
    fn remove(
        &self,
        repo_path: &str,
        worktree_path: &str,
        force: bool,
    ) -> Result<Option<String>, GitError> {
        let _ = (repo_path, worktree_path, force);
        Ok(None)
    }
    fn set_branch_base_override(
        &self,
        repo_path: &str,
        branch_name: &str,
        base: Option<&str>,
    ) -> Result<(), GitError> {
        let _ = (repo_path, branch_name, base);
        Ok(())
    }
    fn remove_branch_base_overrides(
        &self,
        repo_path: &str,
        branches: &[String],
    ) -> Result<(), GitError> {
        let _ = (repo_path, branches);
        Ok(())
    }
    fn resolve_current_base_branch(&self, path_hint: &str) -> Result<Option<String>, GitError> {
        let _ = path_hint;
        Ok(None)
    }
    fn resolve_base_commit_oid(
        &self,
        path_hint: &str,
        base_name: &str,
    ) -> Result<Option<String>, GitError> {
        let _ = (path_hint, base_name);
        Ok(None)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_connect_defaultの枠と待ち行列を超える要求を拒否する() {
    let started = Arc::new(tokio::sync::Notify::new());
    let (resume, receiver) = std::sync::mpsc::channel();
    let receiver = std::sync::Mutex::new(receiver);
    let fixture = Fixture::with_branch(Arc::new(BranchStub(move |repo_path: &str| {
        started.notify_one();
        receiver
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        releashd::test_support::integration::repository::get_current_branch(repo_path)
    })))
    .await;
    let mut pending = tokio::task::JoinSet::new();
    for _ in 0..92 {
        let client = fixture.client();
        let args = json!({"path": fixture.repo.path().to_str().unwrap()});
        pending.spawn(async move { request_client(&client, "add_repo_path", args).await });
    }
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), pending.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .unwrap_err()
            .code,
        connectrpc::ErrorCode::ResourceExhausted
    );
    for _ in 0..91 {
        resume.send(()).unwrap();
    }
    while let Some(result) = pending.join_next().await {
        assert_eq!(result.unwrap().unwrap()["added"], true);
    }
}
