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
    state.selectPromptKind("system", model)
    // Then
    let (_, observedSubscriptions) = try await eventually(
      {
        (
          (
            state.workflows.items.count, state.workflow?.value.name, state.prompts.items.count,
            state.diagnostics.items.items.count
          ), http.state.withLock { $0.subscriptions }
        )
      }, until: { $0.0 == (3, "01_author-spec", 4, 4) })
    let targets = ["workflows", "workflow", "prompts", "diagnostics"]
    let subscriptions = observedSubscriptions.filter { targets.contains($0.target) }
    XCTAssertEqual(subscriptions.count, 4)
    for subscription in subscriptions {
      XCTAssertEqual(
        subscription.args,
        subscription.target == "workflow"
          ? ["01_author-spec"] : subscription.target == "prompts" ? ["system"] : [])
    }
    // When
    state.selectWorkflow("broken", model)
    state.selectPromptKind("user", model)
    // Then
    try await eventually(
      {
        (state.workflow?.value.diagnostics.first?.code, state.prompts.items.first?.kind)
      }, until: { $0.0 == "WFS001" && $0.1 == "user" })
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workflow.value.name = "broken"
    payload.workflow.value.description_p = "修正済み"
    try http.publish(payload, target: "workflow", args: ["broken"])
    // Then
    try await eventually({ state.workflow?.value.description_p }, until: { $0 == "修正済み" })
    let started = http.state.withLock { storage in
      storage.subscriptions.filter { targets.contains($0.target) }.map(\.subscriptionID)
    }
    // When
    state.unsubscribe(model)
    // Then
    try await eventually(
      {
        http.requests("StopStateSubscription").compactMap {
          try? Releash_Client_V1_StopStateSubscriptionRequest(serializedBytes: $0.message ?? Data())
            .subscriptionID
        }
      }, until: { stopped in started.allSatisfy { stopped.contains($0) } })
    let saved = state.workflows
    payload = .init()
    payload.workflows.items = []
    try http.publish(payload, target: "workflows")
    model.selectWorktree("/repo/a")
    try await eventually(
      { model.workflowNames },
      until: {
        $0 == ["01_author-spec", "broken", "builtin-flow"]
      })
    payload = .init()
    payload.workflowNames.items = ["new"]
    try http.publish(payload, target: "workflow-names", args: ["/repo/a"])
    let (_, observedWorkflows) = try await eventually(
      { (model.workflowNames, state.workflows) }, until: { $0.0 == ["new"] })
    XCTAssertEqual(observedWorkflows, saved)
    state.subscribe(model)
    try await eventually({ state.workflows.items }, until: { $0.isEmpty })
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
    state.selectPrompt("system", "guide", model)
    await state.openWorkflow("test", model)
    await state.openPrompt("guide", model)
    try await model.decideRepositoryTrust("/repo", trusted: false)
    // Then
    let (_, workflowRequests, promptRequests, decisions) = try await eventually(
      {
        (
          http.state.withLock { $0.subscriptions }, http.requests("OpenWorkflowInEditor"),
          http.requests("OpenPromptInEditor"), http.requests("DecideRepositoryTrust")
        )
      },
      until: { snapshot in
        ["workflows", "diagnostics", "workflow", "prompt"].allSatisfy { target in
          snapshot.0.contains { $0.target == target && $0.args.last == "/repo/a" }
        }
      })
    let workflow = try Releash_Client_V1_OpenWorkflowInEditorRequest(
      serializedBytes: XCTUnwrap(workflowRequests.last?.message))
    let prompt = try Releash_Client_V1_OpenPromptInEditorRequest(
      serializedBytes: XCTUnwrap(promptRequests.last?.message))
    let decision = try Releash_Client_V1_DecideRepositoryTrustRequest(
      serializedBytes: XCTUnwrap(decisions.last?.message))
    XCTAssertEqual(workflow.worktreePath, "/repo/a")
    XCTAssertEqual(prompt.worktreePath, "/repo/a")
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
    await state.openPrompt("guide", model)
    await state.openDirectory(model)
    // Then
    let workflow = try Releash_Client_V1_OpenWorkflowInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenWorkflowInEditor").last?.message))
    XCTAssertEqual(workflow.name, "01_author-spec")
    let prompt = try Releash_Client_V1_OpenPromptInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenPromptInEditor").last?.message))
    XCTAssertEqual(prompt.path, "guide")
    let directory = try Releash_Client_V1_OpenWorkflowDirectoryInEditorRequest(
      serializedBytes: XCTUnwrap(http.requests("OpenWorkflowDirectoryInEditor").last?.message))
    XCTAssertEqual(try directory.serializedData(), Data())
    for method in ["OpenWorkflowInEditor", "OpenPromptInEditor", "OpenWorkflowDirectoryInEditor"] {
      XCTAssertEqual(http.requests(method).last?.headers["authorization"], ["Bearer operator-test"])
      // When
      http.state.withLock { $0.failedMethod = method }
      switch method {
      case "OpenWorkflowInEditor": await state.openWorkflow("01_author-spec", model)
      case "OpenPromptInEditor": await state.openPrompt("coding", model)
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
