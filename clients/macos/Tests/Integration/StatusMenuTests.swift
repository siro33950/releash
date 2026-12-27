import AppKit
import Carbon
import XCTest

@testable import Releash

final class StatusMenuTests: IntegrationTestCase {
  @MainActor func test_メニューバー_設定項目は主メニューの設定コマンドを実行しアプリを前面化する() throws {
    // Given
    let status = StatusMenu(model: AppModel(), statusBar: NSStatusBar()) {}
    var activated = 0
    status.activate = { activated += 1 }
    defer { status.remove() }
    let menu = try XCTUnwrap(status.item.menu)
    let app = try XCTUnwrap(NSApp.mainMenu?.items.first?.submenu)
    let settings = try XCTUnwrap(
      app.items.first { $0.keyEquivalent == "," && $0.keyEquivalentModifierMask == .command })
    let original = (settings.target, settings.action)
    let receiver = SettingsReceiver()
    settings.target = receiver
    settings.action = #selector(SettingsReceiver.open(_:))
    defer { (settings.target, settings.action) = original }
    status.menuNeedsUpdate(menu)
    // When
    menu.performActionForItem(at: try XCTUnwrap(menu.items.firstIndex { $0.title == "設定…" }))
    // Then
    XCTAssertEqual(receiver.opened, 1)
    XCTAssertEqual(activated, 1)
  }

  @MainActor func test_メニューバー_画面が無くても残り項目から画面を復元して選択する() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let loginItem = LoginItemRegistration()
    loginItem.status = { .notRegistered }
    let delegate = WorkspaceWindows(model: model, loginItem: loginItem)
    let presented = PresentedWindows(delegate)
    let event = NSAppleEventDescriptor(
      eventClass: kCoreEventClass, eventID: kAEOpenApplication,
      targetDescriptor: nil, returnID: AEReturnID(kAutoGenerateReturnID),
      transactionID: AETransactionID(kAnyTransactionID))
    event.setParam(
      NSAppleEventDescriptor(enumCode: keyAELaunchedAsLogInItem), forKeyword: keyAEPropData)
    delegate.prepareLaunch(event: event)
    let status = try XCTUnwrap(delegate.statusMenu)
    defer {
      status.remove()
      for window in NSApp.windows where window.delegate === delegate { window.close() }
    }
    let menu = try XCTUnwrap(status.item.menu)
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        snapshot.contains { $0.target == "execution-overview" }
      })
    var payload = Releash_Client_V1_StatePayload()
    payload.executionOverview.status.value = .active
    payload.executionOverview.executions = [
      .with {
        $0.worktreePath = "/repo/linked"
        $0.worktreeName = "linked"
        $0.name = "build"
        $0.status.value = .active
      }
    ]
    try http.publish(payload, target: "execution-overview")
    try await eventually(
      { () -> (String?, [NSMenuItem]) in
        status.menuNeedsUpdate(menu)
        return (status.item.button?.toolTip, menu.items)
      },
      until: { observed in
        observed.0 == "Releash: active"
          && observed.1.first?.representedObject as? String == "/repo/linked"
      })
    // When
    for window in NSApp.windows where window.delegate === delegate { window.close() }
    let shown = presented.windows.count
    // Then
    XCTAssertTrue(status.item.isVisible)
    XCTAssertFalse(delegate.applicationShouldTerminateAfterLastWindowClosed(NSApp))
    // When
    status.menuNeedsUpdate(menu)
    menu.performActionForItem(at: 0)
    // Then
    let window = try XCTUnwrap(NSApp.windows.first { $0.delegate === delegate && $0.isVisible })
    XCTAssertTrue(presented.windows.dropFirst(shown) == [window])
    XCTAssertEqual(model.selectedWorktree, "/repo/linked")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    // When
    menu.performActionForItem(at: 0)
    // Then
    XCTAssertTrue(presented.windows.dropFirst(shown) == [window, window])
    XCTAssertTrue(window.isVisible)
    XCTAssertEqual(NSApp.windows.filter { $0.delegate === delegate && $0.isVisible }.count, 1)
    // When
    window.close()
    let open = try XCTUnwrap(menu.items.firstIndex { $0.title == "開く" })
    menu.performActionForItem(at: open)
    // Then
    let reopened = try XCTUnwrap(
      NSApp.windows.first { $0.delegate === delegate && $0.isVisible })
    XCTAssertTrue(presented.windows.last === reopened)
    XCTAssertTrue(status.item.isVisible)
    await model.stop()
  }
}

@MainActor private final class SettingsReceiver: NSObject {
  var opened = 0
  @objc func open(_ sender: Any?) { opened += 1 }
}
