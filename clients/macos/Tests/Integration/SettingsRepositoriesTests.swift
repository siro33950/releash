import AppKit
import ApplicationServices
import Connect
import SwiftUI
import XCTest

@testable import Releash

final class SettingsRepositoriesTests: IntegrationTestCase {
  @MainActor func test_Notion初回購読待ち_無効中は接続せず復元後の入力で成功したLabelsを保持する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.deferredInitialTargets = ["notion-config"]
      $0.deferNotionValidation = true
    }
    let model = try await testModel(http)
    let state = RepositorySettingsState(path: "/repo")
    let host = await ViewHarness(RepositorySettingsView(model: model, state: state))
    defer { host.close() }
    try await eventuallyView(
      host,
      reading: {
        http.state.withLock { $0.subscriptions.map { (target: $0.target, args: $0.args) } }
      },
      until: { observed in
        host.element("settings-notion-validate")?.enabled == false
          && observed.contains(where: { $0.target == "notion-config" })
      })
    // When
    try await host.press("settings-notion-validate", enabled: false)
    var payload = Releash_Client_V1_StatePayload()
    payload.notionConfig.value.apiToken = "saved-token"
    payload.notionConfig.value.databaseID = "saved-database"
    try http.publish(payload, target: "notion-config", args: ["/repo"])
    // Then
    try await eventuallyView(
      host,
      reading: {
        (count: http.requests("ValidateNotionConfig").count, validation: state.validation)
      },
      until: {
        observed in
        host.element("settings-notion-database")?.value == "saved-database"
          && host.element("settings-notion-validate")?.enabled == true
          && observed.count == 0
          && observed.validation == nil
          && host.element("保存済みです。接続テストでpropertyを選択できます") != nil
          && host.element("settings-notion-label-Status") == nil
      })
    // When
    try await host.press("settings-notion-validate")
    let (pending, validations) = try await eventually(
      {
        (http.state.withLock { $0.pendingNotionValidation }, http.requests("ValidateNotionConfig"))
      }, until: { $0.0 != nil })
    let request = try Releash_Client_V1_ValidateNotionConfigRequest(
      serializedBytes: XCTUnwrap(validations.last?.message))
    XCTAssertEqual(request.apiToken, "saved-token")
    XCTAssertEqual(request.databaseID, "saved-database")
    let result = Releash_Client_V1_ValidateNotionConfigResponse.with {
      $0.status.value = .configured
      $0.properties.items = [
        .with {
          $0.name = "Name"
          $0.propertyType = "title"
        },
        .with {
          $0.name = "Status"
          $0.propertyType = "status"
        },
      ]
    }
    let completion = try XCTUnwrap(pending)
    completion(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]],
        message: try result.serializedData(), trailers: [:], error: nil,
        tracingInfo: .init(httpStatus: 200)))
    // Then
    try await eventuallyView(
      host,
      reading: {
        (
          count: http.requests("ValidateNotionConfig").count, notSaving: state.saving.isEmpty,
          validation: state.validation, tokenMatches: state.apiToken == request.apiToken,
          databaseID: state.databaseID
        )
      },
      until: { observed in
        observed.validation == result && observed.notSaving
          && host.element("settings-notion-label-Name")?.enabled == true
          && host.element("settings-notion-label-Status")?.enabled == true
          && observed.count == 1
          && observed.tokenMatches
          && observed.databaseID == request.databaseID
          && host.element("settings-notion-label-Name")?.role == kAXCheckBoxRole
          && host.element("settings-notion-label-Status")?.role == kAXCheckBoxRole
          && host.element("接続に成功しました") != nil
      })
    // When
    payload.notionConfig.value.propertyMapping.title = "Name"
    try http.publish(payload, target: "notion-config", args: ["/repo"])
    // Then
    try await eventuallyView(
      host, reading: { (title: state.mapping.title, validation: state.validation) },
      until: { observed in
        observed.title == "Name"
          && host.element("settings-notion-label-Name")?.enabled == true
          && host.element("settings-notion-label-Status")?.enabled == true
          && observed.validation == result
          && host.element("接続に成功しました") != nil
      })
    await model.stop()
  }

  @MainActor func test_Repository選択_購読の一覧から選んだRepositoryの設定を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.repositories = [.with { $0.path = "/first" }, .with { $0.path = "/second" }]
      $0.releashBases["/first"] = .with { $0.value = "main" }
      $0.releashBases["/second"] = .with { $0.value = "develop" }
    }
    let model = try await testModel(http)
    let host = await ViewHarness(RepositoriesSettingsView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(host) {
      host.element("/first") != nil
        && host.element("settings-base-branch") == nil
        && host.element("/second") != nil
    }
    // When
    try await host.press("settings-repository-/second")
    // Then
    try await eventuallyView(host) { host.element("settings-base-branch")?.value == "develop" }
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = [.with { $0.path = "/first" }]
    try http.publish(payload, target: "workspaces")
    // Then
    try await eventuallyView(host) {
      host.element("/second") == nil && host.element("/first") != nil
        && host.element("settings-base-branch") == nil
    }
    // When
    payload.workspaces.repositories.items = []
    try http.publish(payload, target: "workspaces")
    // Then
    try await eventuallyView(host) {
      host.element("settings-repositories") != nil && host.element("/first") == nil
    }
    await model.stop()
  }

  @MainActor func test_Repository削除_確認のキャンセルは保存せず承認後にRPCを呼ぶ() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.repositories = [.with { $0.path = "/repo" }] }
    let model = try await testModel(http)
    let host = await ViewHarness(RepositoriesSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("/repo") != nil }
    try await host.press("settings-repository-/repo")
    try await eventuallyView(host) { host.element("settings-remove-repository") != nil }
    // When
    try await host.press("settings-remove-repository")
    // Then
    XCTAssertTrue(http.requests("RemoveRepoPath").isEmpty)
    // When
    try await eventually({ host.window.sheets }, until: { !$0.isEmpty })
    try await host.pressAlertButton("キャンセル")
    // Then
    XCTAssertTrue(http.requests("RemoveRepoPath").isEmpty)
    // When
    try await eventually({ host.window.sheets }, until: { $0.isEmpty })
    try await eventuallyView(host) {
      host.element("settings-remove-repository")?.actions.contains(kAXPressAction) == true
    }
    try await host.press("settings-remove-repository")
    try await eventually({ host.window.sheets }, until: { !$0.isEmpty })
    try await host.pressAlertButton("削除")
    // Then
    try await eventuallyView(
      host, reading: { http.requests("RemoveRepoPath").count },
      until: { observed in
        observed == 1 && host.element("/repo") != nil
      })
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.workspaces.repositories.items = []
    try http.publish(payload, target: "workspaces")
    // Then
    try await eventuallyView(host) { host.element("/repo") == nil }
    await model.stop()
  }

  @MainActor func test_BaseBranch操作_一覧から選択して自動に戻し拒否の理由を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.releashBases["/repo"] = .with { $0.value = "main" }
      $0.branches["/repo"] = .with {
        $0.items = [.with { $0.name = "main" }, .with { $0.name = "develop" }]
      }
    }
    let model = try await testModel(http)
    let host = await ViewHarness(
      RepositorySettingsView(model: model, state: RepositorySettingsState(path: "/repo")))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-base-branch")?.enabled == true }
    // When
    http.state.withLock { $0.failedMethod = "SetReleashBase" }
    try await host.menu("settings-base-branch", selecting: "develop") { titles in
      XCTAssertTrue(titles.contains("main"))
      XCTAssertTrue(titles.contains("自動（mainまたはmaster）"))
    }
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        observed == "SetReleashBase failed"
          && host.element("settings-base-branch")?.value == "main"
      })
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await host.menu("settings-base-branch", selecting: "自動（mainまたはmaster）") { _ in }
    try await eventually({ http.requests("SetReleashBase").count }, until: { $0 == 2 })
    var payload = Releash_Client_V1_StatePayload()
    payload.releashBase = .init()
    try http.publish(payload, target: "releash-base", args: ["/repo"])
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.element("settings-base-branch")?.value == "自動（mainまたはmaster）"
          && observed == nil
      })
    await model.stop()
  }

  @MainActor func test_Notion操作_接続成功後だけpropertyを選べて保存失敗時に購読値へ戻る() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.notionConfigs["/repo"] = .with {
        $0.value.apiToken = "saved-token"
        $0.value.databaseID = "saved-database"
        $0.value.propertyMapping.title = "Name"
        $0.value.propertyMapping.branchPrefix = "feat/"
      }
      $0.notionValidation.status.value = .configured
      $0.notionValidation.properties.items = [
        .with {
          $0.name = "Name"
          $0.propertyType = "title"
        },
        .with {
          $0.name = "Status"
          $0.propertyType = "status"
        },
      ]
    }
    let model = try await testModel(http)
    let host = await ViewHarness(
      RepositorySettingsView(model: model, state: RepositorySettingsState(path: "/repo")))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-notion-database")?.value == "saved-database"
        && host.element("settings-notion-save") == nil
    }
    // When
    try await host.press("settings-notion-validate")
    // Then
    try await eventuallyView(host) {
      host.texts().contains("接続に成功しました") && host.element("settings-notion-save") != nil
    }
    // When
    try await host.menu("settings-notion-title", selecting: "Status (status)") { titles in
      XCTAssertTrue(titles.contains("Name (title)"))
    }
    try await eventuallyView(host) {
      host.element("settings-notion-title")?.value == "Status (status)"
    }
    try await eventuallyView(host) { host.element("settings-notion-label-Status") != nil }
    try await host.press("settings-notion-label-Status")
    try await host.menu("settings-notion-branch", selecting: "Name (title)") { _ in }
    try await eventuallyView(host) {
      host.element("settings-notion-branch")?.value == "Name (title)"
    }
    http.state.withLock { $0.failedMethod = "SaveNotionConfig" }
    try await host.press("settings-notion-save")
    // Then
    func saveState() -> (
      failure: String?, title: String?, label: String?, branchName: String?, branchPrefix: String?
    ) {
      let data: Data? = http.requests("SaveNotionConfig").last?.message
      let mapping = data.flatMap {
        try? Releash_Client_V1_SaveNotionConfigRequest(serializedBytes: $0)
      }?.propertyMapping
      return (
        model.failure, mapping?.title, mapping?.labels.items.first?.name, mapping?.branchName,
        mapping?.branchPrefix
      )
    }
    try await eventuallyView(
      host, reading: saveState,
      until: { observed in
        guard observed.title == "Status", observed.label == "Status",
          observed.branchName == "Name", observed.branchPrefix == "feat/"
        else { return false }
        return observed.failure == "SaveNotionConfig failed"
          && host.element("settings-notion-database")?.value == "saved-database"
          && host.element("settings-notion-save") == nil
      })
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await host.press("settings-notion-delete")
    try await eventually({ http.requests("DeleteNotionConfig").count }, until: { $0 == 1 })
    var payload = Releash_Client_V1_StatePayload()
    payload.notionConfig = .init()
    try http.publish(payload, target: "notion-config", args: ["/repo"])
    // Then
    try await eventuallyView(host) {
      host.texts().contains("未設定です")
        && host.element("settings-notion-database")?.value == ""
        && host.element("settings-notion-delete") == nil
    }
    await model.stop()
  }

  @MainActor func test_Settingsのタブ往復_選択と未保存のNotion設定と接続結果を保持する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.repositories = [.with { $0.path = "/first" }, .with { $0.path = "/second" }]
      $0.notionValidation.status.value = .configured
      $0.notionValidation.properties.items = [
        .with {
          $0.name = "Name"
          $0.propertyType = "title"
        }
      ]
    }
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model))
    defer { host.close() }
    try await host.press("Repositories")
    try await eventuallyView(host) { host.element("settings-repository-/second") != nil }
    try await host.press("settings-repository-/second")
    try await eventuallyView(host) { host.element("settings-notion-database")?.enabled == true }
    try await host.focusTextField(index: 0)
    let tokenEditor = try XCTUnwrap(host.window.firstResponder as? NSTextView)
    tokenEditor.selectAll(nil)
    tokenEditor.insertText("draft-token", replacementRange: tokenEditor.selectedRange())
    try await host.focusTextField(index: 1)
    try await host.setTextField("draft-database")
    try await host.press("settings-notion-validate")
    try await eventuallyView(host) { host.element("settings-notion-save") != nil }
    try await host.menu("settings-notion-title", selecting: "Name (title)") { _ in }
    // When
    try await host.press("General")
    try await host.press("Repositories")
    // Then
    try await eventuallyView(
      host, reading: { http.requests("SaveNotionConfig").count },
      until: {
        observed in
        host.element("settings-notion-database")?.value == "draft-database"
          && host.element("接続に成功しました") != nil
          && host.element("settings-notion-title")?.value == "Name (title)"
          && observed == 0
      })
    try await host.press("settings-notion-save")
    let recordedRequests = try await eventually(
      { http.requests("SaveNotionConfig") },
      until: {
        $0.count == 1
      })
    let request = try Releash_Client_V1_SaveNotionConfigRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.repoPath, "/second")
    XCTAssertEqual(request.apiToken, "draft-token")
    XCTAssertEqual(request.databaseID, "draft-database")
    XCTAssertEqual(request.propertyMapping.title, "Name")
    await model.stop()
  }
}
