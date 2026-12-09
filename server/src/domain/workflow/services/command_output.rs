//! Command の出力から Artifact を作る規則。

use std::collections::BTreeMap;

use crate::domain::workflow::services::contract as workflow_contract;
use crate::domain::workflow::services::secret_masker;
use crate::domain::workflow::{
    CommandOutput, ContractValidationResult, SchemaDef, WorkflowInteger, WorkflowValue,
};

/// Command の stdout と stderr を Artifact に残す長さの上限（バイト）。
pub const MAX_OUTPUT_SIZE: usize = 100 * 1024;
/// 上限で切った出力の末尾に付ける印。
pub const TRUNCATION_MARKER: &str = "... (truncated)";

/// 出力 `text` を `MAX_OUTPUT_SIZE` バイト以内に切り、切ったときは末尾に `TRUNCATION_MARKER` を付ける。
///
/// 文字の途中では切らず、その手前の文字の境目で切る。
pub fn truncate_output(text: String) -> String {
    if text.len() <= MAX_OUTPUT_SIZE {
        return text;
    }
    let mut end = MAX_OUTPUT_SIZE;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut truncated = text[..end].to_string();
    truncated.push_str(TRUNCATION_MARKER);
    truncated
}

/// Command の出力から作った Artifact。
#[derive(Debug, Clone, PartialEq)]
pub struct CommandArtifact {
    /// Artifact の値。Object である。
    pub value: WorkflowValue,
    /// 出力が Contract を満たしたときの Contract 名。
    pub contract: Option<String>,
    /// 結果の要約。`exit_code=<終了コード>` である。
    pub result_summary: String,
}

/// Command の出力 `output` から Artifact を作る。
///
/// Artifact は Object で、`exit_code`、`stdout`、`stderr`、`duration`（ミリ秒）、`ok` を持つ。
/// stdout と stderr は secret を伏せてから `truncate_output` で切る。
/// Contract `contract` があり、stdout を JSON として読め、secret を伏せた値が Contract を満たす
/// Object なら、その field を Artifact に重ねる。そのとき Artifact の Contract を `contract` にする。
/// Contract があるときは、重ねた後の Artifact 全体にも Contract の規則で secret を伏せる。
/// 最後に、各 field の文字列から secret を伏せる。
/// `ok` は、終了コードが 0 で、Contract が無いか Contract を満たしたときに true である。
pub fn command_artifact(
    schemas: &BTreeMap<String, SchemaDef>,
    contract: Option<&str>,
    output: &CommandOutput,
    secrets: &[String],
) -> CommandArtifact {
    let stdout = truncate_output(secret_masker::mask_sensitive_text(&output.stdout, secrets));
    let stderr = truncate_output(secret_masker::mask_sensitive_text(&output.stderr, secrets));
    let mut object = BTreeMap::new();
    object.insert(
        "exit_code".to_string(),
        WorkflowValue::Integer(WorkflowInteger::from(i64::from(output.exit_code))),
    );
    object.insert("stdout".to_string(), WorkflowValue::String(stdout));
    object.insert("stderr".to_string(), WorkflowValue::String(stderr));
    object.insert(
        "duration".to_string(),
        WorkflowValue::Integer(WorkflowInteger::from(output.duration_ms)),
    );

    let mut validation_success = contract.is_none();
    let mut event_contract = None;
    if let Some(contract) = contract {
        if let Some(parsed) = output.stdout_value.clone() {
            let parsed = secret_masker::mask_sensitive_artifact(contract, parsed, secrets);
            if let ContractValidationResult::Valid { artifact, .. } =
                workflow_contract::validate_artifact_value(schemas, contract, parsed)
            {
                if let Some(fields) = artifact.as_object() {
                    for (field, value) in fields {
                        object.insert(field.clone(), value.clone());
                    }
                    validation_success = true;
                    event_contract = Some(contract.to_string());
                }
            }
        }
        let masked = secret_masker::mask_sensitive_artifact(
            contract,
            WorkflowValue::Object(std::mem::take(&mut object)),
            secrets,
        );
        if let WorkflowValue::Object(masked_object) = masked {
            object = masked_object;
        }
    }
    for value in object.values_mut() {
        secret_masker::mask_json_strings(value, secrets);
    }

    let ok = output.exit_code == 0 && validation_success;
    object.insert("ok".to_string(), WorkflowValue::Boolean(ok));
    CommandArtifact {
        value: WorkflowValue::Object(object),
        contract: event_contract,
        result_summary: format!("exit_code={}", output.exit_code),
    }
}

#[cfg(test)]
#[path = "command_output_test.rs"]
mod command_output_tests;
