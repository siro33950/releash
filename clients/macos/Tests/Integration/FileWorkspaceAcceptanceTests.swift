import AppKit
import ApplicationServices
import SwiftUI
import XCTest

@testable import Releash

final class FileWorkspaceAcceptanceTests: IntegrationTestCase {
  @MainActor private func panel(center: Bool = false) async throws -> (
    TestHTTPClient, AppModel, ViewHarness
  ) {
    XCTAssertEqual(AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 0.2), .success)
    addTeardownBlock {
      AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 0)
    }
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    let host = await ViewHarness(
      HStack {
        if center { WorkspacePaneView(model: model) }
        RightPanelView(expanded: .constant(true), model: model)
      },
      size: NSSize(width: center ? 1400 : 1000, height: 700))
    try await host.press("ファイル")
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        snapshot.contains { $0.target == "directory" }
      })
    return (http, model, host)
  }

  private func entry(_ path: String, directory: Bool = false) -> Releash_Client_V1_DirectoryEntry {
    .with {
      $0.path = path
      $0.name = URL(fileURLWithPath: path).lastPathComponent
      $0.directory = directory
    }
  }

  private func publish(
    _ http: TestHTTPClient, directory: String = ".",
    entries: [Releash_Client_V1_DirectoryEntry]
  ) throws {
    var payload = Releash_Client_V1_StatePayload()
    payload.directory.entries = entries
    payload.directory.order = entries.map(\.path)
    try http.publish(payload, target: "directory", args: ["/repo", directory])
  }

  @MainActor private func enterSearch(_ value: String, in host: ViewHarness) async throws {
    try await host.focusTextField()
    let editor = try XCTUnwrap(host.window.firstResponder as? NSTextView)
    editor.insertText(
      value, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
    await host.refresh()
  }

  @MainActor private func publishFile(_ name: String, http: TestHTTPClient) async throws {
    let args = ["/repo", name, "head"]
    let threadArgs = ["/repo", name]
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        snapshot.contains { $0.target == "file-tab" && $0.args == args }
          && snapshot.contains { $0.target == "file-threads" && $0.args == threadArgs }
      })
    var payload = Releash_Client_V1_StatePayload()
    payload.fileTab.initialMode = "file"
    payload.fileTab.view.textDiff.path = name
    payload.fileTab.view.textDiff.original = ""
    payload.fileTab.view.textDiff.modified = "fn main() {}\n"
    try http.publish(payload, target: "file-tab", args: args)
    try http.publish(
      .with { $0.fileThreads = .init() }, target: "file-threads", args: threadArgs)
  }

  @MainActor private func views<T: NSView>(_ view: NSView, of type: T.Type) -> [T] {
    (view as? T).map { [$0] } ?? view.subviews.flatMap { views($0, of: type) }
  }

  @MainActor private func element(_ name: String, in host: ViewHarness, role: String? = nil) throws
    -> AXUIElement
  {
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
      var value: CFTypeRef?
      AXUIElementCopyAttributeValue(element, name as CFString, &value)
      return value
    }
    func find(_ element: AXUIElement) -> AXUIElement? {
      if role == nil || attribute(element, kAXRoleAttribute) as? String == role,
        [kAXIdentifierAttribute, kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
          .contains(where: {
            attribute(element, $0) as? String == name
          })
      {
        return element
      }
      for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if let found = find(child) { return found }
      }
      return nil
    }
    guard let found = find(try accessibilityWindow(host.window)) else {
      throw NSError(
        domain: "FileWorkspaceAcceptance", code: 1,
        userInfo: [NSLocalizedDescriptionKey: "Missing accessibility element: \(name)"])
    }
    return found
  }

  @MainActor private func frame(_ name: String, in host: ViewHarness, role: String? = nil) throws
    -> CGRect
  {
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
      var value: CFTypeRef?
      AXUIElementCopyAttributeValue(element, name as CFString, &value)
      return value
    }
    let element = try element(name, in: host, role: role)
    var position = CGPoint.zero
    var size = CGSize.zero
    XCTAssertTrue(
      AXValueGetValue(
        try XCTUnwrap(attribute(element, kAXPositionAttribute)) as! AXValue, .cgPoint, &position))
    XCTAssertTrue(
      AXValueGetValue(
        try XCTUnwrap(attribute(element, kAXSizeAttribute)) as! AXValue, .cgSize, &size))
    return CGRect(origin: position, size: size)
  }

  @MainActor private func renderedControl(_ name: String, in host: ViewHarness) throws -> [UInt8] {
    let view = try XCTUnwrap(host.window.contentView)
    view.layoutSubtreeIfNeeded()
    view.displayIfNeeded()
    let rect = try contentRect(of: element(name, in: host), in: host.window)
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: rect))
    view.cacheDisplay(in: rect, to: bitmap)
    var pixels: [UInt8] = []
    for y in 0..<bitmap.pixelsHigh {
      for x in 0..<bitmap.pixelsWide {
        let color = try XCTUnwrap(bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB))
        pixels += [
          color.redComponent, color.greenComponent, color.blueComponent, color.alphaComponent,
        ]
        .map { UInt8((min(1, max(0, $0)) * 255).rounded()) }
      }
    }
    XCTAssertGreaterThan(
      Set(
        stride(from: 0, to: pixels.count, by: 4).map {
          Array(pixels[$0..<($0 + 4)])
        }
      ).count, 1, "コントロールの描画が単色で、アイコンを確認できません: \(name)")
    return pixels
  }

  @MainActor private func clickRow(_ path: String, in host: ViewHarness) async throws {
    try await eventuallyView(host) { host.element("file:\(path)") != nil }
    let row = try host.tableRow("file:\(path)")
    let rect = try contentRect(of: row, in: host.window)
    let point = try XCTUnwrap(host.window.contentView).convert(
      NSPoint(x: rect.midX, y: rect.midY), to: nil)
    let up = try XCTUnwrap(
      NSEvent.mouseEvent(
        with: .leftMouseUp, location: point, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: host.window.windowNumber, context: nil, eventNumber: 1,
        clickCount: 1, pressure: 0))
    let down = try XCTUnwrap(
      NSEvent.mouseEvent(
        with: .leftMouseDown, location: point, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: host.window.windowNumber, context: nil, eventNumber: 1,
        clickCount: 1, pressure: 1))
    NSApp.postEvent(up, atStart: true)
    host.window.sendEvent(down)
    await host.refresh()
  }

  @MainActor private func tabFrame(_ name: String, in host: ViewHarness) throws -> CGRect {
    try frame(name, in: host, role: kAXButtonRole)
  }

  @MainActor private func selected(_ name: String, in host: ViewHarness) throws -> Bool {
    var value: CFTypeRef?
    AXUIElementCopyAttributeValue(
      try element(name, in: host, role: kAXButtonRole), kAXSelectedAttribute as CFString, &value)
    return value as? Bool == true
  }

  @MainActor private func strip(_ name: String, in host: ViewHarness) throws -> [String] {
    var node = try element(name, in: host, role: kAXButtonRole)
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
      var value: CFTypeRef?
      AXUIElementCopyAttributeValue(element, name as CFString, &value)
      return value
    }
    while attribute(node, kAXRoleAttribute) as? String != kAXScrollAreaRole {
      node = try XCTUnwrap(attribute(node, kAXParentAttribute)) as! AXUIElement
    }
    func titles(_ element: AXUIElement) -> [String] {
      let title =
        attribute(element, kAXTitleAttribute) as? String ?? attribute(
          element, kAXDescriptionAttribute) as? String ?? ""
      let own =
        attribute(element, kAXRoleAttribute) as? String == kAXButtonRole
          && (title.hasSuffix(".rs") || title.hasPrefix("Terminal "))
        ? [title] : []
      return own
        + (attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap(titles)
    }
    return titles(node)
  }

  @MainActor private func files(
    _ names: [String] = ["first.rs", "second.rs"], center: Bool = false,
    additionalFiles: [String] = []
  )
    async throws -> (TestHTTPClient, AppModel, ViewHarness)
  {
    let (http, model, host) = try await panel(center: center)
    try publish(http, entries: (names + additionalFiles).map { entry($0) })
    for name in names {
      try await clickRow(name, in: host)
      try await eventuallyView(host) { (try? self.tabFrame(name, in: host)) != nil }
      try await publishFile(name, http: http)
      try await eventuallyView(host) { host.element("file-content") != nil }
    }
    return (http, model, host)
  }

  @MainActor private func splitFiles(_ model: AppModel, in host: ViewHarness) async throws {
    guard case .pane(_, let tabs, _) = try model.filePanes.layout() else {
      return XCTFail("分割前のタブ領域が 1 つでない")
    }
    let first = try XCTUnwrap(tabs.first { $0.title == "first.rs" })
    let rest = tabs.filter { $0.id != first.id }
    try model.filePanes.restore(
      .split(
        id: UUID().uuidString, axis: .vertical, ratio: 0.5,
        first: .pane(id: UUID().uuidString, tabs: rest, active: rest.first?.id),
        second: .pane(id: UUID().uuidString, tabs: [first], active: first.id)))
    try await eventuallyView(host) { (try? self.strip("first.rs", in: host)) == ["first.rs"] }
  }

  @MainActor func test_ファイル面_b001_選んだ時点で一覧とタブ領域が左右に出る() async throws {
    // Given / When
    let (_, model, host) = try await panel()
    defer { host.close() }
    // Then
    let content = try XCTUnwrap(host.window.contentView)
    let outline = try XCTUnwrap(views(content, of: NSOutlineView.self).first)
    let split = try XCTUnwrap(
      views(content, of: NSSplitView.self)
        .first { $0.isVertical && $0.arrangedSubviews.count == 2 })
    XCTAssertTrue(outline.isDescendant(of: split.arrangedSubviews[0]))
    XCTAssertGreaterThan(split.arrangedSubviews[1].frame.width, 0)
    await model.stop()
  }

  @MainActor func test_ファイルタブ_b002_一覧から本文を開いても中央のタブは増えない() async throws {
    // Given
    let (http, model, host) = try await files([], center: true)
    defer { host.close() }
    let pane = try XCTUnwrap(model.panes.controller.focusedPaneId)
    model.panes.open(.terminal, in: pane)
    try await eventuallyView(host) { host.element("Terminal 1") != nil }
    let centerTabs = try strip("Terminal 1", in: host)
    try publish(http, entries: [entry("first.rs")])
    // When
    try await clickRow("first.rs", in: host)
    try await publishFile("first.rs", http: http)
    // Then
    try await eventuallyView(host) {
      host.element("file-content") != nil
        && host.element("first.rs") != nil
        && host.element("Terminal 1") != nil
        && (try? (strip("first.rs", in: host) == ["first.rs"])) == true
        && (try? (strip("Terminal 1", in: host) == centerTabs)) == true
        && host.element("file-path")?.value == "first.rs"
        && (try? (frame("file-content", in: host).minX > tabFrame("Terminal 1", in: host).maxX))
          == true
    }
    await model.stop()
  }

  @MainActor func test_ファイルタブ_b003_既存のタブを増やさず選ぶ() async throws {
    // Given
    let (_, model, host) = try await files()
    defer { host.close() }
    XCTAssertTrue(try selected("second.rs", in: host))
    let tabs = try strip("first.rs", in: host)
    // When
    try await clickRow("first.rs", in: host)
    // Then
    try await eventuallyView(host) {
      (try? self.selected("first.rs", in: host)) == true
        && (try? (strip("first.rs", in: host) == tabs)) == true
    }
    await model.stop()
  }

  @MainActor func test_ファイルタブ_b006_フォーカスのある領域へ開く() async throws {
    // Given
    let (_, model, host) = try await files(additionalFiles: ["third.rs"])
    defer { host.close() }
    try await splitFiles(model, in: host)
    try await host.press("first.rs")
    let other = try strip("second.rs", in: host)
    // When
    try await clickRow("third.rs", in: host)
    // Then
    try await eventuallyView(host) {
      Set((try? self.strip("first.rs", in: host)) ?? []) == ["first.rs", "third.rs"]
        && host.element("second.rs") != nil
        && (try? (strip("second.rs", in: host) == other)) == true
    }
    await model.stop()
  }

  @MainActor func test_ファイルタブ_b007_閉じたタブだけが消える() async throws {
    // Given
    let (_, model, host) = try await files()
    defer { host.close() }
    let tab = try element("first.rs", in: host, role: kAXButtonRole)
    var actions: CFArray?
    XCTAssertEqual(AXUIElementCopyActionNames(tab, &actions), .success)
    let close = try XCTUnwrap(
      (actions as? [String])?.first { action in
        var description: CFString?
        AXUIElementCopyActionDescription(tab, action as CFString, &description)
        return action == "Close Tab" || description as String? == "Close Tab"
      })
    // When
    XCTAssertEqual(AXUIElementPerformAction(tab, close as CFString), .success)
    // Then
    try await eventuallyView(host) { (try? self.strip("second.rs", in: host)) == ["second.rs"] }
    await model.stop()
  }

  @MainActor func test_ファイル面_b014_worktreeを選び直すと開いていたタブが戻る() async throws {
    // Given
    let (http, model, host) = try await files(["first.rs"])
    defer { host.close() }
    // When
    model.selectWorktree("/other")
    try await eventuallyView(
      host,
      reading: {
        (
          loaded: model.layoutLoaded, selectedWorktree: model.selectedWorktree,
          subscriptions: http.state.withLock {
            $0.subscriptions.map { (target: $0.target, args: $0.args) }
          }
        )
      },
      until: { observed in
        observed.selectedWorktree == "/other" && observed.loaded
          && observed.subscriptions.contains(where: {
            $0.target == "directory" && $0.args.first == "/other"
          })
      })
    try await eventuallyView(host) {
      (try? self.element("first.rs", in: host, role: kAXButtonRole)) == nil
    }
    model.selectWorktree("/repo")
    try await eventually(
      { (model.selectedWorktree, model.layoutLoaded) },
      until: {
        $0.0 == "/repo" && $0.1
      })
    try await host.press("ファイル")
    // Then
    try await eventuallyView(host) { (try? self.strip("first.rs", in: host)) == ["first.rs"] }
    await model.stop()
  }

  @MainActor func test_ファイル面_b015_b016_別の面へ切り替えて戻る() async throws {
    // Given
    let (http, model, host) = try await files(["first.rs"])
    defer { host.close() }
    for surface in ["Node", "Source Control", "Thread"] {
      // When / Then
      try await host.press(surface)
      try await eventuallyView(host) {
        host.element("file:first.rs") == nil && host.element("file-path") == nil
          && (try? self.element("first.rs", in: host, role: kAXButtonRole)) == nil
      }
      let previous = http.state.withLock { Set($0.subscriptions.map(\.subscriptionID)) }
      try await host.press("ファイル")
      try await eventually(
        { http.state.withLock { $0.subscriptions } },
        until: { snapshot in
          snapshot.contains {
            $0.target == "directory" && $0.args == ["/repo", "."]
              && !previous.contains($0.subscriptionID)
          }
        })
      try publish(http, entries: [entry("first.rs")])
      try await eventuallyView(host) {
        host.element("file:first.rs") != nil && host.element("file-path") != nil
          && (try? self.strip("first.rs", in: host)) == ["first.rs"]
      }
    }
    await model.stop()
  }

  @MainActor func test_ファイル面_b017_b027_b035_ヘッダーと外部エディタへの対象を確認する() async throws {
    // Given
    let (http, model, host) = try await panel()
    defer { host.close() }
    try publish(http, entries: [entry("file.rs")])
    // When
    try await clickRow("file.rs", in: host)
    // Then
    try await eventuallyView(host) {
      host.element("差分のみ") != nil && host.element("IDE で開く") != nil
        && host.element("file-mode") != nil && host.element("file-open-editor") != nil
    }
    let search = try XCTUnwrap(
      views(try XCTUnwrap(host.window.contentView), of: NSTextField.self).first { $0.isEditable })
    let searchFrame = host.window.convertToScreen(search.convert(search.bounds, to: nil))
    let changedFrame = try frame("差分のみ", in: host)
    let editorFrame = try frame("IDE で開く", in: host)
    XCTAssertLessThanOrEqual(searchFrame.maxX, changedFrame.minX)
    XCTAssertLessThanOrEqual(changedFrame.maxX, editorFrame.minX)
    for (actual, reference) in [("差分のみ", "file-mode"), ("IDE で開く", "file-open-editor")] {
      XCTAssertEqual(host.element(actual)?.role, host.element(reference)?.role)
      let actualFrame = try frame(actual, in: host)
      let referenceFrame = try frame(reference, in: host)
      XCTAssertEqual(actualFrame.width, referenceFrame.width, accuracy: 0.5)
      XCTAssertEqual(actualFrame.height, referenceFrame.height, accuracy: 0.5)
      let actualPixels = try renderedControl(actual, in: host)
      let referencePixels = try renderedControl(reference, in: host)
      XCTAssertTrue(
        actualPixels == referencePixels,
        "\(actual) と \(reference) のアイコン・表示ラベル・スタイルの描画が一致しません")
    }
    // When
    try await host.press("IDE で開く")
    // Then
    let worktreeRequests = try await eventually(
      { http.requests("OpenInEditor") }, until: { $0.count == 1 })
    let worktree = try Releash_Client_V1_OpenInEditorRequest(
      serializedBytes: XCTUnwrap(worktreeRequests.first?.message))
    XCTAssertEqual(worktree.worktreePath, "/repo")
    XCTAssertFalse(worktree.hasFile)
    // When
    try await host.press("file-open-editor")
    // Then
    let fileRequests = try await eventually(
      { http.requests("OpenInEditor") }, until: { $0.count == 2 })
    let file = try Releash_Client_V1_OpenInEditorRequest(
      serializedBytes: XCTUnwrap(fileRequests.last?.message))
    XCTAssertEqual(file.worktreePath, "/repo")
    XCTAssertEqual(file.file, "file.rs")
    await model.stop()
  }

  @MainActor func test_ファイル一覧_b018_b022_b023_b025_b026_絞り込みをやめると元の開閉状態へ戻る() async throws {
    for search in [true, false] {
      // Given
      let (http, model, host) = try await panel()
      defer { host.close() }
      try publish(
        http, entries: [entry("opened", directory: true), entry("closed", directory: true)])
      try await eventuallyView(host) { host.element("file:opened") != nil }
      try await host.setRowExpanded("file:opened", true)
      try await eventually(
        { http.state.withLock { $0.subscriptions } },
        until: { snapshot in
          snapshot.contains { $0.target == "directory" && $0.args.last == "opened" }
        })
      try publish(http, directory: "opened", entries: [entry("opened/ordinary.rs")])
      try await eventuallyView(host) { host.element("file:opened/ordinary.rs") != nil }
      if search {
        try await enterSearch("needle", in: host)
      } else {
        try await host.press("差分のみ")
      }
      let args = search ? ["/repo", "name=needle"] : ["/repo", "changed=true"]
      try await eventually(
        { http.state.withLock { $0.subscriptions } },
        until: { snapshot in
          snapshot.contains { $0.target == "filtered-files" && $0.args == args }
        })
      var changedMatch = entry("closed/needle.rs")
      changedMatch.status = "modified"
      let cleanMatch = entry("closed/needle-clean.rs")
      var changedOther = entry("closed/other.rs")
      changedOther.status = "modified"
      var payload = Releash_Client_V1_StatePayload()
      payload.filteredFiles.directories = [
        .with {
          $0.path = "."
          $0.entries = [entry("closed", directory: true)]
        },
        .with {
          $0.path = "closed"
          $0.entries = [changedMatch, search ? cleanMatch : changedOther]
        },
      ]
      try http.publish(payload, target: "filtered-files", args: args)
      try await eventuallyView(host) {
        guard host.element("file:closed/needle.rs") != nil,
          let row = try? host.tableRow("file:closed")
        else { return false }
        var value: CFTypeRef?
        let expanded =
          AXUIElementCopyAttributeValue(row, kAXDisclosingAttribute as CFString, &value) == .success
          && value as? Bool == true
        return host.element("file:\(search ? cleanMatch.path : changedOther.path)") != nil
          && host.element("file:opened/ordinary.rs") == nil
          && host.element("file:\(search ? changedOther.path : cleanMatch.path)") == nil
          && expanded
      }
      if search {
        try await host.press("差分のみ")
        let combined = ["/repo", "name=needle", "changed=true"]
        try await eventually(
          { http.state.withLock { $0.subscriptions } },
          until: { snapshot in
            snapshot.contains { $0.target == "filtered-files" && $0.args == combined }
          })
        var combinedPayload = payload
        combinedPayload.filteredFiles.directories[1].entries = [changedMatch]
        try http.publish(combinedPayload, target: "filtered-files", args: combined)
        try await eventuallyView(host) {
          host.element("file:closed/needle.rs") != nil
            && host.element("file:closed/needle-clean.rs") == nil
            && host.element("file:closed/other.rs") == nil
            && host.element("file:opened/ordinary.rs") == nil
        }
        let previousCount = http.state.withLock { $0.subscriptions.count }
        try await host.press("差分のみ")
        try await eventually(
          { http.state.withLock { Array($0.subscriptions.dropFirst(previousCount)) } },
          until: { snapshot in
            snapshot.contains { $0.target == "filtered-files" && $0.args == args }
          })
        try http.publish(payload, target: "filtered-files", args: args)
        try await eventuallyView(host) { host.element("file:closed/needle-clean.rs") != nil }
      }
      // When
      if search {
        try await enterSearch("", in: host)
      } else {
        try await host.press("差分のみ")
      }
      try publish(
        http, entries: [entry("opened", directory: true), entry("closed", directory: true)])
      try publish(http, directory: "opened", entries: [entry("opened/ordinary.rs")])
      // Then
      try await eventuallyView(host) {
        host.element("file:opened/ordinary.rs") != nil
          && host.element("file:closed/needle.rs") == nil
          && [("opened", true), ("closed", false)].allSatisfy { name, expanded in
            guard let row = try? host.tableRow("file:\(name)") else { return false }
            var value: CFTypeRef?
            return AXUIElementCopyAttributeValue(row, kAXDisclosingAttribute as CFString, &value)
              == .success
              && value as? Bool == expanded
          }
      }
      await model.stop()
    }
  }
  @MainActor func test_ファイル検索_b032_b033_一部の結果のときだけ絞り込みを促す() async throws {
    // Given
    let (http, model, host) = try await panel()
    defer { host.close() }
    try await enterSearch("needle", in: host)
    try await eventually(
      { http.state.withLock { $0.subscriptions } },
      until: { snapshot in
        snapshot.contains { $0.target == "filtered-files" }
      })
    for truncated in [false, true, false] {
      var payload = Releash_Client_V1_StatePayload()
      payload.filteredFiles.truncated = truncated
      payload.filteredFiles.directories = [
        .with {
          $0.path = "."
          $0.entries = (0..<512).map { entry("needle-\($0).rs") }
        }
      ]
      // When
      try http.publish(payload, target: "filtered-files")
      // Then
      try await eventuallyView(host) {
        guard host.element("file:needle-0.rs") != nil else { return false }
        let partial = host.texts().contains { $0.contains("一部") }
        let refine = host.texts().contains { $0.contains("入力") && $0.contains("絞") }
        guard let content = host.window.contentView,
          let outline = views(content, of: NSOutlineView.self).first,
          outline.numberOfRows == 512, partial == truncated, refine == truncated
        else { return false }
        guard truncated else { return true }
        guard let message = host.texts().first(where: { $0.contains("一部") }) else { return false }
        return (try? (frame(message, in: host).minY >= frame("差分のみ", in: host).maxY)) == true
      }
    }
    await model.stop()
  }

  @MainActor func test_ファイル検索_b034_続けて入力したとき途中の検索結果を出さない() async throws {
    // Given
    let (http, model, host) = try await panel()
    defer { host.close() }
    try publish(http, entries: [entry("closed", directory: true)])
    try await eventuallyView(host) { host.element("file:closed") != nil }
    let candidates = [entry("closed/alpha.rs"), entry("closed/ab.rs")]
    let responder = Task { @MainActor in
      var delivered = Set<String>()
      while !Task.isCancelled {
        let subscriptions = http.state.withLock {
          $0.subscriptions.filter { $0.target == "filtered-files" }
        }
        for subscription in subscriptions
        where delivered.insert(subscription.subscriptionID).inserted {
          var payload = Releash_Client_V1_StatePayload()
          let matches =
            subscription.args.last == "name=a"
            ? candidates : (subscription.args.last == "name=ab" ? [candidates[1]] : [])
          payload.filteredFiles.directories = [
            .with {
              $0.path = "."
              $0.entries = [entry("closed", directory: true)]
            },
            .with {
              $0.path = "closed"
              $0.entries = matches
            },
          ]
          try http.publish(payload, target: "filtered-files", args: subscription.args)
        }
        try await Task.sleep(for: .milliseconds(10))
      }
    }
    defer { responder.cancel() }
    try await host.focusTextField()
    let editor = try XCTUnwrap(host.window.firstResponder as? NSTextView)
    var observedFirstOnly = false
    var observations = 0
    let observer = Task { @MainActor in
      while !Task.isCancelled {
        await host.refresh()
        observations += 1
        observedFirstOnly = observedFirstOnly || host.element("file:closed/alpha.rs") != nil
        try await Task.sleep(for: .milliseconds(1))
      }
    }
    defer { observer.cancel() }
    // When: allow rendering and the observer to run between keystrokes.
    let firstInput = ContinuousClock.now
    editor.insertText("a", replacementRange: NSRange(location: NSNotFound, length: 0))
    try await Task.sleep(for: .milliseconds(100))
    let interval = firstInput.duration(to: .now)
    XCTAssertLessThan(interval, .milliseconds(250), "入力間隔が受入条件を外れました")
    XCTAssertGreaterThan(observations, 0, "文字入力の間に画面が観測されませんでした")
    editor.insertText("b", replacementRange: NSRange(location: NSNotFound, length: 0))
    // Then
    try await eventuallyView(host) { host.element("file:closed/ab.rs") != nil }
    observedFirstOnly = observedFirstOnly || host.element("file:closed/alpha.rs") != nil
    XCTAssertFalse(observedFirstOnly, "途中の一覧に alpha.rs が表示されました")
    XCTAssertNil(host.element("file:closed/alpha.rs"))
    await model.stop()
  }
}
