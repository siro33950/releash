import AppKit
import ApplicationServices
import ObjectiveC
import XCTest

@testable import Releash

/// 画面の外に置いても、表示中として描画と更新を続けるウィンドウ。
/// シートを付けるときなどに AppKit が画面の中へ動かそうとしても、画面の外に留める。
final class OffscreenWindow: NSWindow {
  override var occlusionState: NSWindow.OcclusionState { .visible }
  override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
    frameRect
  }
  override func setFrame(_ frameRect: NSRect, display flag: Bool) {
    super.setFrame(offscreen(frameRect), display: flag)
  }
  override func setFrame(_ frameRect: NSRect, display displayFlag: Bool, animate animateFlag: Bool)
  {
    super.setFrame(offscreen(frameRect), display: displayFlag, animate: false)
  }
  override func setFrameOrigin(_ point: NSPoint) {
    super.setFrameOrigin(offscreen(NSRect(origin: point, size: frame.size)).origin)
  }
  override func setFrameTopLeftPoint(_ point: NSPoint) {
    setFrameOrigin(NSPoint(x: point.x, y: point.y - frame.height))
  }
}

/// 矩形がどこかの画面と重なるなら、大きさを保ったまま全画面の左下の外へ移す。
@MainActor func offscreen(_ rect: NSRect) -> NSRect {
  let screens = NSScreen.screens.map(\.frame)
  guard screens.contains(where: { !$0.intersection(rect).isEmpty }) else { return rect }
  let all = screens.reduce(NSRect.zero) { $0.union($1) }
  return NSRect(
    x: all.minX - rect.width - 100, y: all.minY - rect.height - 100, width: rect.width,
    height: rect.height)
}

/// どの画面とも重ならない位置に置き、前面化もキーウィンドウ化もせずに表示する。
@MainActor func orderOffscreen(_ window: NSWindow) {
  // 位置の自動保存は製品と同じ defaults に書くため、画面外の位置を残さない。
  window.setFrameAutosaveName("")
  window.setFrameOrigin(offscreen(window.frame).origin)
  // アクセシビリティのウィンドウ一覧は、作業中の Space に無いウィンドウを返さない。
  // 実行中に利用者が Space を切り替えても読めるよう、どの Space にも置く。
  window.collectionBehavior.insert(.canJoinAllSpaces)
  window.orderBack(nil)
  window.displayIfNeeded()
}

/// 製品のウィンドウとメニューバーの項目を画面に出さず、表示を求めたウィンドウを記録する。
@MainActor final class PresentedWindows {
  private(set) var windows: [NSWindow] = []
  init(_ delegate: WorkspaceWindows) {
    delegate.statusBar = NSStatusBar()
    delegate.present = { window in
      self.windows.append(window)
      orderOffscreen(window)
    }
  }
}

/// 自プロセスのアクセシビリティのウィンドウ一覧から、題名が `window` と一致するウィンドウを返す。
/// 見つからなければ失敗を記録せずに、その時点の一覧とウィンドウの状態を持つエラーを throw する。
@MainActor func accessibilityWindow(_ window: NSWindow) throws -> AXUIElement {
  var windows: CFTypeRef?
  let result = AXUIElementCopyAttributeValue(
    AXUIElementCreateApplication(ProcessInfo.processInfo.processIdentifier),
    kAXWindowsAttribute as CFString, &windows)
  let elements = windows as? [AXUIElement] ?? []
  let titles = elements.map {
    var title: CFTypeRef?
    AXUIElementCopyAttributeValue($0, kAXTitleAttribute as CFString, &title)
    return title as? String ?? ""
  }
  if let index = titles.firstIndex(of: window.title) { return elements[index] }
  throw CLIFailure(
    message: "Missing accessibility window: AXError=\(result.rawValue) titles=\(titles) "
      + "title=\(window.title) isVisible=\(window.isVisible) "
      + "isOnActiveSpace=\(window.isOnActiveSpace) frame=\(window.frame) "
      + "collectionBehavior=\(window.collectionBehavior.rawValue) NSApp.isHidden=\(NSApp.isHidden)")
}

/// アクセシビリティの枠（主画面の左上が原点）を、ウィンドウの contentView の座標に直す。
/// 取れないときは失敗を記録せずに throw し、`try?` で取れるまで待つ呼び出し元が使えるようにする。
@MainActor func contentRect(of element: AXUIElement, in window: NSWindow) throws -> NSRect {
  func frame(_ element: AXUIElement) throws -> CGRect {
    var value: CFTypeRef?
    AXUIElementCopyAttributeValue(element, "AXFrame" as CFString, &value)
    var rect = CGRect.zero
    guard let value, CFGetTypeID(value) == AXValueGetTypeID(),
      AXValueGetValue(value as! AXValue, .cgRect, &rect)
    else { throw CLIFailure(message: "Missing accessibility frame") }
    return rect
  }
  let outer = try frame(accessibilityWindow(window))
  let inner = try frame(element)
  let local = NSRect(
    x: inner.minX - outer.minX, y: outer.maxY - inner.maxY, width: inner.width,
    height: inner.height)
  return try XCTUnwrap(window.contentView).convert(local, from: nil)
}

/// テスト bundle の中ではメニューを画面に出さないため、NSMenu の表示の入口（名前が `popUp` /
/// `_popUp` で始まるメソッド）を読み込み時に一度だけ差し替え、プロセスの終了まで戻さない。
/// 差し替えた処理は表示もイベントの追跡もせず、渡されたメニューを記録するだけにする。
/// SwiftUI の Menu は非公開の `_popUpMenuRelativeToRect:...` で表示され、
/// 公開の API には開かずに中身を読む方法が無いため、この非公開の名前に頼る。
enum MenuCapture {
  nonisolated(unsafe) static var recorded: NSMenu?

  fileprivate static func install() {
    for type in [NSMenu.self, object_getClass(NSMenu.self)].compactMap({ $0 }) {
      var count: UInt32 = 0
      guard let methods = class_copyMethodList(type, &count) else { continue }
      defer { free(methods) }
      for method in UnsafeBufferPointer(start: methods, count: Int(count)) {
        let name = NSStringFromSelector(method_getName(method))
        guard name.hasPrefix("popUp") || name.hasPrefix("_popUp") else { continue }
        let returnType = method_copyReturnType(method)
        defer { free(returnType) }
        let block: Any =
          switch (type === NSMenu.self, ["B", "c"].contains(String(cString: returnType))) {
          case (true, true):
            { (menu: NSMenu) -> Bool in
              recorded = menu
              return false
            } as @convention(block) (NSMenu) -> Bool
          case (true, false):
            { (menu: NSMenu) in recorded = menu } as @convention(block) (NSMenu) -> Void
          case (false, _):
            { (_: AnyObject, menu: NSMenu) in recorded = menu }
              as @convention(block) (AnyObject, NSMenu) -> Void
          }
        method_setImplementation(method, imp_implementationWithBlock(block))
      }
    }
  }
}

/// 単体テストと統合テストの各テストで、このプロセスのウィンドウが画面に出ていないこと、
/// アプリが前面にないこと、メニューの追跡が始まっていないことを検査し、破ったテストを失敗させる。
@objc(ReleashScreenPolicy)
final class ScreenPolicy: NSObject, XCTestObservation,
  @unchecked Sendable
{
  private var testCase: XCTestCase?
  private var reported = false
  private var observers: [NSObjectProtocol] = []

  override init() {
    super.init()
    MenuCapture.install()
    XCTestObservationCenter.shared.addTestObserver(self)
  }

  func testCaseWillStart(_ testCase: XCTestCase) {
    self.testCase = testCase
    reported = false
    observers = [
      NSWindow.didUpdateNotification, NSWindow.didChangeOcclusionStateNotification,
      NSWindow.didChangeScreenNotification, NSWindow.didMoveNotification,
      NSWindow.didResizeNotification, NSApplication.didBecomeActiveNotification,
      NSMenu.didBeginTrackingNotification,
    ].map {
      NotificationCenter.default.addObserver(forName: $0, object: nil, queue: nil) {
        [weak self] notification in
        nonisolated(unsafe) let menu = notification.object as? NSMenu
        if Thread.isMainThread { MainActor.assumeIsolated { self?.check(tracking: menu) } }
      }
    }
    testCase.addTeardownBlock { @MainActor [self] in check() }
  }

  func testCaseDidFinish(_ testCase: XCTestCase) {
    for observer in observers { NotificationCenter.default.removeObserver(observer) }
    observers = []
    self.testCase = nil
  }

  @MainActor private func check(tracking menu: NSMenu? = nil) {
    guard let testCase else { return }
    // メニューの追跡は利用者の入力を奪うため、始まったらすぐに止める。
    menu?.cancelTrackingWithoutAnimation()
    let shown = NSApp.windows.filter { $0.isVisible && offscreen($0.frame) != $0.frame }
    guard NSApp.isActive || menu != nil || !shown.isEmpty else { return }
    let names = shown.map { "\(type(of: $0))「\($0.title)」\($0.frame)" }
    // 画面に出たウィンドウは、失敗として記録したうえで画面の外へ移し、利用者の画面に残さない。
    for window in shown {
      window.setFrameOrigin(offscreen(window.frame).origin)
      if offscreen(window.frame) != window.frame { window.orderOut(nil) }
    }
    guard !reported else { return }
    reported = true
    testCase.record(
      XCTIssue(
        type: .assertionFailure,
        compactDescription:
          "単体テストと統合テストは画面にウィンドウを出さず、アプリを前面にせず、メニューを開かない: "
          + "active=\(NSApp.isActive) menu=\(menu?.items.map(\.title) ?? []) windows=\(names)"))
  }
}
