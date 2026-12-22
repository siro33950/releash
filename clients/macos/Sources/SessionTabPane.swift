import Bonsplit
import SwiftUI

struct SessionTabPane: View {
  @Bindable var model: AppModel
  let tabID: TabID
  let sessionID: String
  let focused: Bool
  let selected: Bool
  @State private var snapshot = Releash_Client_V1_SessionTabSnapshot()
  @State private var subscription: UUID?

  var body: some View {
    VStack {
      switch snapshot.session.access {
      case .ready:
        TerminalPane(
          session: model.terminal(
            path: snapshot.session.item.workspaceWorktreePath, id: sessionID, agent: true),
          focused: focused)
      case .failed(let failure):
        Text("Sessionを開けませんでした")
        Text(failure.reason)
        Button("開き直す") { subscribe() }
      case .archived: Text("SessionはArchiveされています")
      case .pending, nil: ProgressView().accessibilityIdentifier("session-pending")
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
      .onAppear { subscribe() }
      .onChange(of: selected) { _, visible in
        if visible { subscribe() }
      }
      .onDisappear {
        if let subscription { model.unsubscribe(subscription) }
        subscription = nil
        if model.panes.sessionSnapshots[tabID]?.session.item.id == sessionID {
          model.panes.sessionSnapshots.removeValue(forKey: tabID)
        }
        if model.panes.tab(tabID)?.agentSessionID != sessionID
          || !model.panes.controller.allTabIds.contains(tabID)
        {
          releaseTerminal()
        }
      }
  }

  private func releaseTerminal() {
    if case .ready = snapshot.session.access {
      model.releaseAgentTerminal(path: snapshot.session.item.workspaceWorktreePath, id: sessionID)
    }
  }

  private func subscribe() {
    if let subscription {
      model.unsubscribe(subscription)
      model.restartSessionSubscription(sessionID)
    }
    subscription = model.subscribe("session-tab", [sessionID]) { payload in
      guard case .sessionTab(let value) = payload.value else { return }
      switch value.session.access {
      case .ready: break
      case .pending, .failed, .archived, nil: releaseTerminal()
      }
      snapshot = value
      model.panes.updateSession(tabID, snapshot: value)
    }
  }
}

struct SessionTabMenu: View {
  @Bindable var model: AppModel
  let tabID: TabID

  var body: some View {
    if let snapshot = model.panes.sessionSnapshots[tabID], snapshot.hasSession, snapshot.hasNode {
      if snapshot.node.capabilities.canRename {
        Button("Rename") {
          model.panes.sessionName = snapshot.node.title
          model.panes.renamingSession = snapshot
        }
      }
      if snapshot.session.item.operations.canArchive {
        Button("Archive") {
          model.requestArchiveSessionTab(snapshot)
        }
      }
    }
  }
}

extension AppModel {
  func requestArchiveSessionTab(_ snapshot: Releash_Client_V1_SessionTabSnapshot) {
    guard snapshot.hasNode, snapshot.session.item.operations.canArchive else { return }
    if snapshot.node.archiveStopsProcess {
      panes.archivingSession = snapshot
    } else {
      archiveSessionTab(snapshot)
    }
  }

  func confirmArchiveSessionTab() {
    if let snapshot = panes.archivingSession { archiveSessionTab(snapshot) }
    panes.archivingSession = nil
  }

  func renameSessionTab(_ snapshot: Releash_Client_V1_SessionTabSnapshot, name: String) {
    guard let client else { return }
    var request = Releash_Client_V1_RenameWorkspaceSessionNodeRequest()
    request.worktreePath = snapshot.session.item.workspaceWorktreePath
    request.nodeID = snapshot.node.id
    request.name = name
    perform {
      _ = try await client.renameWorkspaceSessionNode(request: request, headers: self.headers)
        .result.get()
    }
  }

  func archiveSessionTab(_ snapshot: Releash_Client_V1_SessionTabSnapshot) {
    guard let client else { return }
    var request = Releash_Client_V1_ArchiveWorkspaceWorkflowExecutionRequest()
    request.worktreePath = snapshot.session.item.workspaceWorktreePath
    request.executionID = snapshot.session.item.treeLocation.treeID
    perform {
      _ = try await client.archiveWorkspaceWorkflowExecution(
        request: request, headers: self.headers
      ).result.get()
    }
  }
}
