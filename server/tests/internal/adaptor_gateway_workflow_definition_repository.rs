use releashd::test_support::integration::workflow::*;
#[tokio::test]
async fn test_目録_利用者の重複と隠れた同梱定義を区別する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let repo = WorkflowDefinitionFileRepository;
    std::fs::create_dir(dir.path().join("parts")).unwrap();
    for name in [
        "parts/helper.lua",
        "simple.lua",
        "simple.yml",
        "ignored.yaml",
        "bad name.yml",
    ] {
        std::fs::write(
            dir.path().join(name),
            "description: ok\nnodes: {main: {command: {run: echo}}}",
        )
        .unwrap();
    }
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let simple = catalog.get("simple").unwrap();
    let definition = repo.get(&origins, simple).await.unwrap();
    // Then
    assert!(catalog.find("helper").is_none() && catalog.find("ignored").is_none());
    assert_eq!(simple.files().len(), 2);
    assert_eq!(simple.origin(), DefinitionOrigin::User);
    assert_eq!(
        catalog
            .entries()
            .iter()
            .find(|entry| entry.name() == "simple" && entry.origin() == DefinitionOrigin::Builtin)
            .unwrap()
            .hidden_by(),
        simple.files()
    );
    assert!(
        matches!(definition.editor_paths(),Err(WorkflowError::Diagnostics(errors)) if errors.len()==2)
    );
    assert_eq!(
        catalog.get("bad name").unwrap().diagnostics()[0].code(),
        "WFN001"
    );
}
#[tokio::test]
async fn test_定義読込_読めないファイルと不正な内容を不在と区別する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let repo = WorkflowDefinitionFileRepository;
    std::fs::write(dir.path().join("simple.yml"), [255]).unwrap();
    std::fs::write(
        dir.path().join("old.yml"),
        "name: old\nbuiltin: true\ndescription: old\nnodes: {main: {command: {run: echo}}}",
    )
    .unwrap();
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    // Then
    assert!(matches!(
        repo.get(&origins,catalog.get("simple").unwrap())
            .await
            .unwrap()
            .content(),
        Err(WorkflowError::Diagnostics(items)) if items.len()==1 && items[0].code()=="WFS001"
            && items[0].severity() == Severity::Error
            && items[0].stage() == DiagnosticStage::ParseShape
            && items[0].prompt.is_none()
            && items[0].file.as_ref().unwrap().relative_path()=="simple.yml" && items[0].message.starts_with("ワークフロー 'simple' の読み込みに失敗: ")
    ));
    assert!(
        matches!(repo.get(&origins,catalog.get("old").unwrap()).await.unwrap().content(),Err(WorkflowError::Diagnostics(errors)) if errors.len()==2 && errors.iter().all(|item|item.code()=="WFS002"))
    );
    assert!(matches!(
        catalog.get("none"),
        Err(WorkflowError::NotFound(_))
    ));
    let missing = origins
        .with_user_directory(&DiagnosticsDirectory::new(dir.path().join("missing")).unwrap());
    assert!(matches!(
        repo.catalog(&missing).await,
        Err(WorkflowError::NotFound(_))
    ));
    let invalid = origins
        .with_user_directory(&DiagnosticsDirectory::new(dir.path().join("old.yml")).unwrap());
    assert!(matches!(
        repo.catalog(&invalid).await,
        Err(WorkflowError::Technical(_))
    ));
}

#[tokio::test]
async fn test_目録_ディレクトリへのリンクを除き切れたリンクの定義も登録する() {
    use std::os::unix::fs::symlink;
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        dir.path().join("builtin"),
    );
    let repo = WorkflowDefinitionFileRepository;
    std::fs::create_dir(dir.path().join("parts")).unwrap();
    std::fs::write(
        dir.path().join("parts/source.yml"),
        "description: linked\nnodes: {main: {command: {run: echo}}}",
    )
    .unwrap();
    symlink("parts/source.yml", dir.path().join("alias.yml")).unwrap();
    symlink("parts", dir.path().join("directory.yml")).unwrap();
    symlink("missing", dir.path().join("broken.yml")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(dir.path().join("socket.lua")).unwrap();
    symlink("socket.lua", dir.path().join("socket-link.yml")).unwrap();

    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let entry = catalog.get("alias").unwrap();
    let definition = repo.get(&origins, entry).await.unwrap();

    // Then
    assert_eq!(catalog.entries().len(), 2);
    assert!(catalog.find("directory").is_none());
    assert!(catalog.find("socket").is_none());
    assert!(catalog.find("socket-link").is_none());
    assert!(
        matches!(repo.get(&origins,catalog.get("broken").unwrap()).await.unwrap().content(),Err(WorkflowError::Diagnostics(items)) if items[0].code()=="WFS001")
    );
    assert_eq!(entry.files()[0].file().relative_path(), "alias.yml");
    assert_eq!(definition.content().unwrap().name, "alias");
    assert_eq!(definition.content().unwrap().description, "linked");
}

#[tokio::test]
async fn test_目録_循環リンクの定義だけに読取失敗を返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        dir.path().join("builtin"),
    );
    std::os::unix::fs::symlink("loop.yml", dir.path().join("loop.yml")).unwrap();

    // When
    let catalog = WorkflowDefinitionFileRepository
        .catalog(&origins)
        .await
        .unwrap();
    let definition = WorkflowDefinitionFileRepository
        .get(&origins, catalog.get("loop").unwrap())
        .await
        .unwrap();

    // Then
    assert!(
        matches!(definition.content(),Err(WorkflowError::Diagnostics(items)) if items[0].code()=="WFS001")
    );
}

#[tokio::test]
async fn test_目録_対象外の循環リンクがあっても定義を取得できる() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        dir.path().join("builtin"),
    );
    let repo = WorkflowDefinitionFileRepository;
    std::os::unix::fs::symlink("loop.yaml", dir.path().join("loop.yaml")).unwrap();
    std::fs::write(
        dir.path().join("valid.yml"),
        "description: valid\nnodes: {main: {command: {run: echo}}}",
    )
    .unwrap();

    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let definition = repo
        .get(&origins, catalog.get("valid").unwrap())
        .await
        .unwrap();

    // Then
    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(definition.content().unwrap().name, "valid");
}

#[test]
fn test_組み込み定義_レビューのsessionはclaudeを明示する() {
    // Given
    let name = "review";
    // When
    let source = std::fs::read_to_string(builtin_directory().join(format!("{name}.yml"))).unwrap();
    // Then
    let workflow = parse_workflow_yaml(&source).unwrap();
    let providers: Vec<_> = workflow
        .nodes
        .into_iter()
        .filter_map(|node| match node.kind {
            NodeKind::Session { spec: session, .. } => Some(session.provider),
            _ => None,
        })
        .collect();
    assert!(!providers.is_empty());
    assert!(providers.iter().all(|provider| *provider
        == releashd::test_support::integration::providers::ProviderKind::Claude));
}

#[test]
fn test_組み込み定義_レビュー専用のsessionを読み取り専用にする() {
    // Given
    let mut session_count = 0;
    for name in ["development", "simple", "bugfix", "review", "review-fix"] {
        let path = builtin_directory().join(format!("{name}.yml"));
        // When
        let workflow = parse_workflow_yaml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // Then
        for node in workflow.nodes {
            let NodeKind::Session { spec: session, .. } = node.kind else {
                continue;
            };
            session_count += 1;
            assert_eq!(
                session.permission,
                Some(
                    if name == "review"
                        || matches!(
                            node.name.as_str(),
                            "correctness"
                                | "review-only"
                                | "plan"
                                | "analyze"
                                | "investigate"
                                | "design"
                                | "decide"
                        )
                    {
                        SessionPermission::ReadOnly
                    } else {
                        SessionPermission::Auto
                    }
                ),
                "{}:{}",
                path.display(),
                node.name
            );
        }
    }
    assert_eq!(session_count, 25);
}

#[test]
fn test_組み込み定義_担当ごとに必要な入力だけを渡す() {
    // Given
    for (name, expected) in [
        (
            "development",
            &[
                ("analyze", "goal=request"),
                ("investigate", "question=analyze.question"),
                (
                    "design",
                    "evidence=investigate.summary goal=analyze.summary",
                ),
                (
                    "plan",
                    "design=design.summary evidence=investigate.summary goal=analyze.summary",
                ),
                (
                    "implement",
                    "failures=verify.feedback findings=correctness.feedback task=plan.summary",
                ),
                ("verify", "criteria=plan.criteria goal=analyze.summary"),
                ("correctness", "goal=analyze.summary plan=plan.summary"),
                ("verify-only", "goal=analyze.summary"),
                ("review-only", "goal=analyze.summary"),
            ][..],
        ),
        (
            "simple",
            &[
                ("implement", "failures=verify.feedback task=request"),
                ("verify", "goal=request"),
            ][..],
        ),
        (
            "review",
            &[
                ("gather", "goal=request"),
                ("reviews", "target=gather.summary"),
                ("extended", "target=gather.summary"),
                (
                    "merge",
                    "extended=extended reports=reviews target=gather.summary",
                ),
                ("reviews-correctness", "target=target"),
                ("reviews-coverage", "target=target"),
                ("extended-correctness", "target=target"),
                ("extended-coverage", "target=target"),
                ("extended-security", "target=target"),
            ][..],
        ),
        (
            "review-fix",
            &[
                ("decide", "goal=request"),
                ("fix", "findings=verify.feedback task=decide.changes"),
                ("verify", "criteria=decide.changes"),
            ][..],
        ),
        (
            "bugfix",
            &[
                ("reproduce", "goal=request observation=verify.observation"),
                ("regression", "evidence=reproduce.summary goal=request"),
                ("fix", "failures=verify.feedback task=regression.summary"),
                (
                    "verify",
                    "goal=request hypothesis=regression.cause regression=regression.test",
                ),
            ][..],
        ),
    ] {
        let workflow = parse_workflow_yaml(
            &std::fs::read_to_string(builtin_directory().join(format!("{name}.yml"))).unwrap(),
        )
        .unwrap();
        // When
        let children = workflow
            .nodes
            .iter()
            .flat_map(|node| match &node.kind {
                NodeKind::Sequence(s) => s
                    .children
                    .iter()
                    .map(|c| (&c.name, &c.inputs))
                    .collect::<Vec<_>>(),
                NodeKind::Fanout(f) => f
                    .children
                    .iter()
                    .map(|c| (&c.name, &c.inputs))
                    .collect::<Vec<_>>(),
                _ => vec![],
            })
            .collect::<Vec<_>>();
        // Then
        for &(node, inputs) in expected {
            let child = children.iter().find(|child| child.0 == node).unwrap();
            let mut actual = child
                .1
                .iter()
                .map(|(key, source)| format!("{key}={}", source.raw()))
                .collect::<Vec<_>>();
            actual.sort();
            assert_eq!(actual.join(" "), inputs, "{name}: {node}");
        }
    }
}

#[test]
fn test_組み込み定義_担当の会話だけを再利用し検証とレビューは独立させる() {
    // Given
    for (name, expected) in [
        (
            "development",
            vec!["analyze", "design", "implement", "plan"],
        ),
        ("simple", vec!["implement"]),
        ("bugfix", vec!["fix", "regression", "reproduce"]),
        ("review", vec![]),
        ("review-fix", vec!["decide", "fix"]),
    ] {
        // When
        let workflow = parse_workflow_yaml(
            &std::fs::read_to_string(builtin_directory().join(format!("{name}.yml"))).unwrap(),
        )
        .unwrap();
        let mut actual = workflow
            .nodes
            .iter()
            .flat_map(|node| {
                node.sequence().into_iter().flat_map(move |seq| {
                    seq.children
                        .iter()
                        .filter(|child| {
                            child.lifetime.unwrap_or_default() != SessionLifetime::Transient
                        })
                        .map(move |child| (node.name.as_str(), child.name.as_str(), child.lifetime))
                })
            })
            .collect::<Vec<_>>();
        actual.sort_unstable_by_key(|entry| entry.1);
        let expected = expected
            .into_iter()
            .map(|name| ("main", name, Some(SessionLifetime::Scoped)))
            .collect::<Vec<_>>();
        // Then
        assert_eq!(actual, expected, "{name}");
    }
}

#[test]
fn test_組み込み定義_結果から修正先と承認対象を選び上限では未解決にする() {
    use serde_json::json;
    // Given
    for (name, from, value, attempts, expected) in [
        ("simple", "verify", json!({"result":"pass"}), 1, "accept"),
        ("simple", "verify", json!({"result":"fix"}), 2, "implement"),
        ("simple", "verify", json!({"result":"fix"}), 3, "unresolved"),
        (
            "bugfix",
            "verify",
            json!({"result":"investigate"}),
            1,
            "retry",
        ),
        (
            "bugfix",
            "verify",
            json!({"result":"investigate"}),
            3,
            "unresolved",
        ),
        ("bugfix", "verify", json!({"result":"fix"}), 1, "retry"),
        (
            "bugfix",
            "retry",
            json!({"ok":true,"result":"fix"}),
            1,
            "fix",
        ),
        (
            "bugfix",
            "retry",
            json!({"ok":true,"result":"investigate"}),
            1,
            "reproduce",
        ),
        (
            "bugfix",
            "verify",
            json!({"result":"blocked"}),
            1,
            "unresolved",
        ),
        (
            "development",
            "choose-implement",
            json!({"run":true}),
            0,
            "plan",
        ),
        (
            "development",
            "choose-implement",
            json!({"run":false}),
            0,
            "choose-verify",
        ),
        (
            "development",
            "correctness",
            json!({"result":"fix"}),
            1,
            "implement",
        ),
        ("development", "implement", json!({}), 1, "verify"),
        (
            "development",
            "verify",
            json!({"result":"pass"}),
            1,
            "correctness",
        ),
        (
            "development",
            "correctness",
            json!({"result":"pass"}),
            1,
            "accept",
        ),
        (
            "development",
            "correctness",
            json!({"result":"fix"}),
            3,
            "unresolved",
        ),
        (
            "development",
            "verify-only",
            json!({"result":"fix"}),
            0,
            "choose-correctness",
        ),
        (
            "development",
            "choose-correctness",
            json!({"run":true}),
            0,
            "review-only",
        ),
        (
            "development",
            "choose-correctness",
            json!({"run":false}),
            0,
            "finish",
        ),
        ("review", "gather", json!({"security":true}), 0, "extended"),
        ("review", "gather", json!({"security":false}), 0, "reviews"),
        ("review-fix", "decide", json!({"apply":false}), 0, "finish"),
        ("review-fix", "decide", json!({"apply":true}), 0, "fix"),
        (
            "review-fix",
            "verify",
            json!({"result":"fix"}),
            3,
            "unresolved",
        ),
    ] {
        let workflow = parse_workflow_yaml(
            &std::fs::read_to_string(builtin_directory().join(format!("{name}.yml"))).unwrap(),
        )
        .unwrap()
        .load(&mut new_definition_id)
        .unwrap();
        let sequence = workflow.entry_node().unwrap().sequence().unwrap();
        let id = |key: &str| {
            sequence
                .children
                .iter()
                .find(|child| child.name == key)
                .unwrap_or_else(|| panic!("{name}: missing child {key}"))
                .node
                .clone()
        };
        let mut counts: std::collections::HashMap<_, u32> = ["implement", "fix"]
            .into_iter()
            .flat_map(|key| workflow.ids_by_display_name(key))
            .map(|key| (key, attempts))
            .collect();
        if name == "bugfix" {
            counts.insert(id("retry"), attempts.saturating_sub(1));
        }
        let artifact = workflow_value_from_json(value);
        // When
        let result = sequence.route(&id(from), Some(&artifact), &counts).unwrap();
        // Then
        assert_eq!(
            result,
            RouteDecision::TransitionTo(id(expected)),
            "{name}: {from}"
        );
    }
}

#[tokio::test]
async fn test_部品探索_信用した層を優先し入れ子の参照も同じ層を探す() {
    use std::fs;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let user = root.join("user");
    let builtin = root.join("builtin");
    let repository = root.join(".releash");
    for dir in [&user, &builtin, &repository] {
        fs::create_dir_all(dir.join("parts")).unwrap();
    }
    fs::write(user.join("flow.lua"),"local r=require('releash'); return r.workflow{description=require('parts.a'),main=r.command{run='true'}}").unwrap();
    fs::write(user.join("parts/a.lua"), "return 'user'").unwrap();
    fs::write(repository.join("parts/a.lua"), "return require('parts.b')").unwrap();
    fs::write(builtin.join("parts/b.lua"), "return require('checks')").unwrap();
    fs::create_dir(repository.join("checks.lua")).unwrap();
    fs::write(user.join("checks.lua"), "return 'nested'").unwrap();
    let base = DefinitionOrigins::new(WorkflowDirectory::new(user), builtin);
    let repo = WorkflowDefinitionFileRepository;
    for (trust, expected) in [
        (RepositoryTrust::Undecided, "user"),
        (RepositoryTrust::Trusted, "nested"),
    ] {
        let tree = ManagedWorktree::new(root.to_str().unwrap().into(), "repo".into(), trust);
        let origins = base.for_worktree(&tree);
        // When
        let catalog = repo.catalog(&origins).await.unwrap();
        let definition = repo
            .get(&origins, catalog.get("flow").unwrap())
            .await
            .unwrap();
        // Then
        assert!(catalog.find("checks").is_some());
        assert_eq!(definition.content().unwrap().description, expected);
    }
}

#[tokio::test]
async fn test_部品探索_途中が通常ファイルなら次の層を探し不在なら全候補を示す() {
    use std::fs;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let user = root.join("user");
    let builtin = root.join("builtin");
    let repository = root.join(".releash");
    fs::create_dir_all(user.join("parts")).unwrap();
    fs::create_dir(&repository).unwrap();
    fs::write(repository.join("parts"), "file").unwrap();
    fs::write(user.join("flow.lua"),"local r=require('releash'); return r.workflow{description=require('parts.a'),main=r.command{run='true'}}").unwrap();
    let tree = ManagedWorktree::new(
        root.to_str().unwrap().into(),
        "repo".into(),
        RepositoryTrust::Trusted,
    );
    let origins = DefinitionOrigins::new(WorkflowDirectory::new(user.clone()), builtin.clone())
        .for_worktree(&tree);
    let repo = WorkflowDefinitionFileRepository;
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let entry = catalog.get("flow").unwrap();
    let missing = repo.get(&origins, entry).await.unwrap();
    // Then
    let Err(WorkflowError::Diagnostics(items)) = missing.content() else {
        panic!("expected missing module")
    };
    let candidates = [&repository, &user, &builtin].map(|dir| dir.join("parts/a.lua"));
    assert!(
        items.iter().any(|item| candidates
            .iter()
            .all(|path| item.message.contains(path.to_str().unwrap()))),
        "expected all module candidates {candidates:?} in one diagnostic: {items:?}"
    );
    // Given
    fs::write(user.join("parts/a.lua"), "return 'user'").unwrap();
    // When / Then
    assert_eq!(
        repo.get(&origins, entry)
            .await
            .unwrap()
            .content()
            .unwrap()
            .description,
        "user"
    );
    // Given
    fs::remove_file(repository.join("parts")).unwrap();
    fs::remove_dir(&repository).unwrap();
    fs::write(&repository, "file").unwrap();
    // When / Then
    assert!(repo.catalog(&origins).await.unwrap().find("flow").is_some());
}

#[tokio::test]
async fn test_ディレクトリ指定の診断_同梱だけにある部品を読む() {
    use std::fs;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let specified = temp.path().join("specified");
    let builtin = temp.path().join("builtin");
    fs::create_dir(&specified).unwrap();
    fs::create_dir_all(builtin.join("parts")).unwrap();
    fs::write(builtin.join("parts/helper.lua"), "return 'builtin'").unwrap();
    fs::write(specified.join("flow.lua"),"local r=require('releash'); return r.workflow{description=require('parts.helper'),main=r.command{run='true'}}").unwrap();
    let base = DefinitionOrigins::new(WorkflowDirectory::new(temp.path().join("user")), builtin);
    let origins = WorkflowDiagnosticsTarget::new(Some(specified), None)
        .unwrap()
        .origins(&base);
    let repo = WorkflowDefinitionFileRepository;
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let definition = repo
        .get(&origins, catalog.get("flow").unwrap())
        .await
        .unwrap();
    // Then
    assert_eq!(definition.content().unwrap().description, "builtin");
}
