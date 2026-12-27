import AppKit
import ApplicationServices
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class RootListViewTests: IntegrationTestCase {
  @MainActor func testChildRowsCloseWhenIdleAndReopenWhenRunning() async throws {
    for status in [Releash_Client_V1_WorkspaceStatusClassification.Value.active, .attention] {
      try await checkExpansion(initial: status, updates: [(.idle, false), (status, true)])
    }
  }

  @MainActor func testManuallyClosedRowsStayClosedUntilTheyLeaveIdle() async throws {
    for status in [Releash_Client_V1_WorkspaceStatusClassification.Value.active, .attention] {
      try await checkExpansion(
        initial: .active, manualExpansion: false,
        updates: [(.attention, false), (.active, false), (.idle, false), (status, true)])
    }
  }

  @MainActor func testManuallyOpenedIdleRowsCloseWhenTheyBecomeIdleAgain() async throws {
    for status in [Releash_Client_V1_WorkspaceStatusClassification.Value.active, .attention] {
      try await checkExpansion(
        initial: .idle, manualExpansion: true,
        updates: [(status, true), (.idle, false)])
    }
  }

  @MainActor func testReinsertedRowsForgetManualExpansion() async throws {
    for status in [Releash_Client_V1_WorkspaceStatusClassification.Value.idle, .active, .attention]
    {
      try await checkExpansion(
        initial: status, manualExpansion: status == .idle, removeAndReinsert: true, updates: [])
    }
  }

  @MainActor private func checkExpansion(
    initial: Releash_Client_V1_WorkspaceStatusClassification.Value,
    manualExpansion: Bool? = nil,
    removeAndReinsert: Bool = false,
    updates: [(Releash_Client_V1_WorkspaceStatusClassification.Value, Bool)]
  ) async throws {
    let http = TestHTTPClient()
    let branchIDs = ["sequence", "fanout"]
    var items = branchIDs.map { id in
      var child = Releash_Client_V1_WorkspaceTreeItem()
      child.node.id = "\(id)-child"
      child.node.title = "\(id) child"
      child.node.contentKind.value = .command
      var item = Releash_Client_V1_WorkspaceTreeItem()
      if id == "sequence" {
        item.sequence.id = id
        item.sequence.title = id
        item.sequence.children.items = [child]
      } else {
        item.fanout.id = id
        item.fanout.title = id
        item.fanout.children.items = [child]
      }
      return item
    }
    var session = Releash_Client_V1_WorkspaceTreeItem()
    session.node.id = "session"
    session.node.title = "session"
    session.node.contentKind.value = .session
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    func payload(_ status: Releash_Client_V1_WorkspaceStatusClassification.Value)
      -> Releash_Client_V1_StatePayload
    {
      items[0].sequence.status.value = status
      items[1].fanout.status.value = status
      session.node.status.value = status
      tree.snapshot.nodes.items = items + [session]
      repo.worktrees.items = [tree]
      var payload = Releash_Client_V1_StatePayload()
      payload.workspaces.repositories.items = [repo]
      return payload
    }
    try http.publish(payload(initial), target: "workspaces")
    let model = try await testModel(http)
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    defer { host.close() }
    func expectExpansion(
      _ expanded: Bool, status: Releash_Client_V1_WorkspaceStatusClassification.Value
    ) async throws {
      try await eventuallyView(host) {
        host.element("root:session")?.value == String(describing: status)
          && branchIDs.allSatisfy { id in
            host.element("root:\(id)")?.value == String(describing: status)
              && (host.element("root:\(id)-child") != nil) == expanded
          }
      }
    }
    try await expectExpansion(initial != .idle, status: initial)
    if let manualExpansion {
      for id in branchIDs {
        try await host.setRowExpanded("root:\(id)", manualExpansion)
      }
      try await expectExpansion(manualExpansion, status: initial)
    }
    if removeAndReinsert {
      tree.snapshot.nodes.items = []
      repo.worktrees.items = [tree]
      var removed = Releash_Client_V1_StatePayload()
      removed.workspaces.repositories.items = [repo]
      try http.publish(removed, target: "workspaces")
      try await eventuallyView(host) {
        host.element("root:session") == nil
          && branchIDs.allSatisfy { host.element("root:\($0)") == nil }
      }
      try http.publish(payload(initial), target: "workspaces")
      try await expectExpansion(initial != .idle, status: initial)
    }
    for (status, expanded) in updates {
      try http.publish(payload(status), target: "workspaces")
      try await expectExpansion(expanded, status: status)
    }
    await model.stop()
  }

  @MainActor func testPendingWorkflowBelongsToStartingWorktreeAcrossSelectionChanges() async throws
  {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/a")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    try await model.startWorkflow(name: "flow", path: "/a")
    XCTAssertEqual(model.pendingRoots["/a"], "workflow-execution")
    model.selectWorktree("/b")
    let (_, observedPendingRoots) = try await eventually(
      { (model.layoutLoaded, model.pendingRoots["/b"]) }, until: { $0.0 })
    XCTAssertNil(observedPendingRoots)
    let host = await ViewHarness(RootListView(model: model, path: "/b"))
    try await eventuallyView(host) {
      host.element("New") != nil
        && host.element("Starting Workflow…") == nil
    }
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.node.id = "workflow-execution"
    root.node.title = "A command"
    root.node.contentKind.value = .command
    var a = Releash_Client_V1_WorkspaceWorktreeList()
    a.path = "/a"
    a.snapshot.nodes.items = [root]
    var b = Releash_Client_V1_WorkspaceWorktreeList()
    b.path = "/b"
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.worktrees.items = [a, b]
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    let (_, observedPanes, pendingRoot) = try await eventually(
      {
        (
          model.repositories.first?.worktrees.items.count, model.panes.controller.allTabIds.isEmpty,
          model.pendingRoots["/a"]
        )
      }, until: { $0.0 == 2 })
    XCTAssertTrue(observedPanes)
    XCTAssertEqual(pendingRoot, "workflow-execution")
    try await model.startWorkflow(name: "another", path: "/b")
    XCTAssertEqual(model.pendingRoots["/b"], "workflow-execution")
    host.close()
    model.deselectWorktree("/b")
    XCTAssertEqual(model.pendingRoots.count, 2)
    model.selectWorktree("/a")
    let (_, nodeID, kind, otherRoot) = try await eventually(
      {
        (
          (model.layoutLoaded, model.pendingRoots["/a"]),
          try? model.panes.layout().tabs.last?.nodeID, try? model.panes.layout().tabs.last?.kind,
          model.pendingRoots["/b"]
        )
      }, until: { $0.0.0 && $0.0.1 == nil })
    XCTAssertEqual(nodeID, "workflow-execution")
    XCTAssertEqual(kind, .command)
    XCTAssertEqual(otherRoot, "workflow-execution")
    await model.stop()
  }

  @MainActor func testRootRowsMenusArchiveConfirmationAndRenameSubscription() async throws {
    let http = TestHTTPClient()
    var session = Releash_Client_V1_WorkspaceTreeItem()
    session.node.id = "session-root"
    session.node.sessionID = "agent-session"
    session.node.title = "Original title"
    session.node.contentKind.value = .session
    session.node.provider.value = .claude
    session.node.status.value = .active
    var command = Releash_Client_V1_WorkspaceTreeItem()
    command.node.id = "command-root"
    command.node.title = "Command title"
    command.node.contentKind.value = .command
    command.node.status.value = .attention
    var sequence = Releash_Client_V1_WorkspaceTreeItem()
    sequence.sequence.id = "sequence-root"
    sequence.sequence.title = "Sequence title"
    sequence.sequence.status.value = .idle
    var fanout = Releash_Client_V1_WorkspaceTreeItem()
    fanout.fanout.id = "fanout-root"
    fanout.fanout.title = "Fanout title"
    fanout.fanout.status.value = .active
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    tree.snapshot.nodes.items = [session, command, sequence, fanout]
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.path = "/repo"
    repo.worktrees.items = [tree]
    http.state.withLock { $0.repositories = [repo] }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    let host = await ViewHarness(
      VStack {
        RootListView(model: model, path: "/repo")
        WorkspacePaneView(model: model)
      })
    try await eventuallyView(host) { host.element("root:session-root") != nil }
    for (id, status, title) in [
      ("session-root", "active", "Original title"), ("command-root", "attention", "Command title"),
      ("sequence-root", "idle", "Sequence title"), ("fanout-root", "active", "Fanout title"),
    ] {
      let element = try XCTUnwrap(host.element("root:\(id)"))
      XCTAssertEqual(host.value(element), status)
      XCTAssertTrue(element.label.contains(title))
    }
    let sessionLabel = try XCTUnwrap(host.element("root:session-root")).label
    XCTAssertLessThan(
      try XCTUnwrap(sessionLabel.range(of: "Claude")).lowerBound,
      try XCTUnwrap(sessionLabel.range(of: "Original title")).lowerBound)
    XCTAssertTrue(host.element("root:session-root")?.label.contains("Claude") == true)
    XCTAssertTrue(host.element("root:session-root")?.label.contains("Session") == true)
    XCTAssertTrue(host.element("root:command-root")?.label.contains("Command") == true)
    func detailSubscribed(_ id: String) -> Bool {
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "node-detail" && $0.args == ["/repo", id] }
      }
    }
    XCTAssertTrue(model.panes.controller.allTabIds.isEmpty)
    try await host.selectRow("root:session-root")
    let (_, tabsEmpty) = try await eventually(
      { (detailSubscribed("session-root"), model.panes.controller.allTabIds.isEmpty) },
      until: { $0.0 })
    XCTAssertTrue(tabsEmpty)
    try await host.press("root:sequence-root")
    let (_, observedPanes) = try await eventually(
      { (detailSubscribed("sequence-root"), model.panes.controller.allTabIds.isEmpty) },
      until: { $0.0 })
    XCTAssertTrue(observedPanes)
    try await host.press("root:session-root")
    XCTAssertEqual(try model.panes.layout().tabs.last?.agentSessionID, "agent-session")
    try await host.press("root:session-root")
    XCTAssertEqual(try model.panes.layout().tabs.count, 1)
    try await host.menu("root:command-root", selecting: nil) { texts in
      for action in ["Rename", "Archive"] { XCTAssertFalse(texts.contains(action)) }
    }
    session.node.capabilities.canRename = true
    session.node.workflowCapabilities.canArchive = true
    session.node.workflowCapabilities.archiveStopsProcess = true
    tree.snapshot.nodes.items[0] = session
    repo.worktrees.items = [tree]
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    try await eventually(
      {
        model.repositories.first?.worktrees.items.first?.snapshot.nodes.items.first?.variant
      },
      until: {
        guard case .node(let root) = $0
        else { return false }
        return root.capabilities.canRename
      })
    try await host.menu("root:session-root", selecting: "Archive") { texts in
      for action in ["Rename", "Archive"] { XCTAssertTrue(texts.contains(action)) }
    }
    try await eventuallyView(
      host, reading: { http.requests("ArchiveWorkspaceWorkflowExecution").count },
      until: { observed in
        host.element("Cancel") != nil
          && observed == 0
      })
    try await host.pressAlertButton("Cancel")
    XCTAssertTrue(http.requests("ArchiveWorkspaceWorkflowExecution").isEmpty)
    try await host.menu("root:session-root", selecting: "Archive") {
      XCTAssertTrue($0.contains("Archive"))
    }
    try await eventuallyView(host) { host.element("Cancel") != nil }
    try await host.pressAlertButton(
      processArchiveButton(in: host.window, texts: host.texts(), cancel: "Cancel"))
    try await eventually(
      { http.requests("ArchiveWorkspaceWorkflowExecution").count }, until: { $0 == 1 })
    try await host.menu("root:session-root", selecting: "Rename") {
      XCTAssertTrue($0.contains("Rename"))
    }
    try await eventuallyView(host) { host.element("Save") != nil }
    try await host.setTextField("Renamed title")
    try await host.pressAlertButton("Save")
    let recordedRequests = try await eventually(
      { http.requests("RenameWorkspaceSessionNode") },
      until: {
        !$0.isEmpty
      })
    let request = try Releash_Client_V1_RenameWorkspaceSessionNodeRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.nodeID, "session-root")
    XCTAssertEqual(request.name, "Renamed title")
    var tabSnapshot = Releash_Client_V1_SessionTabSnapshot()
    tabSnapshot.session.item.id = "agent-session"
    tabSnapshot.session.item.workspaceWorktreePath = "/repo"
    tabSnapshot.session.item.availability = .paused
    tabSnapshot.session.pending = .init()
    tabSnapshot.node.title = "Renamed title"
    var tabPayload = Releash_Client_V1_StatePayload()
    tabPayload.sessionTab = tabSnapshot
    try http.publish(tabPayload, target: "session-tab")
    session.node.title = "Renamed title"
    session.node.workflowCapabilities.archiveStopsProcess = false
    tree.snapshot.nodes.items[0] = session
    repo.worktrees.items = [tree]
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    try await eventuallyView(
      host,
      reading: {
        model.panes.controller.allPaneIds.flatMap { model.panes.controller.tabs(inPane: $0) }.last?
          .title
      },
      until: { observed in
        observed == "Renamed title"
          && host.element("root:session-root")?.label.contains("Renamed title") == true
      })
    try await host.menu("root:session-root", selecting: "Archive") {
      XCTAssertTrue($0.contains("Archive"))
    }
    try await eventually(
      { http.requests("ArchiveWorkspaceWorkflowExecution").count }, until: { $0 == 2 })
    await host.refresh()
    XCTAssertNil(host.element("Cancel"))
    tree.snapshot.nodes.items.removeFirst()
    repo.worktrees.items = [tree]
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    try await eventuallyView(host) { host.element("root:session-root") == nil }
    sequence.sequence.workflowCapabilities.canArchive = true
    sequence.sequence.workflowCapabilities.archiveStopsProcess = false
    tree.snapshot.nodes.items = [sequence]
    repo.worktrees.items = [tree]
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    try await eventuallyView(host) { host.element("root:command-root") == nil }
    try await host.menu("root:sequence-root", selecting: "Archive") {
      XCTAssertTrue($0.contains("Archive"))
    }
    let (_, attachedSheet) = try await eventually(
      { (http.requests("ArchiveWorkspaceWorkflowExecution").count, host.window.attachedSheet) },
      until: { $0.0 == 3 })
    XCTAssertNil(attachedSheet)
    host.close()
    await model.stop()
  }

  @MainActor func testRowsShowKindsFailuresModelsArtifactsAndExpandPastAttempts() async throws {
    let http = TestHTTPClient()
    var session = Releash_Client_V1_WorkspaceTreeItem()
    session.node.id = "specified-session"
    session.node.title = "Specified session"
    session.node.contentKind.value = .session
    session.node.model = "session-model"
    session.node.errorReason = "Session failed"
    session.node.artifactCount = 3
    var past = Releash_Client_V1_WorkspacePastAttempt()
    past.node.id = "past-session"
    past.node.title = "Previous session"
    past.node.contentKind.value = .session
    session.node.pastAttempts.items = [past]
    var unset = Releash_Client_V1_WorkspaceTreeItem()
    unset.node.id = "unset-session"
    unset.node.title = "Unset session"
    unset.node.contentKind.value = .session
    var command = Releash_Client_V1_WorkspaceTreeItem()
    command.node.id = "failed-command"
    command.node.title = "Failed command"
    command.node.contentKind.value = .command
    command.node.errorReason = "Command failed"
    command.node.artifactCount = 1
    var sequence = Releash_Client_V1_WorkspaceTreeItem()
    sequence.sequence.id = "failed-sequence"
    sequence.sequence.title = "Flow"
    sequence.sequence.errorReason = "Sequence failed"
    var fanout = Releash_Client_V1_WorkspaceTreeItem()
    fanout.fanout.id = "plain-fanout"
    fanout.fanout.title = "Parallel"
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    tree.snapshot.nodes.items = [session, unset, command, sequence, fanout]
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.worktrees.items = [tree]
    http.state.withLock { $0.repositories = [repo] }
    let model = try await testModel(http)
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    defer { host.close() }
    try await eventuallyView(host) {
      for (id, reason) in [
        ("specified-session", "Session failed"), ("failed-command", "Command failed"),
        ("failed-sequence", "Sequence failed"),
      ] {
        guard host.element("node-failure:\(id)")?.value == reason,
          host.element("root:\(id)")?.label.contains(reason) == false
        else { return false }
      }
      for (id, title, modelValue, artifact) in [
        ("specified-session", "Specified session", "session-model", "◆×3"),
        ("unset-session", "Unset session", "—", ""),
        ("failed-command", "Failed command", "shell", "◆"),
      ] {
        guard host.element("node-model:\(id)")?.label == "\(title), Model \(modelValue)",
          host.element("node-artifact:\(id)")?.value == artifact
        else { return false }
      }
      for (id, kind, title) in [
        ("specified-session", "Session", "Specified session"),
        ("failed-command", "Command", "Failed command"),
        ("failed-sequence", "Sequence", "Flow"), ("plain-fanout", "Fanout", "Parallel"),
      ] {
        guard host.element("root:\(id)")?.label == "\(kind), \(title)" else { return false }
      }
      let texts = host.texts()
      return ["Node", "Elapsed", "Active", "Token", "Cost", "Model", "Artifact", "Timeline"]
        .allSatisfy { texts.contains($0) }
        && host.element("node-failure:unset-session") == nil
        && host.element("node-failure:plain-fanout") == nil
        && host.element("node-model:plain-fanout")?.label == "Parallel, Model "
        && host.element("node-events-empty") != nil
        && host.element("root:past-session") == nil
        && host.element("past-attempts:specified-session")?.label == "Past attempts"
        && host.element("past-attempts:specified-session")?.value == "2"
    }
    try await host.press("past-attempts:specified-session")
    try await eventuallyView(host) {
      host.element("root:past-session") != nil
        && host.element("root:past-session")?.label.contains("Previous session") == true
    }
    try await host.press("past-attempts:specified-session")
    try await eventuallyView(host) { host.element("root:past-session") == nil }
    await model.stop()
  }

  @MainActor func testDetailHeaderUsesTheNameShownInTheSelectedRow() async throws {
    let http = TestHTTPClient()
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.sequence.id = "execution"
    root.sequence.title = "dev-cycle"
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    tree.snapshot.nodes.items = [root]
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.worktrees.items = [tree]
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "execution"
    detail.title = "main"
    detail.content.sequence = .init()
    http.state.withLock {
      $0.repositories = [repo]
      $0.nodeDetails["execution"] = detail
    }
    let model = try await testModel(http)
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    defer { host.close() }

    try await eventuallyView(host) {
      host.element("root:execution") != nil
        && host.texts().contains("No Node selected")
    }
    try await host.press("root:execution")
    try await eventuallyView(host) {
      host.element("node-detail-title")?.value == "dev-cycle"
        && !host.texts().contains("main")
        && host.element("node-panel-divider") != nil
    }
    await model.stop()
  }

  @MainActor func testSequenceChildrenAndPastAttemptsExpandIndependently() async throws {
    let http = TestHTTPClient()
    var session = Releash_Client_V1_WorkspaceTreeItem()
    session.node.id = "session"
    session.node.title = "Session"
    session.node.contentKind.value = .session
    var child = Releash_Client_V1_WorkspaceTreeItem()
    child.node.id = "command"
    child.node.title = "Command"
    child.node.contentKind.value = .command
    var sequence = Releash_Client_V1_WorkspaceTreeItem()
    sequence.sequence.id = "sequence"
    sequence.sequence.title = "Sequence"
    sequence.sequence.children.items = [child]
    var past = Releash_Client_V1_WorkspacePastAttempt()
    past.node.id = "past"
    past.node.title = "Past"
    past.node.contentKind.value = .session
    session.node.pastAttempts.items = [past]
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    tree.snapshot.nodes.items = [sequence, session]
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.worktrees.items = [tree]
    http.state.withLock { $0.repositories = [repo] }
    let model = try await testModel(http)
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("root:command") != nil
        && host.element("root:past") == nil
    }
    try await host.press("Past attempts")
    try await eventuallyView(host) {
      host.element("root:past") != nil
        && host.element("root:command") != nil
    }
    try await host.setRowExpanded("root:sequence", false)
    try await eventuallyView(host) {
      host.element("root:command") == nil
        && host.element("root:past") != nil
    }
    try await host.press("Past attempts")
    try await eventuallyView(host) {
      host.element("root:past") == nil
        && host.element("root:command") == nil
    }
    try await host.press("Past attempts")
    try await eventuallyView(host) {
      host.element("root:past") != nil
        && host.element("root:command") == nil
    }
    try await host.setRowExpanded("root:sequence", true)
    try await eventuallyView(host) {
      host.element("root:command") != nil
        && host.element("root:past") != nil
    }
    try await host.press("Past attempts")
    try await eventuallyView(host) {
      host.element("root:past") == nil
        && host.element("root:command") != nil
    }
    await model.stop()
  }

  @MainActor func testTreeDefaultsToExpandedForParallelChildrenAndDeepReentriesAndApproveUsesNode()
    async throws
  {
    let http = TestHTTPClient()
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.sequence.id = "flow"
    root.sequence.title = "Flow"
    root.sequence.status.value = .attention
    root.sequence.canApprove = true
    var fanout = Releash_Client_V1_WorkspaceTreeItem()
    fanout.fanout.id = "parallel"
    fanout.fanout.title = "Parallel"
    fanout.fanout.status.value = .attention
    fanout.fanout.canApprove = true
    for index in 0..<12 {
      var leaf = Releash_Client_V1_WorkspaceTreeItem()
      leaf.node.id = "leaf-\(index)"
      leaf.node.title = "loop"
      leaf.node.nodeExecutionID = "visit-\(index)"
      leaf.node.contentKind.value = .session
      leaf.node.status.value = index == 0 ? .attention : .idle
      leaf.node.capabilities.canApprove = index == 0
      leaf.node.model = "test-model"
      fanout.fanout.children.items.append(leaf)
    }
    var deep = Releash_Client_V1_WorkspaceTreeItem()
    deep.node.id = "deep"
    deep.node.title = "Deep"
    deep.node.contentKind.value = .command
    for depth in (1...3).reversed() {
      var sequence = Releash_Client_V1_WorkspaceTreeItem()
      sequence.sequence.id = "depth-\(depth)"
      sequence.sequence.title = "Depth \(depth)"
      sequence.sequence.children.items = [deep]
      deep = sequence
    }
    root.sequence.children.items = [fanout, deep]
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = "/repo"
    tree.snapshot.nodes.items = [root]
    var repo = Releash_Client_V1_WorkspaceRepositoryList()
    repo.worktrees.items = [tree]
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "leaf-0"
    detail.title = "loop"
    detail.nodeExecutionID = "visit-0"
    detail.nodeName = "loop"
    detail.model = "test-model"
    detail.content.session = .init()
    detail.classification.value = .attention
    var output = Releash_Client_V1_WorkflowOutputView()
    output.submitted.contract = "implementation_plan"
    output.submitted.structuredOutput.objectValue.entries["kind", default: .init()].stringValue
      .value = "implementation_plan"
    output.submitted.structuredOutput.objectValue.entries["node", default: .init()].stringValue
      .value = "loop"
    var task = Releash_Client_V1_WorkflowValue()
    task.objectValue.entries["id", default: .init()].stringValue.value = "fanout-child-key-anchor"
    task.objectValue.entries["problem", default: .init()].stringValue.value =
      "Observe each NodeExecution separately."
    output.submitted.structuredOutput.objectValue.entries["tasks", default: .init()].listValue
      .items = [task]
    http.state.withLock {
      $0.repositories = [repo]
      $0.nodeDetails["leaf-0"] = detail
      $0.artifacts["visit-0"] = output
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    host.window.setContentSize(NSSize(width: 540, height: 900))
    try await eventuallyView(host) { host.element("root:flow") != nil }
    try await eventuallyView(host) { host.element("root:parallel") != nil }
    for index in 0..<12 {
      try await eventuallyView(host) { host.element("root:leaf-\(index)") != nil }
    }
    for depth in 1...3 {
      try await eventuallyView(host) { host.element("root:depth-\(depth)") != nil }
    }
    try await eventuallyView(host) { host.element("root:deep") != nil }
    try await host.press("root:leaf-0")
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        snapshot.contains { $0.target == "node-detail" && $0.args == ["/repo", "leaf-0"] }
      })
    try await eventuallyView(
      host, reading: { try? model.panes.layout() },
      until: { observed in
        host.texts().contains("implementation_plan")
          && observed?.tabs.map(\.nodeID) == ["leaf-0"]
      })
    let before = http.state.withLock { $0.subscriptions.count }
    try await host.setRowExpanded("root:parallel", false)
    try await eventuallyView(
      host, reading: { http.state.withLock { $0.subscriptions.count } },
      until: { observed in
        host.element("root:leaf-0") == nil
          && host.texts().contains("implementation_plan")
          && observed == before
      })
    var command = Releash_Client_V1_WorkspaceTreeItem()
    command.node.id = "new-command"
    command.node.title = "New command"
    command.node.contentKind.value = .command
    var sequence = Releash_Client_V1_WorkspaceTreeItem()
    sequence.sequence.id = "new-sequence"
    sequence.sequence.title = "New sequence"
    sequence.sequence.children.items = [command]
    var newFanout = Releash_Client_V1_WorkspaceTreeItem()
    newFanout.fanout.id = "new-fanout"
    newFanout.fanout.title = "New fanout"
    newFanout.fanout.children.items = [sequence]
    root.sequence.children.items.append(newFanout)
    tree.snapshot.nodes.items = [root]
    repo.worktrees.items = [tree]
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = [repo]
    try http.publish(payload, target: "workspaces")
    try await eventuallyView(host) {
      host.element("root:new-command") != nil
        && host.element("root:leaf-0") == nil
        && host.texts().contains("implementation_plan")
    }
    try await host.setRowExpanded("root:parallel", true)
    try await eventuallyView(host) {
      guard host.element("approve:leaf-0") != nil, let row = try? host.tableRow("root:leaf-0")
      else { return false }
      var selected: CFTypeRef?
      return AXUIElementCopyAttributeValue(row, kAXSelectedAttribute as CFString, &selected)
        == .success
        && selected as? Bool == true && host.texts().contains("implementation_plan")
        && host.element("approve:flow") != nil && host.element("approve:parallel") != nil
    }
    for id in ["flow", "parallel"] {
      try await eventuallyView(host) { host.element("approve:" + id) != nil }
      let count = http.requests("ApproveWorkspaceNode").count
      try await host.press("approve:" + id)
      let recordedRequests = try await eventually(
        { http.requests("ApproveWorkspaceNode") },
        until: {
          $0.count == count + 1
        })
      let request = try Releash_Client_V1_ApproveWorkspaceNodeRequest(
        serializedBytes: XCTUnwrap(recordedRequests.last?.message))
      XCTAssertEqual(request.nodeID, id)
      XCTAssertEqual(request.worktreePath, "/repo")
    }
    try await eventuallyView(host) { host.element("approve:depth-1") == nil }
    let approveCount = http.requests("ApproveWorkspaceNode").count
    try await host.press("approve:leaf-0")
    let recordedRequests = try await eventually(
      { http.requests("ApproveWorkspaceNode") }, until: { $0.count == approveCount + 1 })
    await host.refresh()
    let request = try Releash_Client_V1_ApproveWorkspaceNodeRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.nodeID, "leaf-0")
    XCTAssertEqual(request.worktreePath, "/repo")
    XCTAssertNil(host.element("approve:leaf-1"))
    host.close()
    await model.stop()
  }
}

extension RootListViewTests {
  @MainActor func testUnreadableExecutionShowsItsIDAndFactAndOffersOnlyArchive() async throws {
    // Given
    let http = TestHTTPClient()
    let path = "/repo"
    let execution = "execution-from-earlier-version"
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = path
    tree.snapshot.nodes.items = [
      .with {
        $0.node.id = "healthy"
        $0.node.title = "Healthy workflow"
        $0.node.contentKind.value = .command
        $0.node.status.value = .attention
      }
    ]
    tree.unreadableExecutions = [
      .with {
        $0.executionID = execution
        $0.cause = .unknownFactType
        $0.factType = "abort_requested"
      }
    ]
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = path
    repository.worktrees.items = [tree]
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    // When: select the worktree containing both executions.
    model.selectWorktree(path)
    let host = await ViewHarness(RootListView(model: model, path: path))
    defer { host.close() }

    // Then
    try await eventuallyView(host) {
      let healthy = host.element("root:healthy")
      return healthy?.value == "attention" && healthy?.label.contains("Healthy workflow") == true
        && host.texts().contains { $0.contains(execution) }
        && host.texts().contains { $0.contains("abort_requested") }
    }
    let reasons: [(Releash_Client_V1_UnreadableCause, String?, String)] = [
      (.unknownFactType, "abort_requested", "unknown|unrecognized|未知|知らない|未対応"),
      (.factShapeMismatch, "session_attached", "shape|incompatible|mismatch|不一致|形式|形"),
      (.definitionUnreadable, "started", "definition|定義"),
      (.stateUnderivable, nil, "deriv|reconstruct|状態.*(導|復元|構築)"),
    ]
    var previousFact: String?
    for (cause, fact, meaning) in reasons {
      // Given
      tree.unreadableExecutions[0].cause = cause
      tree.unreadableExecutions[0].clearFactType()
      if let fact { tree.unreadableExecutions[0].factType = fact }
      repository.worktrees.items = [tree]
      var payload = Releash_Client_V1_StatePayload()
      payload.workspaces.repositories.items = [repository]
      // When: deliver the reason for this execution.
      try http.publish(payload, target: "workspaces")
      // Then
      try await eventuallyView(host) {
        let text = host.texts().joined(separator: " ").lowercased()
        return text.contains(execution)
          && text.range(of: "unreadable|cannot read|読み込め|読み取れ", options: .regularExpression) != nil
          && text.range(of: meaning, options: .regularExpression) != nil
          && (fact.map { text.contains($0) } ?? true)
          && (previousFact.map { !text.contains($0) } ?? true)
      }
      previousFact = fact
    }
    // Given: the unreadable row is visible.
    let row = try XCTUnwrap(host.texts().first { $0.contains(execution) })
    var actions = [String]()
    // When
    try await host.menu(row, selecting: "Archive") { actions = $0.filter { !$0.isEmpty } }

    // Then
    XCTAssertEqual(actions, ["Archive"])
    let recordedRequests = try await eventually(
      {
        http.requests("ArchiveWorkspaceWorkflowExecution")
      }, until: { !$0.isEmpty })
    let request = try Releash_Client_V1_ArchiveWorkspaceWorkflowExecutionRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.executionID, execution)
    XCTAssertEqual(request.worktreePath, path)

    // When: press the row's own Archive button without opening the menu.
    try await host.press("archive:\(execution)")

    // Then
    let pressedRequests = try await eventually(
      {
        http.requests("ArchiveWorkspaceWorkflowExecution")
      }, until: { $0.count == 2 })
    let pressed = try Releash_Client_V1_ArchiveWorkspaceWorkflowExecutionRequest(
      serializedBytes: XCTUnwrap(pressedRequests.last?.message))
    XCTAssertEqual(pressed.executionID, execution)
    await model.stop()
  }
}
