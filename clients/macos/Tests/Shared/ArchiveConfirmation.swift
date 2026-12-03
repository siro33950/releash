import AppKit
import XCTest

@MainActor func processArchiveButton(in window: NSWindow, texts: [String], cancel: String) throws
  -> String
{
  let confirmation = texts.filter { !$0.isEmpty }
  XCTAssertFalse(confirmation.contains { $0.localizedCaseInsensitiveContains("abort") })
  XCTAssertTrue(
    confirmation.contains {
      $0.localizedCaseInsensitiveContains("stop") || $0.contains("停止") || $0.contains("止め")
    })
  let buttons = try XCTUnwrap(window.attachedSheet?.contentView)
  func actionButton(_ view: NSView) -> NSButton? {
    if let button = view as? NSButton, !button.title.isEmpty, button.title != cancel {
      return button
    }
    return view.subviews.lazy.compactMap(actionButton).first
  }
  return try XCTUnwrap(actionButton(buttons)).title
}
