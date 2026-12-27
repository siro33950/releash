import SwiftUI
import XCTest

@testable import Releash

final class NodeInspectorTests: IntegrationTestCase {
  @MainActor func testInspectorActionsTargetSelectedNodeAndDisableWhenCapabilitiesChange()
    async throws
  {
    let http = TestHTTPClient()
    var detail = Releash_Client_V1_WorkspaceNodeDetailDto()
    detail.id = "selected-child"
    detail.title = "Selected child"
    detail.executionID = "selected-execution"
    detail.errorReason = "Selected node failed"
    detail.content.command = .init()
    detail.capabilities.canRetry = true
    http.state.withLock { $0.nodeDetails[detail.id] = detail }
    let model = try await testModel(http)
    let host = await ViewHarness(
      NodeInspector(model: model, path: "/selected-worktree", nodeID: detail.id))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("Retry")?.enabled == true
        && host.texts().contains("Selected node failed")
        && host.texts().contains("No Artifact")
        && host.element("artifact-json") == nil
    }
    try await host.press("Retry")
    let retryRequests = try await eventually(
      { http.requests("RetryWorkspaceNode") },
      until: {
        !$0.isEmpty
      })
    let retry = try Releash_Client_V1_RetryWorkspaceNodeRequest(
      serializedBytes: XCTUnwrap(retryRequests.last?.message))
    XCTAssertEqual(retry.worktreePath, "/selected-worktree")
    XCTAssertEqual(retry.nodeID, "selected-child")
    detail.clearErrorReason()
    detail.capabilities.canRetry = false
    var payload = Releash_Client_V1_StatePayload()
    payload.nodeDetail.value = detail
    try http.publish(payload, target: "node-detail")
    try await eventuallyView(host) {
      host.element("Retry")?.enabled == false
        && !host.texts().contains("Selected node failed")
    }
    await model.stop()
  }

  @MainActor func testInspectorShowsSameHeaderAndIsolatedWorktreeForCompositeNodes() async throws {
    let http = TestHTTPClient()
    var sequence = Releash_Client_V1_WorkspaceNodeDetailDto()
    sequence.id = "sequence"
    sequence.title = "spec"
    sequence.content.sequence = .init()
    sequence.worktree.branch = "releash/isolated/spec"
    sequence.worktree.path = "/isolated/spec"
    var fanout = Releash_Client_V1_WorkspaceNodeDetailDto()
    fanout.id = "fanout"
    fanout.title = "review"
    fanout.content.fanout = .init()
    http.state.withLock { $0.nodeDetails = ["sequence": sequence, "fanout": fanout] }
    let model = try await testModel(http)
    for (id, title, worktree) in [
      ("sequence", "spec", "releash/isolated/spec · /isolated/spec"), ("fanout", "review", nil),
    ] {
      let host = await ViewHarness(NodeInspector(model: model, path: "/repo", nodeID: id))
      try await eventuallyView(host) {
        host.texts().contains(title)
          && host.texts().contains("Elapsed — · Active — · Token — · Cost —")
          && host.element("Retry")?.enabled == false
          && host.element("node-detail-worktree")?.value == worktree
          && host.element("node-detail-failure") == nil && host.texts().contains("No Artifact")
      }
      host.close()
    }
    await model.stop()
  }

  @MainActor func testInspectorSubscribesToSelectedExecutionAndReleasesSubscriptions() async throws
  {
    let http = TestHTTPClient()
    var first = Releash_Client_V1_WorkspaceNodeDetailDto()
    first.id = "first"
    first.title = "Human session"
    first.nodeName = "loop"
    first.nodeExecutionID = "visit-1"
    first.model = "model-1"
    var second = first
    second.id = "second"
    second.nodeExecutionID = "visit-2"
    var one = Releash_Client_V1_WorkflowOutputView()
    one.submitted.structuredOutput.stringValue.value = "first artifact"
    var two = one
    two.submitted.structuredOutput.stringValue.value = "second artifact"
    http.state.withLock {
      $0.nodeDetails = ["first": first, "second": second]
      $0.artifacts = ["visit-1": one, "visit-2": two]
    }
    let model = try await testModel(http)
    for (id, artifact) in [("first", "first artifact"), ("second", "second artifact")] {
      let host = await ViewHarness(AnyView(NodeInspector(model: model, path: "/repo", nodeID: id)))
      try await eventuallyView(host) {
        host.texts().contains(artifact)
          && host.texts().contains("Human session")
          && host.texts().contains("model-1 · Elapsed — · Active — · Token — · Cost —")
          && host.texts().contains("1 field")
          && ["FIELD", "TYPE", "VALUE", "string"].allSatisfy { host.texts().contains($0) }
      }
      try await host.press("artifact-json")
      try await eventuallyView(host) {
        host.texts().contains("\"" + artifact + "\"")
          && host.element("Retry")?.enabled == false
      }
      let subscriptions = http.state.withLock { state in
        state.subscriptions.filter {
          ($0.target == "node-detail" && $0.args == ["/repo", id]) || $0.target == "node-artifact"
        }.map(\.subscriptionID)
      }
      let hostingView = try XCTUnwrap(host.window.contentView as? NSHostingView<AnyView>)
      hostingView.rootView = AnyView(EmptyView())
      try await eventually(
        { http.requests("StopStateSubscription") },
        until: { observed in
          let stopped = observed.compactMap {
            try? Releash_Client_V1_StopStateSubscriptionRequest(
              serializedBytes: $0.message ?? Data()
            )
            .subscriptionID
          }
          return subscriptions.allSatisfy { stopped.contains($0) }
        })
      host.close()
    }
    let ids = http.state.withLock {
      $0.subscriptions.filter { $0.target == "node-artifact" }.map(\.args)
    }
    XCTAssertEqual(ids, [["visit-1"], ["visit-2"]])
    await model.stop()
  }
}
