import Connect
import SwiftProtobuf
import XCTest

@testable import Releash

final class SettingsWorkflowsTests: XCTestCase {
  @MainActor func test_Workflows購読_選択した引数で購読し更新を受け終了時に解放する() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let state = WorkflowsSettingsState()
    // When
    state.subscribe(model)
    state.subscribe(model)
    state.selectWorkflow("01_author-spec", model)
    state.selectFacetKind("policy", model)
    // Then
    try await eventually {
      state.workflows.items.count == 3 && state.workflow?.value.name == "01_author-spec"
        && state.facets.items.count == 4 && state.diagnostics.items.items.count == 4
    }
    let targets = ["workflows", "workflow", "facets", "diagnostics"]
    let subscriptions = http.state.withLock {
      $0.subscriptions.filter { targets.contains($0.target) }
    }
    XCTAssertEqual(subscriptions.count, 4)
    for subscription in subscriptions {
      XCTAssertEqual(
        subscription.args,
        subscription.target == "workflow"
          ? ["01_author-spec"] : subscription.target == "facets" ? ["policy"] : [])
    }
    // When
    state.selectWorkflow("broken", model)
    state.selectFacetKind("knowledge", model)
    // Then
    try await eventually {
      state.workflow?.value.diagnostics.first?.code == "WFS001"
        && state.facets.items.first?.kind == "knowledge"
    }
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workflow.value.name = "broken"
    payload.workflow.value.description_p = "修正済み"
    try http.publish(payload, target: "workflow", args: ["broken"])
    // Then
    try await eventually { state.workflow?.value.description_p == "修正済み" }
    // When
    state.unsubscribe(model)
    // Then
    try await eventually {
      let stopped = http.requests("StopStateSubscription").compactMap {
        try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
          .subscriptionID
      }
      return http.state.withLock {
        $0.subscriptions.filter { targets.contains($0.target) }
          .allSatisfy {
            stopped.contains($0.subscriptionID)
          }
      }
    }
    let saved = state.workflows
    payload = .init()
    payload.workflows.items = []
    try http.publish(payload, target: "workflows")
    model.selectWorktree("/repo/a")
    try await eventually { model.workflowNames == ["01_author-spec", "broken", "builtin-flow"] }
    payload = .init()
    payload.workflowNames.items = ["new"]
    try http.publish(payload, target: "workflow-names", args: ["/repo/a"])
    try await eventually { model.workflowNames == ["new"] }
    XCTAssertEqual(state.workflows, saved)
    state.subscribe(model)
    try await eventually { state.workflows.items.isEmpty }
    state.unsubscribe(model)
    await model.stop()
  }

  @MainActor func test_対象の切替_購読とエディタにworktreeを渡し信用はリポジトリに記録する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let state = WorkflowsSettingsState()
    state.worktree = "/repo/a"
    // When
    state.subscribe(model)
    state.selectWorkflow("test", model)
    state.selectFacet("policy", "guide", model)
    await state.openWorkflow("test", model)
    await state.openFacet("guide", model)
    try await model.decideRepositoryTrust("/repo", trusted: false)
    // Then
    try await eventually {
      http.state.withLock { state in
        ["workflows", "diagnostics", "workflow", "facet"].allSatisfy { target in
          state.subscriptions.contains { $0.target == target && $0.args.last == "/repo/a" }
        }
      }
    }
    let workflow = try Releash_Client_V1_OpenWorkflowInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenWorkflowInEditor").last?.message))
    let facet = try Releash_Client_V1_OpenFacetInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenFacetInEditor").last?.message))
    let decision = try Releash_Client_V1_DecideRepositoryTrustRequest(
      serializedBytes: XCTUnwrap(http.requests("DecideRepositoryTrust").last?.message))
    XCTAssertEqual(workflow.worktreePath, "/repo/a")
    XCTAssertEqual(facet.worktreePath, "/repo/a")
    XCTAssertEqual(decision.repoPath, "/repo")
    XCTAssertTrue(decision.hasTrusted)
    XCTAssertFalse(decision.trusted)
    state.unsubscribe(model)
    await model.stop()
  }

  @MainActor func test_外部エディタ_各RPCの引数と認証を送り失敗を保持する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let state = WorkflowsSettingsState()
    // When
    await state.openWorkflow("01_author-spec", model)
    await state.openFacet("guide", model)
    await state.openDirectory(model)
    // Then
    let workflow = try Releash_Client_V1_OpenWorkflowInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenWorkflowInEditor").last?.message))
    XCTAssertEqual(workflow.name, "01_author-spec")
    let facet = try Releash_Client_V1_OpenFacetInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenFacetInEditor").last?.message))
    XCTAssertEqual(facet.path, "guide")
    let directory = try Releash_Client_V1_OpenWorkflowDirectoryInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenWorkflowDirectoryInEditor").last?.message))
    XCTAssertEqual(try directory.serializedData(), Data())
    for method in ["OpenWorkflowInEditor", "OpenFacetInEditor", "OpenWorkflowDirectoryInEditor"] {
      XCTAssertEqual(http.requests(method).last?.headers["authorization"], ["Bearer operator-test"])
      // When
      http.state.withLock { $0.failedMethod = method }
      switch method {
      case "OpenWorkflowInEditor": await state.openWorkflow("01_author-spec", model)
      case "OpenFacetInEditor": await state.openFacet("coding", model)
      default: await state.openDirectory(model)
      }
      // Then
      XCTAssertEqual(model.failure, "\(method) failed")
      XCTAssertTrue(state.saving.isEmpty)
    }
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    await state.openDirectory(model)
    // Then
    XCTAssertNil(model.failure)
    await model.stop()
    let disconnected = AppModel()
    await state.openDirectory(disconnected)
    XCTAssertEqual(disconnected.failure, "サーバに接続されていません")
  }
}
