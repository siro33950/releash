use crate::domain::workflow::NodeExecutionId;
use std::collections::BTreeMap;

use crate::domain::workflow::services::contract as workflow_contract;
use crate::domain::workflow::services::reference;
use crate::domain::workflow::{FacetContents, ResolvedNodeDefinition, SchemaDef, WorkflowValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedPrompt {
    pub system_prompt: Option<String>,
    pub user_message: String,
}

pub fn empty_facet_contents() -> &'static FacetContents {
    static EMPTY: std::sync::OnceLock<FacetContents> = std::sync::OnceLock::new();
    EMPTY.get_or_init(FacetContents::default)
}

pub fn compose_facets(resolved: Option<&FacetContents>) -> ComposedPrompt {
    let resolved = match resolved {
        Some(resolved) => resolved,
        None => empty_facet_contents(),
    };
    let mut user_parts = resolved
        .knowledge
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    if let Some(content) = resolved.instruction.as_deref() {
        user_parts.push(content);
    }
    ComposedPrompt {
        system_prompt: resolved.policy.clone(),
        user_message: user_parts.join("\n\n"),
    }
}

pub fn provider_tui_initial_instruction(system_prompt: Option<&str>, user_message: &str) -> String {
    match system_prompt.filter(|value| !value.trim().is_empty()) {
        Some(system_prompt) if !user_message.trim().is_empty() => {
            format!("{system_prompt}\n\n{user_message}")
        }
        Some(system_prompt) => system_prompt.to_string(),
        None => user_message.to_string(),
    }
}

pub fn artifact_completion_action(key: &str, node_execution_id: &NodeExecutionId) -> String {
    let quoted_key = crate::domain::shell::quote_path_for_shell(key);
    let quoted_node_execution_id =
        crate::domain::shell::quote_path_for_shell(node_execution_id.as_str());
    format!(
        "## 完了時の必須アクション\n\n\
提出値が確定した時点で、次の assistant action は最終応答ではなく CLI 実行でなければならない。\n\
チャット本文に JSON や要約を書いても提出とは扱われない。必ず次のコマンドで Artifact を提出すること。\n\
このコマンドが成功するまで node は完了していない。\n\
成功したら追加の調査やtool実行を行わず、そのturnを終了すること。\n\n\
```sh\n\
releash workflow output submit \\\n  --node-execution {node_execution_id} \\\n  --type {key} \\\n  --json '{{...}}'\n\
```",
        node_execution_id = quoted_node_execution_id,
        key = quoted_key
    )
}

pub fn delegate_submission_guidance() -> &'static str {
    "このSessionはdelegateを持つ。提出成功後はいったんturnを終了する。engineがchildの結果を追加入力したら、同じ会話で結果を確認して作業を続行し、同じnode-executionへArtifactを再提出する。childキーはengineが管理するため提出JSONに含めない。"
}

pub fn delegate_continuation_instruction(
    artifact: &crate::domain::workflow::WorkflowValue,
) -> String {
    format!("delegate childが完了した。以下の親Artifactのchildが今回の結果である。この結果を確認し、同じSessionで作業を続行してArtifactを再提出すること。\n\n{}", artifact.to_compact_json_text())
}

pub fn artifactless_completion_action(node_execution_id: &NodeExecutionId) -> String {
    let quoted_node_execution_id =
        crate::domain::shell::quote_path_for_shell(node_execution_id.as_str());
    format!(
        "## 完了時の必須アクション\n\n\
作業が完了した時点で、次の assistant action は最終応答ではなく CLI 実行でなければならない。\n\
チャット本文に完了報告を書いても提出とは扱われない。必ず次のコマンドで完了を提出すること。\n\
このコマンドが成功するまで node は完了していない。\n\
成功したら追加の調査やtool実行を行わず、そのturnを終了すること。\n\n\
```sh\n\
releash workflow output submit \\\n  --node-execution {node_execution_id}\n\
```",
        node_execution_id = quoted_node_execution_id,
    )
}

/// Session の起動のプロンプトを作れない理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafPromptRejection {
    /// Node が Facet を参照していない。
    NoFacetRefs { node_name: String },
    /// Node が参照する Facet の内容が読み込まれていない。
    UnresolvedFacetRefs { node_name: String },
}

impl std::fmt::Display for LeafPromptRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoFacetRefs { node_name } => write!(f, "Node '{node_name}' has no facet refs."),
            Self::UnresolvedFacetRefs { node_name } => write!(
                f,
                "Node '{node_name}' has unresolved facet refs (workflow must go through load pipeline)"
            ),
        }
    }
}

fn binding_values(
    bindings: &[(String, WorkflowValue)],
) -> std::collections::HashMap<String, WorkflowValue> {
    bindings.iter().cloned().collect()
}

/// `{{ <パラメータ>(.field...) }}` を束縛済みパラメータ値で置換する。
///
/// 値は `WorkflowValue::to_reference_text` の形で埋め込む。解決できない参照と、
/// 閉じていない `{{` はそのまま残す。
pub fn render_parameter_references(content: &str, bindings: &[(String, WorkflowValue)]) -> String {
    let values = binding_values(bindings);
    replace_template_refs(content, |inner| {
        let (root, field_path) = reference::split_reference(inner)?;
        reference::resolve_template_value(root, &field_path, &values)
            .map(WorkflowValue::to_reference_text)
    })
}

/// 束縛済みパラメータを `## input: <パラメータ>` ブロックとして本文末尾へ足す。
///
/// 値は `WorkflowValue::to_pretty_json_text` の形で ```` ```json ```` のブロックに入れる。
/// Contract 付きのパラメータは見出しに Contract 名を併記する。
/// 束縛が無ければ本文をそのまま返す。本文が空なら、ブロックだけを返す。
pub fn inject_input_parameters(
    prompt: &str,
    node: &ResolvedNodeDefinition,
    bindings: &[(String, WorkflowValue)],
) -> String {
    let mut blocks = Vec::new();
    for (parameter, value) in bindings {
        let json = value.to_pretty_json_text();
        let heading = match node
            .input_parameter(parameter)
            .and_then(|param| param.contract.as_deref())
        {
            Some(contract) => format!("## input: {parameter} ({contract})"),
            None => format!("## input: {parameter}"),
        };
        blocks.push(format!("{heading}\n```json\n{json}\n```"));
    }
    if blocks.is_empty() {
        return prompt.to_string();
    }
    if prompt.is_empty() {
        blocks.join("\n\n")
    } else {
        format!("{prompt}\n\n{}", blocks.join("\n\n"))
    }
}

fn replace_template_refs(content: &str, mut resolve: impl FnMut(&str) -> Option<String>) -> String {
    let mut result = String::with_capacity(content.len());
    let mut rest = content;
    while !rest.is_empty() {
        let Some(open_idx) = rest.find("{{") else {
            result.push_str(rest);
            break;
        };
        result.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 2..];
        let Some(close_idx) = after_open.find("}}") else {
            result.push_str("{{");
            result.push_str(after_open);
            break;
        };
        let raw_inner = &after_open[..close_idx];
        match resolve(raw_inner.trim()) {
            Some(value) => result.push_str(&value),
            None => {
                result.push_str("{{");
                result.push_str(raw_inner);
                result.push_str("}}");
            }
        }
        rest = &after_open[close_idx + 2..];
    }
    result
}

/// 完了時の必須アクションを本文の末尾に足す。
///
/// Artifact の Contract があれば、その Contract の案内と Artifact の提出のアクションを、
/// 無ければ Artifact の無い提出のアクションを足す。本文が空でなければ空行で区切る。
pub fn append_completion_action(
    prompt: &mut String,
    artifact: Option<&str>,
    schemas: &BTreeMap<String, SchemaDef>,
    node_execution_id: &NodeExecutionId,
) {
    let (schema_guidance, action) = match artifact {
        Some(contract) => {
            let schema_guidance =
                workflow_contract::render_contract_prompt_guidance(schemas, contract);
            let action = artifact_completion_action(contract, node_execution_id);
            (schema_guidance, action)
        }
        None => (None, artifactless_completion_action(node_execution_id)),
    };
    if !prompt.is_empty() {
        prompt.push_str("\n\n");
    }
    if let Some(schema_guidance) = schema_guidance {
        prompt.push_str(&schema_guidance);
        prompt.push_str("\n\n");
    }
    prompt.push_str(&action);
}

/// Session の Node の起動のプロンプトを、system prompt と user message の組で作る。
///
/// Facet の内容を `compose_facets` で組み、束縛済みパラメータの参照を描画し、
/// 今回の呼び出しの分を [`call_instruction`] で足す。
/// Node が Facet を参照していないとき、Facet の内容が無いか空のときは失敗する。
pub fn leaf_prompt(
    node: &ResolvedNodeDefinition,
    facet_contents: Option<&FacetContents>,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> Result<(Option<String>, String), LeafPromptRejection> {
    if !node.has_facet_refs() {
        return Err(LeafPromptRejection::NoFacetRefs {
            node_name: node.name.clone(),
        });
    }
    if facet_contents.is_none_or(FacetContents::is_empty) {
        return Err(LeafPromptRejection::UnresolvedFacetRefs {
            node_name: node.name.clone(),
        });
    }
    let composed = compose_facets(facet_contents);
    let system_prompt = composed
        .system_prompt
        .map(|content| render_parameter_references(&content, bindings));
    let rendered_user = render_parameter_references(&composed.user_message, bindings);
    let prompt = call_instruction(&rendered_user, node, node_execution_id, bindings, schemas);
    Ok((system_prompt, prompt))
}

/// 本文 `body` に、今回の呼び出しの分を足して、Session に届く指示を作る。
///
/// 足すのは、束縛済みパラメータのブロック、delegate の案内（delegate を持つ Node のみ）、
/// NodeExecution `node_execution_id` への完了時の必須アクションである。足す順と区切りは、ここだけが決める。
/// 前に本文があるときだけ、空行で区切る。最初の呼び出しの指示（[`leaf_prompt`]）も、会話を引き継いだ
/// 呼び出しの指示（[`session_continuation_instruction`]）も、ここを通す。
fn call_instruction(
    body: &str,
    node: &ResolvedNodeDefinition,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> String {
    let mut prompt = inject_input_parameters(body, node, bindings);
    if node.completion.delegate.is_some() {
        if !prompt.is_empty() {
            prompt.push_str("\n\n");
        }
        prompt.push_str(delegate_submission_guidance());
    }
    append_completion_action(
        &mut prompt,
        node.artifact.as_deref(),
        schemas,
        node_execution_id,
    );
    prompt
}

/// Session の Node に最初に渡す指示を作る。
///
/// `leaf_prompt` のプロンプトを `provider_tui_initial_instruction` で 1 つの指示にする。
/// 失敗は `leaf_prompt` の失敗である。
pub fn session_initial_instruction(
    node: &ResolvedNodeDefinition,
    facet_contents: Option<&FacetContents>,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> Result<String, LeafPromptRejection> {
    let (system_prompt, user_message) =
        leaf_prompt(node, facet_contents, node_execution_id, bindings, schemas)?;
    Ok(provider_tui_initial_instruction(
        system_prompt.as_deref(),
        &user_message,
    ))
}

/// 会話を引き継いだ Session の Node に、今回の呼び出しで渡す指示を作る。
///
/// 本文を持たない指示を [`call_instruction`] で作る。Facet の内容は含めない。Facet の指示は、
/// その会話の最初の呼び出しで渡してある。
pub fn session_continuation_instruction(
    node: &ResolvedNodeDefinition,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> String {
    call_instruction("", node, node_execution_id, bindings, schemas)
}

#[cfg(test)]
#[path = "prompt_composition_test.rs"]
mod prompt_composition_tests;
