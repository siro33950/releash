use crate::domain::workflow::NodeExecutionId;
use std::collections::BTreeMap;

use crate::domain::workflow::services::contract as workflow_contract;
use crate::domain::workflow::{ResolvedNodeDefinition, SchemaDef, WorkflowValue};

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

/// 本文 `body` に、今回の呼び出しの分を足して、Session に届く指示を作る。
///
/// 足すのは、束縛済みパラメータのブロックと、NodeExecution `node_execution_id` への完了時の必須アクションである。
/// 足す順と区切りは、ここだけが決める。
/// 前に本文があるときだけ、空行で区切る。最初の呼び出しの指示（[`session_initial_instruction`]）も、
/// 会話を引き継いだ呼び出しの指示（[`session_continuation_instruction`]）も、ここを通す。
/// 本文の中の `{{ }}` は、値に置き換えない。
fn call_instruction(
    body: &str,
    node: &ResolvedNodeDefinition,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> String {
    let mut prompt = inject_input_parameters(body, node, bindings);
    append_completion_action(
        &mut prompt,
        node.artifact.as_deref(),
        schemas,
        node_execution_id,
    );
    prompt
}

/// Session の Node に、新しい会話の最初に渡す指示を作る。
///
/// `user_body` は、`prompts` の `user` のファイルの本文をつないだもの（`PromptContents::user_body`）である。
/// 指示は、その本文、input の値、提出の手順の順になる（[`call_instruction`]）。`user` のファイルが無い
/// Session では、input の値と提出の手順だけになる。
/// `system` のファイルの本文は含めない。その本文は、provider の system prompt に入る
/// （`PromptContents::system_prompt`）。
pub fn session_initial_instruction(
    node: &ResolvedNodeDefinition,
    user_body: Option<&str>,
    node_execution_id: &NodeExecutionId,
    bindings: &[(String, WorkflowValue)],
    schemas: &BTreeMap<String, SchemaDef>,
) -> String {
    call_instruction(
        user_body.unwrap_or_default(),
        node,
        node_execution_id,
        bindings,
        schemas,
    )
}

/// 会話を引き継いだ Session の Node に、今回の呼び出しで渡す指示を作る。
///
/// 本文を持たない指示を [`call_instruction`] で作る。`prompts` の `user` のファイルの本文は含めない。
/// その本文は、その会話の最初の呼び出しで渡してある。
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
