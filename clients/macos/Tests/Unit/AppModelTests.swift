import Connect
import Foundation
import SwiftProtobuf
import Synchronization
import XCTest

@testable import Releash

private func workspaceFailures(_ messages: [String])
  -> [Releash_Client_V1_WorkspaceStateReadFailure]
{
  messages.map { message in
    var failure = Releash_Client_V1_WorkspaceStateReadFailure()
    failure.referenceID = message
    failure.message = message
    return failure
  }
}

final class AppModelTests: XCTestCase {
  @MainActor func testGitMenuActionsSendSelectedWorktreeAndEmptyPaths() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/linked"
    // When
    model.stageAll()
    model.unstageAll()
    try await model.createBranch("feature/menu", path: "/repo/linked")
    model.selectedWorktree = "/repo/other"
    // Then
    try await eventually {
      ["GitStage", "GitUnstage", "GitCreateBranch"].allSatisfy { !http.requests($0).isEmpty }
    }
    let stage = try Releash_Client_V1_GitStageRequest(
      serializedBytes: XCTUnwrap(http.requests("GitStage").first?.message))
    let unstage = try Releash_Client_V1_GitUnstageRequest(
      serializedBytes: XCTUnwrap(http.requests("GitUnstage").first?.message))
    let branch = try Releash_Client_V1_GitCreateBranchRequest(
      serializedBytes: XCTUnwrap(http.requests("GitCreateBranch").first?.message))
    XCTAssertEqual(stage.repoPath, "/repo/linked")
    XCTAssertTrue(stage.hasPaths)
    XCTAssertTrue(stage.paths.items.isEmpty)
    XCTAssertEqual(unstage.repoPath, "/repo/linked")
    XCTAssertTrue(unstage.hasPaths)
    XCTAssertTrue(unstage.paths.items.isEmpty)
    XCTAssertEqual(branch.repoPath, "/repo/linked")
    XCTAssertEqual(branch.branchName, "feature/menu")
    XCTAssertNil(model.failure)
    await model.stop()
  }

  @MainActor func testGitMenuActionsWithoutSelectionOrClientDoNotSendRequests() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    // When
    model.stageAll()
    model.unstageAll()
    await model.stop()
    // Given
    let disconnected = AppModel(httpClient: http)
    disconnected.selectedWorktree = "/repo/linked"
    // When
    disconnected.stageAll()
    disconnected.unstageAll()
    do {
      try await disconnected.createBranch("feature/menu", path: "/repo/linked")
      XCTFail("Missing client must fail")
    } catch {
      XCTAssertEqual(error.localizedDescription, "サーバに接続されていません")
    }
    // Then
    await Task.yield()
    for method in ["GitStage", "GitUnstage", "GitCreateBranch"] {
      XCTAssertTrue(http.requests(method).isEmpty)
    }
  }

  @MainActor func testGitMenuFailuresUseOperationFailure() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/linked"
    for method in ["GitStage", "GitUnstage"] {
      // Given
      http.state.withLock { $0.failedMethod = method }
      // When
      switch method {
      case "GitStage": model.stageAll()
      case "GitUnstage": model.unstageAll()
      default: XCTFail("Unexpected method")
      }
      // Then
      try await eventually { model.failure == "\(method) failed" }
      model.failure = nil
    }
    http.state.withLock { $0.failedMethod = "GitCreateBranch" }
    do {
      try await model.createBranch("invalid branch", path: "/repo/linked")
      XCTFail("RPC failure must be thrown")
    } catch {
      XCTAssertEqual((error as? ConnectError)?.message, "GitCreateBranch failed")
    }
    XCTAssertNil(model.failure)
    await model.stop()
  }

  @MainActor func testDeletingSelectedWorktreeClearsLayoutWithoutChangingAnotherSelection() {
    let model = AppModel()
    model.selectedWorktree = "/repo/current"
    model.layoutLoaded = true
    model.layout = testLayout(.terminal)
    let layout = model.layout
    model.deselectWorktree("/repo/previous")
    XCTAssertEqual(model.selectedWorktree, "/repo/current")
    XCTAssertEqual(model.layout, layout)
    model.deselectWorktree("/repo/current")
    XCTAssertNil(model.selectedWorktree)
    XCTAssertFalse(model.layoutLoaded)
    guard case .pane(_, let tabs, let active) = model.layout else {
      return XCTFail("Missing empty pane")
    }
    XCTAssertTrue(tabs.isEmpty)
    XCTAssertNil(active)
  }
  @MainActor func testReselectingCurrentWorktreeKeepsLoadedLayout() {
    let model = AppModel()
    model.selectedWorktree = "/repo/current"
    model.layoutLoaded = true
    model.layout = testLayout(.terminal)
    let layout = model.layout
    model.selectWorktree("/repo/current")
    XCTAssertTrue(model.layoutLoaded)
    XCTAssertEqual(model.layout, layout)
  }
  @MainActor func testPendingLayoutInputSurvivesOlderServerEchoUntilSaveFinishes() throws {
    let model = AppModel()
    model.selectedWorktree = "/repo/worktree"
    model.layout = testLayout(.terminal)
    let input = model.layout
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = PaneLayout.empty().message
    model.pendingSaves["/repo/worktree"] = 2
    model.receiveWorkspaceState(state, path: "/repo/worktree")
    XCTAssertEqual(model.layout, input)
    model.pendingSaves["/repo/worktree"] = 1
    model.receiveWorkspaceState(state, path: "/repo/worktree")
    XCTAssertEqual(model.layout, input)
    model.pendingSaves.removeValue(forKey: "/repo/worktree")
    model.receiveWorkspaceState(state, path: "/repo/worktree")
    XCTAssertNotEqual(model.layout, input)
    XCTAssertTrue(model.layoutLoaded)
  }
  @MainActor func testSnapshotFromPreviouslySelectedWorktreeDoesNotReplaceCurrentLayout() throws {
    let model = AppModel()
    model.selectedWorktree = "/repo/current"
    let input = model.layout
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = PaneLayout.empty().message
    model.receiveWorkspaceState(state, path: "/repo/previous")
    XCTAssertEqual(model.layout, input)
    XCTAssertFalse(model.layoutLoaded)
  }
  @MainActor func test_通知_同じ文言は一つにまとめ一定時間で消える() async throws {
    // Given
    let model = AppModel()
    model.noticeDuration = .milliseconds(100)
    // When
    model.failure = "first"
    model.failure = "second"
    model.failure = "first"
    // Then
    XCTAssertEqual(model.notices.map(\.message), ["second", "first"])
    XCTAssertEqual(model.failure, "first")
    try await eventually { model.notices.isEmpty }
  }

  @MainActor func test_通知_マウスを載せている間は消さず離すと消える() async throws {
    // Given
    let model = AppModel()
    model.noticeDuration = .milliseconds(100)
    model.failure = "hovered"
    // When
    model.hoveredNotice = model.notices.first?.id
    try await Task.sleep(for: .milliseconds(400))
    // Then
    XCTAssertEqual(model.failure, "hovered")
    // When
    model.hoveredNotice = nil
    // Then
    try await eventually { model.notices.isEmpty }
  }

  @MainActor func test_配置復元エラー_知らせた継続失敗を再び知らせず新規と解消後の再発を知らせる() {
    // Given
    let model = AppModel()
    model.selectWorktree("/repo")
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.readFailures = workspaceFailures(["first", "second"])
    // When
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.failure, "first\nsecond")
    // When
    model.failure = nil
    state.value.readFailures.reverse()
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertNil(model.failure)
    // When
    state.value.readFailures = workspaceFailures(["second", "third"])
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.failure, "third")
    // When
    model.failure = nil
    state.value.readFailures = workspaceFailures(["second"])
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertNil(model.failure)
    // When
    state.value.readFailures = workspaceFailures(["first", "second"])
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.failure, "first")
    // When
    model.failure = nil
    model.deselectWorktree("/repo")
    model.selectWorktree("/other")
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertNil(model.failure)
    // When
    model.receiveWorkspaceState(state, path: "/other")
    // Then
    XCTAssertEqual(model.failure, "first\nsecond")
  }

  @MainActor func test_配置復元エラー_診断文言が変わっても同じ参照は再び知らせない() {
    // Given
    let model = AppModel()
    model.selectWorktree("/repo")
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    var first = Releash_Client_V1_WorkspaceStateReadFailure()
    first.referenceID = "first-reference"
    first.message = "StorageAccessRequired correlation_id=\(UUID().uuidString)"
    state.value.readFailures = [first]
    model.receiveWorkspaceState(state, path: "/repo")
    model.failure = nil
    // When
    first.message = "StorageAccessRequired correlation_id=\(UUID().uuidString)"
    state.value.readFailures = [first]
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertNil(model.failure)
    // When
    var second = first
    second.referenceID = "second-reference"
    state.value.readFailures = [first, second]
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.failure, second.message)
    // When
    model.failure = nil
    state.value.readFailures = [second]
    model.receiveWorkspaceState(state, path: "/repo")
    first.message = "StorageAccessRequired correlation_id=\(UUID().uuidString)"
    state.value.readFailures = [first, second]
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.failure, first.message)
  }

  @MainActor func test_配置復元エラー_解消してから再発すると知らせる() {
    for remaining in [[], ["second"]] {
      // Given
      let model = AppModel()
      model.selectWorktree("/repo")
      var state = Releash_Client_V1_NullableWorkspaceStateDto()
      state.value.readFailures = workspaceFailures(["first", "second"])
      model.receiveWorkspaceState(state, path: "/repo")
      // When
      state.value.readFailures = workspaceFailures(remaining)
      model.receiveWorkspaceState(state, path: "/repo")
      model.failure = nil
      model.receiveWorkspaceState(state, path: "/repo")
      // Then
      XCTAssertNil(model.failure)
      // When
      state.value.readFailures = workspaceFailures(["first", "second"])
      model.receiveWorkspaceState(state, path: "/repo")
      // Then
      XCTAssertEqual(model.failure, remaining.isEmpty ? "first\nsecond" : "first")
    }
  }

  @MainActor func test_復元エラーと同文言の操作失敗_解消と切替で操作失敗の通知を消さない() {
    for switchWorkspace in [false, true] {
      let model = AppModel()
      model.selectWorktree("/repo")
      var state = Releash_Client_V1_NullableWorkspaceStateDto()
      state.value.readFailures = workspaceFailures(["same failure"])
      model.receiveWorkspaceState(state, path: "/repo")
      model.failure = "same failure"
      if switchWorkspace {
        model.selectWorktree("/other")
        XCTAssertEqual(model.failure, "same failure")
      } else {
        model.failure = nil
        state.value.readFailures = workspaceFailures(["same failure", "new failure"])
        model.receiveWorkspaceState(state, path: "/repo")
        XCTAssertEqual(model.failure, "new failure")
        model.failure = "same failure"
        state.value.readFailures = workspaceFailures([])
        model.receiveWorkspaceState(state, path: "/repo")
        XCTAssertEqual(model.failure, "same failure")
      }
    }
  }

  @MainActor func test_配置復元_取得失敗を表示し未解決参照と他のタブを保持する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    let layout = PaneLayout.pane(
      id: "pane",
      tabs: [
        PaneTab(id: "legacy", kind: .session, nodeID: "unresolved"),
        PaneTab(id: "ready", kind: .session, agentSessionID: "agent"),
      ], active: "ready")
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = layout.message
    state.value.readFailures = workspaceFailures(["Session reference could not be read"])
    // When
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertTrue(model.layoutLoaded)
    XCTAssertEqual(try model.panes.layout(), layout)
    XCTAssertEqual(model.failure, "Session reference could not be read")
    // When
    model.editLayout { $0 = .empty() }
    try await eventually { !http.requests("SaveWorkspaceState").isEmpty }
    // Then
    let saved = try Releash_Client_V1_SaveWorkspaceStateRequest(
      serializedBytes: XCTUnwrap(http.requests("SaveWorkspaceState").last?.message))
    XCTAssertTrue(saved.state.readFailures.isEmpty)
    await model.stop()
  }

  @MainActor func test_購読開始_停止後に開始が成功した購読をもう一度停止する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    http.state.withLock { $0.deferredSubscriptionTarget = "session-tab" }
    let subscriber = model.subscribe("session-tab", ["agent"]) { _ in }
    try await eventually { http.state.withLock { $0.pendingTerminal != nil } }
    let id = try XCTUnwrap(
      http.requests("StartStateSubscription").map {
        try Releash_Client_V1_StartStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
      }.last { $0.target == "session-tab" }
    ).subscriptionID
    func stops() -> Int {
      http.requests("StopStateSubscription").filter {
        (try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
          .subscriptionID) == id
      }.count
    }
    // When
    model.unsubscribe(subscriber)
    try await eventually { stops() == 1 }
    let release = try XCTUnwrap(http.state.withLock { $0.pendingTerminal })
    release(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]], message: Data(), trailers: [:],
        error: nil, tracingInfo: .init(httpStatus: 200)))
    // Then
    try await eventually { stops() == 2 }
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testServerCommandErrorDetailsRemainVisible() async throws {
    let model = AppModel()
    var message = Releash_Client_V1_CommandError()
    message.message.value = "revspec 'missing-base' not found"
    var coded = Releash_Client_V1_CommandError()
    coded.coded.code = "WORKTREE_LOCKED"
    coded.coded.message = "Worktree is locked"
    for (detail, expected) in [(message, message.message.value), (coded, coded.coded.message)] {
      let error = ConnectError(
        code: .internalError, message: "Command failed",
        details: [
          .init(
            type: Releash_Client_V1_CommandError.protoMessageName,
            payload: try detail.serializedData())
        ])
      model.perform { throw error }
      try await eventually { model.failure == expected }
    }
    let malformed = ConnectError(
      code: .internalError, message: "Fallback reason",
      details: [
        .init(
          type: Releash_Client_V1_CommandError.protoMessageName,
          payload: Data([0xff]))
      ])
    model.perform { throw malformed }
    try await eventually { model.failure == "Fallback reason" }
  }

  @MainActor func testLocalFailureAndConnectFailureWithoutMessageRemainVisible() async throws {
    let model = AppModel()
    model.perform { throw CLIFailure(message: "local failure") }
    try await eventually { model.failure == "local failure" }
    let error = ConnectError(code: .internalError, message: nil)
    model.perform { throw error }
    try await eventually { model.failure == error.localizedDescription }
  }

  @MainActor func testLayoutsSavePerWorktreeAndRestoreOnReselectionAndNewClient() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var layouts: [String: PaneLayout] = [:]
    for (path, axis) in [("/repo/a", PaneLayout.Axis.horizontal), ("/repo/b", .vertical)] {
      model.selectWorktree(path)
      try await eventually { model.layoutLoaded }
      let tabs = PaneTab.Kind.allCases.filter { $0 != .file && $0 != .checkLog }.map {
        PaneTab(kind: $0)
      }
      model.editLayout { layout in
        layout = .split(
          id: "split", axis: axis, ratio: 0.5,
          first: .pane(id: "left", tabs: Array(tabs.dropFirst()), active: tabs.last!.id),
          second: .pane(id: "right", tabs: [tabs[0]], active: tabs[0].id))
      }
      layouts[path] = model.layout
      try await eventually { model.pendingSaves[path] == nil }
    }
    let requests = http.requests("SaveWorkspaceState")
    XCTAssertEqual(requests.count, 2)
    for request in requests {
      let save = try Releash_Client_V1_SaveWorkspaceStateRequest(
        serializedBytes: request.message ?? Data())
      XCTAssertEqual(
        try PaneLayout(save.state.paneLayout),
        layouts[save.worktreeName])
    }
    for path in ["/repo/a", "/repo/b"] {
      model.selectWorktree(path)
      try await eventually { model.layoutLoaded && model.layout == layouts[path] }
    }
    await model.stop()
    let restarted = try await testModel(http)
    for path in ["/repo/a", "/repo/b"] {
      restarted.selectWorktree(path)
      try await eventually { restarted.layoutLoaded && restarted.layout == layouts[path] }
    }
    await restarted.stop()
  }

  @MainActor func testLayoutSaveFailureReachesOperationFailure() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    try await eventually { model.layoutLoaded }
    http.state.withLock { $0.failedMethod = "SaveWorkspaceState" }
    model.editLayout { $0 = testLayout(.session) }
    try await eventually {
      model.pendingSaves["/repo/a"] == nil
        && model.failure?.contains("SaveWorkspaceState failed") == true
    }
    XCTAssertNil(http.state.withLock { $0.layouts["/repo/a"] })
    try await eventually {
      if case .pane(_, let tabs, let active) = model.layout { return tabs.isEmpty && active == nil }
      return false
    }
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testFailedSubscriptionCanBeRegisteredAgain() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    try await eventually { http.requests("StartStateSubscription").count >= 3 }
    http.state.withLock { $0.failedMethod = "StartStateSubscription" }
    model.subscribe("repository-group-state", ["/retry"]) { _ in }
    try await eventually { model.failure?.contains("StartStateSubscription failed") == true }
    let count = http.requests("StartStateSubscription").count
    http.state.withLock { $0.failedMethod = nil }
    model.subscribe("repository-group-state", ["/retry"]) { _ in }
    try await eventually {
      http.requests("StartStateSubscription").dropFirst(count).contains {
        (try? Releash_Client_V1_StartStateSubscriptionRequest(serializedBytes: $0.message!))?
          .args == ["/retry"]
      }
    }
    await model.stop()
  }
  @MainActor func testRemovedRepositoryStopsSubscriptionAndClearsCollapsed() async throws {
    let http = TestHTTPClient()
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = "/repo"
    http.state.withLock {
      $0.repositories = [repository]
      $0.collapsed["/repo"] = true
    }
    let model = try await testModel(http)
    try await eventually { model.collapsed["/repo"] == true }
    let subscriptions = http.state.withLock { $0.subscriptions }
    let group = try XCTUnwrap(subscriptions.first { $0.target == "repository-group-state" })
    let workspaces = try XCTUnwrap(subscriptions.first { $0.target == "workspaces" })
    var event = Releash_Client_V1_OpenStateStreamResponse()
    event.subscriptionID = workspaces.subscriptionID
    event.snapshot.workspaces.repositories = .init()
    try TestHTTPClient.send(event, on: http.state.withLock { $0.streams.last! })
    try await eventually {
      model.repositories.isEmpty && model.collapsed["/repo"] == nil
        && !http.requests("StopStateSubscription").isEmpty
    }
    let stop = try Releash_Client_V1_StopStateSubscriptionRequest(
      serializedBytes: http.requests("StopStateSubscription").last!.message!)
    XCTAssertEqual(stop.subscriptionID, group.subscriptionID)
    await model.stop()
  }
  @MainActor func testCollapsedSavesOneRepositoryAndRestoresOnNewClient() async throws {
    let http = TestHTTPClient()
    http.state.withLock { storage in
      storage.repositories = ["/a", "/b"].map { path in
        var repo = Releash_Client_V1_WorkspaceRepositoryList()
        repo.path = path
        return repo
      }
    }
    let model = try await testModel(http)
    try await eventually { model.collapsed["/a"] == false && model.collapsed["/b"] == false }
    model.setCollapsed("/a", true)
    try await eventually { http.state.withLock { $0.collapsed["/a"] == true } }
    let save = try Releash_Client_V1_SaveRepositoryGroupStateRequest(
      serializedBytes: http.requests("SaveRepositoryGroupState")[0].message!)
    XCTAssertEqual(save.repositoryPath, "/a")
    XCTAssertTrue(save.collapsed)
    XCTAssertNil(http.state.withLock { $0.collapsed["/b"] })
    await model.stop()
    let restarted = try await testModel(http)
    try await eventually { restarted.collapsed["/a"] == true && restarted.collapsed["/b"] == false }
    await restarted.stop()
  }
  @MainActor func testStartFailureKeepsCLIGuidanceAndRetryDiscoversAndStartsAgain() async throws {
    let http = TestHTTPClient()
    let initial = try await testModel(http)
    await initial.stop()
    http.state.withLock {
      $0.requests.removeAll()
      $0.streams.removeAll()
      $0.subscriptions.removeAll()
    }
    let calls = Mutex<[String]>([])
    let fail = Mutex(true)
    let started = Mutex(false)
    let status = try JSONSerialization.data(withJSONObject: [
      "running": true, "compatibility": "compatible", "discovery_file": http.discoveryFile.path,
    ])
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/test/releash"),
        run: { _, args in
          calls.withLock { $0.append(args.joined(separator: " ")) }
          if args == ["server", "start", "--json"] {
            if fail.withLock({ $0 }) {
              throw CLIFailure(
                message:
                  #"{"error":{"message":"Cannot start server","guidance":"CLI startup guidance"}}"#)
            }
            started.withLock { $0 = true }
            return Data()
          }
          if started.withLock({ $0 }) {
            return status
          }
          return Data(#"{"running":false,"discovery_file":"unused"}"#.utf8)
        }), httpClient: http)
    await model.start()
    XCTAssertEqual(
      model.connectionFailure, "サーバを起動できません\nCannot start server\nCLI startup guidance")
    XCTAssertFalse(model.connected)
    fail.withLock { $0 = false }
    await model.start()
    try await eventually { model.connected && !http.requests("StartStateSubscription").isEmpty }
    XCTAssertNil(model.connectionFailure)
    XCTAssertEqual(
      calls.withLock { $0 },
      [
        "status --json", "server start --json", "status --json", "server start --json",
        "status --json",
      ])
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testDiscoveryAndCompatibilityFailuresPreserveCategoryAndCLIGuidance() async {
    for (status, expected) in [
      (
        #"{"running":false,"discovery_file":"unused","startup_guidance":"CLI startup guidance"}"#,
        "サーバを発見できません\nCLI startup guidance"
      ),
      (
        #"{"running":true,"discovery_file":"unused","compatibility":"server_older","guidance":"CLI compatibility guidance"}"#,
        "サーバと互換性がありません\nserver_older\nCLI compatibility guidance"
      ),
    ] {
      let model = AppModel(
        cli: CLI(
          executable: URL(fileURLWithPath: "/test/releash"),
          run: { _, _ in
            Data(status.utf8)
          }))
      await model.start()
      XCTAssertEqual(model.connectionFailure, expected)
      XCTAssertFalse(model.connected)
      await model.stop()
    }
  }

  @MainActor func testMissingStartupGuidanceReportsInvalidCLIOutput() async {
    for status in [
      #"{"running":false,"discovery_file":"unused","startup_guidance":null}"#,
      #"{"running":false,"discovery_file":"unused"}"#,
    ] {
      let model = AppModel(
        cli: CLI(
          executable: URL(fileURLWithPath: "/test/releash"),
          run: { _, _ in
            Data(status.utf8)
          }))
      await model.start()
      XCTAssertEqual(
        model.connectionFailure,
        "サーバを発見できません\nCLI の status --json 出力に startup_guidance がありません\n\(status)")
      XCTAssertFalse(model.connected)
      await model.stop()
    }
  }

  @MainActor func testStatusCommandFailurePreservesCategoryAndStderr() async {
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/test/releash"),
        run: { _, _ in
          throw CLIFailure(message: "status stderr")
        }))
    await model.start()
    XCTAssertEqual(model.connectionFailure, "サーバを発見できません\nstatus stderr")
    await model.stop()
  }
}

@MainActor final class AppModelLayoutEchoTests: XCTestCase {
  func test_配置の保存結果を受信しても開いたcheckログを閉じない() throws {
    // Given
    let model = AppModel()
    model.selectedWorktree = "/repo"
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = testLayout(.session).message
    model.receiveWorkspaceState(state, path: "/repo")
    model.panes.openCheckLog(worktree: "/repo", job: 42, title: "CI")
    model.layout = try model.panes.layout()
    state.value.paneLayout = model.layout.message
    // When
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(
      try model.panes.layout().tabs.filter { $0.kind == .checkLog }.map(\.checkJob), [42])
  }

  func test_同じ配置の再配信_未保存のペイン分割を取り消さない() throws {
    // Given
    let model = AppModel()
    model.selectedWorktree = "/repo"
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = testLayout(.session).message
    model.receiveWorkspaceState(state, path: "/repo")
    XCTAssertTrue(model.layoutLoaded)
    let first = try XCTUnwrap(model.panes.controller.allPaneIds.first)
    let second = try XCTUnwrap(model.panes.controller.splitPane(first, orientation: .vertical))
    // When
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.panes.controller.allPaneIds, [first, second])
    // When
    state.value.paneLayout = PaneLayout.empty().message
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.panes.controller.allPaneIds.count, 1)
  }

  func test_未設定配置の再配信_未保存のペイン分割を取り消さない() throws {
    // Given
    let model = AppModel()
    model.selectedWorktree = "/repo"
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value = Releash_Client_V1_WorkspaceStateDto()
    model.receiveWorkspaceState(state, path: "/repo")
    let first = try XCTUnwrap(model.panes.controller.allPaneIds.first)
    let second = try XCTUnwrap(model.panes.controller.splitPane(first, orientation: .vertical))
    // When
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.panes.controller.allPaneIds, [first, second])
    // When
    state.value.paneLayout = testLayout(.session).message
    model.receiveWorkspaceState(state, path: "/repo")
    state.value.clearPaneLayout()
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertEqual(model.panes.controller.allPaneIds.count, 1)
    XCTAssertTrue(model.layout.isEmpty)
  }

  func test_復元に失敗した配置_比較用の配置を更新しない() throws {
    // Given
    let model = AppModel()
    model.selectedWorktree = "/repo"
    let saved = testLayout(.session)
    var state = Releash_Client_V1_NullableWorkspaceStateDto()
    state.value.paneLayout = saved.message
    model.receiveWorkspaceState(state, path: "/repo")
    let panes = model.panes.controller.allPaneIds
    // When
    state.value.paneLayout = PaneLayout.pane(id: "broken", tabs: [], active: "missing").message
    model.receiveWorkspaceState(state, path: "/repo")
    // Then
    XCTAssertNotNil(model.failure)
    XCTAssertEqual(model.layout, saved)
    XCTAssertEqual(model.panes.controller.allPaneIds, panes)
  }
}

private func testLayout(_ kind: PaneTab.Kind) -> PaneLayout {
  let tab = PaneTab(kind: kind)
  return .pane(id: "test-pane", tabs: [tab], active: tab.id)
}

extension AppModelTests {
  @MainActor func testSerialSavesIgnoreOldEchoAndRestoreLastOfPendingEdits() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let path = "/repo/a"
    model.selectWorktree(path)
    try await eventually { model.layoutLoaded }
    let subscription = try XCTUnwrap(
      http.state.withLock {
        $0.subscriptions.last { $0.target == "workspace-state" }
      })
    http.state.withLock { $0.deferSave = true }
    model.editLayout { $0 = testLayout(.terminal) }
    try await eventually { http.state.withLock { $0.pendingSave != nil } }
    model.editLayout { $0 = testLayout(.session) }
    model.editLayout { $0 = testLayout(.command) }
    let last = model.layout
    XCTAssertEqual(http.requests("SaveWorkspaceState").count, 1)
    XCTAssertEqual(model.pendingSaves[path], 3)
    let oldLayout = PaneLayout.empty()
    var receivedEcho = false
    let echoSubscriber = model.subscribe("workspace-state", [path, path]) { payload in
      receivedEcho =
        payload.workspaceState.hasValue
        && payload.workspaceState.value.paneLayout == oldLayout.message
    }
    var echo = Releash_Client_V1_OpenStateStreamResponse()
    echo.subscriptionID = subscription.subscriptionID
    echo.snapshot.workspaceState.value.paneLayout = oldLayout.message
    try TestHTTPClient.send(echo, on: http.state.withLock { $0.streams.last! })
    try await eventually { receivedEcho }
    XCTAssertEqual(model.pendingSaves[path], 3)
    XCTAssertEqual(model.layout, last)
    model.unsubscribe(echoSubscriber)
    let release = try XCTUnwrap(
      http.state.withLock { state in
        let callback = state.pendingSave
        state.pendingSave = nil
        state.deferSave = false
        return callback
      })
    let layout = try http.state.withLock { try XCTUnwrap($0.layouts[path]) }
    let saved = try Releash_Client_V1_SaveWorkspaceStateResponse.with { $0.state = layout }
      .serializedData()
    release(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]], message: saved, trailers: [:],
        error: nil, tracingInfo: .init(httpStatus: 200)))
    try await eventually { model.pendingSaves[path] == nil }
    let saves = try http.requests("SaveWorkspaceState").map {
      try Releash_Client_V1_SaveWorkspaceStateRequest(serializedBytes: $0.message!)
    }
    XCTAssertEqual(saves.count, 3)
    for (request, kind) in zip(saves, [PaneTab.Kind.terminal, .session, .command]) {
      guard case .pane(_, let tabs, _) = try PaneLayout(request.state.paneLayout) else {
        return XCTFail("Saved pane missing")
      }
      XCTAssertEqual(tabs.first?.kind, kind)
    }
    XCTAssertEqual(try PaneLayout(saves.last!.state.paneLayout), last)
    model.selectWorktree("/repo/b")
    try await eventually { model.layoutLoaded }
    model.selectWorktree(path)
    try await eventually { model.layoutLoaded && model.layout == last }
    await model.stop()
    let restarted = try await testModel(http)
    restarted.selectWorktree(path)
    try await eventually { restarted.layoutLoaded && restarted.layout == last }
    await restarted.stop()
  }

  @MainActor func testSharedSubscriptionDeliversCacheAndStopsOnlyLastSubscriber() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var first: [Bool] = []
    var second: [Bool] = []
    let one = model.subscribe("repository-group-state", ["/shared"]) {
      first.append($0.repositoryGroupState.collapsed)
    }
    try await eventually { first == [false] }
    let two = model.subscribe("repository-group-state", ["/shared"]) {
      second.append($0.repositoryGroupState.collapsed)
    }
    XCTAssertEqual(second, [false])
    let subscriptions = http.state.withLock {
      $0.subscriptions.filter { $0.target == "repository-group-state" && $0.args == ["/shared"] }
    }
    XCTAssertEqual(subscriptions.count, 1)
    let subscription = try XCTUnwrap(subscriptions.first)
    var event = Releash_Client_V1_OpenStateStreamResponse()
    event.subscriptionID = subscription.subscriptionID
    event.change.payload.repositoryGroupState.collapsed = true
    try TestHTTPClient.send(event, on: http.state.withLock { $0.streams.last! })
    try await eventually { first == [false, true] && second == [false, true] }
    model.unsubscribe(one)
    XCTAssertTrue(http.requests("StopStateSubscription").isEmpty)
    event.change.payload.repositoryGroupState.collapsed = false
    try TestHTTPClient.send(event, on: http.state.withLock { $0.streams.last! })
    try await eventually { second == [false, true, false] }
    XCTAssertEqual(first, [false, true])
    model.unsubscribe(two)
    try await eventually { http.requests("StopStateSubscription").count == 1 }
    var third: [Bool] = []
    let three = model.subscribe("repository-group-state", ["/shared"]) {
      third.append($0.repositoryGroupState.collapsed)
    }
    XCTAssertTrue(third.isEmpty)
    try await eventually { third == [false] }
    model.unsubscribe(three)
    await model.stop()
  }
  @MainActor func testLateDirectorySubscriberReceivesFullMirrorAfterDelta() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var received = false
    let first = model.subscribe("directory", ["/repo", "."]) { payload in
      if case .directory(let value) = payload.value, value.delta { received = true }
    }
    try await eventually {
      http.state.withLock { $0.subscriptions.contains(where: { $0.target == "directory" }) }
    }
    let subscription = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.first(where: { $0.target == "directory" }) })
    func entry(_ path: String) -> Releash_Client_V1_DirectoryEntry {
      var value = Releash_Client_V1_DirectoryEntry()
      value.path = path
      value.name = path
      return value
    }
    var snapshot = Releash_Client_V1_OpenStateStreamResponse()
    snapshot.subscriptionID = subscription.subscriptionID
    snapshot.snapshot.directory.entries = [entry("old"), entry("same")]
    snapshot.snapshot.directory.order = ["old", "same"]
    try TestHTTPClient.send(snapshot, on: http.state.withLock { $0.streams.last! })
    var delta = Releash_Client_V1_OpenStateStreamResponse()
    delta.subscriptionID = subscription.subscriptionID
    delta.change.payload.directory.delta = true
    delta.change.payload.directory.entries = [entry("new")]
    delta.change.payload.directory.removed = ["old"]
    delta.change.payload.directory.order = ["same", "new"]
    try TestHTTPClient.send(delta, on: http.state.withLock { $0.streams.last! })
    try await eventually { received }
    var mirror = Releash_Client_V1_DirectorySnapshot()
    let second = model.subscribe("directory", ["/repo", "."]) { payload in
      mirror = payload.directory
    }
    XCTAssertEqual(mirror.order, ["same", "new"])
    XCTAssertFalse(mirror.delta)
    XCTAssertEqual(Set(mirror.entries.map(\.path)), ["same", "new"])
    model.unsubscribe(first)
    model.unsubscribe(second)
    await model.stop()
  }

  @MainActor func testDirectoryDeltaWithoutSnapshotReportsFailure() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let id = model.subscribe("directory", ["/repo", "."]) { _ in }
    try await eventually {
      http.state.withLock { $0.subscriptions.contains(where: { $0.target == "directory" }) }
    }
    let subscription = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.first(where: { $0.target == "directory" }) })
    var delta = Releash_Client_V1_OpenStateStreamResponse()
    delta.subscriptionID = subscription.subscriptionID
    delta.change.payload.directory.delta = true
    try TestHTTPClient.send(delta, on: http.state.withLock { $0.streams.last! })
    try await eventually { model.failure == "ディレクトリの初期状態を受信していません" }
    model.unsubscribe(id)
    await model.stop()
  }

}

extension AppModelTests {
  @MainActor func testStoppingDaemonClearsUsageAndDoesNotDiscoverOrStartAgain() async throws {
    let calls = Mutex<[[String]]>([])
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/bundled/releash"),
        run: { _, args in
          calls.withLock { $0.append(args) }
          return Data()
        }))
    var usage = Releash_Client_V1_ProviderUsageEntry()
    usage.provider = "claude"
    model.providerUsage = [usage]
    model.connected = true
    await model.stopDaemon()
    XCTAssertEqual(calls.withLock { $0 }, [["server", "stop"]])
    XCTAssertEqual(model.connectionFailure, "サーバは停止しています")
    XCTAssertFalse(model.connected)
    XCTAssertFalse(model.reconnecting)
    XCTAssertTrue(model.providerUsage.isEmpty)
    XCTAssertFalse(model.serverOperation)
  }

  @MainActor func testRestartFailureRemainsVisibleWithoutStartingServerAgain() async throws {
    let calls = Mutex<[[String]]>([])
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/bundled/releash"),
        run: { _, args in
          calls.withLock { $0.append(args) }
          throw CLIFailure(message: "restart failed")
        }))
    model.connected = true
    await model.restartDaemon()
    XCTAssertEqual(calls.withLock { $0 }, [["server", "restart"]])
    XCTAssertEqual(model.connectionFailure, "restart failed")
    XCTAssertFalse(model.connected)
    XCTAssertFalse(model.serverOperation)
  }
}

extension AppModelTests {
  @MainActor func testFooterReceivesUsageHookWarningsAndDaemonInfo() async throws {
    let http = TestHTTPClient()
    http.state.withLock { state in
      var usage = Releash_Client_V1_ProviderUsageEntry()
      usage.provider = "claude"
      var window = Releash_Client_V1_ProviderUsageWindow()
      window.usedPercent = 81
      window.windowMinutes = 300
      window.resetsAt = 123
      window.warning = true
      usage.windows = [window]
      state.providerUsage.items = [usage]
      var warning = Releash_Client_V1_ProviderHookHealthWarningResponse()
      warning.provider.value = .claude
      warning.reason = "hook missing"
      state.hookHealth.warnings.items = [warning]
      state.hookHealth.readErrors = ["record unreadable"]
      state.daemonInfo.release = "1.0.0"
    }
    let model = try await testModel(http)
    try await eventually {
      model.providerUsage.count == 1 && model.daemonInfo != nil
        && !model.hookHealth.warnings.items.isEmpty
    }
    XCTAssertEqual(try XCTUnwrap(model.providerUsage.first?.windows.first).usedPercent, 81)
    XCTAssertEqual(try XCTUnwrap(model.hookHealth.warnings.items.first).reason, "hook missing")
    XCTAssertEqual(model.hookHealth.readErrors, ["record unreadable"])
    XCTAssertEqual(model.daemonInfo?.release, "1.0.0")
    await model.stop()
  }

  @MainActor func testHookSubscriptionFailureIsKeptInFooterWithoutOperationAlert() async throws {
    let http = TestHTTPClient()
    http.state.withLock { $0.failedSubscriptionTargets["provider-hook-health"] = 1 }
    let model = try await testModel(http)
    try await eventually { model.hookSubscriptionFailure != nil }
    XCTAssertTrue(model.hookSubscriptionFailure?.contains("StartStateSubscription failed") == true)
    XCTAssertNil(model.failure)
    XCTAssertTrue(model.connected)
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testRestartReconnectsWithCLIAndDropsPreviousUsage() async throws {
    let http = TestHTTPClient()
    try Data(
      #"{"port":12345,"token":"operator-test","daemon_id":"test","pid":1,"process_started_at":"1"}"#
        .utf8
    ).write(to: http.discoveryFile)
    let status = try JSONSerialization.data(withJSONObject: [
      "running": true, "compatibility": "compatible", "release_compatibility": "server_older",
      "discovery_file": http.discoveryFile.path,
    ])
    let calls = Mutex<[[String]]>([])
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/bundled/releash"),
        run: { _, args in
          calls.withLock { $0.append(args) }
          return status
        }), httpClient: http)
    await model.start()
    try await eventually { model.connected }
    var usage = Releash_Client_V1_ProviderUsageEntry()
    usage.provider = "codex"
    model.providerUsage = [usage]
    await model.restartDaemon()
    try await eventually { model.connected }
    XCTAssertEqual(
      calls.withLock { $0 }, [["status", "--json"], ["server", "restart"], ["status", "--json"]])
    XCTAssertTrue(model.providerUsage.isEmpty)
    XCTAssertEqual(model.releaseCompatibility, "server_older")
    XCTAssertNil(model.connectionFailure)
    await model.stop()
  }

  @MainActor func testHookStreamFailureStaysInFooter() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    try await eventually {
      http.state.withLock { $0.subscriptions.contains { $0.target == "provider-hook-health" } }
    }
    let subscription = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.first { $0.target == "provider-hook-health" } })
    var event = Releash_Client_V1_OpenStateStreamResponse()
    event.subscriptionID = subscription.subscriptionID
    event.failure.message = "hook stream failed"
    try TestHTTPClient.send(event, on: http.state.withLock { $0.streams.last! })
    try await eventually { model.hookSubscriptionFailure == "hook stream failed" }
    XCTAssertNil(model.failure)
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testUsageSubscriptionFailureKeepsServerFooterAndConnectionAvailable() async throws
  {
    let http = TestHTTPClient()
    http.state.withLock { state in
      state.failedSubscriptionTargets["provider-usage"] = 1
      state.daemonInfo.release = "0.0.1"
    }
    let model = try await testModel(http)
    try await eventually { model.failure != nil && model.daemonInfo != nil }
    XCTAssertTrue(model.failure?.contains("StartStateSubscription failed") == true)
    XCTAssertEqual(model.daemonInfo?.release, "0.0.1")
    XCTAssertTrue(model.connected)
    XCTAssertFalse(model.reconnecting)
    XCTAssertEqual(http.state.withLock { $0.streams.count }, 1)
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testRestoredCommandTitlesUseRootsAndSessionTitlesUseOwnSnapshot() async throws {
    let http = TestHTTPClient()
    var roots: [Releash_Client_V1_WorkspaceTreeItem] = []
    for (id, title, kind) in [
      ("session-root", "Session name", Releash_Client_V1_WorkspaceContentKind.Value.session),
      ("command-root", "Command name", .command),
    ] {
      var root = Releash_Client_V1_WorkspaceTreeItem()
      root.node.id = id
      root.node.title = title
      root.node.contentKind.value = kind
      if kind == .session { root.node.sessionID = "agent-session" }
      roots.append(root)
    }
    var worktree = Releash_Client_V1_WorkspaceWorktreeList()
    worktree.path = "/repo/a"
    worktree.snapshot.nodes.items = roots
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.worktrees.items = [worktree]
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    try await eventually { !model.repositories.isEmpty }
    model.selectWorktree("/repo/a")
    try await eventually { model.layoutLoaded }
    for root in roots { model.openRoot(root) }
    try await eventually { model.pendingSaves["/repo/a"] == nil }
    model.selectWorktree("/repo/b")
    try await eventually { model.layoutLoaded }
    model.selectWorktree("/repo/a")
    try await eventually { model.layoutLoaded }
    let tab = try XCTUnwrap(
      model.panes.controller.allTabIds.first {
        model.panes.tab($0)?.agentSessionID == "agent-session"
      })
    var snapshot = Releash_Client_V1_SessionTabSnapshot()
    snapshot.node.title = "Session name"
    model.panes.updateSession(tab, snapshot: snapshot)
    repository.worktrees.items[0].snapshot.nodes.items[0].node.title = "List title"
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = [repository]
    try http.publish(payload, target: "workspaces")
    try await eventually {
      model.repositories.first?.worktrees.items.first?.snapshot.nodes.items.first?.node.title
        == "List title"
    }
    XCTAssertEqual(
      model.panes.controller.allPaneIds.flatMap { model.panes.controller.tabs(inPane: $0) }.map(
        \.title), ["Session name", "Command name"])
    await model.stop()
  }

  @MainActor func testSessionTerminalNotFoundDuringRecoveryKeepsOtherSnapshotsConnected()
    async throws
  {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.subscribe("terminal", ["/repo", "deleted-session"]) { _ in }
    try await eventually {
      http.state.withLock { $0.subscriptions.contains { $0.target == "terminal" } }
    }
    let stream = http.state.withLock { state in
      state.failedSubscriptionTargets["terminal"] = 1
      state.subscriptionFailureCode = .notFound
      var repository = Releash_Client_V1_WorkspaceRepositoryList()
      repository.path = "/updated"
      state.repositories = [repository]
      return state.streams.last!
    }
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    try await eventually {
      model.repositories.first?.path == "/updated" && !model.reconnecting
        && http.state.withLock {
          $0.streams.count == 2 && $0.failedSubscriptionTargets["terminal"] == 0
        }
    }
    XCTAssertNotNil(model.failure)
    let recovered = http.state.withLock { state in
      var repository = Releash_Client_V1_WorkspaceRepositoryList()
      repository.path = "/reconnected"
      state.repositories = [repository]
      return state.streams.last!
    }
    recovered.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    try await eventually { model.repositories.first?.path == "/reconnected" && !model.reconnecting }
    let attempts = http.requests("StartStateSubscription").compactMap {
      try? Releash_Client_V1_StartStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
    }.filter { $0.target == "terminal" }
    XCTAssertEqual(attempts.count, 2)
    await model.stop()
  }

  @MainActor func testSessionTerminalTransientFailureDuringRecoveryRetriesRegistration()
    async throws
  {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.subscribe("terminal", ["/repo", "session"]) { _ in }
    try await eventually {
      http.state.withLock { $0.subscriptions.contains { $0.target == "terminal" } }
    }
    let stream = http.state.withLock { state in
      state.failedSubscriptionTargets["terminal"] = 1
      state.subscriptionFailureCode = .internalError
      return state.streams.last!
    }
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    try await eventually {
      http.state.withLock {
        $0.streams.count >= 3 && $0.subscriptions.filter { $0.target == "terminal" }.count == 2
      } && !model.reconnecting
    }
    let attempts = http.requests("StartStateSubscription").compactMap {
      try? Releash_Client_V1_StartStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
    }.filter { $0.target == "terminal" }
    XCTAssertEqual(attempts.count, 3)
    await model.stop()
  }
}

extension AppModelTests {
  @MainActor func testSavesSendObservedEtagAndChainResponseEtag() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let path = "/repo/a"
    model.selectWorktree(path)
    try await eventually { model.layoutLoaded }
    let last = testLayout(.session)
    model.editLayout { $0 = testLayout(.terminal) }
    model.editLayout { $0 = last }
    try await eventually { model.pendingSaves[path] == nil }
    let saves = try http.requests("SaveWorkspaceState").map {
      try Releash_Client_V1_SaveWorkspaceStateRequest(serializedBytes: $0.message!)
    }
    XCTAssertEqual(saves.map(\.state.etag), ["0", "1"])
    XCTAssertEqual(http.state.withLock { $0.layouts[path]?.etag }, "2")
    XCTAssertEqual(try PaneLayout(saves.last!.state.paneLayout), last)
    XCTAssertNil(model.failure)
    await model.stop()
  }

  @MainActor func testStaleSaveIsDroppedAndServerLayoutIsReloaded() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let path = "/repo/a"
    model.selectWorktree(path)
    try await eventually { model.layoutLoaded }
    let serverLayout = testLayout(.command)
    var server = Releash_Client_V1_WorkspaceStateDto()
    server.version = 1
    server.paneLayout = serverLayout.message
    server.etag = "1"
    http.state.withLock { $0.layouts[path] = server }
    // When
    model.editLayout { $0 = testLayout(.session) }
    // Then
    try await eventually { model.pendingSaves[path] == nil && model.layout == serverLayout }
    XCTAssertEqual(http.state.withLock { $0.layouts[path] }, server)
    XCTAssertNil(model.failure)
    let request = try Releash_Client_V1_SaveWorkspaceStateRequest(
      serializedBytes: XCTUnwrap(http.requests("SaveWorkspaceState").last?.message))
    XCTAssertEqual(request.state.etag, "0")
    await model.stop()
  }
}
