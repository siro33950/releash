use std::collections::HashMap;

use crate::domain::workflow::{
    Facet, FacetKind, ResolvedWorkflowDefinition, WorkflowError, WorkflowFacetContents,
};

/// 定義 `workflow` の Session が参照する Facet を、種類と key の組で返す。
pub fn referenced_facets(workflow: &ResolvedWorkflowDefinition) -> Vec<(FacetKind, &str)> {
    let mut seen = std::collections::HashSet::new();
    workflow
        .nodes()
        .into_iter()
        .filter(|node| node.source.is_none())
        .filter_map(|node| node.session())
        .flat_map(|session| facet_keys(&session.facets))
        .filter(|pair| seen.insert(*pair))
        .collect()
}

/// 定義 `workflow` の Session ごとの Facet の内容を、読んだ Facet `facets` から作る。
///
/// `facets` は、[`referenced_facets`] が返した組ごとに読んだ Facet である。
/// 参照先の Facet が `facets` に無いとき、Facet の内容が定義に無い値を参照しているときは失敗する。
pub fn workflow_facet_contents(
    workflow: &ResolvedWorkflowDefinition,
    facets: &HashMap<(FacetKind, &str), Facet>,
) -> Result<WorkflowFacetContents, WorkflowError> {
    let mut nodes = std::collections::BTreeMap::new();
    for node in workflow
        .nodes()
        .into_iter()
        .filter(|node| node.source.is_none())
    {
        let Some(session) = node.session() else {
            continue;
        };
        let mut contents = crate::domain::workflow::FacetContents::default();
        for (kind, key) in facet_keys(&session.facets) {
            let facet = facets.get(&(kind, key)).ok_or_else(|| {
                WorkflowError::validation(format!(
                    "node '{}': {} facet '{key}' が見つかりません",
                    node.name,
                    kind.canonical_name()
                ))
            })?;
            let mut errors = Vec::new();
            super::reference::validate_node_template_content(
                &node.input,
                workflow.schemas(),
                facet.content(),
                &mut errors,
            );
            if let Some(error) = errors.first() {
                return Err(WorkflowError::validation(format!(
                    "node '{}': {} facet '{key}': {error:?}",
                    node.name,
                    kind.canonical_name()
                )));
            }
            let content = facet.content().to_owned();
            match kind {
                FacetKind::Policy => contents.policy = Some(content),
                FacetKind::Knowledge => contents.knowledge.push(content),
                FacetKind::Instruction => contents.instruction = Some(content),
            }
        }
        nodes.insert(node.id.clone(), contents);
    }
    Ok(WorkflowFacetContents::new(nodes))
}

fn facet_keys(
    refs: &crate::domain::workflow::value_objects::FacetRefs,
) -> impl Iterator<Item = (FacetKind, &str)> {
    refs.policy
        .iter()
        .map(|key| (FacetKind::Policy, key.as_str()))
        .chain(
            refs.knowledge
                .iter()
                .map(|key| (FacetKind::Knowledge, key.as_str())),
        )
        .chain(
            refs.instruction
                .iter()
                .map(|key| (FacetKind::Instruction, key.as_str())),
        )
}

#[cfg(test)]
#[path = "facet_loading_test.rs"]
mod facet_loading_tests;
