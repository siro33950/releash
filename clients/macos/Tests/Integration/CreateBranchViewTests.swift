import Connect
import SwiftUI
import XCTest

@testable import Releash

final class CreateBranchViewTests: IntegrationTestCase {
  @MainActor func testBranchSheetRetainsDestinationAndInputAcrossDaemonConnectionChanges()
    async throws
  {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/original"
    let host = await ViewHarness(branchWindow(model))
    defer { host.close() }
    try await host.press("open-branch-sheet")
    try await eventuallyView(host) { host.element("create-branch-name") != nil }
    try focusSheet(host)
    try await host.setTextField("feature/original")
    // When
    model.selectedWorktree = "/repo/other"
    model.connected = false
    // Then
    try await eventuallyView(host) {
      host.element("作成")?.enabled == false
        && host.window.attachedSheet != nil
        && host.value(host.element("create-branch-name")) == "feature/original"
    }
    // When
    model.connected = true
    try await eventuallyView(host) { host.element("作成")?.enabled == true }
    try await host.press("作成")
    // Then
    let recordedRequests = try await eventually(
      { http.requests("GitCreateBranch") },
      until: {
        $0.count == 1
      })
    let request = try Releash_Client_V1_GitCreateBranchRequest(
      serializedBytes: XCTUnwrap(recordedRequests.first?.message))
    XCTAssertEqual(request.repoPath, "/repo/original")
    XCTAssertEqual(request.branchName, "feature/original")
    await model.stop()
  }

  @MainActor func testBranchSheetRetainsInputDuringStreamRecovery() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    let host = await ViewHarness(branchWindow(model))
    defer { host.close() }
    try await host.press("open-branch-sheet")
    try await eventuallyView(host) { host.element("create-branch-name") != nil }
    try focusSheet(host)
    try await host.setTextField("feature/recover")
    let stream = http.state.withLock { $0.streams.last! }
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    let (_, observedConnected, sheet, branchName) = try await eventually(
      {
        (
          model.reconnecting, model.connected, host.window.attachedSheet,
          host.value(host.element("create-branch-name"))
        )
      }, until: { $0.0 })
    XCTAssertTrue(observedConnected)
    XCTAssertNotNil(sheet)
    XCTAssertEqual(branchName, "feature/recover")
    try await eventually({ model.reconnecting }, until: { !$0 })
    try await eventuallyView(host) {
      host.element("作成")?.enabled == true
        && host.value(host.element("create-branch-name")) == "feature/recover"
    }
    await model.stop()
  }

  @MainActor func testBranchInputSubmitsNameAndDisablesUnavailableActions() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/linked"
    // When
    let host = await ViewHarness(CreateBranchView(model: model, path: "/repo/linked"))
    defer { host.close() }
    // Then
    try await eventuallyView(host) { host.element("作成")?.enabled == false }
    // When
    try await host.focusTextField()
    try await host.setTextField("feature/menu")
    // Then
    try await eventuallyView(host) { host.element("作成")?.enabled == true }
    // When
    model.connected = false
    // Then
    try await eventuallyView(host) { host.element("作成")?.enabled == false }
    // When
    model.connected = true
    model.selectedWorktree = nil
    // Then
    try await eventuallyView(host) { host.element("作成")?.enabled == true }
    // When
    try await host.press("作成")
    // Then
    let recordedRequests = try await eventually(
      { http.requests("GitCreateBranch") },
      until: {
        $0.count == 1
      })
    let request = try Releash_Client_V1_GitCreateBranchRequest(
      serializedBytes: XCTUnwrap(recordedRequests.first?.message))
    XCTAssertEqual(request.repoPath, "/repo/linked")
    XCTAssertEqual(request.branchName, "feature/menu")
    await model.stop()
  }

  @MainActor func testCancelDoesNotCreateBranch() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/linked"
    let host = await ViewHarness(branchWindow(model))
    defer { host.close() }
    try await host.press("open-branch-sheet")
    try await eventuallyView(host) { host.element("create-branch-name") != nil }
    // When
    try await host.press("キャンセル")
    // Then
    let (_, observedRequests) = try await eventually(
      { (host.window.attachedSheet, http.requests("GitCreateBranch").isEmpty) },
      until: { $0.0 == nil })
    XCTAssertTrue(observedRequests)
    await model.stop()
  }

  @MainActor func testOnlyKeyWindowPresentsBranchSheetAndCancelIsIndependent() async throws {
    // Given
    let model = try await testModel(TestHTTPClient())
    model.selectedWorktree = "/repo/linked"
    let first = await ViewHarness(branchWindow(model))
    defer { first.close() }
    let second = await ViewHarness(branchWindow(model))
    defer { second.close() }
    // When
    try await first.press("open-branch-sheet")
    // Then
    try await eventuallyView(first) {
      first.element("create-branch-name") != nil
        && second.window.attachedSheet == nil
    }
    // When
    try focusSheet(first)
    try await first.setTextField("feature/first")
    try await second.press("open-branch-sheet")
    // Then
    try await eventuallyView(second) { second.element("create-branch-name") != nil }
    // When
    try await second.press("キャンセル")
    // Then
    let (_, firstSheet) = try await eventually(
      { (second.window.attachedSheet, first.window.attachedSheet) }, until: { $0.0 == nil })
    XCTAssertNotNil(firstSheet)
    try await eventuallyView(first) {
      first.value(first.element("create-branch-name")) == "feature/first"
    }
    // When
    try await first.press("キャンセル")
    // Then
    try await eventually({ first.window.attachedSheet }, until: { $0 == nil })
    await model.stop()
  }

  @MainActor func testFailedCreationKeepsNameAndSheetUntilSuccessfulRetry() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.failedMethod = "GitCreateBranch" }
    let model = try await testModel(http)
    model.selectedWorktree = "/repo/linked"
    let host = await ViewHarness(branchWindow(model))
    defer { host.close() }
    // When
    try await host.press("open-branch-sheet")
    // Then
    try await eventuallyView(host) { host.element("create-branch-name") != nil }
    // When
    try focusSheet(host)
    try await host.setTextField("feature/menu")
    // Then
    try await eventuallyView(host) { host.element("作成")?.enabled == true }
    // When
    try await host.press("作成")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.texts().contains("GitCreateBranch failed")
          && host.window.attachedSheet != nil
          && host.value(host.element("create-branch-name")) == "feature/menu"
          && observed == nil
      })
    // Given
    http.state.withLock { $0.failedMethod = nil }
    try await eventuallyView(host) { host.element("作成")?.enabled == true }
    // When
    try await host.press("作成")
    // Then
    let (_, observedRequests) = try await eventually(
      { (host.window.attachedSheet, http.requests("GitCreateBranch").count) },
      until: { $0.0 == nil })
    XCTAssertEqual(observedRequests, 2)
    await model.stop()
  }

  @MainActor private func focusSheet(_ host: ViewHarness) throws {
    func fields(_ view: NSView) -> [NSTextField] {
      (view as? NSTextField).map { [$0] } ?? view.subviews.flatMap(fields)
    }
    let sheet = try XCTUnwrap(host.window.attachedSheet)
    let field = try XCTUnwrap(fields(try XCTUnwrap(sheet.contentView)).first { $0.isEditable })
    XCTAssertTrue(sheet.makeFirstResponder(field))
  }
}

@MainActor private func branchWindow(_ model: AppModel) -> some View {
  let state = WorkspaceWindowState()
  return RootView(model: model, state: state).overlay {
    Button("Open branch sheet") {
      state.branchDestination = model.selectedWorktree.map { BranchDestination(id: $0) }
    }
    .accessibilityIdentifier("open-branch-sheet")
  }
}
