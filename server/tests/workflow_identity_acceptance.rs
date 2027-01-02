use connectrpc::client::{ClientConfig, HttpClient};
use prost::Message;
use releashd::test_support::wait_until;
use releashd::test_support::{
    integration::{
        client_protocol::{rpc, wire},
        daemon::{compose, Daemon},
        wire::from_message,
    },
    EnvVarGuard,
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

struct Workflow {
    _server: Daemon,
    _environment: Vec<EnvVarGuard>,
    _lock: tokio::sync::MutexGuard<'static, ()>,
    home: tempfile::TempDir,
    path: String,
    client: rpc::ClientServiceClient<HttpClient>,
}

impl Workflow {
    async fn new(name: &str, nodes: &str) -> Self {
        static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let lock = LOCK.lock().await;
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let repo = root.join("repo");
        let repository = git2::Repository::init(&repo).unwrap();
        let signature = git2::Signature::now("Test", "test@example.com").unwrap();
        let tree = repository.index().unwrap().write_tree().unwrap();
        repository
            .commit(
                Some("HEAD"),
                &signature,
                &signature,
                "initial",
                &repository.find_tree(tree).unwrap(),
                &[],
            )
            .unwrap();
        let workflows = root.join("workflows");
        fs::create_dir_all(workflows.join("prompts/instructions")).unwrap();
        fs::write(
            workflows.join("prompts/instructions/report.md"),
            "Report the result.",
        )
        .unwrap();
        fs::write(
            workflows.join(format!("{name}.yml")),
            format!("\ndescription: acceptance\n{nodes}"),
        )
        .unwrap();
        let data = root.join("data");
        fs::create_dir_all(&data).unwrap();
        let environment = [
            ("HOME", root.clone()),
            ("SHELL", "/bin/sh".into()),
            ("XDG_CONFIG_HOME", root.join("config")),
            ("RELEASH_WORKFLOWS_DIR", workflows),
            ("RELEASH_DATA_DIR", data.clone()),
            ("CLAUDE_CONFIG_DIR", root.join("claude")),
            ("CODEX_HOME", root.join("codex")),
        ]
        .into_iter()
        .map(|(key, path)| EnvVarGuard::set_path(key, &path))
        .collect();
        let _server = compose(data, Ok(std::env::var_os("PATH").unwrap_or_default()))
            .await
            .unwrap();
        let discovery: Value =
            serde_json::from_slice(&fs::read(root.join("data/client-api.json")).unwrap()).unwrap();
        let config = ClientConfig::new(
            format!("http://127.0.0.1:{}", discovery["port"])
                .parse()
                .unwrap(),
        )
        .with_default_header(
            "authorization",
            format!("Bearer {}", discovery["token"].as_str().unwrap()),
        );
        let client = rpc::ClientServiceClient::new(HttpClient::plaintext_http2_only(), config);
        let path = repo.to_str().unwrap().to_owned();
        client
            .add_repo_path(rpc::AddRepoPathRequest {
                path: Some(path.clone()),
                ..Default::default()
            })
            .await
            .unwrap();
        Self {
            _server,
            _environment: environment,
            _lock: lock,
            home,
            path,
            client,
        }
    }

    async fn start(&self, name: &str) -> String {
        self.start_with_request(name, None).await
    }

    async fn start_with_request(&self, name: &str, request: Option<String>) -> String {
        self.client
            .start_workflow(rpc::StartWorkflowRequest {
                workflow_name: Some(name.into()),
                worktree_path: Some(self.path.clone()),
                request,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned()
            .execution_id
    }

    async fn artifact(&self, id: &str, name: &str) -> Value {
        let wire::state_payload::Value::WorkflowOutput(output) = self
            .snapshot("workflow-output", vec![id.into(), name.into()])
            .await
        else {
            panic!("expected workflow output")
        };
        let wire::workflow_output_view::Variant::Submitted(output) =
            output.value.unwrap().variant.unwrap()
        else {
            panic!("missing artifact {name}")
        };
        from_message(
            "releash.client.v1.WorkflowValue",
            &output.structured_output.unwrap(),
        )
        .unwrap()
    }

    async fn status(&self, id: &str) -> Value {
        let wire::state_payload::Value::WorkflowExecution(state) =
            self.snapshot("workflow-execution", vec![id.into()]).await
        else {
            panic!("expected workflow execution")
        };
        from_message(
            "releash.client.v1.WorkflowExecutionView",
            &state.value.unwrap(),
        )
        .unwrap()
    }

    async fn submit(&self, node: &str, label: &str) {
        let value = wire::WorkflowValue {
            variant: Some(wire::workflow_value::Variant::ObjectValue(
                wire::WorkflowValueObject {
                    entries: [(
                        "label".into(),
                        wire::WorkflowValue {
                            variant: Some(wire::workflow_value::Variant::StringValue(
                                wire::ResultString {
                                    value: Some(label.into()),
                                },
                            )),
                        },
                    )]
                    .into_iter()
                    .collect(),
                },
            )),
        };
        let request = wire::WorkflowSubmitOutputRequest {
            node_execution_id: Some(node.into()),
            artifact: Some(wire::WorkflowSubmitArtifactInput {
                contract: Some("report".into()),
                value: Some(value),
            }),
        };
        self.client
            .workflow_submit_output(
                <rpc::WorkflowSubmitOutputRequest as buffa::Message>::decode_from_slice(
                    &request.encode_to_vec(),
                )
                .unwrap(),
            )
            .await
            .unwrap();
    }

    async fn finished(&self, id: &str) {
        wait_until(
            Duration::from_secs(45),
            &format!("workflow {id} completed"),
            async || self.status(id).await,
            |state| state["status"] == "completed",
        )
        .await;
    }

    async fn snapshot(&self, target: &str, args: Vec<String>) -> wire::state_payload::Value {
        self.wait_for_state(target, args, |_| true).await
    }

    async fn wait_for_state(
        &self,
        target: &str,
        args: Vec<String>,
        matches: impl Fn(&wire::state_payload::Value) -> bool,
    ) -> wire::state_payload::Value {
        let condition = format!("state for {target} {args:?} in {}", self.path);
        let id = uuid::Uuid::new_v4().to_string();
        let mut stream = self
            .client
            .open_state_stream(rpc::OpenStateStreamRequest {
                client_id: id.clone(),
                ..Default::default()
            })
            .await
            .unwrap();
        stream
            .message::<rpc::OpenStateStreamResponse>()
            .await
            .unwrap()
            .unwrap();
        self.client
            .start_state_subscription(rpc::StartStateSubscriptionRequest {
                client_id: id,
                subscription_id: uuid::Uuid::new_v4().to_string(),
                target: target.into(),
                args,
                ..Default::default()
            })
            .await
            .unwrap();
        wait_until(
            Duration::from_secs(10),
            &condition,
            async || loop {
                let message = stream
                    .message::<rpc::OpenStateStreamResponse>()
                    .await
                    .unwrap()
                    .unwrap()
                    .to_owned_message();
                let event = wire::OpenStateStreamResponse::decode(
                    buffa::Message::encode_to_vec(&message).as_slice(),
                )
                .unwrap();
                use wire::open_state_stream_response::Event;
                let payload = match event.event.unwrap() {
                    Event::Snapshot(payload) => Some(payload),
                    Event::Change(change) => change.payload,
                    Event::Failure(error) => panic!("subscription {target}: {}", error.message),
                    _ => None,
                };
                if let Some(value) = payload.and_then(|p| p.value) {
                    return value;
                }
            },
            matches,
        )
        .await
    }

    async fn rows(&self) -> Value {
        fn tree<'a>(
            value: &'a wire::state_payload::Value,
            path: &str,
        ) -> Option<&'a wire::WorkspaceTreeSnapshot> {
            let wire::state_payload::Value::Workspaces(state) = value else {
                panic!("workspaces")
            };
            state
                .repositories
                .as_ref()?
                .items
                .iter()
                .filter_map(|repo| repo.worktrees.as_ref())
                .flat_map(|trees| &trees.items)
                .filter(|tree| tree.path.as_deref() == Some(path))
                .find_map(|tree| tree.snapshot.as_ref())
        }
        let state = self
            .wait_for_state("workspaces", vec![], |value| {
                tree(value, &self.path).is_some()
            })
            .await;
        from_message(
            "releash.client.v1.ListWorkspaceTreeItem",
            tree(&state, &self.path).unwrap().nodes.as_ref().unwrap(),
        )
        .unwrap()
    }
}

fn row<'a>(rows: &'a Value, name: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {rows}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn test_定義一覧_既存の組み込み五件が一件ずつ診断エラーなしで出る() {
    // Given
    let workflow =
        Workflow::new("listing", "nodes:\n  main: {command: {run: 'printf ok'}}\n").await;
    // When
    let wire::state_payload::Value::Workflows(definitions) =
        workflow.snapshot("workflows", vec![]).await
    else {
        panic!("workflow definitions")
    };
    let wire::state_payload::Value::Diagnostics(report) =
        workflow.snapshot("diagnostics", vec![]).await
    else {
        panic!("workflow diagnostics")
    };
    let items = report.items.unwrap().items;
    // Then
    let expected = ["development", "simple", "bugfix", "review", "review-fix"];
    for name in expected {
        assert_eq!(
            definitions
                .items
                .iter()
                .filter(|d| d.origin() == wire::DefinitionOrigin::Builtin
                    && d.name.as_deref() == Some(name))
                .count(),
            1,
            "{name}"
        );
        assert!(
            !items
                .iter()
                .any(|item| item.workflow_name.as_deref() == Some(name)
                    && item.severity.and_then(|s| s.value)
                        == Some(wire::severity::Value::Error as i32)),
            "{name}: {items:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_名前で配線した辺と入力からsequenceの成果を得る() {
    // Given
    let workflow = Workflow::new(
        "wiring",
        r#"nodes:
  main:
    sequence:
      children:
        - produce:
            next: consume
        - consume:
            inputs: {source: produce}
            next: exit
  produce: {command: {run: 'printf from-producer'}}
  consume:
    input: [source]
    command:
      env: {SOURCE: source}
      run: 'printf "%s" "$SOURCE"'
"#,
    )
    .await;
    // When
    let id = workflow.start("wiring").await;
    workflow.finished(&id).await;
    // Then
    let artifact = workflow.artifact(&id, "main").await;
    assert_eq!(artifact["produce"]["stdout"], "from-producer");
    let received: Value =
        serde_json::from_str(artifact["consume"]["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(received, artifact["produce"]);
    assert_eq!(artifact.as_object().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_fanoutの再実行でも位置ごとの表示名と成果を保ち上限で次へ進む() {
    // Given
    let workflow = Workflow::new(
        "repeat",
        r#"schemas:
  text: {type: string}
  labels: {type: array, items: text}
  data: {type: object, properties: {labels: {type: array, items: text}}, required: [labels]}
nodes:
  seed:
    command: {run: 'printf ''{"labels":["left","right"]}'''}
    artifact: data
  main:
    sequence:
      children:
        - seed: {next: fan}
        - fan:
            inputs: {labels: seed.labels}
            loop_guard: {max_iterations: 2, on_exhausted: done}
            next: fan
        - done: {next: exit}
  fan:
    input: [{labels: labels}]
    fanout: {children: [{task: {each: labels, inputs: {label: item}}}]}
  task:
    input: [label]
    command: {env: {ITEM: label}, run: 'printf "%s" "$ITEM"'}
  done: {command: {run: 'printf finished'}}
"#,
    )
    .await;
    // When
    let id = workflow.start("repeat").await;
    workflow.finished(&id).await;
    // Then
    let result = workflow.artifact(&id, "main").await;
    assert_eq!(result["done"]["stdout"], "finished");
    let fan = &result["fan"]["task"];
    assert_eq!(fan.as_object().unwrap().len(), 2);
    assert_eq!(fan["0"]["stdout"], "left");
    assert_eq!(fan["1"]["stdout"], "right");
    let rows = workflow.rows().await;
    let children = rows[0]["children"].as_array().unwrap();
    let runs: Vec<_> = children.iter().filter(|r| r["title"] == "fan").collect();
    assert_eq!(runs.len(), 2, "{rows}");
    let state = workflow.status(&id).await;
    let executions = state["nodeExecutions"].as_array().unwrap();
    let latest = runs.last().unwrap();
    for index in 0..2 {
        let child = row(&latest["children"], &format!("task#{index}"));
        let execution = executions
            .iter()
            .find(|n| n["id"] == child["nodeExecutionId"])
            .unwrap();
        assert_eq!(fan[index.to_string()], execution["artifact"]["value"]);
    }
    for run in runs {
        for index in 0..2 {
            row(&run["children"], &format!("task#{index}"));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_sequenceと入れ子のfanoutの行に親ごとの位置が出る() {
    // Given
    let workflow = Workflow::new(
        "nested",
        r#"schemas:
  text: {type: string}
  labels: {type: array, items: text}
  data: {type: object, properties: {labels: {type: array, items: text}}, required: [labels]}
nodes:
  seed:
    command: {run: 'printf ''{"labels":["left","right"]}'''}
    artifact: data
  main:
    sequence:
      children:
        - seed: {next: parallel}
        - parallel: {inputs: {labels: seed.labels}, next: outer}
        - outer: {inputs: {labels: seed.labels}, next: exit}
  parallel:
    input: [{labels: labels}]
    fanout: {children: [{pair: {each: labels}}]}
  pair:
    sequence: {children: [{first: {next: second}}, {second: {next: exit}}]}
  first: {command: {run: 'printf a'}}
  second: {command: {run: 'printf b'}}
  outer:
    input: [{labels: labels}]
    fanout: {children: [{inner: {each: labels, inputs: {values: labels}}}]}
  inner:
    input: [{values: labels}]
    fanout: {children: [{task: {each: values, inputs: {label: item}}}]}
  task:
    input: [label]
    command: {run: 'printf c'}
"#,
    )
    .await;
    // When
    let id = workflow.start("nested").await;
    workflow.finished(&id).await;
    let rows = workflow.rows().await;
    // Then
    let roots = &rows[0]["children"];
    for index in 0..2 {
        let pair = row(
            &row(roots, "parallel")["children"],
            &format!("pair#{index}"),
        );
        for child in ["first", "second"] {
            row(&pair["children"], &format!("{child}#{index}"));
        }
        let inner = row(&row(roots, "outer")["children"], &format!("inner#{index}"));
        for slot in 0..2 {
            row(&inner["children"], &format!("task#{index}#{slot}"));
        }
    }
}

async fn active_sessions(workflow: &Workflow, id: &str, count: usize) -> Vec<Value> {
    wait_until(
        Duration::from_secs(45),
        &format!("{count} active sessions for {id}"),
        async || {
            let state = workflow.status(id).await;
            let nodes: Vec<_> = state["nodeExecutions"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| {
                    n["sessionId"].is_string()
                        && n["status"] == "running"
                        && n["stopReceived"] == true
                        && n["submitReceived"] == false
                })
                .cloned()
                .collect();
            nodes
        },
        |nodes| nodes.len() == count,
    )
    .await
}

fn session_row<'a>(rows: &'a Value, execution_id: &str) -> &'a Value {
    rows[0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|parent| parent["title"] == "fan")
        .flat_map(|fan| fan["children"].as_array().into_iter().flatten())
        .find(|row| row["nodeExecutionId"] == execution_id)
        .unwrap_or_else(|| panic!("missing Session {execution_id} in {rows}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn test_sessionの成果を表示名で取得し再実行と行の改名を反映する() {
    // Given
    let workflow = Workflow::new(
        "reports",
        r#"schemas:
  text: {type: string}
  labels: {type: array, items: text}
  data: {type: object, properties: {labels: {type: array, items: text}}, required: [labels]}
  report: {type: object, properties: {label: {type: string}}, required: [label]}
nodes:
  main:
    sequence:
      children:
        - seed: {next: fan}
        - fan:
            inputs: {labels: seed.labels}
            loop_guard: {max_iterations: 2, on_exhausted: finish}
            next: fan
        - finish: {next: exit}
  seed:
    command: {run: 'printf ''{"labels":["left","right"]}'''}
    artifact: data
  fan:
    input: [{labels: labels}]
    fanout: {children: [{reporter: {each: labels, inputs: {label: item}}}]}
  reporter:
    input: [label]
    session: {provider: claude, prompts: {user: [prompts/instructions/report.md]}}
    artifact: report
  finish:
    session: {provider: claude, prompts: {user: [prompts/instructions/report.md]}}
    artifact: report
"#,
    )
    .await;
    let root = workflow.home.path();
    let provider = root.join("claude-fixture");
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_releash-agent-tui-fixture"),
        root.join("fixture-cli"),
    )
    .unwrap();
    fs::write(&provider,r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'claude 1.0.0'; exit; fi
dir=${0%/*}
for event in SessionStart Stop; do
  printf '{"session_id":"%s","transcript_path":"provider://fixture/%s","hook_event_name":"%s"}\n' "$RELEASH_PROVIDER_LIFECYCLE_AGENT_SESSION_ID" "$RELEASH_PROVIDER_LIFECYCLE_AGENT_SESSION_ID" "$event" | "$dir/fixture-cli" hook receive --provider claude
done
exec cat
"#).unwrap();
    fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
    workflow
        .client
        .update_provider_executable(rpc::UpdateProviderExecutableRequest {
            provider: Some("claude".into()),
            executable: Some(provider.to_str().unwrap().into()),
            ..Default::default()
        })
        .await
        .unwrap();
    let id = workflow.start("reports").await;
    let mut renamed = None;
    for round in 1..=2 {
        let nodes = active_sessions(&workflow, &id, 2).await;
        for node in nodes {
            let index = node["parent"]["itemIndex"].as_u64().unwrap();
            let node_id = node["id"].as_str().unwrap();
            if round == 2 && index == 0 {
                renamed = Some(node_id.to_owned());
                let rows = workflow.rows().await;
                let row = session_row(&rows, node_id);
                workflow
                    .client
                    .rename_workspace_session_node(rpc::RenameWorkspaceSessionNodeRequest {
                        worktree_path: Some(workflow.path.clone()),
                        node_id: Some(row["id"].as_str().unwrap().into()),
                        name: Some("利用者の名前".into()),
                        ..Default::default()
                    })
                    .await
                    .unwrap();
            }
            workflow
                .submit(node_id, &format!("round-{round}-item-{index}"))
                .await;
        }
        // When / Then
        for index in 0..2 {
            assert_eq!(
                workflow.artifact(&id, &format!("reporter#{index}")).await,
                json!({"label":format!("round-{round}-item-{index}")})
            );
        }
    }
    let rows = workflow.rows().await;
    assert_eq!(
        session_row(&rows, renamed.as_deref().unwrap())["title"],
        "利用者の名前"
    );
    let nodes = active_sessions(&workflow, &id, 1).await;
    let artifact = json!({"label":"final"});
    workflow
        .submit(nodes[0]["id"].as_str().unwrap(), "final")
        .await;
    assert_eq!(workflow.artifact(&id, "finish").await, artifact);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_定義形式の実行_yamlとluaで実行順と各ノードの成果が一致する() {
    // Given
    let workflow = Workflow::new(
        "wired",
        r#"schemas:
  report:
    type: object
    properties: {text: string}
    required: [text]
nodes:
  main:
    sequence:
      children:
        - produce:
            inputs: {text: request}
            next: consume
        - consume:
            inputs: {text: produce.text}
            next: exit
  produce:
    input: [text]
    command:
      env: {TEXT: text}
      run: 'printf ''{"text":"processed-%s"}'' "$TEXT"'
    artifact: report
  consume:
    input: [text]
    command:
      env: {TEXT: text}
      run: 'printf ''{"text":"%s"}'' "$TEXT"'
    artifact: report
"#,
    )
    .await;
    fs::write(
        workflow.home.path().join("workflows/wired-lua.lua"),
        r#"local r=require('releash')
local report=r.schema.object{name='report',properties={text=r.schema.string{}},required={'text'}}
local function command(name,script)
  local text=r.input('text')
  return r.command{name=name,input={text},env={TEXT=text},run=script,artifact=report}
end
local produce=command('produce',[[printf '{"text":"processed-%s"}' "$TEXT"]])
local consume=command('consume',[[printf '{"text":"%s"}' "$TEXT"]])
return r.workflow{description='acceptance',main=r.sequence{children={
  r.child{node=produce,inputs={text=r.request},next=consume},
  r.child{node=consume,inputs={text=produce.text},next=r.exit},
}}}"#,
    )
    .unwrap();
    // When
    let mut runs = Vec::new();
    for name in ["wired", "wired-lua"] {
        let id = workflow
            .start_with_request(name, Some("sample".into()))
            .await;
        workflow.finished(&id).await;
        let state = workflow.status(&id).await;
        let mut outputs = Vec::new();
        for node in state["nodeExecutions"].as_array().unwrap() {
            let name = node["nodeName"].as_str().unwrap();
            let mut artifact = workflow.artifact(&id, name).await;
            if name == "main" {
                for child in artifact.as_object_mut().unwrap().values_mut() {
                    child.as_object_mut().unwrap().remove("duration");
                }
            } else {
                artifact.as_object_mut().unwrap().remove("duration");
            }
            outputs.push((name.to_string(), artifact));
        }
        runs.push(outputs);
    }
    // Then
    for outputs in &runs {
        assert_eq!(
            outputs
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["main", "produce", "consume"]
        );
        let (main, commands) = outputs.split_first().unwrap();
        assert_eq!(main.1.as_object().unwrap().len(), commands.len());
        for (name, artifact) in commands {
            assert_eq!(main.1[name.as_str()], *artifact);
            assert_eq!(artifact["ok"], true);
            assert_eq!(artifact["text"], "processed-sample");
        }
    }
    assert_eq!(runs[0], runs[1]);
}
