import AppKit
import SwiftUI
import XCTest

@MainActor final class ViewHarnessTests: IntegrationTestCase {
  @Observable fileprivate final class ButtonState {
    var visible = false
    var presses = 0
  }

  private struct DelayedButton: View {
    var state: ButtonState

    var body: some View {
      VStack {
        if state.visible {
          Button("遅延ボタン") { state.presses += 1 }
        }
      }
    }
  }

  func test_ボタン操作_要素の表示を待って一度だけ押す() async throws {
    // Given
    let state = ButtonState()
    let host = await ViewHarness(DelayedButton(state: state))
    defer { host.close() }
    XCTAssertNil(host.element("遅延ボタン"))
    var started = false
    // When
    let press = Task {
      started = true
      try await host.press("遅延ボタン")
    }
    try await eventually({ started }, until: { $0 })
    state.visible = true
    try await press.value
    // Then
    XCTAssertEqual(state.presses, 1)
  }

  func test_画面待機_複数行の読み取りに続く判定条件を記録する() async throws {
    // Given
    let state = ButtonState()
    let host = await ViewHarness(DelayedButton(state: state))
    defer { host.close() }
    var reads = 0
    var screen = ""
    XCTExpectFailure("期限切れで最後の観測値を記録する", strict: true) { issue in
      let message = issue.compactDescription
      return message.contains("observed.presses == 0 && !observed.visible")
        && message.contains("保存拒否") && message.contains("count: 3")
        && !screen.isEmpty && message.contains("最後の画面: " + screen)
    }
    // When
    try await eventuallyView(
      host,
      reading: {
        screen = host.debugDump()
        reads += 1
        return (visible: state.visible, presses: state.presses, failure: "保存拒否", count: reads + 2)
      }, timeout: .zero,
      until: { observed in
        observed.presses == 0 && !observed.visible && observed.count == 1
      })
    // Then
    XCTAssertEqual(reads, 1)
  }

  @Observable fileprivate final class MenuState {
    var current = 0
    var selected: Int?
  }

  private struct CapturingMenu: View {
    var state: MenuState

    var body: some View {
      let current = state.current
      Button("選択") { state.selected = current }
    }
  }

  private struct ContextMenuTarget: View {
    var state: MenuState

    var body: some View {
      Text("右クリック対象").contextMenu { CapturingMenu(state: state) }
    }
  }

  func test_メニュー操作_直前に変えたモデルの値を捕まえた項目を選択する() async throws {
    // Given
    let state = MenuState()
    let host = await ViewHarness(ContextMenuTarget(state: state))
    defer { host.close() }
    try await host.menu("右クリック対象", selecting: "選択") { _ in }
    XCTAssertEqual(state.selected, 0)
    // When
    state.current = 1
    try await host.menu("右クリック対象", selecting: "選択") { _ in }
    // Then
    XCTAssertEqual(state.selected, 1)
  }

  private final class MenuButton: NSButton, NSMenuDelegate {
    var onSelection: (Bool) -> Void = { _ in }
    enum Timing { case immediate, afterOpen, onReopen, lateInitial, lateReopen, reorder }
    var timing = Timing.immediate
    var onVisibility: (Bool) -> Void = { _ in }
    private var menuClosed = false
    private var openings = 0
    private weak var pending: NSMenu?

    override func accessibilityPerformShowMenu() -> Bool {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [self] in
        guard window != nil else { return }
        let menu = NSMenu()
        menu.delegate = self
        if timing == .immediate || timing == .reorder { addAction(to: menu) }
        menu.popUp(positioning: nil, at: .zero, in: self)
      }
      return true
    }

    private func addAction(to menu: NSMenu) {
      let item = NSMenuItem(title: "実行", action: #selector(selectItem), keyEquivalent: "")
      item.target = self
      menu.addItem(item)
    }

    func menuWillOpen(_ menu: NSMenu) {
      onVisibility(true)
      openings += 1
      menuClosed = false
      if timing == .lateInitial || timing == .lateReopen {
        let target = timing == .lateInitial ? 1 : 2
        if openings == target { pending = menu }
        if openings == target + 1, let pending { addAction(to: pending) }
      } else if timing == .afterOpen && openings == 1 {
        DispatchQueue.main.async { self.addAction(to: menu) }
      } else if timing == .onReopen && openings > 1 {
        addAction(to: menu)
      }
    }

    func menuDidClose(_ menu: NSMenu) {
      onVisibility(false)
      menuClosed = true
      if timing == .reorder {
        menu.insertItem(withTitle: "補助", action: nil, keyEquivalent: "", at: 0)
      }
    }

    @objc private func selectItem() { onSelection(menuClosed) }
  }

  private struct DelayedMenu: NSViewRepresentable {
    var timing = MenuButton.Timing.immediate
    var onSelection: (Bool) -> Void

    func makeNSView(context: Context) -> MenuButton {
      let button = MenuButton(title: "非同期メニュー", target: nil, action: nil)
      button.timing = timing
      button.onSelection = onSelection
      return button
    }

    func updateNSView(_ nsView: MenuButton, context: Context) {}
  }

  func test_メニュー操作_表示要求が先に完了しても項目の表示を待って選択する() async throws {
    // Given
    var selectedAfterClose: Bool?
    let host = await ViewHarness(DelayedMenu { selectedAfterClose = $0 })
    defer { host.close() }
    // When
    try await host.menu("非同期メニュー", selecting: "実行") {
      // Then
      XCTAssertEqual($0, ["実行"])
    }
    XCTAssertEqual(selectedAfterClose, true)
  }

  func test_メニュー操作_項目の遅延追加と閉じる際の並べ替え後も指定項目を選択する() async throws {
    for timing in [
      MenuButton.Timing.afterOpen, .onReopen, .lateInitial, .lateReopen, .reorder,
    ] {
      for usePath in [false, true] {
        // Given
        let scenario = "timing=\(timing), usePath=\(usePath)"
        var selections: [Bool] = []
        var observed: [String] = []
        let host = await ViewHarness(DelayedMenu(timing: timing) { selections.append($0) })
        defer { host.close() }
        // When
        if usePath {
          try await host.menu("非同期メニュー", selection: ["実行"]) { menu in
            observed = menu.items.map(\.title)
          }
        } else {
          try await host.menu("非同期メニュー", selecting: "実行") { titles in
            observed = titles
          }
        }
        // Then
        XCTAssertEqual(observed, ["実行"], scenario)
        XCTAssertEqual(selections, [true], scenario)
      }
    }
  }

  private struct PersistentMenu: NSViewRepresentable {
    var onVisibility: (Bool) -> Void
    var onSelection: (Bool) -> Void

    func makeCoordinator() -> MenuButton {
      let delegate = MenuButton()
      delegate.timing = .onReopen
      delegate.onVisibility = onVisibility
      delegate.onSelection = onSelection
      return delegate
    }

    func makeNSView(context: Context) -> NSPopUpButton {
      let button = NSPopUpButton(frame: .zero, pullsDown: false)
      button.addItem(withTitle: "候補")
      button.setAccessibilityIdentifier("固定メニュー")
      button.menu?.delegate = context.coordinator
      return button
    }

    func updateNSView(_ nsView: NSPopUpButton, context: Context) {}
  }

  func test_メニュー操作_同じメニューを開き直して追加された項目を選択する() async throws {
    // Given
    var selections: [Bool] = []
    var visibility: [Bool] = []
    let host = await ViewHarness(
      PersistentMenu(onVisibility: { visibility.append($0) }) { selections.append($0) })
    defer { host.close() }
    // When
    try await host.menu("固定メニュー", selection: ["実行"])
    // Then
    XCTAssertEqual(visibility, [true, false, true, false])
    XCTAssertEqual(selections, [true])
  }

  func test_メニュー操作_項目の期限切れを呼び出し元へ伝える() async throws {
    // Given
    let host = await ViewHarness(DelayedMenu { _ in XCTFail("選択されました") })
    defer { host.close() }
    XCTExpectFailure("期限切れに待った項目と最後の項目を記録する", strict: true) { issue in
      issue.compactDescription.contains("未登録") && issue.compactDescription.contains("実行")
    }
    var failure: ViewHarness.MenuTimeout?
    // When
    do {
      try await host.menu("非同期メニュー", selection: ["未登録"])
    } catch let error as ViewHarness.MenuTimeout {
      failure = error
    }
    // Then
    XCTAssertTrue(try XCTUnwrap(failure).message.contains("未登録"))
  }
}
