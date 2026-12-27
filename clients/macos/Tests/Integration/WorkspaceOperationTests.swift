import AppKit
import SwiftUI
import Synchronization
import XCTest

@testable import Releash

final class WorkspaceOperationTests: IntegrationTestCase {
  @MainActor func test_追加_選択したフォルダを登録する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.chooseRepository = { "/repo with spaces" }
    let host = await ViewHarness(SidebarView(model: model, creating: .constant(false)))
    defer { host.close() }
    // When
    try await host.press("Repositoryを追加")
    // Then
    let addRepoPathRequests = try await eventually(
      { http.requests("AddRepoPath") }, until: { !$0.isEmpty })
    let request = try Releash_Client_V1_AddRepoPathRequest(
      serializedBytes: XCTUnwrap(addRepoPathRequests.first?.message))
    XCTAssertEqual(request.path, "/repo with spaces")
    await model.stop()
  }

  private var repository: Releash_Client_V1_WorkspaceRepositoryList {
    .with {
      $0.path = "/repo"
      $0.branches.items = [
        .with {
          $0.name = "topic"
          $0.worktreePath = "/topic"
        }
      ]
    }
  }

  @MainActor func test_サイドバー_折りたたんだグループを保存する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    let host = await ViewHarness(SidebarView(model: model, creating: .constant(false)))
    defer { host.close() }
    try await eventuallyView(host) { host.element("worktree:topic") != nil }
    // When
    try await host.setRowExpanded("repository:/repo", false)
    // Then
    let saveRepositoryGroupStateRequests = try await eventually(
      {
        http.requests("SaveRepositoryGroupState")
      }, until: { !$0.isEmpty })
    let request = try Releash_Client_V1_SaveRepositoryGroupStateRequest(
      serializedBytes: XCTUnwrap(saveRepositoryGroupStateRequests.first?.message))
    XCTAssertEqual(request.repositoryPath, "/repo")
    XCTAssertTrue(request.collapsed)
    await model.stop()
  }

  @MainActor func test_削除_確認したworktreeを削除する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    let host = await ViewHarness(SidebarView(model: model, creating: .constant(false)))
    defer { host.close() }
    // When
    try await host.menu("worktree:topic", selection: ["削除"])
    try await eventually({ host.window.sheets }, until: { !$0.isEmpty })
    try await host.pressAlertButton("削除")
    // Then
    let removeWorktreeRequests = try await eventually(
      { http.requests("RemoveWorktree") },
      until: {
        !$0.isEmpty
      })
    let request = try Releash_Client_V1_RemoveWorktreeRequest(
      serializedBytes: XCTUnwrap(removeWorktreeRequests.first?.message))
    XCTAssertEqual(request.repoPath, "/repo")
    XCTAssertEqual(request.worktreePath, "/topic")
    XCTAssertFalse(request.force)
    await model.stop()
  }

  @MainActor func test_サーバ_フッターから停止する() async throws {
    // Given
    let http = TestHTTPClient()
    let stopped = Mutex(false)
    let model = try await testModel(http) { stopped.withLock { $0 = true } }
    let host = await ViewHarness(FooterView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("footer-server")?.enabled == true }
    // When
    try await host.menu("footer-server", selection: ["サーバを停止"])
    // Then
    try await eventuallyView(
      host, reading: { stopped.withLock { $0 } },
      until: { $0 && host.element("footer-server") == nil })
  }

  @MainActor func test_外部エディタ_選択したアプリのパスを保存する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.externalEditor.editors.items = [
        .with {
          $0.name = "Code"
          $0.path = "/Applications/Code.app"
        }
      ]
    }
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model))
    defer { host.close() }
    // When
    try await eventuallyView(host) { host.element("settings-external-editor")?.enabled == true }
    try await host.menu("settings-external-editor", selecting: "Code") { _ in }
    // Then
    let updateExternalEditorRequests = try await eventually(
      {
        http.requests("UpdateExternalEditor")
      }, until: { !$0.isEmpty })
    let request = try Releash_Client_V1_UpdateExternalEditorRequest(
      serializedBytes: XCTUnwrap(updateExternalEditorRequests.first?.message))
    XCTAssertEqual(request.editor, "/Applications/Code.app")
    await model.stop()
  }

  @MainActor func test_端末_タブを閉じるとその端末を停止する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    let host = await ViewHarness(WorkspacePaneView(model: model))
    defer { host.close() }
    try await host.menu("開く", selection: ["Terminal"])
    let id = try XCTUnwrap(model.panes.layout().tabs.first?.id)
    try await eventually(
      { model.terminal(path: "/repo", id: id).hasForegroundProcess },
      until: {
        $0 == false
      })
    // When
    let tabs = try XCTUnwrap(NSApp.mainMenu?.item(withTitle: "タブ")?.submenu)
    tabs.update()
    XCTAssertNotNil(tabs.item(withTitle: "タブを閉じる"))
    let commands = await ViewHarness(Menu("タブ") { TabCommands(model: model) })
    defer { commands.close() }
    try await commands.menu("タブ", selection: ["タブを閉じる"])
    // Then
    let (killRequests, _) = try await eventually(
      { (http.requests("KillTerminalSurface"), model.panes.controller.allTabIds) },
      until: { !$0.0.isEmpty && $0.1.isEmpty })
    let request = try Releash_Client_V1_KillTerminalSurfaceRequest(
      serializedBytes: XCTUnwrap(killRequests.first?.message))
    XCTAssertEqual(request.owner.workspaceTerminal.terminalID, id)
    XCTAssertEqual(request.owner.workspaceTerminal.workspacePath, "/repo")
    await model.stop()
  }
}
