import AppKit
import Carbon
import Connect
import ServiceManagement
import XCTest

@testable import Releash

final class WorkspaceWindowsTests: IntegrationTestCase {
  @MainActor func test_起動_ログイン起動と初回設定に応じてウィンドウを表示する() async throws {
    for login in [false, true] {
      for autoLaunch in [false, true] {
        for minimized in [false, true] {
          // Given
          let http = TestHTTPClient()
          http.state.withLock {
            $0.desktopSettings.autoLaunch = autoLaunch
            $0.desktopSettings.startMinimized = minimized
            $0.loginRegistration.status = .readOnly
          }
          let model = try await testModel(http)
          let item = LoginItemRegistration()
          var unregistered = 0
          item.status = { .enabled }
          item.unregister = { unregistered += 1 }
          item.register = { XCTFail("登録できない場所で登録しました") }
          let delegate = WorkspaceWindows(model: model, loginItem: item)
          let presented = PresentedWindows(delegate)
          // When
          delegate.prepareLaunch(event: login ? loginEvent() : nil)
          try await eventually(
            {
              autoLaunch ? http.requests("CheckLoginRegistration").count : unregistered
            }, until: { $0 == 1 })
          // Then
          let hidden = login && autoLaunch && minimized
          try await eventually(
            { (self.windows(delegate), presented.windows.count) },
            until: {
              $0.0.count == (hidden ? 0 : 1) && $0.0.allSatisfy(\.isVisible)
                && $0.1 == (hidden ? 0 : 1)
            })
          // When
          var payload = Releash_Client_V1_StatePayload()
          payload.desktopSettings.autoLaunch = !autoLaunch
          payload.desktopSettings.startMinimized = !minimized
          try http.publish(payload, target: "desktop-settings")
          let (_, observedDelegate, presentedCount, installEmpty) = try await eventually(
            {
              (
                autoLaunch ? unregistered : http.requests("CheckLoginRegistration").count,
                windows(delegate).count, presented.windows.count,
                http.requests("InstallCli").isEmpty
              )
            }, until: { $0.0 == 1 })
          XCTAssertEqual(observedDelegate, hidden ? 0 : 1)
          XCTAssertEqual(presentedCount, hidden ? 0 : 1)
          XCTAssertTrue(installEmpty)
          for window in windows(delegate) { window.close() }
          await model.stop()
        }
      }
    }
  }

  @MainActor func test_ログイン起動_接続失敗で画面を表示し明示の再表示後は画面を増やさない() async throws {
    // Given
    let http = TestHTTPClient()
    let model = AppModel(
      cli: CLI(
        executable: URL(fileURLWithPath: "/test/releash"),
        run: { _, _ in throw CLIFailure(message: "connection failed") }),
      httpClient: http)
    let item = LoginItemRegistration()
    item.status = { .notRegistered }
    let delegate = WorkspaceWindows(model: model, loginItem: item)
    let presented = PresentedWindows(delegate)
    defer { for window in windows(delegate) { window.close() } }
    // When
    delegate.prepareLaunch(event: loginEvent())
    await delegate.start()
    // Then
    XCTAssertNotNil(model.connectionFailure)
    XCTAssertEqual(windows(delegate).count, 1)
    let original = try XCTUnwrap(windows(delegate).first)
    XCTAssertTrue(original.isVisible)
    XCTAssertTrue(presented.windows == [original])
    XCTAssertTrue(http.requests("InstallCli").isEmpty)
    // When
    XCTAssertFalse(delegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false))
    // Then
    XCTAssertEqual(windows(delegate).count, 1)
    XCTAssertTrue(windows(delegate).first === original)
    XCTAssertTrue(presented.windows == [original, original])
    XCTAssertTrue(windows(delegate)[0].isVisible)
    XCTAssertTrue(http.requests("OpenStateStream").isEmpty)
    await model.stop()
  }

  @MainActor func test_再起動要求_既存画面を復元し最後の画面を閉じても終了しない() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let item = LoginItemRegistration()
    item.status = { .notRegistered }
    let delegate = WorkspaceWindows(model: model, loginItem: item)
    let presented = PresentedWindows(delegate)
    delegate.prepareLaunch(event: nil)
    defer { for window in windows(delegate) { window.close() } }
    let original = try XCTUnwrap(windows(delegate).first)
    let streams = http.requests("OpenStateStream").count
    // When
    XCTAssertFalse(delegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false))
    // Then
    XCTAssertEqual(windows(delegate).count, 1)
    XCTAssertTrue(windows(delegate).first === original)
    XCTAssertTrue(presented.windows == [original, original])
    XCTAssertTrue(original.isVisible)
    // When
    original.close()
    // Then
    XCTAssertFalse(original.isVisible)
    XCTAssertFalse(original.isMiniaturized)
    XCTAssertTrue(windows(delegate).isEmpty)
    XCTAssertFalse(delegate.applicationShouldTerminateAfterLastWindowClosed(NSApp))
    XCTAssertTrue(model.connected)
    // When
    delegate.showWindow()
    // Then
    XCTAssertEqual(windows(delegate).count, 1)
    XCTAssertFalse(windows(delegate).first === original)
    XCTAssertTrue(presented.windows.last === windows(delegate).first)
    XCTAssertEqual(http.requests("OpenStateStream").count, streams)
    XCTAssertEqual(delegate.applicationShouldTerminate(NSApp), .terminateNow)
    XCTAssertTrue(model.connected)
    XCTAssertTrue(http.requests("InstallCli").isEmpty)
    await model.stop()
  }

  @MainActor func test_ログイン起動_設定受信前に明示で開いた画面を重複して開かない() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let item = LoginItemRegistration()
    item.status = { .enabled }
    var synchronized = false
    item.unregister = { synchronized = true }
    let delegate = WorkspaceWindows(model: model, loginItem: item)
    let presented = PresentedWindows(delegate)
    defer { for window in windows(delegate) { window.close() } }
    delegate.prepareLaunch(event: loginEvent())
    XCTAssertTrue(windows(delegate).isEmpty)
    // When
    delegate.showWindow()
    let original = try XCTUnwrap(windows(delegate).first)
    let (_, observedDelegate, sameWindow, presentedOriginal) = try await eventually(
      {
        (
          synchronized, windows(delegate).count, windows(delegate).first === original,
          presented.windows == [original]
        )
      }, until: { $0.0 })
    XCTAssertEqual(observedDelegate, 1)
    XCTAssertTrue(sameWindow)
    XCTAssertTrue(presentedOriginal)
    await model.stop()
  }

  @MainActor func test_ログイン項目_購読で登録解除し失敗は画面のエラーへ渡す() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.desktopSettings.autoLaunch = true
      $0.desktopSettings.startMinimized = true
      $0.loginRegistration.status = .allowed
    }
    let model = try await testModel(http)
    let item = LoginItemRegistration()
    let suite = "WorkspaceWindowsTests.\(UUID().uuidString)"
    item.defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { item.defaults.removePersistentDomain(forName: suite) }
    var status: SMAppService.Status = .notRegistered
    var registered = 0
    var unregistered = 0
    item.status = { status }
    item.register = {
      registered += 1
      status = .enabled
    }
    item.unregister = {
      unregistered += 1
      status = .notRegistered
    }
    let delegate = WorkspaceWindows(model: model, loginItem: item)
    let presented = PresentedWindows(delegate)
    delegate.prepareLaunch(event: loginEvent())
    // Then
    let (_, visible) = try await eventually(
      { (registered, windows(delegate)) }, until: { $0.0 == 1 })
    XCTAssertTrue(visible.isEmpty)
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.desktopSettings.autoLaunch = false
    try http.publish(payload, target: "desktop-settings")
    // Then
    try await eventually({ unregistered }, until: { $0 == 1 })
    // When
    item.register = { throw CLIFailure(message: "registration failed") }
    payload.desktopSettings.autoLaunch = true
    try http.publish(payload, target: "desktop-settings")
    // Then
    let (_, observedDelegate, presentationEmpty, installEmpty) = try await eventually(
      {
        (
          model.failure, windows(delegate).isEmpty, presented.windows.isEmpty,
          http.requests("InstallCli").isEmpty
        )
      }, until: { $0.0 == "registration failed" })
    XCTAssertTrue(observedDelegate)
    XCTAssertTrue(presentationEmpty)
    XCTAssertTrue(installEmpty)
    await model.stop()
  }

  @MainActor func test_終了_登録完了と失敗を待ち期限超過でも一度だけ終了を許可する() async throws {
    for outcome in ["success", "failure", "timeout"] {
      // Given
      let http = TestHTTPClient()
      http.state.withLock {
        $0.desktopSettings.autoLaunch = true
        $0.desktopSettings.startMinimized = true
        $0.deferredTerminalMethod = "CheckLoginRegistration"
      }
      let model = try await testModel(http)
      let item = LoginItemRegistration()
      let suite = "WorkspaceWindowsTests.\(UUID().uuidString)"
      item.defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
      defer { item.defaults.removePersistentDomain(forName: suite) }
      item.status = { .notRegistered }
      var registered = 0
      item.register = { registered += 1 }
      let delegate = WorkspaceWindows(model: model, loginItem: item)
      _ = PresentedWindows(delegate)
      if outcome == "timeout" { delegate.terminationTimeout = .milliseconds(20) }
      var replies: [Bool] = []
      delegate.replyToTermination = { replies.append($0) }
      delegate.prepareLaunch(event: loginEvent())
      let pending = try await eventually(
        { http.state.withLock { $0.pendingTerminal } }, until: { $0 != nil })
      let completion = try XCTUnwrap(pending)
      // When
      XCTAssertEqual(delegate.applicationShouldTerminate(NSApp), .terminateLater)
      XCTAssertEqual(delegate.applicationShouldTerminate(NSApp), .terminateLater)
      XCTAssertTrue(replies.isEmpty)
      if outcome == "timeout" { try await eventually({ replies }, until: { $0 == [true] }) }
      let allowed = Releash_Client_V1_CheckLoginRegistrationResponse.with { $0.status = .allowed }
      let synchronized = expectation(description: "ログイン項目の同期終了 (\(outcome))")
      let observer = NotificationCenter.default.addObserver(
        forName: LoginItemRegistration.didSynchronize, object: model, queue: .main
      ) { _ in synchronized.fulfill() }
      defer { NotificationCenter.default.removeObserver(observer) }
      completion(
        HTTPResponse(
          code: outcome == "failure" ? .internalError : .ok,
          headers: ["content-type": ["application/proto"]],
          message: try allowed.serializedData(), trailers: [:],
          error: outcome == "failure"
            ? ConnectError(code: .internalError, message: "registration failed") : nil,
          tracingInfo: nil))
      // Then
      await fulfillment(of: [synchronized], timeout: 5)
      let (observedReplies, count) = try await eventually(
        { (replies, registered) }, until: { !$0.0.isEmpty })
      XCTAssertEqual(count, outcome == "success" ? 1 : 0)
      XCTAssertEqual(observedReplies, [true])
      await model.stop()
    }
  }

  @MainActor private func windows(_ delegate: WorkspaceWindows) -> [NSWindow] {
    NSApp.windows.filter { $0.delegate === delegate && ($0.isVisible || $0.isMiniaturized) }
  }

  private func loginEvent() -> NSAppleEventDescriptor {
    let event = NSAppleEventDescriptor(
      eventClass: kCoreEventClass, eventID: kAEOpenApplication,
      targetDescriptor: nil, returnID: AEReturnID(kAutoGenerateReturnID),
      transactionID: AETransactionID(kAnyTransactionID))
    event.setParam(
      NSAppleEventDescriptor(enumCode: keyAELaunchedAsLogInItem), forKeyword: keyAEPropData)
    return event
  }
}
