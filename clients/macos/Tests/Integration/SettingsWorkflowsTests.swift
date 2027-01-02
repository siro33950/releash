import SwiftUI
import XCTest

@testable import Releash

final class SettingsWorkflowsTests: IntegrationTestCase {
  @MainActor func test_Workflows一覧_名前と印を表示し購読更新に追従する() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model), size: NSSize(width: 1024, height: 800))
    defer { host.close() }
    // When
    try await host.press("Workflows")
    // Then
    try await eventuallyView(host) {
      host.element("settings-workflow-01_author-spec")?.label
        == "01_author-spec, user, 01_author-spec.lua, 実行中, error: 1"
        && host.element("settings-workflow-builtin-flow")?.label
          == "builtin-flow, builtin, builtin-flow.yml"
        && host.element("settings-workflow-broken")?.label == "broken, user, broken.yml, error: 1"
        && host.element("error: 0") != nil
        && host.element("info: 0") != nil
    }
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workflows = http.state.withLock { $0.workflows }
    payload.workflows.items[1].description_p = "一覧の更新"
    payload.workflows.items[1].origin = .builtin
    try http.publish(payload, target: "workflows")
    payload = .init()
    payload.diagnostics = http.state.withLock { $0.diagnostics }
    payload.diagnostics.workflows[1].origin = .builtin
    payload.diagnostics.workflows[1].summary.errorCount = 7
    try http.publish(payload, target: "diagnostics")
    // Then
    try await eventuallyView(host) {
      host.element("settings-workflow-01_author-spec")?.label
        == "01_author-spec, builtin, 01_author-spec.lua, 実行中, error: 7"
    }
    // When
    http.state.withLock { $0.failedMethod = "OpenWorkflowDirectoryInEditor" }
    try await host.press("settings-open-workflows-directory")
    // Then
    try await eventuallyView(host) {
      host.texts().contains("OpenWorkflowDirectoryInEditor failed")
        && host.element("snackbar") != nil
    }
    model.connected = false
    try await eventuallyView(host) {
      host.element("settings-open-workflows-directory")?.enabled == false
    }
    await model.stop()
  }

  @MainActor func test_重複した定義_両方のファイルを示し外部編集の失敗を受け取る() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { state in
      let summary = Releash_Client_V1_WorkflowSummaryDto.with {
        $0.name = "01_author-spec"
        $0.origin = .user
        $0.duplicated = true
        $0.description_p = ""
        $0.isRunning = false
        $0.files = ["01_author-spec.lua", "01_author-spec.yml"].map { path in
          .with {
            $0.origin = .user
            $0.path = path
          }
        }
      }
      let broken = Releash_Client_V1_WorkflowSummaryDto.with {
        $0.name = "broken"
        $0.origin = .user
        $0.description_p = ""
        $0.isRunning = false
        $0.sourceFormat.value = .yaml
        $0.files = [
          .with {
            $0.origin = .user
            $0.path = "broken.yml"
          }
        ]
      }
      state.workflows.items = [summary, broken]
      let diagnostics: [Releash_Client_V1_DiagnosticItem] = summary.files.map { file in
        .with {
          $0.code = "WFS006"
          $0.severity.value = .error
          $0.stage.value = .parseShape
          $0.workflowName = summary.name
          $0.file = file
          $0.field = "name"
          $0.message = "workflow name '\(summary.name)' is duplicated"
        }
      }
      state.workflowDetails[summary.name] = .with {
        $0.value.name = summary.name
        $0.value.origin = summary.origin
        $0.value.canOpenInEditor = false
        $0.value.duplicated = summary.duplicated
        $0.value.description_p = summary.description_p
        $0.value.nodes.items = []
        $0.value.files = summary.files
        $0.value.diagnostics = diagnostics
      }
      let counts = Releash_Client_V1_DiagnosticSummary.with {
        $0.errorCount = 2
        $0.infoCount = 0
      }
      state.diagnostics.items.items = diagnostics
      state.diagnostics.items.items.append(
        .with {
          $0.code = "WFS001"
          $0.severity.value = .error
          $0.stage.value = .parseShape
          $0.workflowName = broken.name
          $0.file = broken.files[0]
          $0.message = "ワークフロー 'broken' の読み込みに失敗: Permission denied (os error 13)"
        })
      state.diagnostics.total.errorCount = 3
      state.diagnostics.total.infoCount = 0
      state.diagnostics.workflows = [
        .with {
          $0.name = summary.name
          $0.origin = summary.origin
          $0.files = summary.files
          $0.summary = counts
        },
        .with {
          $0.name = broken.name
          $0.origin = broken.origin
          $0.files = broken.files
          $0.summary.errorCount = 1
          $0.summary.infoCount = 0
        },
      ]
      state.failedMethod = "OpenWorkflowInEditor"
    }
    let model = try await testModel(http)
    addTeardownBlock { @MainActor in
      await model.stop()
    }
    // When
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(host) {
      guard let label = host.element("settings-workflow-01_author-spec")?.label else {
        return false
      }
      return label.contains("error: 2") && label.contains("名前が重複")
        && label.contains("01_author-spec.lua") && label.contains("01_author-spec.yml")
    }
    try await eventuallyView(host) {
      host.element("error: 3") != nil && host.element("info: 0") != nil
    }
    // When
    try await host.press("settings-workflow-01_author-spec")
    // Then
    try await eventuallyView(host) {
      let texts = host.texts()
      return texts.contains("名前が重複")
        && texts.contains {
          $0.contains("01_author-spec.lua") && $0.contains("01_author-spec.yml")
        } && texts.filter { $0 == "WFS006 / error / parse_shape" }.count == 2
        && texts.contains("user / 01_author-spec.lua")
        && texts.contains("user / 01_author-spec.yml")
        && !texts.contains("利用者の定義") && host.element("settings-workflow-node-review") == nil
        && host.element("settings-open-workflow-in-editor") == nil
    }
    // When
    var update = Releash_Client_V1_StatePayload()
    update.workflow.value.name = "01_author-spec"
    update.workflow.value.origin = .user
    update.workflow.value.files = [
      .with {
        $0.origin = .user
        $0.path = "01_author-spec.yml"
      }
    ]
    update.workflow.value.canOpenInEditor = true
    try http.publish(update, target: "workflow", args: ["01_author-spec"])
    try await host.press("settings-open-workflow-in-editor")
    // Then
    try await eventually({ model.failure }, until: { $0 == "OpenWorkflowInEditor failed" })
  }

  @MainActor func test_形式のない定義_重複していなければ一覧と詳細に重複を表示しない() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    http.state.withLock { state in
      state.workflows.items[1].clearSourceFormat()
      state.workflowDetails["01_author-spec"]?.value.clearSourceFormat()
    }
    let model = try await testModel(http)
    addTeardownBlock { @MainActor in
      await model.stop()
    }
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    // When
    try await eventuallyView(host) {
      host.element("settings-workflow-01_author-spec")?.label.contains("名前が重複") == false
    }
    // When
    try await host.press("settings-workflow-01_author-spec")
    // Then
    try await eventuallyView(host) {
      host.element("settings-diagnostic-WFE001") != nil
        && !host.texts().contains("名前が重複")
    }
  }

  @MainActor func test_定義詳細_同名でも出所かファイルが違う診断は表示しない() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    http.state.withLock { state in
      var hidden = state.diagnostics.items.items[0]
      hidden.code = "WFS006"
      hidden.file.origin = .builtin
      state.diagnostics.items.items.append(hidden)
      var other = state.diagnostics.items.items[0]
      other.code = "WFS002"
      other.file.path = "01_author-spec.yml"
      state.diagnostics.items.items.append(other)
    }
    let model = try await testModel(http)
    addTeardownBlock { @MainActor in
      await model.stop()
    }
    let state = WorkflowsSettingsState()
    let host = await ViewHarness(WorkflowsSettingsView(model: model, state: state))
    defer { host.close() }
    try await eventually(
      { Set(state.diagnostics.items.items.map(\.code)) },
      until: { $0.isSuperset(of: ["WFS006", "WFS002"]) })
    try await eventuallyView(host) { host.element("settings-workflow-01_author-spec") != nil }
    // When
    try await host.press("settings-workflow-01_author-spec")
    // Then
    try await eventuallyView(host) {
      host.element("settings-diagnostic-WFE001") != nil
        && host.element("settings-diagnostic-WFS006") == nil
        && host.element("settings-diagnostic-WFS002") == nil
    }
  }

  @MainActor func test_定義詳細_Nodeの内容と診断を表示し購読更新とPromptへの往復に追従する() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-workflow-01_author-spec") != nil }
    // When
    try await host.press("settings-workflow-01_author-spec")
    // Then
    try await eventuallyView(host) {
      host.element("settings-workflow-node-review") != nil
        && host.element("settings-diagnostic-WFE001") != nil
        && ["利用者の定義", "WFE001 / error / parse_shape", "01_author-spec.lua:2:3–4:5", "定義のエラー"]
          .allSatisfy { host.texts().contains($0) }
        && host.element("settings-diagnostic-WFI000") == nil
        && host.element("settings-open-workflow-in-editor") != nil
    }
    // When
    try await host.press("settings-workflow-node-review")
    // Then
    try await eventuallyView(host) {
      let texts = host.texts()
      return [
        "test-model", "codex", "read-only", "system: coding", "user: guide",
        "user: implement",
        "report", "source", "ReviewInput",
      ].allSatisfy { texts.contains($0) }
    }
    for (name, text) in [("check", "echo checked"), ("parallel", "worker"), ("serial", "first")] {
      try await host.press("settings-workflow-node-\(name)")
      try await eventuallyView(host) {
        host.texts().contains(text)
      }
    }
    let childLabels = host.texts().filter { !$0.isEmpty }
    for label in ["first.approval", "worker.isolated"] {
      let index = try XCTUnwrap(childLabels.firstIndex(of: label))
      XCTAssertEqual(childLabels.dropFirst(index + 1).first, "true", label)
    }
    XCTAssertFalse(childLabels.contains("worker.approval"))
    XCTAssertFalse(childLabels.contains("first.isolated"))
    // When
    http.state.withLock { $0.failedMethod = "OpenWorkflowInEditor" }
    try await host.press("settings-open-workflow-in-editor")
    // Then
    try await eventually({ model.failure }, until: { $0 == "OpenWorkflowInEditor failed" })
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workflow = try XCTUnwrap(http.state.withLock { $0.workflowDetails["01_author-spec"] })
    payload.workflow.value.description_p = "詳細の更新"
    payload.workflow.value.origin = .builtin
    payload.workflow.value.canOpenInEditor = false
    payload.workflow.value.files[0].origin = .builtin
    payload.workflow.value.diagnostics[0].file.origin = .builtin
    payload.workflow.value.diagnostics[0].message = "診断の更新"
    payload.workflow.value.diagnostics[0].stage.value = .UNRECOGNIZED(99)
    try http.publish(payload, target: "workflow", args: ["01_author-spec"])
    // Then
    try await eventuallyView(host) {
      host.texts().contains("詳細の更新") && host.texts().contains("診断の更新")
        && host.texts().contains("WFE001 / error / 99")
        && host.element("settings-open-workflow-in-editor") == nil
    }
    // When
    try await host.press("system: coding")
    // Then
    try await eventuallyView(
      host,
      reading: {
        http.state.withLock { $0.subscriptions.map { (target: $0.target, args: $0.args) } }
      },
      until: { observed in
        host.element("settings-prompt-usage-01_author-spec-review") != nil
          && host.texts().contains("共有Promptの説明")
          && host.element("settings-prompt-usage-builtin-flow-review") != nil
          && host.element("settings-diagnostic-WFE003") != nil
          && host.element("settings-diagnostic-WFE001") == nil
          && host.element("settings-open-prompt-in-editor") != nil
          && observed.contains(where: { $0.target == "prompt" && $0.args == ["system", "coding"] })
      })
    // When
    http.state.withLock { $0.failedMethod = "OpenPromptInEditor" }
    try await host.press("settings-open-prompt-in-editor")
    // Then
    try await eventually({ model.failure }, until: { $0 == "OpenPromptInEditor failed" })
    // When
    payload = .init()
    payload.prompt = try XCTUnwrap(http.state.withLock { $0.promptDetails[["system", "coding"]] })
    payload.prompt.value.content = "Promptの更新"
    payload.prompt.value.origin = .builtin
    payload.prompt.value.canOpenInEditor = false
    try http.publish(payload, target: "prompt", args: ["system", "coding"])
    // Then
    try await eventuallyView(host) {
      host.texts().contains("Promptの更新") && host.element("settings-open-prompt-in-editor") == nil
    }
    // When
    try await host.press("settings-prompt-usage-builtin-flow-review")
    // Then
    try await eventuallyView(host) {
      host.element("settings-workflow-node-review") != nil
        && host.texts().contains("組み込みの定義")
        && host.texts().contains("組み込みの情報")
        && host.element("settings-open-workflow-in-editor") == nil
    }
    await model.stop()
  }

  @MainActor func test_詳細間の移動後_戻るボタンで一覧に戻る() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-workflow-01_author-spec") != nil }
    // When
    try await host.press("settings-workflow-01_author-spec")
    try await eventuallyView(host) { host.element("settings-workflow-node-review") != nil }
    try await host.press("settings-workflow-node-review")
    try await eventuallyView(host) { host.element("system: coding") != nil }
    try await host.press("system: coding")
    try await eventuallyView(host) {
      host.element("settings-prompt-usage-01_author-spec-review") != nil
    }
    try await host.press("戻る")
    // Then
    try await eventuallyView(host) { host.element("settings-workflow-01_author-spec") != nil }
    // When
    try await host.press("Prompts")
    try await eventuallyView(host) { host.element("settings-prompt-system-coding") != nil }
    try await host.press("settings-prompt-system-coding")
    try await eventuallyView(host) {
      host.element("settings-prompt-usage-01_author-spec-review") != nil
    }
    try await host.press("settings-prompt-usage-01_author-spec-review")
    try await eventuallyView(host) { host.element("settings-workflow-node-review") != nil }
    try await host.press("戻る")
    // Then
    try await eventuallyView(host) { host.element("settings-prompt-system-coding") != nil }
    await model.stop()
  }

  @MainActor func test_読めない利用者定義_診断と編集操作を表示しnodeは表示しない() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-workflow-broken") != nil }
    // When
    try await host.press("settings-workflow-broken")
    // Then
    try await eventuallyView(host) {
      let texts = host.texts()
      return host.element("settings-diagnostic-WFS001") != nil
        && [
          "WFS001 / error / parse_shape", "user / broken.yml",
          "ワークフロー 'broken' の読み込みに失敗: Permission denied (os error 13)",
        ].allSatisfy { texts.contains($0) }
        && host.element("settings-open-workflow-in-editor") != nil
        && host.element("settings-workflow-node-review") == nil
        && !texts.contains(where: { $0.contains("01_author-spec.lua:") })
    }
    await model.stop()
  }

  @MainActor func test_Prompt一覧_種類を切り替え各欄と件数を表示しbuiltinには編集操作がない() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    let model = try await testModel(http)
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-workflows-mode") != nil }
    // When
    try await host.press("Prompts")
    // Then
    try await eventuallyView(host) {
      host.element("settings-prompt-system-coding")?.label == "coding, system, user, error: 3"
        && host.element("settings-prompt-system-builtin-prompt")?.label
          == "builtin-prompt, system, builtin"
    }
    for kind in ["user", "system"] {
      // When
      try await host.press(kind)
      // Then
      try await eventuallyView(host) { host.element("settings-prompt-\(kind)-coding") != nil }
    }
    // When
    try await host.press("settings-prompt-system-builtin-prompt")
    // Then
    try await eventuallyView(host) {
      host.texts().contains("組み込みPrompt") && host.element("settings-prompt-kind") == nil
        && host.element("settings-open-prompt-in-editor") == nil
    }
    await model.stop()
  }

  @MainActor func test_リポジトリの層がないか信用を決定済みなら確認を出さない() async throws {
    for use in [Releash_Client_V1_RepositoryLayerUse.absent, .declined, .read] {
      // Given
      let http = TestHTTPClient()
      testWorkflowSettings(http)
      http.state.withLock { state in
        state.repositories = [
          .with {
            $0.path = "/repo"
            $0.worktrees.items = [.with { $0.path = "/wt" }]
          }
        ]
        state.repositoryLayers["/wt"] = .with {
          $0.repositoryPath = "/repo"
          $0.use = use
        }
      }
      let model = try await testModel(http)
      let host = await ViewHarness(WorkflowsSettingsView(model: model))
      defer { host.close() }
      try await eventually({ model.repositories }, until: { !$0.isEmpty })
      let sheet = XCTNSNotificationExpectation(
        name: NSWindow.willBeginSheetNotification, object: host.window)
      sheet.isInverted = true
      // When
      try await host.menu("settings-workflows-worktree", selection: ["/wt"])
      try await eventually(
        { http.state.withLock { $0.subscriptions } },
        until: { snapshot in
          snapshot.contains { $0.target == "repository-layer" && $0.args == ["/wt"] }
        })
      // Then
      let result = await XCTWaiter.fulfillment(of: [sheet], timeout: 0.3)
      XCTAssertEqual(result, .completed, "\(use)")
      XCTAssertNil(host.window.attachedSheet)
      await model.stop()
    }
  }

  @MainActor func test_作業ツリー選択で購読を切り替え未決定のときだけ信用を尋ねる() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    http.state.withLock { state in
      state.repositories = [
        .with {
          $0.path = "/repo"
          $0.worktrees.items = [.with { $0.path = "/wt" }]
        }
      ]
      state.repositoryLayers["/wt"] = .with {
        $0.repositoryPath = "/repo"
        $0.use = .awaitingDecision
      }
    }
    let model = try await testModel(http)
    addTeardownBlock { @MainActor in await model.stop() }
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    let (_, initialSheet) = try await eventually(
      { (model.repositories, host.window.attachedSheet) }, until: { !$0.0.isEmpty })
    XCTAssertNil(initialSheet)
    // When
    try await host.menu("settings-workflows-worktree", selection: ["/wt"])
    // Then
    try await eventuallyView(host) { host.window.attachedSheet != nil }
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        ["diagnostics", "workflows"].allSatisfy { name in
          snapshot.contains { $0.target == name && $0.args == ["/wt"] }
        }
      })
    try await host.pressAlertButton("信用しない")
    let decisionRequests = try await eventually(
      { http.requests("DecideRepositoryTrust") },
      until: {
        !$0.isEmpty
      })
    let decision = try Releash_Client_V1_DecideRepositoryTrustRequest(
      serializedBytes: XCTUnwrap(decisionRequests.last?.message))
    XCTAssertEqual(decision.repoPath, "/repo")
    XCTAssertFalse(decision.trusted)
    var payload = Releash_Client_V1_StatePayload()
    payload.repositoryLayer.repositoryPath = "/repo"
    payload.repositoryLayer.use = .declined
    try http.publish(payload, target: "repository-layer", args: ["/wt"])
    try await host.menu("settings-workflows-worktree", selection: ["選択なし"])
    let (_, reopenedSheet) = try await eventually(
      { (http.state.withLock { $0.subscriptions }, host.window.attachedSheet) },
      until: { snapshot in
        snapshot.0.filter { $0.target == "workflows" && $0.args.isEmpty }.count == 2
      })
    XCTAssertNil(reopenedSheet)
  }

  @MainActor func test_優先された定義とPromptを示し一覧の切替で購読を止める() async throws {
    // Given
    let http = TestHTTPClient()
    testWorkflowSettings(http)
    http.state.withLock { state in
      state.workflows.items[0].hiddenBy = [
        .with {
          $0.origin = .user
          $0.path = "builtin-flow.lua"
        }
      ]
      state.prompts["system"]?.items[1].hiddenFiles = [
        .with {
          $0.origin = .builtin
          $0.path = "coding"
        }
      ]
    }
    let model = try await testModel(http)
    addTeardownBlock { @MainActor in
      await model.stop()
    }
    let host = await ViewHarness(WorkflowsSettingsView(model: model))
    defer { host.close() }
    // When
    try await eventuallyView(
      host,
      reading: {
        http.state.withLock { $0.subscriptions.map { (target: $0.target, args: $0.args) } }
      },
      until: { observed in
        guard let row = host.element("settings-workflow-builtin-flow") else { return false }
        return row.label.contains("優先: user の builtin-flow.lua") && !row.enabled
          && !observed.contains(where: { $0.target == "prompts" })
      })
    // When
    try await host.press("Prompts")
    // Then
    try await eventuallyView(host) {
      host.element("settings-prompt-system-coding")?.label.contains("builtin の coding より優先") == true
    }
    let id = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.first { $0.target == "prompts" }?.subscriptionID })
    // When
    try await host.press("定義")
    // Then
    try await eventually(
      { http.requests("StopStateSubscription") },
      until: { observed in
        observed.contains {
          (try? Releash_Client_V1_StopStateSubscriptionRequest(
            serializedBytes: $0.message ?? Data()
          )
          .subscriptionID) == id
        }
      })
  }
}
