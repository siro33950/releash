import Observation
import SwiftProtobuf
import Synchronization
import XCTest

@testable import Releash

final class SessionHistoryRestoreTests: IntegrationTestCase {
  @MainActor func testRestoreKeepsExistingTabsAndSelection() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    model.panes.openSession(id: "agent-session", nodeID: "session-tree", title: "Session")
    model.panes.openNode(.command, id: "command", title: "Command")
    let layout = model.panes.layoutInput
    let host = await ViewHarness(RootListView(model: model, path: "/repo"))
    defer { host.close() }
    try await host.menu("More", selection: ["History…"])
    try await eventually(
      { http.state.withLock { $0.subscriptions.map(\.target) } },
      until: { $0.contains("archived-history") })
    var payload = Releash_Client_V1_StatePayload()
    payload.archivedHistory.items = [
      .with {
        $0.session.agentSessionID = "archived"
        $0.session.name = "Archived session"
        $0.session.provider.value = .claude
      }
    ]
    try http.publish(payload, target: "archived-history")
    try await eventuallyView(host) {
      !host.window.sheets.isEmpty && host.element("Archived session") != nil
    }
    try await host.press("Archived session")
    let changed = Mutex(false)
    withObservationTracking {
      _ = model.panes.layoutInput
    } onChange: {
      changed.withLock { $0 = true }
    }
    // When
    try await host.press("復元")
    // Then
    let (requests, _, restored) = try await eventually(
      { (http.requests("RestoreAgentSession"), host.window.sheets.count, model.panes.layoutInput) },
      until: { $0.0.count == 1 && $0.1 == 0 })
    XCTAssertFalse(changed.withLock { $0 })
    XCTAssertEqual(restored, layout)
    let request = try Releash_Client_V1_RestoreAgentSessionRequest(
      serializedBytes: XCTUnwrap(requests.first?.message))
    XCTAssertEqual(request.agentSessionID, "archived")
    XCTAssertEqual(request.rows, UIStyle.terminalRows)
    XCTAssertEqual(request.cols, UIStyle.terminalColumns)
    XCTAssertFalse(request.callerRequestID.isEmpty)
    await model.stop()
  }
}
