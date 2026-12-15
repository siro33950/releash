import AppKit
import Bonsplit
import Connect
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class SessionTabPaneTests: IntegrationTestCase {
  private final class OpenLifetime: Sendable {}
  @TaskLocal private static var openLifetime: OpenLifetime?

  private func sessionRow() -> Releash_Client_V1_WorkspaceTreeItem {
    var row = Releash_Client_V1_WorkspaceTreeItem()
    row.node.id = "attached-node"
    row.node.title = "Session"
    row.node.sessionID = "agent"
    row.node.contentKind.value = .session
    return row
  }

  @MainActor func test_配置復元_準備中のタブに会話が届いても起動しない() async throws {
    // Given
    let http = TestHTTPClient()
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "node"
    detail.content.session = Releash_Client_V1_WorkspaceSessionNodeContentDto()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.availability = .paused
    snapshot.session.workspaceWorktreePath = "/repo"
    http.state.withLock {
      $0.nodeDetails["node"] = detail
      $0.sessionTabs["agent"] = snapshot
      $0.layouts["/repo", default: .init()].paneLayout =
        PaneLayout.pane(
          id: "pane", tabs: [PaneTab(id: "pending", kind: .session, nodeID: "node")],
          active: "pending"
        ).message
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.texts().contains("Sessionを準備しています") }
    // When
    detail.content.session.sessionID = "agent"
    var payload = Releash_Client_V1_StatePayload()
    payload.nodeDetail.value = detail
    try http.publish(payload, target: "node-detail")
    // Then
    try await eventuallyView(host) { host.texts().contains("Sessionは停止しています") }
    XCTAssertEqual(try model.panes.layout().tabs.first?.agentSessionID, "agent")
    XCTAssertTrue(http.requests("OpenAgentSession").isEmpty)
    await model.stop()
  }

  @MainActor func test_会話タブ_再表示の成功後に届いた古い起動失敗を表示しない() async throws {
    // Given
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .paused
    http.state.withLock {
      $0.sessionTabs["agent"] = snapshot
      $0.deferOpenSession = true
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    // 最初の要求の Task が継承した値は、応答の処理を終えるまで解放されない。
    weak var firstOpen: OpenLifetime?
    Self.$openLifetime.withValue(OpenLifetime()) {
      firstOpen = Self.openLifetime
      model.openRoot(sessionRow())
    }
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(
      SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true))
    defer { host.close() }
    try await eventually { http.state.withLock { $0.pendingOpenSession != nil } }
    let respond = try XCTUnwrap(http.state.withLock { $0.pendingOpenSession })
    http.state.withLock { $0.deferOpenSession = false }
    // When
    model.openRoot(sessionRow())
    try await eventuallyView(host) {
      http.requests("OpenAgentSession").count == 2 && model.panes.sessionOpenRequests[tab] == nil
        && host.texts().contains("Sessionは停止しています")
    }
    XCTAssertNotNil(firstOpen)
    respond(
      HTTPResponse(
        code: .unavailable, headers: [:], message: nil, trailers: [:],
        error: ConnectError(code: .unavailable, message: "OpenAgentSession failed"),
        tracingInfo: nil))
    // Then
    try await eventually { firstOpen == nil }
    XCTAssertNil(model.panes.sessionOpenFailures[tab])
    XCTAssertFalse(host.texts().contains("OpenAgentSession failed"))
    await model.stop()
  }

  @MainActor func test_会話タブ_停止中にNodeから開き直すと停止表示を保つ() async throws {
    // Given
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .paused
    snapshot.node.id = "node"
    snapshot.node.content.session.sessionID = "agent"
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    XCTAssertTrue(model.panes.controller.allTabIds.isEmpty)
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.node.id = "node"
    root.node.sessionID = "agent"
    root.node.contentKind.value = .session
    // When
    model.openRoot(root)
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(
      SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true))
    defer { host.close() }
    // Then
    try await eventuallyView(host) {
      host.texts().contains("Sessionは停止しています")
    }
    try await eventually { http.requests("OpenAgentSession").count == 1 }
    // When
    model.openRoot(root)
    // Then
    try await eventually { http.requests("OpenAgentSession").count == 2 }
    for _ in 0..<20 {
      try await Task.sleep(for: .milliseconds(50))
      XCTAssertEqual(model.panes.controller.allTabIds, [tab])
      XCTAssertTrue(host.texts().contains("Sessionは停止しています"))
    }
    await model.stop()
  }

  @MainActor func test_会話タブ購読_利用可否未設定で端末と購読を解放する() async throws {
    // Given
    let http = TestHTTPClient()
    var session = Releash_Client_V1_AgentSessionItemDto()
    session.id = "agent"
    session.availability = .open
    var node = Releash_Client_V1_WorkspaceNodeDetailDto()
    node.id = "node"
    node.content.session.sessionID = "agent"
    http.state.withLock {
      var snapshot = Releash_Client_V1_SessionTabSnapshot()
      snapshot.session = session
      snapshot.session.workspaceWorktreePath = "/repo"
      snapshot.node = node
      $0.sessionTabs["agent"] = snapshot
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    // When
    model.openRoot(sessionRow())
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(
      AnyView(SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true)))
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    session.clearAvailability()
    var payload = Releash_Client_V1_StatePayload()
    payload.sessionTab.session = session
    payload.sessionTab.session.workspaceWorktreePath = "/repo"
    payload.sessionTab.node = node
    // When
    try http.publish(payload, target: "session-tab")
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") == nil }
    try await eventually {
      model.terminalAttachment(path: "/repo", id: "agent", agent: true) == nil
    }
    let subscription = try XCTUnwrap(
      http.state.withLock {
        $0.subscriptions.first { $0.target == "session-tab" && $0.args == ["agent"] }
      })
    let hostingView = try XCTUnwrap(host.window.contentView as? NSHostingView<AnyView>)
    hostingView.rootView = AnyView(EmptyView())
    try await eventually {
      http.requests("StopStateSubscription").contains {
        (try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
          .subscriptionID) == subscription.subscriptionID
      }
    }
    host.close()
    await model.stop()
  }

  @MainActor func test_会話タブ購読_状態別の表示と自動再開後の出力を反映する() async throws {
    for (availability, message) in [
      (Releash_Client_V1_AgentSessionAvailability.paused, "Sessionは停止しています"),
      (.indeterminate, "Sessionを開けるか判定できません"),
      (.archived, "SessionはArchiveされています"),
    ] {
      // Given
      let http = TestHTTPClient()
      var session = Releash_Client_V1_AgentSessionItemDto()
      session.id = "agent"
      session.availability = availability
      var node = Releash_Client_V1_WorkspaceNodeDetailDto()
      node.id = "node"
      node.title = "Session"
      node.content.session.sessionID = "agent"
      http.state.withLock {
        var snapshot = Releash_Client_V1_SessionTabSnapshot()
        snapshot.session = session
        snapshot.session.workspaceWorktreePath = "/repo"
        snapshot.node = node
        $0.sessionTabs["agent"] = snapshot
        $0.terminalReplay = "resumed-output"
      }
      let model = try await testModel(http)
      model.selectWorktree("/repo")
      try await eventually { model.layoutLoaded }
      // When
      model.openRoot(sessionRow())
      let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
      let host = await ViewHarness(
        SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true))
      // Then
      try await eventuallyView(host) { host.texts().contains(message) }
      XCTAssertNil(host.element("terminal:agent"))
      try await eventually { !http.requests("OpenAgentSession").isEmpty }
      if availability == .paused {
        var payload = Releash_Client_V1_StatePayload()
        session.availability = .open
        payload.sessionTab.session = session
        payload.sessionTab.session.workspaceWorktreePath = "/repo"
        payload.sessionTab.node = node
        // When
        try http.publish(payload, target: "session-tab")
        // Then
        try await eventuallyView(host) { host.element("terminal:agent") != nil }
        try await eventually {
          http.state.withLock {
            $0.subscriptions.contains { $0.target == "terminal" && $0.args == ["/repo", "agent"] }
          }
        }
        // Then
        try await eventuallyView(host) { host.texts().contains { $0.contains("resumed-output") } }
        XCTAssertEqual(http.requests("OpenAgentSession").count, 1)
        payload.sessionTab = .init()
        // When
        try http.publish(payload, target: "session-tab")
        // Then
        try await eventuallyView(host) { host.element("terminal:agent") == nil }
        try await eventually {
          model.terminalAttachment(path: "/repo", id: "agent", agent: true) == nil
        }
      }
      host.close()
      await model.stop()
    }
  }

  @MainActor func test_会話タブ購読_idだけで名前と利用可否を更新し端末を解放する() async throws {
    // Given
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .open
    snapshot.node.id = "node"
    snapshot.node.title = "Before"
    snapshot.node.classification.value = .active
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    // When
    model.openRoot(sessionRow())
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(
      AnyView(SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true)))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    XCTAssertTrue(
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "session-tab" && $0.args == ["agent"] }
      })
    XCTAssertFalse(
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "node-detail" || $0.target == "agent-session" }
      })
    for (availability, message) in [
      (Releash_Client_V1_AgentSessionAvailability.indeterminate, "Sessionを開けるか判定できません"),
      (.archived, "SessionはArchiveされています"),
      (.paused, "Sessionは停止しています"),
    ] {
      // Given
      snapshot.session.availability = availability
      snapshot.node.title = "After"
      snapshot.node.classification.value = .idle
      var payload = Releash_Client_V1_StatePayload()
      payload.sessionTab = snapshot
      // When
      try http.publish(payload, target: "session-tab")
      // Then
      try await eventuallyView(host) { host.texts().contains(message) }
      XCTAssertNil(host.element("terminal:agent"))
      XCTAssertEqual(model.panes.controller.tab(tab)?.title, "After")
      try await eventually {
        model.terminalAttachment(path: "/repo", id: "agent", agent: true) == nil
      }
    }
    await model.stop()
  }
  @MainActor func test_会話タブメニュー_改名と整理確認と取消と操作制限を反映する()
    async throws
  {
    // Given
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.treeLocation.treeID = "tree"
    snapshot.session.availability = .paused
    snapshot.session.operations.canArchive = true
    snapshot.node.id = "node"
    snapshot.node.title = "Session title"
    snapshot.node.archiveStopsProcess = true
    snapshot.node.capabilities.canRename = true
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    // When
    model.openRoot(sessionRow())
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.element("Session title") != nil }
    // When
    try await host.menu("Session title", selecting: "Rename") {
      // Then
      XCTAssertTrue($0.contains("Rename"), "Menu: \($0)")
    }
    // Then
    try await eventuallyView(host) { host.element("保存") != nil }
    // When
    try await host.setTextField("Renamed")
    try await host.pressAlertButton("保存")
    // Then
    try await eventually { http.requests("RenameWorkspaceSessionNode").count == 1 }
    try await eventuallyView(host) { host.element("保存") == nil }
    // When
    try await host.menu("Session title", selecting: "Archive") {
      // Then
      XCTAssertTrue($0.contains("Archive"))
    }
    // Then
    try await eventuallyView(host) { host.element("キャンセル") != nil }
    // When
    try await host.pressAlertButton("キャンセル")
    // Then
    XCTAssertTrue(http.requests("ArchiveWorkspaceWorkflowExecution").isEmpty)
    try await eventuallyView(host) { host.element("キャンセル") == nil }
    // When
    try await host.menu("Session title", selecting: "Archive") {
      // Then
      XCTAssertTrue($0.contains("Archive"))
    }
    // Then
    try await eventuallyView(host) { host.element("キャンセル") != nil }
    // When
    try await host.pressAlertButton(
      processArchiveButton(in: host.window, texts: host.texts(), cancel: "キャンセル"))
    // Then
    try await eventually { http.requests("ArchiveWorkspaceWorkflowExecution").count == 1 }
    try await eventuallyView(host) { host.element("キャンセル") == nil }
    // Given
    snapshot.node.archiveStopsProcess = false
    var payload = Releash_Client_V1_StatePayload()
    payload.sessionTab = snapshot
    // When
    try http.publish(payload, target: "session-tab")
    // Then
    try await eventually {
      model.panes.sessionSnapshots.values.first?.node.archiveStopsProcess == false
    }
    // When
    try await host.menu("Session title", selecting: "Archive") {
      // Then
      XCTAssertTrue($0.contains("Archive"))
    }
    // Then
    try await eventually { http.requests("ArchiveWorkspaceWorkflowExecution").count == 2 }
    // Given
    snapshot.session.operations.canArchive = false
    payload.sessionTab = snapshot
    // When
    try http.publish(payload, target: "session-tab")
    // Then
    try await eventually {
      model.panes.sessionSnapshots.values.first?.session.operations.canArchive == false
    }
    // When
    try await host.menu("Session title", selecting: "Rename") {
      // Then
      XCTAssertTrue($0.contains("Rename"), "Menu: \($0)")
      XCTAssertFalse($0.contains("Archive"))
    }
    // Then
    try await eventuallyView(host) { host.element("保存") != nil }
    // When
    try await host.pressAlertButton("キャンセル")
    // Then
    XCTAssertEqual(http.requests("RenameWorkspaceSessionNode").count, 1)
    await model.stop()
  }
  @MainActor func test_会話タブ_起動失敗は利用可能な購読値の受信で消える() async throws {
    // Given
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .paused
    http.state.withLock {
      $0.sessionTabs["agent"] = snapshot
      $0.failedMethod = "OpenAgentSession"
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    // When
    model.openRoot(sessionRow())
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    // When
    let host = await ViewHarness(
      AnyView(SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true)))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.texts().contains("OpenAgentSession failed") }
    // Given
    var payload = Releash_Client_V1_StatePayload()
    snapshot.node.title = "Updated"
    payload.sessionTab = snapshot
    // When
    try http.publish(payload, target: "session-tab")
    // Then
    try await eventually { model.panes.controller.tab(tab)?.title == "Updated" }
    XCTAssertTrue(host.texts().contains("OpenAgentSession failed"))
    // Given
    snapshot.session.availability = .open
    payload.sessionTab = snapshot
    // When
    try http.publish(payload, target: "session-tab")
    // Then
    try await eventuallyView(host) {
      host.element("terminal:agent") != nil && !host.texts().contains("OpenAgentSession failed")
    }
    await model.stop()
  }

  @MainActor func test_会話タブ_同じ状態の再表示で起動が成功すると以前の失敗を消す() async throws {
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .paused
    http.state.withLock {
      $0.sessionTabs["agent"] = snapshot
      $0.failedMethod = "OpenAgentSession"
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    model.openRoot(sessionRow())
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(
      AnyView(SessionTabPane(model: model, tabID: tab, sessionID: "agent", focused: true)))
    defer { host.close() }
    try await eventuallyView(host) { host.texts().contains("OpenAgentSession failed") }
    let content = try XCTUnwrap(host.window.contentView as? NSHostingView<AnyView>)
    host.window.contentView = NSView()
    try await eventually { model.panes.sessionSnapshots[tab] == nil }
    http.state.withLock {
      $0.failedMethod = nil
      $0.deferOpenSession = true
    }
    host.window.contentView = content
    model.openRoot(sessionRow())
    try await eventuallyView(host) {
      http.state.withLock { $0.pendingOpenSession != nil }
        && host.texts().contains("OpenAgentSession failed")
    }
    let respond = try XCTUnwrap(http.state.withLock { $0.pendingOpenSession })
    respond(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]], message: Data(),
        trailers: [:], error: nil, tracingInfo: .init(httpStatus: 200)))
    try await eventuallyView(host) {
      host.texts().contains("Sessionは停止しています")
        && !host.texts().contains("OpenAgentSession failed")
    }
    XCTAssertEqual(http.requests("OpenAgentSession").count, 2)
    await model.stop()
  }

  @MainActor func test_準備中の会話タブ_失敗理由を表示し紐付け後も同じタブで会話を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "node"
    detail.content.session = Releash_Client_V1_WorkspaceSessionNodeContentDto()
    http.state.withLock { $0.nodeDetails["node"] = detail }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.node.id = "node"
    root.node.title = "Preparing"
    root.node.contentKind.value = .session
    // When
    model.openRoot(root)
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.texts().contains("Sessionを準備しています") }
    XCTAssertEqual(try model.panes.layout().tabs.first?.nodeID, "node")
    // Given
    detail.errorReason = "Provider could not start"
    var payload = Releash_Client_V1_StatePayload()
    payload.nodeDetail.value = detail
    // When
    try http.publish(payload, target: "node-detail")
    // Then
    try await eventuallyView(host) { host.texts().contains("Provider could not start") }
    // Given
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .open
    snapshot.node.title = "Ready"
    snapshot.node.classification.value = .active
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    // Given
    detail.content.session.sessionID = "agent"
    payload.nodeDetail.value = detail
    // When
    try http.publish(payload, target: "node-detail")
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    XCTAssertEqual(http.requests("OpenAgentSession").count, 1)
    XCTAssertFalse(
      http.state.withLock { $0.subscriptions.contains { $0.target == "agent-session" } })
    XCTAssertEqual(model.panes.controller.allTabIds, [tab])
    XCTAssertEqual(model.panes.controller.tab(tab)?.title, "Ready")
    XCTAssertEqual(try model.panes.layout().tabs.first?.agentSessionID, "agent")
    XCTAssertNil(try model.panes.layout().tabs.first?.nodeID)
    try await eventually { http.requests("SaveWorkspaceState").count > 0 }
    let saved = try Releash_Client_V1_SaveWorkspaceStateRequest(
      serializedBytes: XCTUnwrap(http.requests("SaveWorkspaceState").last?.message))
    XCTAssertEqual(try PaneLayout(saved.state.paneLayout).tabs.first?.agentSessionID, "agent")
    let subscriptions = http.state.withLock { $0.subscriptions }
    let preparing = try XCTUnwrap(
      subscriptions.first { $0.target == "node-detail" && $0.args == ["/repo", "node"] })
    let session = try XCTUnwrap(
      subscriptions.first { $0.target == "session-tab" && $0.args == ["agent"] })
    let terminal = try XCTUnwrap(
      subscriptions.first { $0.target == "terminal" && $0.args == ["/repo", "agent"] })
    func stopped(_ id: String) -> Bool {
      http.requests("StopStateSubscription").contains {
        (try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
          .subscriptionID) == id
      }
    }
    // Then
    try await eventually { stopped(preparing.subscriptionID) }
    XCTAssertNotNil(model.terminalAttachment(path: "/repo", id: "agent", agent: true))
    let attachment = try XCTUnwrap(
      model.terminalAttachment(path: "/repo", id: "agent", agent: true))
    // When
    for count in 2...4 {
      model.openRoot(root)
      try await eventually { http.requests("OpenAgentSession").count == count }
      try http.publish(payload, target: "node-detail")
    }
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    XCTAssertEqual(model.panes.controller.allTabIds, [tab])
    XCTAssertEqual(http.requests("OpenAgentSession").count, 4)
    for request in http.requests("OpenAgentSession") {
      let open = try Releash_Client_V1_OpenAgentSessionRequest(
        serializedBytes: XCTUnwrap(request.message))
      XCTAssertEqual(open.agentSessionID, snapshot.session.id)
    }
    XCTAssertEqual(
      model.terminalAttachment(path: "/repo", id: "agent", agent: true), attachment)
    // When
    model.panes.controller.closeTab(tab)
    // Then
    try await eventually {
      stopped(session.subscriptionID) && stopped(terminal.subscriptionID)
        && model.terminalAttachment(path: "/repo", id: "agent", agent: true) == nil
    }
    await model.stop()
  }

  @MainActor func test_準備中の会話タブ_遅い紐付けは別ペインの既存会話へ戻り余分な購読を解放する() async throws {
    for fromDetail in [false, true] {
      // Given
      let http = TestHTTPClient()
      var snapshot = Releash_Client_V1_SessionTabSnapshot()
      snapshot.session.id = "agent"
      snapshot.session.workspaceWorktreePath = "/repo"
      snapshot.session.availability = .open
      snapshot.node.title = "Ready"
      var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
      detail.id = "node"
      detail.content.session = Releash_Client_V1_WorkspaceSessionNodeContentDto()
      http.state.withLock {
        $0.sessionTabs["agent"] = snapshot
        $0.nodeDetails["node"] = detail
      }
      let model = try await testModel(http)
      model.selectWorktree("/repo")
      try await eventually { model.layoutLoaded }
      model.openRoot(sessionRow())
      let host = await ViewHarness(WorkspacePaneView(model: model))
      try await eventuallyView(host) {
        host.element("terminal:agent") != nil && model.pendingSaves["/repo"] == nil
      }
      let existing = try XCTUnwrap(model.panes.controller.allTabIds.first)
      let first = try XCTUnwrap(model.panes.controller.allPaneIds.first)
      let second = try XCTUnwrap(model.panes.controller.splitPane(first, orientation: .vertical))
      try await eventuallyView(host) {
        host.element("terminal:agent") != nil
          && model.terminalAttachment(path: "/repo", id: "agent", agent: true) != nil
          && model.layout == (try? model.panes.layout()) && model.pendingSaves["/repo"] == nil
      }
      XCTAssertEqual(model.panes.controller.allPaneIds, [first, second])
      let attachment = try XCTUnwrap(
        model.terminalAttachment(path: "/repo", id: "agent", agent: true))
      model.panes.controller.focusPane(second)
      XCTAssertEqual(model.panes.controller.focusedPaneId, second)
      var root = Releash_Client_V1_WorkspaceTreeItem()
      root.node.id = "node"
      root.node.contentKind.value = .session
      model.openRoot(root)
      try await eventuallyView(host) { host.texts().contains("Sessionを準備しています") }
      let opens = http.requests("OpenAgentSession").count
      let subscriptions = http.state.withLock {
        $0.subscriptions.filter { $0.target == "session-tab" || $0.target == "terminal" }
      }
      let preparing = try XCTUnwrap(
        http.state.withLock { $0.subscriptions.last { $0.target == "node-detail" } })
      detail.content.session.sessionID = "agent"
      var payload = Releash_Client_V1_StatePayload()
      payload.nodeDetail.value = detail
      // When
      if fromDetail {
        try http.publish(payload, target: "node-detail")
      } else {
        var bound = root
        bound.node.sessionID = "agent"
        model.openRoot(bound)
      }
      // Then
      try await eventually {
        model.panes.controller.allTabIds == [existing]
          && http.requests("StopStateSubscription").contains {
            (try? Releash_Client_V1_StopStateSubscriptionRequest(
              serializedBytes: $0.message ?? Data()
            ).subscriptionID) == preparing.subscriptionID
          }
      }
      // When
      for _ in 0..<3 {
        model.openRoot(root)
        try http.publish(payload, target: "node-detail")
      }
      // Then
      try await eventuallyView(host) { host.element("terminal:agent") != nil }
      XCTAssertEqual(model.panes.controller.allTabIds, [existing])
      XCTAssertEqual(model.panes.controller.allPaneIds, [first, second])
      XCTAssertEqual(model.panes.controller.focusedPaneId, first)
      XCTAssertEqual(model.panes.controller.selectedTab(inPane: first)?.id, existing)
      try await eventually { http.requests("OpenAgentSession").count == opens + 4 }
      for request in http.requests("OpenAgentSession").dropFirst(opens) {
        let open = try Releash_Client_V1_OpenAgentSessionRequest(
          serializedBytes: XCTUnwrap(request.message))
        XCTAssertEqual(open.agentSessionID, snapshot.session.id)
      }
      XCTAssertEqual(
        model.terminalAttachment(path: "/repo", id: "agent", agent: true), attachment)
      XCTAssertEqual(
        http.state.withLock {
          $0.subscriptions.filter { $0.target == "session-tab" || $0.target == "terminal" }
        }, subscriptions)
      XCTAssertTrue(http.requests("ArchiveWorkspaceWorkflowExecution").isEmpty)
      try await eventually {
        guard let data = http.requests("SaveWorkspaceState").last?.message,
          let saved = try? Releash_Client_V1_SaveWorkspaceStateRequest(serializedBytes: data),
          let layout = try? PaneLayout(saved.state.paneLayout)
        else { return false }
        return layout.tabs.count == 1 && layout.tabs.first?.agentSessionID == "agent"
          && layout.tabs.first?.nodeID == nil
      }
      host.close()
      await model.stop()
    }
  }

  @MainActor func test_サーバが足した会話タブ_配信を受けると端末を購読して表示し起動応答後も保つ()
    async throws
  {
    // Given: 会話 "agent" は開ける状態で、画面はまだタブを持たない
    let http = TestHTTPClient()
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .open
    snapshot.node.title = "Ready"
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    // When: サーバが会話タブを足した配置を配信する（タブ id はサーバの付ける session-<id>）
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaceState.value.paneLayout =
      PaneLayout.pane(
        id: "pane", tabs: [PaneTab(id: "session-agent", kind: .session, agentSessionID: "agent")],
        active: nil
      ).message
    payload.workspaceState.value.etag = "1"
    http.state.withLock { $0.layouts["/repo"] = payload.workspaceState.value }
    try http.publish(payload, target: "workspace-state")
    // Then: タブが 1 つ作られ、会話と端末を購読する（サーバは選択を付けないので中身はまだ見えない）
    try await eventually { model.panes.controller.allTabIds.count == 1 }
    try await eventually {
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "session-tab" && $0.args == ["agent"] }
          && $0.subscriptions.contains { $0.target == "terminal" && $0.args == ["/repo", "agent"] }
      }
    }
    XCTAssertTrue(http.requests("OpenAgentSession").isEmpty)
    // When: 起動の応答が届き、画面がその会話のタブを選ぶ（startSession の後半）
    var selection = Releash_Client_V1_SessionSelection()
    selection.agentSessionID = "agent"
    selection.nodeID = "node"
    model.openSession(selection, path: "/repo")
    try await eventually { model.pendingSaves["/repo"] == nil }
    // Then: タブは増えず、端末が見え、枠を得た端末が自分の寸法を報告し、端末の購読は解放されていない
    XCTAssertEqual(model.panes.controller.allTabIds.count, 1)
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    try await eventually { !http.requests("ResizeTerminalSurface").isEmpty }
    let terminalSubscriptions = http.state.withLock {
      $0.subscriptions.filter { $0.target == "terminal" && $0.args == ["/repo", "agent"] }
    }
    XCTAssertEqual(terminalSubscriptions.count, 1)
    XCTAssertFalse(
      http.requests("StopStateSubscription").contains { request in
        guard let data = request.message,
          let stop = try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: data)
        else { return false }
        return terminalSubscriptions.contains { $0.subscriptionID == stop.subscriptionID }
      })
    await model.stop()
  }

  @MainActor func test_サーバが足した会話タブ_既にタブがあるpaneへの復元でも中身を表示する() async throws {
    // Given: 会話 "agent" のタブを持つ配置が復元され、端末が表示されている
    let http = TestHTTPClient()
    for id in ["agent", "agent2"] {
      var snapshot = Releash_Client_V1_SessionTabSnapshot()
      snapshot.session.id = id
      snapshot.session.workspaceWorktreePath = "/repo"
      snapshot.session.availability = .open
      snapshot.node.title = id
      http.state.withLock { $0.sessionTabs[id] = snapshot }
    }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    let first = PaneTab(id: "session-agent", kind: .session, agentSessionID: "agent")
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaceState.value.paneLayout =
      PaneLayout.pane(id: "pane", tabs: [first], active: first.id).message
    payload.workspaceState.value.etag = "1"
    http.state.withLock { $0.layouts["/repo"] = payload.workspaceState.value }
    try http.publish(payload, target: "workspace-state")
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    // When: サーバが同じ pane に会話 "agent2" のタブを足した配置を配信し、起動の応答でそのタブを選ぶ
    let second = PaneTab(id: "session-agent2", kind: .session, agentSessionID: "agent2")
    payload.workspaceState.value.paneLayout =
      PaneLayout.pane(id: "pane", tabs: [first, second], active: first.id).message
    payload.workspaceState.value.etag = "2"
    http.state.withLock { $0.layouts["/repo"] = payload.workspaceState.value }
    try http.publish(payload, target: "workspace-state")
    try await eventually { model.panes.controller.allTabIds.count == 2 }
    var selection = Releash_Client_V1_SessionSelection()
    selection.agentSessionID = "agent2"
    selection.nodeID = "node2"
    model.openSession(selection, path: "/repo")
    try await eventually { model.pendingSaves["/repo"] == nil }
    // Then: 足されたタブの中身が作られ、会話を購読し、端末が表示される
    try await eventually {
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "session-tab" && $0.args == ["agent2"] }
      }
    }
    try await eventuallyView(host) { host.element("terminal:agent2") != nil }
    await model.stop()
  }

  @MainActor func test_準備中の会話タブ_一覧の紐付けが先に届いても同じタブを保存し購読する() async throws {
    // Given
    let http = TestHTTPClient()
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "node"
    detail.content.session = Releash_Client_V1_WorkspaceSessionNodeContentDto()
    http.state.withLock { $0.nodeDetails["node"] = detail }
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually { model.layoutLoaded }
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.node.id = "node"
    root.node.contentKind.value = .session
    // When
    model.openRoot(root)
    let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.texts().contains("Sessionを準備しています") }
    // Given
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.session.id = "agent"
    snapshot.session.workspaceWorktreePath = "/repo"
    snapshot.session.availability = .open
    snapshot.node.title = "Ready"
    http.state.withLock { $0.sessionTabs["agent"] = snapshot }
    root.node.sessionID = "agent"
    // When
    model.openRoot(root)
    // Then
    try await eventuallyView(host) { host.element("terminal:agent") != nil }
    XCTAssertEqual(model.panes.controller.allTabIds, [tab])
    XCTAssertEqual(
      model.panes.controller.selectedTab(inPane: model.panes.controller.allPaneIds[0])?.id, tab)
    XCTAssertEqual(model.panes.controller.tab(tab)?.title, "Ready")
    XCTAssertEqual(try model.panes.layout().tabs.first?.agentSessionID, "agent")
    XCTAssertNil(try model.panes.layout().tabs.first?.nodeID)
    // Given
    detail.content.session.sessionID = "agent"
    var payload = Releash_Client_V1_StatePayload()
    payload.nodeDetail.value = detail
    // When
    try http.publish(payload, target: "node-detail")
    model.openRoot(root)
    // Then
    XCTAssertEqual(model.panes.controller.allTabIds, [tab])
    try await eventually { http.requests("SaveWorkspaceState").count > 0 }
    let saved = try Releash_Client_V1_SaveWorkspaceStateRequest(
      serializedBytes: XCTUnwrap(http.requests("SaveWorkspaceState").last?.message))
    XCTAssertEqual(try PaneLayout(saved.state.paneLayout).tabs.first?.agentSessionID, "agent")
    XCTAssertTrue(
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "session-tab" && $0.args == ["agent"] }
      })
    await model.stop()
  }

  @MainActor func test_準備中の会話タブ_操作応答と通知の順序によらず同じ配置を購読し保存する() async throws {
    for history in [false, true] {
      for notificationFirst in [false, true] {
        // Given
        let http = TestHTTPClient()
        var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
        detail.id = "session-tree"
        detail.nodeExecutionID = "internal-session-node"
        detail.content.session = Releash_Client_V1_WorkspaceSessionNodeContentDto()
        var snapshot = Releash_Client_V1_SessionTabSnapshot()
        snapshot.session.id = "agent-session"
        snapshot.session.availability = .open
        snapshot.session.workspaceWorktreePath = "/repo"
        snapshot.node.title = "Ready"
        http.state.withLock {
          $0.nodeDetails["session-tree"] = detail
          $0.sessionTabs["agent-session"] = snapshot
        }
        var archived = Releash_Client_V1_ArchivedSessionHistoryItem()
        archived.agentSessionID = "agent-session"
        archived.provider.value = .codex
        archived.name = "history"
        var worktree = Releash_Client_V1_WorkspaceWorktreeList()
        worktree.path = "/repo"
        var repository = Releash_Client_V1_WorkspaceRepositoryList()
        repository.path = "/repo"
        repository.worktrees.items = [worktree]
        http.state.withLock { $0.repositories = [repository] }
        let model = try await testModel(http)
        model.selectWorktree("/repo")
        try await eventually { model.layoutLoaded }
        var root = Releash_Client_V1_WorkspaceTreeItem()
        root.node.id = "session-tree"
        root.node.contentKind.value = .session
        model.openRoot(root)
        let tab = try XCTUnwrap(model.panes.controller.allTabIds.first)
        let observer = TabCreationObserver()
        model.panes.controller.delegate = observer
        let host = await ViewHarness(WorkspacePaneView(model: model))
        try await eventuallyView(host) { host.texts().contains("Sessionを準備しています") }
        detail.content.session.sessionID = "agent-session"
        var payload = Releash_Client_V1_StatePayload()
        payload.nodeDetail.value = detail
        // When
        if notificationFirst {
          try http.publish(payload, target: "node-detail")
          try await eventuallyView(host) { host.element("terminal:agent-session") != nil }
        }
        var historyHost: ViewHarness?
        if history {
          let harness = await ViewHarness(SessionHistoryView(model: model, path: "/repo"))
          historyHost = harness
          try await eventually {
            http.state.withLock { $0.subscriptions.contains { $0.target == "archived-history" } }
          }
          var archivePayload = Releash_Client_V1_StatePayload()
          archivePayload.archivedHistory.items = [.with { $0.session = archived }]
          try http.publish(archivePayload, target: "archived-history")
          try await eventuallyView(harness) { harness.element("history") != nil }
          try await harness.press("history")
          XCTAssertTrue(http.requests("RestoreAgentSession").isEmpty)
          try await harness.press("復元")
          try await eventually { http.requests("RestoreAgentSession").count == 1 }
        } else {
          try await model.startSession(provider: "codex", path: "/repo")
        }
        // サーバが仮タブに Session を結び付けた配置を配信する（画面はタブを作らず、届いたタブを選ぶ）
        try await eventually { model.pendingSaves["/repo"] == nil }
        guard case .pane(let id, var tabs, let active) = try model.panes.layout() else {
          return XCTFail("Expected a single pane")
        }
        tabs[0].nodeID = nil
        tabs[0].agentSessionID = "agent-session"
        var state = Releash_Client_V1_StatePayload()
        state.workspaceState.value.version = 1
        state.workspaceState.value.paneLayout =
          PaneLayout.pane(id: id, tabs: tabs, active: active).message
        try http.publish(state, target: "workspace-state")
        historyHost?.close()
        try await eventuallyView(host) { host.element("terminal:agent-session") != nil }
        if !notificationFirst { try http.publish(payload, target: "node-detail") }
        // Then
        XCTAssertEqual(observer.created, 0)
        XCTAssertEqual(model.panes.controller.allTabIds, [tab])
        XCTAssertEqual(try model.panes.layout().tabs.first?.agentSessionID, "agent-session")
        XCTAssertNil(try model.panes.layout().tabs.first?.nodeID)
        XCTAssertEqual(model.layout.tabs.first?.agentSessionID, "agent-session")
        host.close()
        await model.stop()
      }
    }
  }
}

@MainActor private final class TabCreationObserver: @preconcurrency BonsplitDelegate {
  var created = 0
  func splitTabBar(
    _ controller: BonsplitController, didCreateTab tab: Bonsplit.Tab, inPane pane: PaneID
  ) {
    created += 1
  }
}
