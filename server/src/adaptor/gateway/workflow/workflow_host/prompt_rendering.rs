//! Workflow prompt construction.
//!
//! 描画の規則は domain の `prompt_composition` が所有する。

use crate::domain::workflow::services::reference;

pub(crate) fn find_undefined_template_variables(content: &str) -> Vec<String> {
    reference::extract_template_references(content)
        .into_iter()
        .filter(|value| reference::split_reference(value).is_none())
        .collect()
}
