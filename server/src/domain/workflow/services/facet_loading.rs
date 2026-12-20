use std::collections::HashMap;

use crate::domain::workflow::{
    Facet, FacetKind, ResolvedWorkflowDefinition, WorkflowDefinitionContent, WorkflowError,
    WorkflowFacetContents,
};

/// Session の Node が参照する Facet のうち、存在しないもの一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFacetReference {
    pub node: String,
    pub kind: FacetKind,
    pub key: String,
}

impl MissingFacetReference {
    /// この失敗を表す Diagnostic の code を返す。`FAC002` である。
    pub fn diagnostic_code(&self) -> &'static str {
        "FAC002"
    }
}

/// Diagnostic の message にする文を書く。
/// `node '<Node の名前>' が存在しないファセット '<key>' (<種類の正規識別子>) を参照しています` とする。
impl std::fmt::Display for MissingFacetReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "node '{}' が存在しないファセット '{}' ({}) を参照しています",
            self.node,
            self.key,
            self.kind.canonical_name()
        )
    }
}

/// 定義 `workflow` の Session が参照する Facet を、Node の名前、種類、key の組で全件返す。
/// 順序は Node の並び順にし、同じ Node の中では policy、knowledge、instruction の順にする。
/// 同じ Facet を複数の Node が参照していれば、Node ごとに一件ずつ返す。
pub fn facet_references(workflow: &WorkflowDefinitionContent) -> Vec<(&str, FacetKind, &str)> {
    let mut references = Vec::new();
    for node in &workflow.nodes {
        if let Some(session) = node.session() {
            references.extend(
                facet_keys(&session.facets).map(|(kind, key)| (node.name.as_str(), kind, key)),
            );
        }
    }
    references
}

/// 定義 `workflow` の Session が参照する Facet のうち、`exists` が偽を返すものを全件返す。
/// 順序は Node の並び順にし、同じ Node の中では policy、knowledge、instruction の順にする。
/// 同じ Facet を複数の Node が参照していれば、Node ごとに一件ずつ返す。
pub fn missing_facet_references(
    workflow: &WorkflowDefinitionContent,
    exists: impl Fn(FacetKind, &str) -> bool,
) -> Vec<MissingFacetReference> {
    facet_references(workflow)
        .into_iter()
        .filter(|&(_, kind, key)| !exists(kind, key))
        .map(|(node, kind, key)| MissingFacetReference {
            node: node.to_owned(),
            kind,
            key: key.to_owned(),
        })
        .collect()
}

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
