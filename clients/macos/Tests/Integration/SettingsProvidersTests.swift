import AppKit
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class SettingsProvidersTests: IntegrationTestCase {
  @MainActor func test_Providersタブ_購読から各Providerの可用性と実行ファイルを表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model))
    defer { host.close() }
    // When
    try await host.press("Providers")
    // Then
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
        && host.element("settings-provider-executable-codex")?.value == ""
    }
    for text in [
      "Claude Code", "Codex", "利用可能", "利用不可", "既定の実行ファイル", "claude", "codex",
      "有効な実行ファイル", "/custom/claude", "解決された実行ファイル", "/resolved/claude",
      "利用できない理由", "not_found",
    ] {
      XCTAssertNotNil(host.element(text), text)
    }
    XCTAssertEqual(host.element("settings-provider-reset-claude")?.enabled, true)
    XCTAssertEqual(host.element("settings-provider-reset-codex")?.enabled, false)
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.providerAvailability = testProviderAvailability()
    payload.providerAvailability.providers.items[1].available = true
    payload.providerAvailability.providers.items[1].resolvedExecutable = "/resolved/codex"
    payload.providerAvailability.providers.items[1].clearUnavailableReason()
    try http.publish(payload, target: "provider-availability")
    // Then
    try await eventuallyView(host) {
      host.element("/resolved/codex") != nil && host.element("not_found") == nil
    }
    await model.stop()
  }

  @MainActor func test_上書き入力_確定時に保存し拒否時は理由と保存済みの値を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(ProvidersSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
    }
    try await focusExecutable(host)
    http.state.withLock { $0.failedMethod = "UpdateProviderExecutable" }
    // When
    try await host.setTextField("/rejected/claude")
    // Then
    XCTAssertTrue(http.requests("UpdateProviderExecutable").isEmpty)
    // When
    try submit(host)
    // Then
    try await eventuallyView(
      host,
      reading: { (failure: model.failure, count: http.requests("UpdateProviderExecutable").count) },
      until: { observed in
        observed.failure == "UpdateProviderExecutable failed"
          && host.element("settings-provider-executable-claude")?.value == "/custom/claude"
          && observed.count == 1
      })
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await focusExecutable(host)
    try await host.setTextField("/new/claude")
    try submit(host)
    try await eventually({ http.requests("UpdateProviderExecutable").count }, until: { $0 == 2 })
    var payload = Releash_Client_V1_StatePayload()
    payload.providerAvailability = testProviderAvailability()
    payload.providerAvailability.providers.items[0].configuredExecutable = "/new/claude"
    payload.providerAvailability.providers.items[0].effectiveExecutable = "/new/claude"
    payload.providerAvailability.providers.items[0].resolvedExecutable = "/new/claude"
    try http.publish(payload, target: "provider-availability")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.element("settings-provider-executable-claude")?.value == "/new/claude"
          && observed == nil
      })
    host.close()
    // When
    let reopened = await ViewHarness(ProvidersSettingsView(model: model))
    defer { reopened.close() }
    // Then
    try await eventuallyView(reopened) {
      reopened.element("settings-provider-executable-claude")?.value == "/new/claude"
    }
    await model.stop()
  }

  @MainActor func test_リセットと再確認_専用RPCで保存し失敗の理由を表示する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(ProvidersSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-reset-claude")?.enabled == true
    }
    http.state.withLock { $0.failedMethod = "ResetProviderExecutable" }
    // When
    try await host.press("settings-provider-reset-claude")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        observed == "ResetProviderExecutable failed"
          && host.element("settings-provider-executable-claude")?.value == "/custom/claude"
      })
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await host.press("settings-provider-reset-claude")
    try await eventually({ http.requests("ResetProviderExecutable").count }, until: { $0 == 2 })
    var payload = Releash_Client_V1_StatePayload()
    payload.providerAvailability = testProviderAvailability()
    payload.providerAvailability.providers.items[0].clearConfiguredExecutable()
    payload.providerAvailability.providers.items[0].effectiveExecutable = "claude"
    payload.providerAvailability.providers.items[0].resolvedExecutable = "/bin/claude"
    try http.publish(payload, target: "provider-availability")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.element("settings-provider-executable-claude")?.value == ""
          && host.element("settings-provider-reset-claude")?.enabled == false
          && observed == nil
      })
    // When
    http.state.withLock { $0.failedMethod = "RefreshProviderAvailability" }
    try await host.press("settings-provider-refresh")
    // Then
    try await eventuallyView(
      host,
      reading: {
        (failure: model.failure, count: http.requests("RefreshProviderAvailability").count)
      },
      until: { observed in
        observed.failure == "RefreshProviderAvailability failed"
          && host.element("settings-provider-refresh")?.enabled == true
          && observed.count == 1
      })
    // When
    http.state.withLock { $0.failedMethod = nil }
    model.failure = nil
    try await host.press("settings-provider-refresh")
    try await eventually({ http.requests("RefreshProviderAvailability").count }, until: { $0 == 2 })
    payload.providerAvailability.providers.items[1].available = true
    payload.providerAvailability.providers.items[1].resolvedExecutable = "/bin/codex"
    try http.publish(payload, target: "provider-availability")
    // Then
    try await eventuallyView(
      host, reading: { model.failure },
      until: { observed in
        host.element("/bin/codex") != nil && observed == nil
      })
    await model.stop()
  }

  @MainActor func test_上書き入力_フォーカスを離れると保存し切断中は操作できない() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(ProvidersSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.enabled == true
    }
    try await focusExecutable(host)
    try await host.setTextField("/new/claude")
    // When
    try await focusExecutable(host, index: 1)
    // Then
    let recordedRequests = try await eventually(
      { http.requests("UpdateProviderExecutable") },
      until: {
        $0.count == 1
      })
    let request = try Releash_Client_V1_UpdateProviderExecutableRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.executable, "/new/claude")
    // When
    await model.stop()
    model.connected = false
    // Then
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.enabled == false
        && host.element("settings-provider-reset-claude")?.enabled == false
        && host.element("settings-provider-refresh")?.enabled == false
    }
  }

  @MainActor func test_リセット_編集中の下書きを上書き保存しない() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(ProvidersSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
    }
    try await focusExecutable(host)
    try await host.setTextField("/draft/claude")
    // When
    try await host.press("settings-provider-reset-claude")
    // Then
    try await eventually({ http.requests("ResetProviderExecutable").count }, until: { $0 == 1 })
    try await eventuallyView(
      host, reading: { http.requests("UpdateProviderExecutable").count },
      until: {
        observed in
        host.element("settings-provider-executable-claude")?.value == "/custom/claude"
          && host.element("settings-provider-reset-claude")?.enabled == true
          && observed == 0
      })
    await model.stop()
  }

  @MainActor func test_Providersの節を離れる_編集中の上書きを確定し購読を解放する() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model))
    defer { host.close() }
    try await host.press("Providers")
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
    }
    try await focusExecutable(host)
    try await host.setTextField("/closing/claude")
    let subscription = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.last { $0.target == "provider-availability" } })
    // When
    try await host.press("General")
    // Then
    let recordedRequests = try await eventually(
      { http.requests("UpdateProviderExecutable") },
      until: {
        $0.count == 1
      })
    let request = try Releash_Client_V1_UpdateProviderExecutableRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.executable, "/closing/claude")
    try await eventually(
      { http.requests("StopStateSubscription") },
      until: { observed in
        observed.contains {
          let request = try? Releash_Client_V1_StopStateSubscriptionRequest(
            serializedBytes: $0.message ?? Data())
          return request?.subscriptionID == subscription.subscriptionID
        }
      })
    await model.stop()
  }

  @MainActor func test_Providersを離れる_編集中でないProviderの下書きを保存しない() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let state = ProvidersSettingsState()
    let host = await ViewHarness(ProvidersSettingsView(model: model, state: state))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
    }
    try await focusExecutable(host)
    try await host.setTextField("/closing/claude")
    state.executables["codex"] = "/draft/codex"
    http.state.withLock { $0.deferSave = true }
    let subscription = try XCTUnwrap(
      http.state.withLock { $0.subscriptions.last { $0.target == "provider-availability" } })
    // When
    host.window.contentView = nil
    // Then
    let (_, pending, observedSaving) = try await eventually(
      {
        (
          http.requests("StopStateSubscription"), http.state.withLock { $0.pendingSave },
          state.saving.contains(.executable("claude"))
        )
      },
      until: { observed in
        observed.1 != nil
          && observed.0.contains {
            let request = try? Releash_Client_V1_StopStateSubscriptionRequest(
              serializedBytes: $0.message ?? Data())
            return request?.subscriptionID == subscription.subscriptionID
          }
      })
    XCTAssertTrue(observedSaving)
    let respond = try XCTUnwrap(pending)
    respond(
      .init(
        code: .ok, headers: [:], message: Data(), trailers: [:], error: nil,
        tracingInfo: nil))
    let (_, updates) = try await eventually(
      { (state.saving, http.requests("UpdateProviderExecutable")) }, until: { $0.0.isEmpty })
    let requests = try updates.map {
      try Releash_Client_V1_UpdateProviderExecutableRequest(
        serializedBytes: XCTUnwrap($0.message))
    }
    XCTAssertEqual(requests.map(\.provider), ["claude"])
    XCTAssertEqual(requests.map(\.executable), ["/closing/claude"])
    await model.stop()
  }

  @MainActor func test_別Providerの保存通知_未確定入力を保持して保存し拒否時に復元する() async throws {
    // Given
    let http = TestHTTPClient()
    var saved = testProviderAvailability()
    saved.providers.items.reverse()
    http.state.withLock { $0.providerAvailability = saved }
    let model = try await testModel(http)
    let host = await ViewHarness(ProvidersSettingsView(model: model))
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("settings-provider-executable-codex")?.enabled == true
    }
    try await focusExecutable(host)
    try await host.setTextField("/draft/codex")
    // When
    var payload = Releash_Client_V1_StatePayload()
    payload.providerAvailability = saved
    payload.providerAvailability.providers.items[1].configuredExecutable = "/new/claude"
    payload.providerAvailability.providers.items[1].effectiveExecutable = "/new/claude"
    try http.publish(payload, target: "provider-availability")
    // Then
    try await eventuallyView(
      host, reading: { http.requests("UpdateProviderExecutable").count },
      until: {
        observed in
        host.element("settings-provider-executable-claude")?.value == "/new/claude"
          && host.element("settings-provider-executable-codex")?.value == "/draft/codex"
          && host.element("codex") != nil
          && observed == 0
      })
    // When
    http.state.withLock { $0.failedMethod = "UpdateProviderExecutable" }
    try submit(host)
    // Then
    func executableState() -> (failure: String?, provider: String?, executable: String?) {
      let data: Data? = http.requests("UpdateProviderExecutable").last?.message
      let request = data.flatMap {
        try? Releash_Client_V1_UpdateProviderExecutableRequest(serializedBytes: $0)
      }
      return (
        failure: model.failure, provider: request?.provider, executable: request?.executable
      )
    }
    try await eventuallyView(
      host, reading: executableState,
      until: { observed in
        guard observed.provider == "codex", observed.executable == "/draft/codex" else {
          return false
        }
        return observed.failure == "UpdateProviderExecutable failed"
          && host.element("settings-provider-executable-codex")?.value == ""
          && host.element("settings-provider-executable-claude")?.value == "/new/claude"
      })
    await model.stop()
  }

  @MainActor func test_Providersへ戻る_保存応答を待つ間も購読を再開し重複保存しない() async throws {
    // Given
    let http = TestHTTPClient()
    http.state.withLock { $0.providerAvailability = testProviderAvailability() }
    let model = try await testModel(http)
    let host = await ViewHarness(SettingsView(model: model))
    defer { host.close() }
    try await host.press("Providers")
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/custom/claude"
    }
    try await focusExecutable(host)
    try await host.setTextField("/pending/claude")
    http.state.withLock { $0.deferSave = true }
    let first = try XCTUnwrap(
      http.state.withLock {
        $0.subscriptions.last { $0.target == "provider-availability" }
      })
    // When
    try await host.press("General")
    let pending = try await eventually(
      { http.state.withLock { $0.pendingSave } }, until: { snapshot in snapshot != nil })
    try await host.press("Providers")
    // Then
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        guard let current = snapshot.last(where: { $0.target == "provider-availability" })
        else { return false }
        return current.subscriptionID != first.subscriptionID
      })
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.enabled == false
    }
    var payload = Releash_Client_V1_StatePayload()
    payload.providerAvailability = testProviderAvailability()
    payload.providerAvailability.providers.items[0].configuredExecutable =
      "/from-subscription/claude"
    try http.publish(payload, target: "provider-availability")
    let respond = try XCTUnwrap(pending)
    respond(
      .init(code: .ok, headers: [:], message: Data(), trailers: [:], error: nil, tracingInfo: nil))
    try await eventuallyView(host) {
      host.element("settings-provider-executable-claude")?.value == "/from-subscription/claude"
        && host.element("settings-provider-executable-claude")?.enabled == true
    }
    try await host.press("General")
    try await host.press("Providers")
    try await eventuallyView(
      host, reading: { http.requests("UpdateProviderExecutable").count },
      until: {
        observed in
        host.element("settings-provider-executable-claude")?.enabled == true
          && observed == 1
      })
    await model.stop()
  }

  @MainActor private func focusExecutable(_ host: ViewHarness, index: Int = 0) async throws {
    try await host.focusTextField(index: index)
  }

  @MainActor private func submit(_ host: ViewHarness) throws {
    let enter = try XCTUnwrap(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: host.window.windowNumber, context: nil, characters: "\r",
        charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
    host.window.sendEvent(enter)
  }
}
