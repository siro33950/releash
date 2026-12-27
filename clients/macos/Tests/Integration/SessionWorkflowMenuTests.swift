import AppKit
import SwiftProtobuf
import XCTest

@testable import Releash

final class SessionWorkflowMenuTests: IntegrationTestCase {
  @MainActor func test_NodeのWorkflowメニュー_Root配信待ちでは一覧を表示せず無効になる() async throws {
    // Given
    let model = AppModel()
    model.workflowNames = ["pending-flow"]
    model.pendingRoots["/repo/a"] = "pending-root"
    let host = await ViewHarness(SessionWorkflowMenu(model: model, path: "/repo/a"))
    defer { host.close() }
    // When
    try await host.menu(
      "New",
      inspect: { menu in
        // Then
        let workflow = try XCTUnwrap(menu.items.first { $0.title == "Workflow" })
        XCTAssertFalse(workflow.isEnabled)
        XCTAssertNil(workflow.submenu)
      })
  }

  @MainActor func test_Sessionメニュー_provider一覧と選択をpane付きで送る() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    model.providers = [.with { $0.value = .codex }, .with { $0.value = .claude }]
    let pane = try XCTUnwrap(model.panes.controller.allPaneIds.first)
    let host = await ViewHarness(PaneOpenMenu(model: model, pane: pane))
    defer { host.close() }
    for (index, provider) in model.providers.enumerated() {
      // When
      try await host.menu(
        "開く", selection: ["Session", provider.displayName],
        inspect: { menu in
          let submenu = try XCTUnwrap(menu.items.first { $0.title == "Session" }?.submenu)
          submenu.update()
          XCTAssertEqual(submenu.items.map(\.title), model.providers.map(\.displayName))
        })
      // Then
      let recordedRequests = try await eventually(
        { http.requests("CreateAgentSession") },
        until: {
          $0.count == index + 1
        })
      let request = try Releash_Client_V1_CreateAgentSessionRequest(
        serializedBytes: XCTUnwrap(recordedRequests.last?.message))
      XCTAssertEqual(request.provider, provider.wireName)
      XCTAssertEqual(request.worktreePath, "/repo/a")
      XCTAssertEqual(request.paneID, model.panes.paneIdentifier(pane))
    }
    await model.stop()
  }

  @MainActor func test_Terminalメニュー_worktree選択の有無によらず押したpaneに開く() async throws {
    for path in [String?.none, "/repo/a"] {
      // Given
      let model = AppModel()
      model.selectedWorktree = path
      model.layoutLoaded = true
      try model.panes.restore(
        .split(
          id: "split", axis: .horizontal, ratio: 0.5,
          first: .pane(id: "first", tabs: [], active: nil),
          second: .pane(id: "second", tabs: [], active: nil)))
      let first = try XCTUnwrap(model.panes.controller.allPaneIds.first)
      let second = try XCTUnwrap(model.panes.controller.allPaneIds.last)
      model.panes.controller.focusPane(first)
      let host = await ViewHarness(PaneOpenMenu(model: model, pane: second))
      defer { host.close() }
      // When
      try await host.menu(
        "開く", selection: ["Terminal"],
        inspect: { menu in
          XCTAssertEqual(
            menu.items.map(\.title),
            path == nil ? ["Terminal"] : ["Session", "Workflow", "Terminal"])
        })
      // Then
      let (_, empty, kind) = try await eventually(
        {
          let selected = model.panes.controller.selectedTab(inPane: second)
          return (
            model.panes.controller.tabs(inPane: second).count,
            model.panes.controller.tabs(inPane: first).isEmpty,
            selected.flatMap { model.panes.tab($0.id)?.kind }
          )
        }, until: { $0.0 == 1 })
      XCTAssertTrue(empty)
      XCTAssertEqual(kind, .terminal)
    }
  }
}
