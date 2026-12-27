import ServiceManagement
import SwiftUI
import XCTest

@testable import Releash

final class SettingsSystemTests: IntegrationTestCase {
  @MainActor func test_ログイン項目_設定を開いたまま登録後の承認待ちと解除後の表示を更新する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.loginRegistration.status = .allowed }
    let model = try await testModel(http)
    var status: SMAppService.Status = .notRegistered
    var registered = 0
    var unregistered = 0
    let item = LoginItemRegistration()
    let suite = "SettingsSystemTests.\(UUID().uuidString)"
    item.defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { item.defaults.removePersistentDomain(forName: suite) }
    item.status = { status }
    item.register = {
      registered += 1
      status = .requiresApproval
    }
    item.unregister = {
      unregistered += 1
      status = .notRegistered
    }
    let delegate = WorkspaceWindows(model: model, loginItem: item)
    _ = PresentedWindows(delegate)
    delegate.prepareLaunch(event: nil)
    defer {
      for window in NSApp.windows where window.delegate === delegate { window.close() }
    }
    let state = SystemSettingsState()
    state.loginItemStatus = { status }
    var opened = false
    let host = await ViewHarness(
      SystemSettingsView(model: model, state: state, openLoginItems: { opened = true }))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-auto-launch")?.value == "0"
        && host.element("settings-auto-launch")?.enabled == true
        && host.element("settings-open-login-items") == nil
    }
    // When
    try await host.press("settings-auto-launch")
    try await eventuallyView(
      host,
      reading: {
        (count: http.requests("UpdateLoginItemPreference").count, notSaving: state.saving.isEmpty)
      },
      until: { observed in
        observed.count == 1 && observed.notSaving
      })
    // Then
    XCTAssertEqual(registered, 0)
    XCTAssertNil(host.element("settings-open-login-items"))
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.desktopSettings.autoLaunch = true
    try http.publish(payload, target: "desktop-settings")
    // Then
    try await eventuallyView(
      host, reading: { (registered: registered, requiresApproval: state.requiresApproval) },
      until: { observed in
        host.texts().contains("ログイン項目は承認待ちです")
          && host.element("settings-open-login-items") != nil
          && observed.registered == 1
          && observed.requiresApproval
      })
    try await host.press("settings-open-login-items")
    XCTAssertTrue(opened)
    // When
    try await host.press("settings-auto-launch")
    let (_, _, unregistrationCount) = try await eventually(
      { (http.requests("UpdateLoginItemPreference").count, state.saving, unregistered) },
      until: {
        $0.0 == 2 && $0.1.isEmpty
      })
    // Then
    XCTAssertEqual(unregistrationCount, 0)
    // When
    payload.desktopSettings.autoLaunch = false
    try http.publish(payload, target: "desktop-settings")
    // Then
    try await eventuallyView(host) {
      host.element("settings-open-login-items") == nil
        && !host.texts().contains("ログイン項目は承認待ちです")
        && unregistered == 1
    }
    await model.stop()
  }

  @MainActor func test_System未接続_未受信の設定を変更できない() async throws {
    // Given
    let host = await ViewHarness(SystemSettingsView(model: AppModel()))
    defer { host.close() }
    // Then
    try await eventuallyView(host) {
      [
        "settings-auto-launch", "settings-start-minimized", "settings-performance-telemetry",
        "settings-crash-reporting", "settings-install-cli",
      ].allSatisfy { host.element($0)?.enabled == false }
    }
  }

  @MainActor func test_System表示_購読値と起動条件と登録できない理由を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.desktopSettings.startMinimized = true
      $0.desktopSettings.performanceTelemetry = true
      $0.daemonInfo.cliInstallation.status = .readOnly
      $0.daemonInfo.cliInstallation.reason = "CLIの設置先は読み取り専用です"
      $0.loginRegistration.status = .translocated
      $0.loginRegistration.reason = "アプリをApplicationsに移動してください"
    }
    let model = try await testModel(http)
    let host = await ViewHarness(SystemSettingsView(model: model))
    defer { host.close() }
    // Then
    try await eventuallyView(
      host, reading: { http.requests("CheckLoginRegistration").last?.message },
      until: { observed in
        guard let data = observed,
          let request = try? Releash_Client_V1_CheckLoginRegistrationRequest(serializedBytes: data)
        else { return false }
        return host.element("settings-start-minimized")?.value == "1"
          && host.texts().contains("アプリをApplicationsに移動してください")
          && host.texts().contains("CLIの設置先は読み取り専用です")
          && host.element("settings-auto-launch")?.value == "0"
          && host.element("settings-start-minimized")?.enabled == false
          && host.element("settings-performance-telemetry")?.value == "1"
          && host.element("settings-crash-reporting")?.value == "0"
          && host.element("settings-install-cli")?.enabled == false
          && host.texts().contains("/usr/local/bin/releash")
          && request.executablePath == Bundle.main.executablePath
      })
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.desktopSettings.autoLaunch = true
    payload.desktopSettings.crashReporting = true
    try http.publish(payload, target: "desktop-settings")
    payload = .init()
    payload.daemonInfo.cliInstallation.status = .allowed
    try http.publish(payload, target: "daemon-info")
    // Then
    try await eventuallyView(host) {
      host.element("settings-start-minimized")?.enabled == true
        && host.element("settings-auto-launch")?.value == "1"
        && host.element("settings-start-minimized")?.value == "0"
        && host.element("settings-performance-telemetry")?.value == "0"
        && host.element("settings-crash-reporting")?.value == "1"
        && host.element("settings-install-cli")?.enabled == true
        && host.element("settings-cli-installation-reason") == nil
    }
    await model.stop()
  }

  @MainActor func test_System操作_各トグルの保存拒否を表示して購読値に戻す() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.desktopSettings.autoLaunch = true }
    let model = try await testModel(http)
    let host = await ViewHarness(SystemSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-start-minimized")?.enabled == true }
    for (id, method, saved) in [
      ("settings-auto-launch", "UpdateLoginItemPreference", "1"),
      ("settings-start-minimized", "UpdateAppSettings", "0"),
      ("settings-performance-telemetry", "UpdatePerformanceTelemetry", "0"),
      ("settings-crash-reporting", "UpdateCrashReporting", "0"),
    ] {
      http.state.withLock { $0.failedMethod = method }
      // When
      try await host.press(id)
      // Then
      try await eventuallyView(
        host,
        reading: { () -> (failure: String?, value: String?, count: Int) in
          (
            failure: model.failure, value: host.element(id)?.value,
            count: http.requests(method).count
          )
        },
        until: { $0.failure == "\(method) failed" && $0.value == saved && $0.count == 1 })
    }
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await host.press("settings-crash-reporting")
    try await eventually({ http.requests("UpdateCrashReporting").count }, until: { $0 == 2 })
    var payload = Releash_Client_V1_StatePayload()
    payload.desktopSettings.autoLaunch = true
    payload.desktopSettings.crashReporting = true
    try http.publish(payload, target: "desktop-settings")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.element("settings-crash-reporting")?.value == "1"
          && observed == nil
      })
    await model.stop()
  }

  @MainActor func test_ログイン項目_承認待ちの表示とシステム設定への導線を持つ() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.loginRegistration.status = .readOnly
      $0.loginRegistration.reason = "アプリの場所は読み取り専用です"
    }
    let model = try await testModel(http)
    let state = SystemSettingsState()
    state.loginItemStatus = { .requiresApproval }
    var opened = false
    let host = await ViewHarness(
      SystemSettingsView(model: model, state: state, openLoginItems: { opened = true }))
    defer { host.close() }
    // Then
    try await eventuallyView(host) {
      host.texts().contains("ログイン項目は承認待ちです")
        && host.texts().contains("アプリの場所は読み取り専用です")
    }
    // When
    try await host.press("settings-open-login-items")
    // Then
    XCTAssertTrue(opened)
    // When
    state.loginItemStatus = { .enabled }
    state.refreshLoginItemStatus()
    // Then
    try await eventuallyView(host) {
      host.element("settings-open-login-items") == nil
        && !host.texts().contains("ログイン項目は承認待ちです")
    }
    await model.stop()
  }

  @MainActor func test_CLI設置_成功と設置済みと失敗の理由を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock {
      $0.daemonInfo.cliInstallation.status = .allowed
      $0.cliInstallResult.path = "/usr/local/bin/releash"
    }
    let model = try await testModel(http)
    let host = await ViewHarness(SystemSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) { host.element("settings-install-cli")?.enabled == true }
    for (status, text): (Releash_Client_V1_CliInstallStatus, String) in [
      (.installed, "CLIを設置しました"), (.alreadyInstalled, "CLIは設置済みです"),
      (.unspecified, "CLIの設置結果を確認できません"),
    ] {
      http.state.withLock { $0.cliInstallResult.status = status }
      // When
      try await host.press("settings-install-cli")
      // Then
      try await eventuallyView(host) {
        host.texts().contains(text)
          && host.texts().contains("/usr/local/bin/releash")
      }
    }
    // When
    http.state.withLock { $0.failedMethod = "InstallCli" }
    try await host.press("settings-install-cli")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        observed == "InstallCli failed"
          && !host.texts().contains("CLIを設置しました")
          && !host.texts().contains("CLIは設置済みです")
      })
    await model.stop()
  }
}
