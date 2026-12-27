import AppKit
import ApplicationServices
import SwiftUI
import XCTest

@testable import Releash

@MainActor private final class FooterHarness {
  let window: NSWindow
  let existingWindows: Set<ObjectIdentifier>

  init(_ model: AppModel) async {
    existingWindows = Set(NSApp.windows.map(ObjectIdentifier.init))
    window = OffscreenWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1600, height: 80),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(
      rootView: FooterView(model: model))
    orderOffscreen(window)
    let result = await Task.detached {
      let application = AXUIElementCreateApplication(ProcessInfo.processInfo.processIdentifier)
      var windows: CFTypeRef?
      return AXUIElementCopyAttributeValue(application, kAXWindowsAttribute as CFString, &windows)
    }.value
    XCTAssertEqual(result, .success)
  }

  func close() {
    for window in NSApp.windows where !existingWindows.contains(ObjectIdentifier(window)) {
      window.close()
    }
  }

  func elements() -> [AnyObject] {
    func descendants(_ object: Any) -> [AnyObject] {
      let element = object as AnyObject
      return [element] + (element.accessibilityChildren?() ?? []).flatMap(descendants)
    }
    return NSApp.windows.filter { !existingWindows.contains(ObjectIdentifier($0)) }
      .flatMap { descendants($0) }
  }

  func provider(_ name: String) -> AnyObject? {
    elements().first {
      let identifier: String? = $0.accessibilityIdentifier?()
      return identifier == "footer-provider:\(name)"
    }
  }

  func texts() -> [String] {
    elements().flatMap { element -> [String] in
      let label: String? = element.accessibilityLabel?()
      let role: NSAccessibility.Role? = element.accessibilityRole?()
      let value: String? = role == .staticText ? element.accessibilityValue?() : nil
      return [label, value].compactMap { $0 }
    }
  }
}

final class FooterViewTests: IntegrationTestCase {
  @MainActor private func usage(plan: String?) -> Releash_Client_V1_ProviderUsageEntry {
    var usage = Releash_Client_V1_ProviderUsageEntry()
    usage.provider = "claude"
    if let plan { usage.plan = plan }
    let now = UInt64(Date().timeIntervalSince1970)
    usage.windows = [(UInt64(300), now + 7245), (UInt64(10080), now + 25245)].map {
      minutes, reset in
      var window = Releash_Client_V1_ProviderUsageWindow()
      window.windowMinutes = minutes
      window.resetsAt = reset
      window.usedPercent = 25
      return window
    }
    return usage
  }

  @MainActor func testOpeningProviderShowsResetForEachWindowWithAndWithoutPlan() async throws {
    for plan in ["test-plan", nil] as [String?] {
      let model = AppModel()
      model.providerUsage = [usage(plan: plan)]
      let footer = await FooterHarness(model)
      defer { footer.close() }
      let provider = try await eventually({ footer.provider("claude") }, until: { $0 != nil })
      XCTAssertTrue(try XCTUnwrap(provider).accessibilityPerformPress?() == true)
      let texts = try await eventually(
        { footer.texts() },
        until: { $0.contains("5h: resetまで2時間0分") && $0.contains("wk: resetまで7時間0分") })
      XCTAssertEqual(texts.contains("test-plan"), plan != nil)
    }
  }

  @MainActor func testHookWarningShowsOnlyItsProviderAndOpensWarningDetails() async throws {
    let model = AppModel()
    var warning = Releash_Client_V1_ProviderHookHealthWarningResponse()
    warning.provider.value = .codex
    warning.reason = "codex hook warning"
    model.hookHealth.warnings.items = [warning]
    let footer = await FooterHarness(model)
    defer { footer.close() }
    let (codex, claude) = try await eventually(
      { (footer.provider("codex"), footer.provider("claude")) }, until: { $0.0 != nil })
    XCTAssertNil(claude)
    let provider = try XCTUnwrap(codex)
    XCTAssertTrue(provider.accessibilityLabel?()?.contains("hook警告") == true)
    XCTAssertTrue(provider.accessibilityPerformPress?() == true)
    try await eventually({ footer.texts() }, until: { $0.contains("codex hook warning") })
  }

  @MainActor func testProvidersWithoutUsageOrHookWarningsAreHidden() async throws {
    let model = AppModel()
    model.daemonInfo = .init()
    let footer = await FooterHarness(model)
    defer { footer.close() }
    try await eventually(
      { footer.elements().compactMap { $0.accessibilityIdentifier?() } },
      until: { $0.contains("footer-server") })
    XCTAssertNil(footer.provider("claude"))
    XCTAssertNil(footer.provider("codex"))
  }

  @MainActor func testHookReadAndSubscriptionFailuresShareOneWarningOutsideProviders() async throws
  {
    for (read, subscription) in [(true, false), (false, true), (true, true)] {
      let model = AppModel()
      if read { model.hookHealth.readErrors = ["read failure"] }
      if subscription { model.hookSubscriptionFailure = "subscription failure" }
      let footer = await FooterHarness(model)
      defer { footer.close() }
      let (warnings, claude, codex) = try await eventually(
        {
          (
            footer.elements().filter { $0.accessibilityLabel?() == "hookの状態を確認できません" }.count,
            footer.provider("claude"), footer.provider("codex")
          )
        }, until: { $0.0 > 0 })
      XCTAssertEqual(
        warnings, 1)
      XCTAssertNil(claude)
      XCTAssertNil(codex)
    }
  }

  @MainActor func testServerAccessibilityIncludesVersionAndStateInsteadOfIconName() async throws {
    let model = AppModel()
    model.daemonInfo = .init()
    model.daemonInfo?.release = "0.4.20"
    model.daemonInfo?.servingStatus = .serving
    model.releaseCompatibility = "compatible"
    let footer = await FooterHarness(model)
    defer { footer.close() }
    let observedLabel = try await eventually(
      {
        footer.elements().first { $0.accessibilityIdentifier?() == "footer-server" }?
          .accessibilityLabel?()
      }, until: { $0 != nil })
    let label = try XCTUnwrap(observedLabel)
    XCTAssertTrue(label.contains("v0.4.20"), label)
    XCTAssertTrue(label.contains("serving"), label)
    XCTAssertTrue(label.contains("compatible"), label)
  }

  @MainActor func testCLIReleaseJudgmentDisplaysMatchingGuidance() async throws {
    for (compatibility, guidance) in [
      ("server_older", "再起動で更新できます"),
      ("client_older", "クライアントが古いです"),
    ] {
      let model = AppModel()
      model.daemonInfo = .init()
      model.releaseCompatibility = compatibility
      let footer = await FooterHarness(model)
      defer { footer.close() }
      let texts = try await eventually({ footer.texts() }, until: { $0.contains(guidance) })

      XCTAssertFalse(
        texts.contains(compatibility == "server_older" ? "クライアントが古いです" : "再起動で更新できます"))
    }
  }
}
