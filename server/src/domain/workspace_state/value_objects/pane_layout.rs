use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct PaneLayout(PaneLayoutNode);

#[derive(Clone, Debug, PartialEq)]
enum PaneLayoutNode {
    Pane {
        id: String,
        tabs: Vec<PaneTab>,
        active_tab: Option<String>,
    },
    Split {
        id: String,
        axis: SplitAxis,
        ratio: f64,
        first: Box<PaneLayout>,
        second: Box<PaneLayout>,
    },
}

/// 中央の pane のタブ。ファイルタブは macOS アプリが持ち、この配置には入らない。
#[derive(Clone, Debug, PartialEq)]
pub struct PaneTab {
    pub id: String,
    pub kind: PaneTabKind,
    pub node_id: Option<String>,
    pub agent_session_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum PaneTabKind {
    Terminal,
    Session,
    Command,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

pub enum PaneLayoutView<'a> {
    Pane {
        id: &'a str,
        tabs: &'a [PaneTab],
        active_tab: Option<&'a str>,
    },
    Split {
        id: &'a str,
        axis: &'a SplitAxis,
        ratio: f64,
        first: &'a PaneLayout,
        second: &'a PaneLayout,
    },
}

impl PaneLayout {
    /// Session のタブを配置に持たせる。
    /// その Session のタブが既にあれば何も変えない。同じ Node の Session 未確定の Session タブがあれば、それに関連付ける。
    /// どちらも無ければ、タブを追加する。追加する先は ID が `pane` の pane である。
    /// `pane` が `None` か、配置に無い pane のときは、先頭の pane（分割の最初の側をたどった先の pane）に追加する。
    pub(in crate::domain::workspace_state) fn add_session_tab(
        &mut self,
        session_id: &str,
        node_id: &str,
        pane: Option<&str>,
    ) {
        if self.contains_session(session_id) || self.bind_pending_session(session_id, node_id) {
            return;
        }
        let mut id = format!("session-{session_id}");
        while self.contains_id(&id) {
            id.push('-');
        }
        let tab = PaneTab {
            id,
            kind: PaneTabKind::Session,
            node_id: None,
            agent_session_id: Some(session_id.into()),
        };
        if let Some(target) = pane.and_then(|id| self.find_pane_mut(id)) {
            target.append_tab(tab);
        } else {
            self.append_tab(tab);
        }
    }

    /// Session `succeeds` のうち、タブが在る最初の Session のタブを、Session `session_id` のタブにする。
    ///
    /// そのタブは、pane、並びの位置、選択、タブの ID を保ったまま、`session_id` のタブになる。
    /// `session_id` のタブと、同じ Node `node_id` の Session 未確定のタブが別に在れば、そのタブを除く。
    /// 除いたタブが選択中なら、その pane の選択は `remove_session_tab` と同じ規則で移す。
    /// `succeeds` の、ほかの Session のタブも除く。置き換えられた Session のタブを、残さないためである。
    /// `succeeds` のどの Session のタブも無ければ、何も変えない。
    /// 返すのは、タブを継いだかである。
    #[must_use]
    pub(in crate::domain::workspace_state) fn succeed_session_tab(
        &mut self,
        succeeds: &[String],
        session_id: &str,
        node_id: &str,
    ) -> bool {
        let Some(previous) = succeeds.iter().find(|id| self.contains_session(id)) else {
            return false;
        };
        self.remove_session_tab(Some(session_id), Some(node_id));
        let replaced = self.replace_session(previous, session_id);
        for id in succeeds {
            self.remove_session_tab(Some(id), None);
        }
        replaced
    }
    fn replace_session(&mut self, previous: &str, session_id: &str) -> bool {
        match &mut self.0 {
            PaneLayoutNode::Pane { tabs, .. } => {
                let Some(tab) = tabs
                    .iter_mut()
                    .find(|t| t.agent_session_id.as_deref() == Some(previous))
                else {
                    return false;
                };
                tab.agent_session_id = Some(session_id.into());
                tab.node_id = None;
                true
            }
            PaneLayoutNode::Split { first, second, .. } => {
                first.replace_session(previous, session_id)
                    || second.replace_session(previous, session_id)
            }
        }
    }

    fn find_pane_mut(&mut self, target: &str) -> Option<&mut Self> {
        if matches!(&self.0, PaneLayoutNode::Pane { id, .. } if id == target) {
            return Some(self);
        }
        match &mut self.0 {
            PaneLayoutNode::Split { first, second, .. } => first
                .find_pane_mut(target)
                .or_else(|| second.find_pane_mut(target)),
            PaneLayoutNode::Pane { .. } => None,
        }
    }

    fn append_tab(&mut self, tab: PaneTab) {
        match &mut self.0 {
            PaneLayoutNode::Pane { tabs, .. } => tabs.push(tab),
            PaneLayoutNode::Split { first, .. } => first.append_tab(tab),
        }
    }

    fn contains_session(&self, session_id: &str) -> bool {
        match &self.0 {
            PaneLayoutNode::Pane { tabs, .. } => tabs
                .iter()
                .any(|tab| tab.agent_session_id.as_deref() == Some(session_id)),
            PaneLayoutNode::Split { first, second, .. } => {
                first.contains_session(session_id) || second.contains_session(session_id)
            }
        }
    }

    fn contains_id(&self, candidate: &str) -> bool {
        match &self.0 {
            PaneLayoutNode::Pane { id, tabs, .. } => {
                id == candidate || tabs.iter().any(|tab| tab.id == candidate)
            }
            PaneLayoutNode::Split {
                id, first, second, ..
            } => id == candidate || first.contains_id(candidate) || second.contains_id(candidate),
        }
    }

    fn bind_pending_session(&mut self, session_id: &str, node_id: &str) -> bool {
        match &mut self.0 {
            PaneLayoutNode::Pane { tabs, .. } => {
                if let Some(tab) = tabs.iter_mut().find(|tab| {
                    tab.kind == PaneTabKind::Session
                        && tab.node_id.as_deref() == Some(node_id)
                        && tab.agent_session_id.is_none()
                }) {
                    tab.agent_session_id = Some(session_id.into());
                    tab.node_id = None;
                    return true;
                }
                false
            }
            PaneLayoutNode::Split { first, second, .. } => {
                first.bind_pending_session(session_id, node_id)
                    || second.bind_pending_session(session_id, node_id)
            }
        }
    }

    pub(in crate::domain::workspace_state) fn remove_session_tab(
        &mut self,
        session_id: Option<&str>,
        node_id: Option<&str>,
    ) {
        match &mut self.0 {
            PaneLayoutNode::Pane {
                tabs, active_tab, ..
            } => {
                let matches_session = |tab: &PaneTab| {
                    session_id.is_some() && tab.agent_session_id.as_deref() == session_id
                };
                let matches_legacy_node = |tab: &PaneTab| {
                    tab.kind == PaneTabKind::Session
                        && tab.agent_session_id.is_none()
                        && node_id.is_some()
                        && tab.node_id.as_deref() == node_id
                };
                let removed = |tab: &PaneTab| matches_session(tab) || matches_legacy_node(tab);
                if let Some(index) = tabs
                    .iter()
                    .position(|tab| active_tab.as_ref() == Some(&tab.id) && removed(tab))
                {
                    *active_tab = tabs[index + 1..]
                        .iter()
                        .find(|tab| !removed(tab))
                        .or_else(|| tabs[..index].iter().rev().find(|tab| !removed(tab)))
                        .map(|tab| tab.id.clone());
                }
                tabs.retain(|tab| !removed(tab));
            }
            PaneLayoutNode::Split { first, second, .. } => {
                first.remove_session_tab(session_id, node_id);
                second.remove_session_tab(session_id, node_id);
            }
        }
    }

    pub fn pane(
        id: String,
        tabs: Vec<PaneTab>,
        active_tab: Option<String>,
    ) -> Result<Self, crate::domain::workspace_state::WorkspaceStateError> {
        Self::checked(PaneLayoutNode::Pane {
            id,
            tabs,
            active_tab,
        })
    }
    pub fn split(
        id: String,
        axis: SplitAxis,
        ratio: f64,
        first: Self,
        second: Self,
    ) -> Result<Self, crate::domain::workspace_state::WorkspaceStateError> {
        Self::checked(PaneLayoutNode::Split {
            id,
            axis,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        })
    }
    pub fn view(&self) -> PaneLayoutView<'_> {
        match &self.0 {
            PaneLayoutNode::Pane {
                id,
                tabs,
                active_tab,
            } => PaneLayoutView::Pane {
                id,
                tabs,
                active_tab: active_tab.as_deref(),
            },
            PaneLayoutNode::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => PaneLayoutView::Split {
                id,
                axis,
                ratio: *ratio,
                first,
                second,
            },
        }
    }
    pub fn legacy_session_nodes(&self) -> Vec<String> {
        match &self.0 {
            PaneLayoutNode::Pane { tabs, .. } => tabs
                .iter()
                .filter(|tab| tab.kind == PaneTabKind::Session && tab.agent_session_id.is_none())
                .filter_map(|tab| tab.node_id.clone())
                .collect(),
            PaneLayoutNode::Split { first, second, .. } => {
                let mut ids = first.legacy_session_nodes();
                ids.extend(second.legacy_session_nodes());
                ids
            }
        }
    }

    pub fn resolve_legacy_sessions(
        &mut self,
        sessions: &std::collections::HashMap<String, String>,
    ) {
        match &mut self.0 {
            PaneLayoutNode::Pane { tabs, .. } => {
                for tab in tabs.iter_mut().filter(|tab| {
                    tab.kind == PaneTabKind::Session && tab.agent_session_id.is_none()
                }) {
                    if let Some(id) = tab.node_id.as_ref().and_then(|id| sessions.get(id)) {
                        tab.agent_session_id = Some(id.clone());
                        tab.node_id = None;
                    }
                }
            }
            PaneLayoutNode::Split { first, second, .. } => {
                first.resolve_legacy_sessions(sessions);
                second.resolve_legacy_sessions(sessions);
            }
        }
    }

    fn checked(
        node: PaneLayoutNode,
    ) -> Result<Self, crate::domain::workspace_state::WorkspaceStateError> {
        let layout = Self(node);
        fn visit(layout: &PaneLayout, ids: &mut HashSet<String>, depth: usize) -> bool {
            if depth > 32 {
                return false;
            }
            let id = match &layout.0 {
                PaneLayoutNode::Pane { id, .. } | PaneLayoutNode::Split { id, .. } => id,
            };
            if id.trim().is_empty() || !ids.insert(id.clone()) {
                return false;
            }
            match &layout.0 {
                PaneLayoutNode::Pane {
                    tabs, active_tab, ..
                } => {
                    tabs.iter().all(|tab| {
                        !tab.id.trim().is_empty()
                            && ids.insert(tab.id.clone())
                            && tab
                                .node_id
                                .as_deref()
                                .is_none_or(|id| !id.trim().is_empty() && !id.contains('\0'))
                            && (matches!(tab.kind, PaneTabKind::Session | PaneTabKind::Command)
                                || tab.node_id.is_none())
                            && tab
                                .agent_session_id
                                .as_deref()
                                .is_none_or(|id| !id.trim().is_empty() && !id.contains('\0'))
                            && (tab.agent_session_id.is_none()
                                || (tab.kind == PaneTabKind::Session && tab.node_id.is_none()))
                    }) && active_tab
                        .as_ref()
                        .is_none_or(|active| tabs.iter().any(|tab| &tab.id == active))
                }
                PaneLayoutNode::Split {
                    ratio,
                    first,
                    second,
                    ..
                } => {
                    ratio.is_finite()
                        && *ratio > 0.0
                        && *ratio < 1.0
                        && visit(first, ids, depth + 1)
                        && visit(second, ids, depth + 1)
                }
            }
        }
        if visit(&layout, &mut HashSet::new(), 0) {
            Ok(layout)
        } else {
            Err(crate::domain::workspace_state::WorkspaceStateError::InvalidLayout)
        }
    }
}

#[cfg(test)]
#[path = "pane_layout_test.rs"]
mod pane_layout_tests;
