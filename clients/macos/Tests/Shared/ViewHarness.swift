import AppKit
import ApplicationServices
import SwiftUI
import XCTest

struct ViewElement {
  fileprivate let reference: AXUIElement
  let identifier: String
  let role: String
  let label: String
  let value: String
  let enabled: Bool
  let actions: [String]
}

@MainActor final class ViewHarness: NSObject {
  struct MenuTimeout: Error {
    let message: String
  }

  let window: NSWindow
  let existingWindows: Set<ObjectIdentifier>
  private var snapshot: [ViewElement] = []
  private var missingWindow: String?
  init<V: View>(
    _ view: V, size: NSSize = NSSize(width: 1000, height: 700)
  ) async {
    existingWindows = Set(NSApp.windows.map(ObjectIdentifier.init))
    window = OffscreenWindow(
      contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered,
      defer: false)
    super.init()
    window.isReleasedWhenClosed = false
    window.title = "ViewHarness-" + UUID().uuidString
    let host = NSHostingView(rootView: view)
    host.sizingOptions = []
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    orderOffscreen(window)
    await refresh()
  }
  func close() {
    for window in NSApp.windows where !existingWindows.contains(ObjectIdentifier(window)) {
      window.close()
    }
  }
  func refresh() async {
    window.contentView?.layoutSubtreeIfNeeded()
    readSnapshot()
  }
  private func readSnapshot() {
    snapshot = {
      func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
          return nil
        }
        return value
      }
      var visited: [AXUIElement] = []
      func collect(_ element: AXUIElement) -> [ViewElement] {
        guard !visited.contains(where: { CFEqual($0, element) }) else { return [] }
        visited.append(element)
        var actionNames: CFArray?
        AXUIElementCopyActionNames(element, &actionNames)
        let rawValue = attribute(element, kAXValueAttribute)
        let entry = ViewElement(
          reference: element,
          identifier: attribute(element, kAXIdentifierAttribute) as? String ?? "",
          role: attribute(element, kAXRoleAttribute) as? String ?? "",
          label: attribute(element, kAXTitleAttribute) as? String ?? attribute(
            element, kAXDescriptionAttribute) as? String ?? "",
          value: rawValue as? String ?? (rawValue as? NSNumber)?.stringValue ?? "",
          enabled: attribute(element, kAXEnabledAttribute) as? Bool ?? false,
          actions: actionNames as? [String] ?? [])
        return [entry]
          + (attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap(collect)
      }
      let app = AXUIElementCreateApplication(ProcessInfo.processInfo.processIdentifier)
      var windows: [AXUIElement] = []
      do {
        windows = [try accessibilityWindow(window)]
        missingWindow = nil
      } catch {
        missingWindow = error.localizedDescription
      }
      let menus = (attribute(app, kAXChildrenAttribute) as? [AXUIElement] ?? []).filter {
        attribute($0, kAXRoleAttribute) as? String == kAXMenuRole
      }
      return (windows + menus).flatMap(collect)
    }()
  }
  func element(_ name: String) -> ViewElement? {
    snapshot.first { $0.identifier == name || $0.label == name || $0.value == name }
  }
  func value(_ element: ViewElement?) -> String? { element?.value }
  func texts() -> [String] { snapshot.flatMap { [$0.label, $0.value] } }
  func debugDump() -> String {
    snapshot.isEmpty
      ? missingWindow ?? ""
      : snapshot.map {
        "\($0.role)#\($0.identifier)[\($0.label)|\($0.value)|enabled=\($0.enabled)]"
      }
      .joined(separator: " ")
  }
  func waitFailure<State>(_ state: State, file: StaticString, line: UInt) -> String {
    "\(waitCondition(file, line)) 最後の状態: \(String(describing: state)) 最後の画面: \(debugDump())"
  }
  func press(
    _ name: String, enabled: Bool = true, file: StaticString = #filePath, line: UInt = #line
  ) async throws {
    func target() -> ViewElement? {
      snapshot.first {
        ($0.identifier == name || $0.label == name || $0.value == name)
          && $0.enabled == enabled && $0.actions.contains(kAXPressAction)
      }
    }
    try await eventuallyView(self, { target() != nil }, file: file, line: line)
    let element = try XCTUnwrap(target(), file: file, line: line)
    let result = AXUIElementPerformAction(element.reference, kAXPressAction as CFString).rawValue
    XCTAssertEqual(result, AXError.success.rawValue, file: file, line: line)
    await refresh()
  }
  private func ancestor(of name: String, role: String) throws -> AXUIElement {
    var reference = try XCTUnwrap(element(name)).reference
    while true {
      var currentRole: CFTypeRef?
      XCTAssertEqual(
        AXUIElementCopyAttributeValue(reference, kAXRoleAttribute as CFString, &currentRole),
        .success)
      if currentRole as? String == role { return reference }
      var parent: CFTypeRef?
      XCTAssertEqual(
        AXUIElementCopyAttributeValue(reference, kAXParentAttribute as CFString, &parent), .success)
      reference = try XCTUnwrap(parent) as! AXUIElement
    }
  }
  func scrollToEnd(containing name: String) throws {
    let area = try ancestor(of: name, role: kAXScrollAreaRole)
    var bar: CFTypeRef?
    XCTAssertEqual(
      AXUIElementCopyAttributeValue(area, kAXVerticalScrollBarAttribute as CFString, &bar), .success
    )
    let scrollbar = try XCTUnwrap(bar) as! AXUIElement
    XCTAssertEqual(
      AXUIElementSetAttributeValue(scrollbar, kAXValueAttribute as CFString, 1.0 as NSNumber),
      .success)
  }
  func tableRow(_ name: String) throws -> AXUIElement {
    try ancestor(of: name, role: kAXRowRole)
  }
  func selectRow(_ name: String) async throws {
    await refresh()
    XCTAssertEqual(
      AXUIElementSetAttributeValue(
        try tableRow(name), kAXSelectedAttribute as CFString, kCFBooleanTrue), .success)
    await refresh()
  }
  func setRowExpanded(_ name: String, _ expanded: Bool) async throws {
    await refresh()
    XCTAssertEqual(
      AXUIElementSetAttributeValue(
        try tableRow(name), kAXDisclosingAttribute as CFString,
        expanded ? kCFBooleanTrue : kCFBooleanFalse), .success)
    await refresh()
  }
  /// 要素が開くメニューを、画面に出さずイベントの追跡も始めずに取り出す。
  /// AppKit のポップアップボタンと右クリックのメニューは、ビューから公開の API で読む。
  /// SwiftUI の Menu はビューから読めないため、要素を押して MenuCapture が記録したメニューを受け取る。
  /// 期限までに記録されなければ nil を返す。
  private func resolveMenu(_ element: AXUIElement, role: String) async throws -> NSMenu? {
    let content = try XCTUnwrap(window.contentView)
    let rect = try contentRect(of: element, in: window)
    let point = NSPoint(x: rect.midX, y: rect.midY)
    let event = try XCTUnwrap(
      NSEvent.mouseEvent(
        with: .rightMouseDown, location: content.convert(point, to: nil), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    let button = [kAXMenuButtonRole, kAXPopUpButtonRole].contains(role)
    var view = content.hitTest(content.convert(point, to: content.superview))
    while let current = view {
      if let menu = (current as? NSPopUpButton)?.menu ?? (button ? nil : current.menu(for: event)) {
        return menu
      }
      view = current.superview
    }
    // メニューの表示の入口は MenuCapture が差し替えてあり、押しても表示も追跡もされない。
    MenuCapture.recorded = nil
    defer { MenuCapture.recorded = nil }
    let action = button ? kAXPressAction : kAXShowMenuAction
    XCTAssertEqual(AXUIElementPerformAction(element, action as CFString), .success)
    let deadline = ContinuousClock.now + .seconds(5)
    while MenuCapture.recorded == nil && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(20))
    }
    return MenuCapture.recorded
  }
  /// 表示したときと同じ順に、開く前の更新、開いた通知、閉じた通知を送る。
  private func open(_ menu: NSMenu) {
    menu.delegate?.menuNeedsUpdate?(menu)
    menu.update()
    menu.delegate?.menuWillOpen?(menu)
  }
  private func close(_ menu: NSMenu) { menu.delegate?.menuDidClose?(menu) }
  /// 名前で見つけた要素のメニューの項目名を `inspect` に渡し、`choice` を選ぶ。
  /// メニューが無ければ空の一覧を渡す。
  func menu(
    _ name: String, selecting choice: String?, file: StaticString = #filePath, line: UInt = #line,
    inspect: @escaping @MainActor ([String]) -> Void
  ) async throws {
    try await eventuallyView(self, { element(name) != nil }, file: file, line: line)
    let row = try XCTUnwrap(element(name), file: file, line: line)
    if let choice {
      try await menu(
        at: row.reference, role: row.role, selection: [choice], file: file, line: line
      ) { inspect($0.items.map(\.title)) }
      return
    }
    guard let menu = try await resolveMenu(row.reference, role: row.role) else {
      inspect([])
      return
    }
    open(menu)
    close(menu)
    inspect(menu.items.map(\.title))
  }
  /// 名前で見つけた要素のメニューを `inspect` に渡し、`selection` の順に項目をたどって選ぶ。
  func menu(
    _ name: String, selection: [String] = [], file: StaticString = #filePath,
    line: UInt = #line, inspect: @MainActor (NSMenu) throws -> Void = { _ in }
  ) async throws {
    try await eventuallyView(self, { element(name) != nil }, file: file, line: line)
    let row = try XCTUnwrap(element(name), file: file, line: line)
    try await menu(
      at: row.reference, role: row.role, selection: selection, file: file, line: line,
      inspect: inspect)
  }
  func menu(
    at element: AXUIElement, role: String = kAXMenuButtonRole, selection: [String] = [],
    file: StaticString = #filePath, line: UInt = #line,
    inspect: @MainActor (NSMenu) throws -> Void = { _ in }
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(5)
    var chosen: (NSMenu, NSMenuItem)?
    do {
      let resolved = try await resolveMenu(element, role: role)
      let initial = try XCTUnwrap(resolved, "メニューを取り出せません", file: file, line: line)
      var opened = [initial]
      defer { for menu in opened.reversed() { close(menu) } }
      open(initial)
      var current = initial
      if let first = selection.first {
        func matchingMenu() -> NSMenu? { opened.first { $0.item(withTitle: first) != nil } }
        while true {
          if let match = matchingMenu() {
            current = match
            break
          }
          if ContinuousClock.now >= deadline {
            let titles = opened.map { $0.items.map(\.title) }
            let message = "メニュー項目「\(first)」を待機。最後の項目: \(titles)"
            XCTFail(message, file: file, line: line)
            throw MenuTimeout(message: message)
          }
          try await Task.sleep(for: .milliseconds(20))
          if matchingMenu() != nil { continue }
          if let next = try await resolveMenu(element, role: role) {
            if let index = opened.firstIndex(where: { $0 === next }) {
              close(opened.remove(at: index))
            }
            open(next)
            opened.append(next)
          }
        }
      }
      try inspect(current)
      for (offset, title) in selection.enumerated() {
        let item = try XCTUnwrap(current.item(withTitle: title), title, file: file, line: line)
        if offset == selection.count - 1 {
          XCTAssertTrue(item.isEnabled, title, file: file, line: line)
          chosen = (current, item)
        } else {
          current = try XCTUnwrap(item.submenu, title, file: file, line: line)
          opened.append(current)
          open(current)
        }
      }
    }
    if let (menu, item) = chosen {
      let index = try XCTUnwrap(
        menu.items.firstIndex { $0 === item }, item.title, file: file, line: line)
      menu.performActionForItem(at: index)
    }
    await refresh()
  }
  func pressAlertButton(_ name: String) async throws {
    func buttons(_ view: NSView) -> [NSButton] {
      (view as? NSButton).map { [$0] } ?? view.subviews.flatMap(buttons)
    }
    let views = ([window] + window.sheets).compactMap(\.contentView)
    let button = try XCTUnwrap(views.flatMap(buttons).first { $0.title == name })
    let sheet = window.attachedSheet
    let dismissed = XCTNSNotificationExpectation(
      name: NSWindow.didEndSheetNotification, object: window)
    button.performClick(nil)
    if let sheet {
      let result = await XCTWaiter.fulfillment(of: [dismissed], timeout: 5)
      XCTAssertEqual(result, .completed)
      try await eventually(
        { (sheet.isVisible, self.window.attachedSheet) },
        until: {
          !$0.0 && $0.1 !== sheet
        })
    }
    await refresh()
  }
  func focusTextField(
    index: Int = 0, file: StaticString = #filePath, line: UInt = #line
  ) async throws {
    func field() -> ViewElement? {
      snapshot.filter { $0.role == kAXTextFieldRole && $0.enabled }.dropFirst(index).first
    }
    let deadline = ContinuousClock.now + .seconds(5)
    var result = AXError.success
    var element: ViewElement?
    repeat {
      await refresh()
      element = field()
      if let element {
        result = AXUIElementSetAttributeValue(
          element.reference, kAXFocusedAttribute as CFString, kCFBooleanTrue)
      }
      try await Task.sleep(for: .milliseconds(20))
      if let element, isEditing(element.reference) { break }
    } while ContinuousClock.now < deadline
    let focused = try XCTUnwrap(element, file: file, line: line)
    XCTAssertTrue(
      isEditing(focused.reference),
      "text field did not take focus: ax=\(result.rawValue) key=\(window.isKeyWindow) "
        + "responder=\(String(describing: window.firstResponder))",
      file: file, line: line)
    await refresh()
  }
  /// 入力欄の編集が始まっているかを、ファーストレスポンダの入力用のビューが
  /// その入力欄の位置にあるかで確かめる。アプリが前面にないと、アクセシビリティの
  /// フォーカスの属性は真にならないため使わない。
  func isEditing(_ element: AXUIElement) -> Bool {
    guard let editor = window.firstResponder as? NSTextView,
      let field = editor.delegate as? NSView, let content = window.contentView,
      let rect = try? contentRect(of: element, in: window)
    else { return false }
    return content.convert(field.bounds, from: field).contains(NSPoint(x: rect.midX, y: rect.midY))
  }
  /// 識別子で見つけた入力欄の入力を、アクセシビリティの操作で確定する。
  func confirm(_ name: String, file: StaticString = #filePath, line: UInt = #line) async throws {
    try await eventuallyView(self, { element(name) != nil }, file: file, line: line)
    let element = try XCTUnwrap(element(name), file: file, line: line)
    let result = AXUIElementPerformAction(element.reference, kAXConfirmAction as CFString).rawValue
    XCTAssertEqual(result, AXError.success.rawValue, file: file, line: line)
    await refresh()
  }
  func setTextField(_ value: String, file: StaticString = #filePath, line: UInt = #line)
    async throws
  {
    await refresh()
    let fields = snapshot.filter { $0.role == kAXTextFieldRole }
    let element = try XCTUnwrap(
      fields.first { isEditing($0.reference) } ?? fields.first, file: file, line: line)
    let result = AXUIElementSetAttributeValue(
      element.reference, kAXValueAttribute as CFString, value as CFString
    ).rawValue
    XCTAssertEqual(result, AXError.success.rawValue, file: file, line: line)
    try await eventually(
      {
        var current: CFTypeRef?
        AXUIElementCopyAttributeValue(element.reference, kAXValueAttribute as CFString, &current)
        return current as? String
      }, file: file, line: line, until: { $0 == value })
    await refresh()
  }
}

@MainActor func eventuallyView(
  _ host: ViewHarness, _ condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line
) async throws {
  try await eventuallyView(host, reading: condition, file: file, line: line, until: { $0 })
}

@MainActor func eventuallyView<State>(
  _ host: ViewHarness, reading read: () -> State, timeout: Duration = .seconds(5),
  file: StaticString = #filePath,
  line: UInt = #line,
  until matches: (State) -> Bool
) async throws {
  let deadline = ContinuousClock.now + timeout
  while true {
    await host.refresh()
    let state = read()
    if matches(state) { return }
    if ContinuousClock.now >= deadline {
      XCTFail(
        host.waitFailure(state, file: file, line: line),
        file: file, line: line)
      return
    }
    try await Task.sleep(for: .milliseconds(20))
  }
}

class IntegrationTestCase: XCTestCase {
  override func record(_ issue: XCTIssue) {
    var issue = issue
    let images: [(String, Data)] =
      Thread.isMainThread
      ? MainActor.assumeIsolated {
        NSApp.windows.filter(\.isVisible).compactMap { window in
          guard let view = window.contentView,
            let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
          else { return nil }
          view.cacheDisplay(in: view.bounds, to: bitmap)
          return bitmap.representation(using: .png, properties: [:]).map { (window.title, $0) }
        }
      } : []
    for (title, png) in images {
      let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
      attachment.name = title
      issue.add(attachment)
    }
    super.record(issue)
  }
}
