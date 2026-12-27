import Connect
import SwiftProtobuf
import Synchronization
import XCTest

@testable import Releash

final class ConnectionTests: XCTestCase {
  func testInitialSubscriptionDeliversUpdatesPublishedDuringSnapshotAndDrainInOrder() throws {
    let http = TestHTTPClient()
    let received = Mutex<[String]>([])
    let stream = ResponseCallbacks(
      receiveResponseHeaders: { _ in },
      receiveResponseData: { [weak http] bytes in
        do {
          let event = try Releash_Client_V1_OpenStateStreamResponse(
            serializedBytes: bytes.dropFirst(5))
          let value = event.snapshot.terminalStartupCommand.value
          received.withLock { $0.append(value) }
          let updates = value.isEmpty ? ["first", "second"] : value == "first" ? ["third"] : []
          for update in updates {
            var payload = Releash_Client_V1_StatePayload()
            payload.terminalStartupCommand.value = update
            try http?.publish(payload, target: "terminal-startup-command")
          }
        } catch {
          XCTFail("\(error)")
        }
      },
      receiveResponseMetrics: { _ in }, receiveClose: { _, _, _ in })
    http.state.withLock { $0.streams.append(stream) }
    var subscription = Releash_Client_V1_StartStateSubscriptionRequest()
    subscription.subscriptionID = "subscription"
    subscription.target = "terminal-startup-command"
    let request = HTTPRequest<Data?>(
      url: URL(string: "http://localhost/StartStateSubscription")!, headers: [:],
      message: try subscription.serializedData(), method: .post, trailers: nil,
      idempotencyLevel: .unknown)

    _ = http.unary(
      request: request, onMetrics: { _ in },
      onResponse: { response in
        XCTAssertNil(response.error)
      })
    var latest = Releash_Client_V1_StatePayload()
    latest.terminalStartupCommand.value = "latest"
    try http.publish(latest, target: "terminal-startup-command")

    XCTAssertEqual(received.withLock { $0 }, ["", "first", "second", "third", "latest"])
    XCTAssertEqual(http.state.withLock { $0.subscriptions }, [subscription])
    XCTAssertTrue(http.state.withLock { $0.initialDeliveries.isEmpty })
  }

  @MainActor func testRequestsAuthenticateAndRecoveryResubscribesUpdatedSidebarAndLayout()
    async throws
  {
    let http = TestHTTPClient()
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = "/repo"
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    try await eventually(
      { (model.layoutLoaded, http.requests("StartStateSubscription")) },
      until: {
        $0.0 && !$0.1.isEmpty
      })
    model.refresh()
    try await eventually({ http.requests("RefreshWorkspaces") }, until: { !$0.isEmpty })
    let previousIDs = http.state.withLock { $0.subscriptions.map(\.subscriptionID) }
    let updated = connectionLayout(.command)
    var state = Releash_Client_V1_WorkspaceStateDto()
    state.paneLayout = updated.message
    repository.status.error = "read failed while disconnected"
    let stream = http.state.withLock { storage in
      storage.repositories = [repository]
      storage.layouts["/repo/a"] = state
      return storage.streams[0]
    }
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    try await eventually({ model.reconnecting }, until: { $0 })
    let (_, _, _, transport) = try await eventually(
      {
        (
          model.reconnecting, model.layout, model.repositories.first?.status.error,
          http.state.withLock { ($0.subscriptions, $0.requests) }
        )
      }, until: { !$0.0 && $0.1 == updated && $0.2 == "read failed while disconnected" })
    let (subscriptions, requests) = transport
    XCTAssertTrue(
      subscriptions.contains {
        $0.target == "workspaces" && !previousIDs.contains($0.subscriptionID)
      })
    XCTAssertTrue(
      subscriptions.contains {
        $0.target == "workspace-state" && $0.args == ["/repo/a", "/repo/a"]
          && !previousIDs.contains($0.subscriptionID)
      })

    XCTAssertGreaterThanOrEqual(
      requests.filter { $0.url.lastPathComponent == "OpenStateStream" }.count, 2)
    for request in requests {
      XCTAssertEqual(request.headers["authorization"], ["Bearer operator-test"])
      XCTAssertFalse(request.headers.keys.contains { $0.lowercased() == "origin" })
    }
    await model.stop()
  }
}

extension ConnectionTests {
  @MainActor func testRecoveryClearsLayoutWhenSnapshotHasNoLayoutOrNoState() async throws {
    for hasState in [true, false] {
      let http = TestHTTPClient()
      let model = try await testModel(http)
      model.selectWorktree("/repo/a")
      try await eventually({ model.layoutLoaded }, until: { $0 })
      model.editLayout { $0 = connectionLayout(.terminal) }
      let (_, observedLayout) = try await eventually(
        { (model.pendingSaves["/repo/a"], model.layout.tabs.map(\.kind)) }, until: { $0.0 == nil })
      XCTAssertEqual(observedLayout, [.terminal])
      let stream = http.state.withLock { storage in
        storage.layouts["/repo/a"] = hasState ? Releash_Client_V1_WorkspaceStateDto() : nil
        return storage.streams.last!
      }
      stream.receiveClose(
        .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
      try await eventually({ model.reconnecting }, until: { $0 })
      try await eventually(
        { (model.layout, model.reconnecting) },
        until: {
          if case .pane(_, let tabs, let active) = $0.0 {
            return !$0.1 && tabs.isEmpty && active == nil
          }
          return false
        })
      await model.stop()
    }
  }
}

extension ConnectionTests {
  @MainActor func testRecoveryRetriesFailedRegistrationWithoutRevivingUnsubscribedTargets()
    async throws
  {
    for target in ["workspaces", "workspace-state"] {
      let http = TestHTTPClient()
      let model = try await testModel(http)
      model.selectWorktree("/repo/a")
      let removed = model.subscribe("removed", ["/old"]) { _ in }
      try await eventually(
        {
          (
            model.layoutLoaded,
            http.state.withLock { $0.subscriptions.contains { $0.target == "removed" } }
          )
        }, until: { $0.0 && $0.1 })
      model.unsubscribe(removed)
      let removedCount = http.state.withLock {
        $0.subscriptions.filter { $0.target == "removed" }.count
      }
      let updated = connectionLayout(.command)
      var state = Releash_Client_V1_WorkspaceStateDto()
      state.paneLayout = updated.message
      var repository = Releash_Client_V1_WorkspaceRepositoryList()
      repository.path = "/updated"
      let stream = http.state.withLock { storage in
        storage.layouts["/repo/a"] = state
        storage.repositories = [repository]
        storage.failedSubscriptionTargets[target] = 1
        return storage.streams.last!
      }
      stream.receiveClose(
        .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
      let (subscriptions, _, _, _) = try await eventually(
        {
          (
            http.state.withLock {
              ($0.streams.count, $0.failedSubscriptionTargets[target], $0.subscriptions)
            },
            model.layout, model.repositories.first?.path, model.reconnecting
          )
        }, until: { $0.0.0 >= 3 && $0.0.1 == 0 && $0.1 == updated && $0.2 == "/updated" && !$0.3 })
      XCTAssertEqual(subscriptions.2.filter { $0.target == "removed" }.count, removedCount)
      let subscription = try XCTUnwrap(subscriptions.2.last { $0.target == "workspace-state" })
      var notification = Releash_Client_V1_OpenStateStreamResponse()
      notification.subscriptionID = subscription.subscriptionID
      notification.change.payload.workspaceState = .init()
      try TestHTTPClient.send(notification, on: http.state.withLock { $0.streams.last! })
      try await eventually(
        { model.layout },
        until: {
          if case .pane(_, let tabs, _) = $0 { return tabs.isEmpty }
          return false
        })
      await model.stop()
    }
  }
}

private func connectionLayout(_ kind: PaneTab.Kind) -> PaneLayout {
  let tab = PaneTab(kind: kind)
  return .pane(id: "connection-pane", tabs: [tab], active: tab.id)
}
