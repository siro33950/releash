//! 実行木の開始と、開始時に固定する Facet の本文。
//!
//! 開始時の本文（[`StartedFacets`]）と開始の記録（[`ExecutionTreeStart`]）は、この file の
//! `ExecutionTree` の操作だけが作る。field はこの file の外から作れない。

use std::collections::BTreeMap;

use super::progress::{LeafLaunchRejection, SessionLeafCandidate};
use super::{ExecutionAdvanceDecision, ExecutionTree};
use crate::domain::workflow::services::facet_loading::ResolvedFacets;
use crate::domain::workflow::services::prompt_composition;
use crate::domain::workflow::{
    FacetContents, FacetPath, FacetRefs, NodeDefinitionId, NodeExecutionId, NodeSessionLaunch,
    PendingNodeFact, WorkflowError,
};

/// 1 本の実行木と、その実行木が開始時に固定した Facet の本文の組。
///
/// 実行木を参照で持ち、その実行木の定義の Session が参照する Facet のパス
/// （`ResolvedWorkflowDefinition::referenced_facets`）のそれぞれに、本文を 1 つ持つ。
/// 本文を持つパスの集合は、定義が参照するパスの集合と過不足なく一致する。
/// 開始時に本文を固定した Facet のパスの集合を持つのは、この値だけである。
///
/// 作るのは [`ExecutionTree::start`] と [`ExecutionTree::started_facets`] だけである。どちらも、自分自身を
/// 実行木にして作る。実行木と本文の組は、作った後に替えられない。
/// 新しい Session を起動する内容は、この値が作る（[`Self::session_leaf_launch`]）。起動する操作は、
/// 実行木と本文を別々に受け取らない。
/// 本文が、その実行木の開始時に記録したものであることは、型では確かめない。`ExecutionTree::start` は
/// 渡された Facet から自分で本文を作る。`ExecutionTree::started_facets` は、記録を読む側が、その実行木の
/// 記録から読んだ本文を渡す約束である。
/// 実行を始めた後に Facet のファイルが変わっても、この値は変わらない。
/// Facet を参照しない定義の実行と、単独の Session の実行木では、本文を 1 つも持たない。
#[derive(Debug)]
pub struct StartedFacets<'a> {
    tree: &'a ExecutionTree,
    contents: BTreeMap<FacetPath, String>,
}

impl StartedFacets<'_> {
    /// Facet のパスと本文の組を、パスの昇順に全件返す。記録に使う。
    pub fn contents(&self) -> &BTreeMap<FacetPath, String> {
        &self.contents
    }

    /// 新しい Session を起動する候補 `candidate` から、起動する内容を作る。
    ///
    /// 候補は、この値の実行木の Node のものとして扱う。
    /// Session の Facet の本文は、この値の本文から、Session の定義の参照で引く（[`Self::contents_for`]）。
    /// Facet のファイルは読まない。最初に渡す指示を `prompt_composition::session_initial_instruction` で作る。
    /// 参照の本文を引けないときは、指示を作れない失敗になる。
    /// 指示を作れないときは [`LeafLaunchRejection::InitialInstruction`]、定義が Session でないときは
    /// [`LeafLaunchRejection::NotSessionNode`] で失敗する。指示の失敗は種類の不一致より先に確かめる。
    /// 定義に無い Node は [`LeafLaunchRejection::Undefined`] で失敗する。
    /// Session が作業する worktree の path は、候補を作ったときに決めた作業場所である。
    /// 宛先は、実行木と、候補の NodeExecution である。Session の所属は、実行木の worktree で決まる。
    /// 宛先も内容も、ここが 1 つの値にして返す。呼び出し元は組み立てない。
    /// 起動する内容には、候補の NodeExecution が引き継ぐ前の Session（実行木の `superseded_sessions`）を、
    /// `NodeSessionLaunch::succeeding` で付ける。
    /// 候補の NodeExecution は、実行木から引く。NodeExecution の ID はサーバが一意に発行するので、
    /// 別の実行木が作った候補は、実行木に NodeExecution が無く、[`LeafLaunchRejection::Undefined`] で失敗する。
    /// 実行木の ID が実行木の ID の形でないときは [`LeafLaunchRejection::InvalidExecutionTreeId`] で失敗する。
    pub fn session_leaf_launch(
        &self,
        candidate: &SessionLeafCandidate,
    ) -> Result<NodeSessionLaunch, LeafLaunchRejection> {
        let (leaf, worktree_path) = candidate.launch_parts();
        let undefined = || LeafLaunchRejection::Undefined {
            node_name: leaf.node_name.clone(),
        };
        let workflow = self.tree.runtime.workflow.as_ref().ok_or_else(undefined)?;
        let node = self
            .tree
            .node_execution(&leaf.node_execution_id)
            .and_then(|execution| workflow.node(&execution.definition_id))
            .ok_or_else(undefined)?;
        let initial_instruction = prompt_composition::session_initial_instruction(
            node,
            node.session()
                .and_then(|spec| self.contents_for(&spec.facets))
                .as_ref(),
            &leaf.node_execution_id,
            &leaf.bindings,
            workflow.schemas(),
        )
        .map_err(|rejection| LeafLaunchRejection::InitialInstruction(rejection.to_string()))?;
        let spec = node
            .session()
            .ok_or_else(|| LeafLaunchRejection::NotSessionNode {
                node_name: node.name.clone(),
            })?;
        let tree_id = crate::domain::workflow::ExecutionTreeId::parse(&self.tree.runtime.id)
            .ok_or(LeafLaunchRejection::InvalidExecutionTreeId)?;
        Ok(NodeSessionLaunch::new(
            spec,
            &self.tree.runtime.worktree_path,
            worktree_path,
            tree_id,
            &leaf.node_execution_id,
            initial_instruction,
        )
        .succeeding(self.tree.superseded_sessions(&leaf.node_execution_id)))
    }

    /// Session の定義が `facets` の欄に書いた参照 `refs` の本文を、種類ごとに返す。
    ///
    /// policy と instruction は、欄に書いたパスの本文である。knowledge は、欄に書いた順に並べた本文である。
    /// 参照を書いていない欄の分は無い。
    /// `refs` に、Facet のパスの書き方に合わない指定か、本文を持たないパスが 1 つでもあれば None を返す。
    /// 参照の一部だけの本文は返さない。
    fn contents_for(&self, refs: &FacetRefs) -> Option<FacetContents<'_>> {
        let get = |path: &String| {
            self.contents
                .get(&FacetPath::new(path).ok()?)
                .map(String::as_str)
        };
        Some(FacetContents {
            policy: match &refs.policy {
                Some(path) => Some(get(path)?),
                None => None,
            },
            knowledge: refs.knowledge.iter().map(get).collect::<Option<_>>()?,
            instruction: match &refs.instruction {
                Some(path) => Some(get(path)?),
                None => None,
            },
        })
    }
}

/// 新しい実行木の開始の記録。root の Node の実行を開始した事実と、開始時の本文の組である。
///
/// 事実は、[`ExecutionTree::start_root`] が作ったものである。先頭は、実行木の実行構成
/// （`TreeRootFact`）を持つ開始の事実である。事実と本文は、同じ実行木のものである。
/// 作るのは [`ExecutionTree::start`] だけである。実行木の開始は、この値でだけ記録できる。
#[derive(Debug)]
pub struct ExecutionTreeStart<'a> {
    facts: Vec<PendingNodeFact>,
    facets: StartedFacets<'a>,
}

impl ExecutionTreeStart<'_> {
    /// 開始の事実を、起きた順に返す。
    pub fn facts(&self) -> &[PendingNodeFact] {
        &self.facts
    }

    /// 開始時の本文を返す。
    pub fn facets(&self) -> &StartedFacets<'_> {
        &self.facets
    }
}

impl ExecutionTree {
    /// 作ったばかりの実行木を始め、開始の記録と、記録した後に行うことを返す。
    ///
    /// root の Node の実行を [`Self::start_root`] で開始し、その事実を開始の記録の事実にする。
    /// 記録した後に行うことは、`start_root` が決めたものである。
    /// 開始時の本文は、定義の Session が参照する Facet のパス
    /// （`ResolvedWorkflowDefinition::referenced_facets`）のそれぞれについて、`facets` で使われる Facet の本文にする。
    /// 参照しない Facet の本文は入れない。
    /// `facets` には、実行を始める操作が定義の検査（`WorkflowDefinition::startable_content`）に使ったものを渡す。
    /// 検査に通った本文と、固定する本文を同じにするためである。
    ///
    /// 使われる Facet が無いパスがあるときは、`ResolvedFacets::get` の失敗で失敗する。
    /// `start_root` の失敗は、そのまま返す。本文の失敗は、`start_root` より先に確かめる。失敗したとき、
    /// 実行木は変わらない。
    /// 返す開始の記録は、開始した後のこの実行木を参照する。記録を使い終えるまで、実行木は変えられない。
    pub fn start<'a>(
        &'a mut self,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        facets: &ResolvedFacets,
        timestamp: f64,
    ) -> Result<(ExecutionTreeStart<'a>, ExecutionAdvanceDecision), WorkflowError> {
        let mut contents = BTreeMap::new();
        for path in self.workflow_definition()?.referenced_facets() {
            let body = facets.get(&path)?.content().to_owned();
            contents.insert(path, body);
        }
        let mut tree = self.clone();
        let applied = tree.start_root(new_id, new_definition_id, timestamp)?;
        *self = tree;
        Ok((
            ExecutionTreeStart {
                facts: applied.facts,
                facets: StartedFacets {
                    tree: self,
                    contents,
                },
            },
            applied.decision,
        ))
    }

    /// 記録から読んだ Facet のパスと本文の組 `contents` を、この実行木の開始時の本文にする。
    ///
    /// 記録を読む側（`ExecutionTreeRepository::find_started_facets` の実装）だけが使う。
    /// `contents` には、この実行木の記録から読んだ組を渡す。ここで確かめるのは、パスの集合だけである。
    /// 本文がこの実行木の記録のものであることは、記録を読む側が保証する。
    /// 返す値は、この実行木を参照する。
    /// `contents` のパスの集合が、この実行木の定義の Session が参照する Facet のパスの集合
    /// （`ResolvedWorkflowDefinition::referenced_facets`）と過不足なく一致しなければ、
    /// `WorkflowError::CorruptStoredState`
    /// （`execution '<実行木の ID>' started facets do not match its definition`）で失敗する。
    /// 開始時の本文を記録していない実行木は、空の `contents` を渡され、定義が Facet を参照しなければ成功する。
    /// 定義を持たない実行木（完了した実行木、読み込めない実行木）のときは、`WorkflowError::InvalidState` で
    /// 失敗する。
    pub fn started_facets(
        &self,
        contents: BTreeMap<FacetPath, String>,
    ) -> Result<StartedFacets<'_>, WorkflowError> {
        if !contents
            .keys()
            .eq(self.workflow_definition()?.referenced_facets().iter())
        {
            return Err(WorkflowError::CorruptStoredState(format!(
                "execution '{}' started facets do not match its definition",
                self.id
            )));
        }
        Ok(StartedFacets {
            tree: self,
            contents,
        })
    }
}

#[cfg(test)]
#[path = "start_test.rs"]
mod start_tests;
