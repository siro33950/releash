import AppKit
import Connect
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class TerminalSessionTests: XCTestCase {
  @MainActor func testDroppedPathsUseEachOwnerAndPreserveInputOrderAndSequence() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let paths = ["/tmp/日本語 file.txt", "/tmp/a'b;$file"]
    for agent in [false, true] {
      model.failure = nil
      let session = model.terminal(path: "/repo", id: agent ? "agent" : "shell", agent: agent)
      XCTAssertFalse(session.writePaths(paths))
      try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
      session.input("before ")
      XCTAssertTrue(session.writePaths(paths))
      session.input(" after")
      let (writeRequests, pathRequests, methodNames) = try await eventually(
        {
          (
            http.requests("WriteTerminalSurface"), http.requests("WritePathsToTerminalSurface"),
            http.state.withLock { $0.requests.map(\.url.lastPathComponent) }
          )
        }, until: { $0.0.count == (agent ? 4 : 2) })
      let drop = try Releash_Client_V1_WritePathsToTerminalSurfaceRequest(
        serializedBytes: XCTUnwrap(pathRequests.last?.message))
      XCTAssertEqual(drop.owner, session.owner)
      XCTAssertEqual(drop.paths.items, paths)
      let writes = try writeRequests.suffix(2).map {
        try Releash_Client_V1_WriteTerminalSurfaceRequest(serializedBytes: $0.message ?? Data())
      }
      XCTAssertEqual(writes.map(\.data), ["before ", " after"])
      XCTAssertEqual(writes.map(\.sequence), [0, 1])
      let methods = methodNames.filter {
        ["WriteTerminalSurface", "WritePathsToTerminalSurface"].contains($0)
      }
      XCTAssertEqual(
        Array(methods.suffix(3)),
        ["WriteTerminalSurface", "WritePathsToTerminalSurface", "WriteTerminalSurface"])
      XCTAssertFalse(session.writePaths([]))
      XCTAssertTrue(session.writePaths(["/tmp/stale"]))
      session.disconnect()
      try await eventually(
        { model.notices },
        until: { observed in
          observed.contains { $0.message.contains("/tmp/stale") }
        })
      XCTAssertFalse(session.writePaths(paths))
      var event = Releash_Client_V1_TerminalEvent()
      event.snapshot.isExited = true
      session.receive(event)
      XCTAssertTrue(model.notices.contains { $0.message.contains("/tmp/stale") })
      XCTAssertFalse(session.writePaths(paths))
      session.stop()
    }
    await model.stop()
    XCTAssertEqual(http.requests("WritePathsToTerminalSurface").count, 2)
  }

  @MainActor func testDroppedPathFailureRestartsAttachmentAndReportsError() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "drop-failure")
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    let previous = model.terminalAttachment(path: "/repo", id: "drop-failure")
    http.state.withLock {
      $0.failedMethod = "WritePathsToTerminalSurface"
      $0.failedSubscriptionTargets["workspace-terminal"] = 1
    }
    XCTAssertTrue(session.writePaths(["/tmp/file"]))
    let (_, observedRequests, writeFailed, fileNotice) = try await eventually(
      {
        (
          model.terminalAttachment(path: "/repo", id: "drop-failure"),
          http.requests("WritePathsToTerminalSurface").count,
          session.failure?.contains("WritePathsToTerminalSurface failed") == true,
          model.notices.contains { $0.message.contains("/tmp/file") }
        )
      }, until: { $0.0 != previous })
    XCTAssertEqual(observedRequests, 1)
    XCTAssertTrue(writeFailed)
    XCTAssertTrue(fileNotice)
    let stream = http.state.withLock { $0.streams.last! }
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    let (_, observedNotices) = try await eventually(
      {
        (
          (session.hasForegroundProcess, session.failure),
          model.notices.contains { $0.message.contains("確認できませんでした") }
        )
      }, until: { $0.0.0 != nil && $0.0.1 == nil })
    XCTAssertTrue(observedNotices)
    session.stop()
    await model.stop()
  }

  @MainActor func testQueuedDropAfterExitDoesNotSendOrRestartSubscription() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "exit-before-drop")
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    http.state.withLock { $0.deferredTerminalMethod = "WriteTerminalSurface" }
    session.input("before")
    let response = try await eventually(
      { http.state.withLock { $0.pendingTerminal } }, until: { $0 != nil })
    XCTAssertTrue(session.writePaths(["/tmp/queued"]))
    let attachment = model.terminalAttachment(path: "/repo", id: "exit-before-drop")
    var event = Releash_Client_V1_TerminalEvent()
    event.exit.exitCode = 0
    session.receive(event)
    let pending = try XCTUnwrap(response)
    pending(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]], message: Data(),
        trailers: [:], error: nil, tracingInfo: .init(httpStatus: 200)))
    let (_, observedRequests, currentAttachment, exitFailure) = try await eventually(
      {
        (
          model.notices, http.requests("WritePathsToTerminalSurface").isEmpty,
          model.terminalAttachment(path: "/repo", id: "exit-before-drop"), session.failure
        )
      },
      until: { pair in
        let observed = pair.0
        return observed.contains { $0.message.contains("端末が終了") }
      })
    XCTAssertTrue(observedRequests)
    XCTAssertEqual(currentAttachment, attachment)
    XCTAssertNil(exitFailure)
    session.stop()
    await model.stop()
  }

  @MainActor func testInFlightDropFailureAfterReconnectRetainsUncertainResultWithoutResend()
    async throws
  {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "in-flight-drop")
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    http.state.withLock { $0.deferredTerminalMethod = "WritePathsToTerminalSurface" }
    XCTAssertTrue(session.writePaths(["/tmp/in-flight"]))
    let response = try await eventually(
      { http.state.withLock { $0.pendingTerminal } }, until: { $0 != nil })
    let previous = model.terminalAttachment(path: "/repo", id: "in-flight-drop")
    model.restartTerminalSubscription(path: "/repo", id: "in-flight-drop", agent: false)
    let (current, _) = try await eventually(
      {
        (
          model.terminalAttachment(path: "/repo", id: "in-flight-drop"),
          session.hasForegroundProcess
        )
      }, until: { $0.0 != previous && $0.1 != nil })
    let pending = try XCTUnwrap(response)
    pending(TestHTTPClient.failure("connection changed"))
    let (notices, failure, attachment, requestCount) = try await eventually(
      {
        (
          model.notices, session.failure,
          model.terminalAttachment(path: "/repo", id: "in-flight-drop"),
          http.requests("WritePathsToTerminalSurface").count
        )
      },
      until: { $0.0.contains { $0.message.contains("/tmp/in-flight") } })
    XCTAssertTrue(notices.contains { $0.message.contains("確認できませんでした") })
    XCTAssertNil(failure)
    XCTAssertEqual(attachment, current)
    XCTAssertEqual(requestCount, 1)
    session.stop()
    await model.stop()
  }

  @MainActor func testStartupInputIsOrderedAndOutputReportsUTF16Units() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "first")
    session.input("echo ")
    session.input("ready\r")
    let writeRequests = try await eventually(
      { http.requests("WriteTerminalSurface") }, until: { !$0.isEmpty })
    let writes = try writeRequests.map {
      try Releash_Client_V1_WriteTerminalSurfaceRequest(serializedBytes: $0.message ?? Data())
    }
    XCTAssertEqual(writes.map(\.data).joined(), "echo ready\r")
    XCTAssertEqual(writes.map(\.sequence), Array(0..<UInt64(writes.count)))
    XCTAssertEqual(writes.first?.owner.workspaceTerminal.terminalID, "first")
    let attachment = try XCTUnwrap(model.terminalAttachment(path: "/repo", id: "first"))
    var event = Releash_Client_V1_TerminalEvent()
    event.output.data = String(repeating: "😀", count: 7501)
    session.receive(event)
    let reports = try await eventually(
      { http.requests("ReportTerminalProcessed") }, until: { $0.count == 3 })
    for request in reports {
      let report = try Releash_Client_V1_ReportTerminalProcessedRequest(
        serializedBytes: request.message ?? Data())
      XCTAssertEqual(report.units, 5000)
      XCTAssertEqual(report.subscriptionID, attachment)
    }
    session.stop()
    await model.stop()
    XCTAssertTrue(http.requests("KillTerminalSurface").isEmpty)
  }

}

extension TerminalSessionTests {
  @MainActor func testExitUsesTheServerStatus() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "exit-status")
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    var event = Releash_Client_V1_TerminalEvent()
    event.exit.exitCode = 0
    event.exit.status.cwd = "/server"
    event.exit.status.hasForegroundProcess_p = true
    session.receive(event)
    XCTAssertEqual(session.hasForegroundProcess, true)
    XCTAssertEqual(session.cwd, "/server")
    event.exit.status.hasForegroundProcess_p = false
    session.receive(event)
    XCTAssertEqual(session.hasForegroundProcess, false)
    event.exit.clearStatus()
    session.receive(event)
    XCTAssertNil(session.hasForegroundProcess)
    XCTAssertNil(session.cwd)
    session.stop()
    await model.stop()
  }
}

extension TerminalSessionTests {
  @MainActor func testIdleCloseStopsOnlyItsOwnerAndPreservesTabOnFailure() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    let session = model.terminal(path: "/repo", id: "first")
    try await eventually({ session.hasForegroundProcess }, until: { $0 == false })
    model.confirmTerminalClose = {
      XCTFail("Idle shell must not require confirmation")
      return false
    }
    let tab = PaneTab(id: "first", kind: .terminal)
    http.state.withLock { $0.failedMethod = "KillTerminalSurface" }
    let failed = await model.closeTerminal(tab)
    XCTAssertFalse(failed)
    XCTAssertTrue(model.failure?.contains("KillTerminalSurface failed") == true)
    http.state.withLock { $0.failedMethod = nil }
    let closed = await model.closeTerminal(tab)
    XCTAssertTrue(closed)
    for request in http.requests("KillTerminalSurface") {
      let kill = try Releash_Client_V1_KillTerminalSurfaceRequest(
        serializedBytes: request.message ?? Data())
      XCTAssertEqual(kill.owner.workspaceTerminal.workspacePath, "/repo")
      XCTAssertEqual(kill.owner.workspaceTerminal.terminalID, "first")
    }
    await model.stop()
  }
}

extension TerminalSessionTests {
  @MainActor func testStatusAndDisplaySizeReachTheSubscribedTab() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "sized")
    session.sizeChanged(source: session.screen, newCols: 110, newRows: 32)
    let (_, initialResizes) = try await eventually(
      { (session.hasForegroundProcess, http.requests("ResizeTerminalSurface")) },
      until: { $0.0 != nil && !$0.1.isEmpty })
    let firstResize = try Releash_Client_V1_ResizeTerminalSurfaceRequest(
      serializedBytes: initialResizes.first?.message ?? Data())
    XCTAssertEqual(firstResize.cols, 110)
    XCTAssertEqual(firstResize.rows, 32)
    var status = Releash_Client_V1_TerminalEvent()
    status.status.cwd = "/repo/moved"
    status.status.hasForegroundProcess_p = true
    session.receive(status)
    XCTAssertEqual(session.cwd, "/repo/moved")
    XCTAssertEqual(session.hasForegroundProcess, true)
    session.sizeChanged(source: session.screen, newCols: 120, newRows: 40)
    let resizes = try await eventually(
      { http.requests("ResizeTerminalSurface") },
      until: { observed in
        guard let data = observed.last?.message,
          let resize = try? Releash_Client_V1_ResizeTerminalSurfaceRequest(serializedBytes: data)
        else { return false }
        return resize.cols == 120 && resize.rows == 40
      })
    let count = resizes.count
    var empty = Releash_Client_V1_TerminalEvent()
    empty.snapshot.processedReportUnits = 5000
    session.receive(empty)
    session.input("after resend")
    let (_, observedRequests) = try await eventually(
      {
        (http.requests("WriteTerminalSurface").count, http.requests("ResizeTerminalSurface"))
      }, until: { $0.0 == 1 })
    XCTAssertEqual(observedRequests.count, count)
    for request in observedRequests {
      let resize = try Releash_Client_V1_ResizeTerminalSurfaceRequest(
        serializedBytes: request.message ?? Data())
      XCTAssertEqual(resize.owner.workspaceTerminal.workspacePath, "/repo")
      XCTAssertEqual(resize.owner.workspaceTerminal.terminalID, "sized")
    }
    let initial = try Releash_Client_V1_ResizeTerminalSurfaceRequest(
      serializedBytes: observedRequests.last?.message ?? Data())
    XCTAssertEqual(initial.cols, 120)
    XCTAssertEqual(initial.rows, 40)
    var received = Releash_Client_V1_TerminalEvent()
    received.resize.cols = 90
    received.resize.rows = 25
    session.receive(received)
    await Task.yield()
    XCTAssertEqual(http.requests("ResizeTerminalSurface").count, count)
    session.stop()
    await model.stop()
  }

  @MainActor func testBusyCloseConfirmsAndCancellationPreservesTabAndAttachment() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    try model.panes.restore(.empty())
    let pane = try XCTUnwrap(model.panes.controller.allPaneIds.first)
    model.panes.open(.terminal, in: pane)
    let tab = try XCTUnwrap(try model.panes.layout().tabs.first)
    let session = model.terminal(path: "/repo", id: tab.id)
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    var event = Releash_Client_V1_TerminalEvent()
    event.status.hasForegroundProcess_p = true
    session.receive(event)
    let attachment = model.terminalAttachment(path: "/repo", id: tab.id)
    var confirmations = 0
    var approved = false
    model.confirmTerminalClose = {
      confirmations += 1
      return approved
    }
    model.panes.requestClose = { await model.closeTerminal($0) }
    model.panes.closeCurrentTab()
    try await eventually({ confirmations }, until: { $0 == 1 })
    await Task.yield()
    XCTAssertTrue(http.requests("KillTerminalSurface").isEmpty)
    XCTAssertEqual(try model.panes.layout().tabs.map(\.id), [tab.id])
    XCTAssertEqual(model.terminalAttachment(path: "/repo", id: tab.id), attachment)
    approved = true
    model.panes.closeCurrentTab()
    let (_, confirmationCount, killRequests) = try await eventually(
      { (model.panes.controller.allTabIds, confirmations, http.requests("KillTerminalSurface")) },
      until: { $0.0.isEmpty })
    XCTAssertEqual(confirmationCount, 2)
    let kill = try Releash_Client_V1_KillTerminalSurfaceRequest(
      serializedBytes: killRequests.last?.message ?? Data())
    XCTAssertEqual(kill.owner, session.owner)
    await model.stop()
  }

  @MainActor func testSnapshotWithTheDisplayedSizeDoesNotResizeTheTerminalSurface() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "same-size", agent: true)
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    session.input("first")
    let (_, observedRequests) = try await eventually(
      {
        (http.requests("WriteTerminalSurface").count, http.requests("ResizeTerminalSurface").count)
      }, until: { $0.0 == 1 })
    XCTAssertEqual(observedRequests, 0)

    // When
    var resent = Releash_Client_V1_TerminalEvent()
    resent.snapshot.cols = UIStyle.terminalColumns
    resent.snapshot.rows = UIStyle.terminalRows
    resent.snapshot.processedReportUnits = 5000
    session.receive(resent)
    session.input("second")
    let (_, resizeCount) = try await eventually(
      {
        (http.requests("WriteTerminalSurface").count, http.requests("ResizeTerminalSurface").count)
      }, until: { $0.0 == 2 })

    // Then
    XCTAssertEqual(resizeCount, 0)
    session.stop()
    await model.stop()
  }

  @MainActor func testOnlyDisplayChangesAndNewAttachmentsReportTheDisplayedSize() async throws {
    // Given: 表示領域が 125x78 に変わり、PTY へ一度だけ報告している
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let session = model.terminal(path: "/repo", id: "report-size", agent: true)
    try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
    session.sizeChanged(source: session.screen, newCols: 125, newRows: 78)
    try await eventually({ http.requests("ResizeTerminalSurface").count }, until: { $0 == 1 })

    // When: 同じ接続のまま、別の寸法の snapshot が送り直される
    var resent = Releash_Client_V1_TerminalEvent()
    resent.snapshot.replay = "resent"
    resent.snapshot.cols = 100
    resent.snapshot.rows = 40
    resent.snapshot.processedReportUnits = 5000
    session.receive(resent)
    session.input("after resend")
    let (_, resizeCount) = try await eventually(
      {
        (http.requests("WriteTerminalSurface").count, http.requests("ResizeTerminalSurface").count)
      }, until: { $0.0 == 1 })

    // Then: 送り直しには応答しない
    XCTAssertEqual(resizeCount, 1)

    // When: 接続を作り直し、新しい接続の最初の snapshot（80x24）が届く
    model.restartTerminalSubscription(path: "/repo", id: "report-size", agent: true)
    let resizes = try await eventually(
      { http.requests("ResizeTerminalSurface") }, until: { $0.count == 2 })

    // Then: 表示領域の寸法を一度だけ報告する
    let request = try Releash_Client_V1_ResizeTerminalSurfaceRequest(
      serializedBytes: XCTUnwrap(resizes.last?.message))
    XCTAssertEqual(request.cols, 125)
    XCTAssertEqual(request.rows, 78)
    session.input("after reattach")
    let (_, observedRequests) = try await eventually(
      {
        (http.requests("WriteTerminalSurface").count, http.requests("ResizeTerminalSurface").count)
      }, until: { $0.0 == 2 })
    XCTAssertEqual(observedRequests, 2)
    session.stop()
    await model.stop()
  }

  @MainActor func testLinkDelegateRequestsTheDisplayedURLWithoutOpeningAnApp() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var opened: [URL] = []
    let session = TerminalSession(
      model: model, path: "/repo", id: "link", openLink: { opened.append($0) })
    let allowed = [
      "http://example.com", "https://example.com/path?q=terminal", "mailto:dev@example.com",
      "tel:+123456789", "HTTPS://example.com",
    ]
    for link in allowed { session.requestOpenLink(source: session.screen, link: link, params: [:]) }
    XCTAssertEqual(opened, allowed.map { URL(string: $0)! })
    for link in ["file:///System/Applications/Calculator.app", "releash-custom://run", "/relative"]
    {
      session.requestOpenLink(source: session.screen, link: link, params: [:])
    }
    XCTAssertEqual(opened.count, allowed.count)
    session.stop()
    await model.stop()
  }

}

extension TerminalSessionTests {

  @MainActor private func closePaneWithChangingTabs(move: Bool, cancel: Bool = false) async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    let paneID = UUID().uuidString
    let otherID = UUID().uuidString
    let first = PaneTab(id: UUID().uuidString, kind: .terminal)
    let extra = PaneTab(id: UUID().uuidString, kind: .terminal)
    let file = PaneTab(id: UUID().uuidString, kind: .file)
    func layout(moved: Bool) -> PaneLayout {
      .split(
        id: "split", axis: .horizontal, ratio: 0.5,
        first: .pane(id: paneID, tabs: moved ? [first, extra] : [first], active: first.id),
        second: .pane(id: otherID, tabs: move && !moved ? [file, extra] : [file], active: file.id))
    }
    try model.panes.restore(layout(moved: false))
    let pane = try XCTUnwrap(model.panes.controller.allPaneIds.first { $0.id.uuidString == paneID })
    let firstSession = model.terminal(path: "/repo", id: first.id)
    try await eventually({ firstSession.hasForegroundProcess }, until: { $0 != nil })
    var release: CheckedContinuation<Void, Never>?
    var cancelled = false
    model.panes.requestClose = { tab in
      if tab.id == first.id { await withCheckedContinuation { release = $0 } }
      let result = await model.closeTerminal(tab)
      if !result { cancelled = true }
      return result
    }
    model.panes.controller.closePane(pane)
    let continuation = try await eventually({ release }, until: { $0 != nil })
    let added: PaneTab
    if move {
      try model.panes.restore(layout(moved: true))
      added = extra
    } else {
      model.panes.open(.terminal, in: pane)
      added = try XCTUnwrap(
        model.panes.controller.tabs(inPane: pane).compactMap { model.panes.tab($0.id) }.first {
          $0.id != first.id
        })
    }
    let addedSession = model.terminal(path: "/repo", id: added.id)
    try await eventually({ addedSession.hasForegroundProcess }, until: { $0 != nil })
    if cancel {
      var event = Releash_Client_V1_TerminalEvent()
      event.status.hasForegroundProcess_p = true
      addedSession.receive(event)
      model.confirmTerminalClose = { false }
    }
    try XCTUnwrap(continuation).resume()
    try await eventually({ http.requests("KillTerminalSurface") }, until: { !$0.isEmpty })
    if cancel {
      let (_, observedPanes, remainingIDs, killCount) = try await eventually(
        {
          (
            cancelled, model.panes.controller.allPaneIds.contains(pane),
            Set(
              model.panes.controller.tabs(inPane: pane).compactMap { model.panes.tab($0.id)?.id }),
            http.requests("KillTerminalSurface").count
          )
        }, until: { $0.0 })
      XCTAssertTrue(observedPanes)
      XCTAssertEqual(
        remainingIDs,
        Set([added.id]))
      XCTAssertEqual(killCount, 1)
      model.confirmTerminalClose = { true }
      model.panes.controller.closePane(pane)
    }
    let (_, killRequests) = try await eventually(
      { (model.panes.controller.allPaneIds, http.requests("KillTerminalSurface")) },
      until: { !$0.0.contains(pane) })
    let kills = try killRequests.map {
      try Releash_Client_V1_KillTerminalSurfaceRequest(serializedBytes: $0.message ?? Data())
        .owner.workspaceTerminal.terminalID
    }
    XCTAssertEqual(kills, [first.id, added.id])
    await model.stop()
  }

  @MainActor func testPaneCloseStopsTerminalAddedWhileWaiting() async throws {
    try await closePaneWithChangingTabs(move: false)
  }
  @MainActor func testPaneCloseStopsTerminalMovedWhileWaiting() async throws {
    try await closePaneWithChangingTabs(move: true)
  }
  @MainActor func testPaneCloseCancellationRemovesStoppedTabAndCanCloseRemainingPane() async throws
  {
    try await closePaneWithChangingTabs(move: false, cancel: true)
  }
}

extension TerminalSessionTests {
  @MainActor func testExitedSnapshotAndExitEventCloseWithoutConfirmationAfterReconnect()
    async throws
  {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    model.confirmTerminalClose = {
      XCTFail("Exited terminal must not require confirmation")
      return false
    }
    for restored in [false, true] {
      let id = restored ? "snapshot" : "exit"
      let session = model.terminal(path: "/repo", id: id)
      try await eventually({ session.hasForegroundProcess }, until: { $0 != nil })
      var event = Releash_Client_V1_TerminalEvent()
      event.status.hasForegroundProcess_p = true
      session.receive(event)
      XCTAssertEqual(session.hasForegroundProcess, true)
      if restored {
        session.disconnect()
        event.snapshot.isExited = true
        event.snapshot.exitCode = 0
        event.snapshot.processedReportUnits = 5000
        event.snapshot.status.cwd = "/last"
        event.snapshot.status.hasForegroundProcess_p = false
      } else {
        event.exit.exitCode = 0
        event.exit.status.cwd = "/last"
        event.exit.status.hasForegroundProcess_p = false
      }
      session.receive(event)
      XCTAssertTrue(session.exited)
      XCTAssertEqual(session.hasForegroundProcess, false)
      let closed = await model.closeTerminal(PaneTab(id: id, kind: .terminal))
      XCTAssertTrue(closed)
    }
    let owners = try http.requests("KillTerminalSurface").map {
      try Releash_Client_V1_KillTerminalSurfaceRequest(serializedBytes: $0.message ?? Data()).owner
        .workspaceTerminal.terminalID
    }
    XCTAssertEqual(owners, ["exit", "snapshot"])
    await model.stop()
  }
}

extension TerminalSessionTests {
  @MainActor func testAgentTerminalUsesSessionOwnerAndPreservesInputProtocol() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    let terminal = model.terminal(path: "/repo", id: "agent-session", agent: true)
    terminal.input("hello\r")
    let writeRequests = try await eventually(
      { http.requests("WriteTerminalSurface") },
      until: {
        !$0.isEmpty
      })
    let write = try Releash_Client_V1_WriteTerminalSurfaceRequest(
      serializedBytes: XCTUnwrap(writeRequests.last?.message))
    XCTAssertEqual(write.owner.session.sessionID, "agent-session")
    XCTAssertEqual(write.owner.session.workspacePath, "/repo")
    XCTAssertEqual(write.sequence, 0)
    XCTAssertEqual(write.data, "hello\r")
    model.releaseAgentTerminal(path: "/repo", id: "agent-session")
    XCTAssertTrue(http.requests("KillTerminalSurface").isEmpty)
    await model.stop()
  }
}

extension TerminalSessionTests {
  @MainActor func testDeletedAgentSessionDoesNotBlockOtherSubscriptionsDuringRecovery() async throws
  {
    // Given
    let http = TestHTTPClient()
    var tab = Releash_Client_V1_SessionTabSnapshot()
    tab.session.item.id = "deleted"
    tab.session.item.availability = .paused
    tab.session.pending = .init()
    http.state.withLock { $0.sessionTabs["deleted"] = tab }
    let model = try await testModel(http)
    var receivedSession = false
    var receivedDeletion = false
    let subscription = model.subscribe("session-tab", ["deleted"]) { payload in
      if case .sessionTab(let value) = payload.value {
        receivedSession = value.hasSession
        receivedDeletion = !value.hasSession
      }
    }
    let terminal = model.terminal(path: "/repo", id: "deleted", agent: true)
    try await eventually(
      { (receivedSession, terminal.hasForegroundProcess) },
      until: {
        $0.0 && $0.1 != nil
      })
    let previous = try XCTUnwrap(
      model.terminalAttachment(path: "/repo", id: "deleted", agent: true))
    let stream = http.state.withLock { state in
      state.sessionTabs.removeValue(forKey: "deleted")
      var repo = Releash_Client_V1_WorkspaceRepositoryList()
      repo.path = "/recovered"
      state.repositories = [repo]
      return state.streams.last!
    }
    // When
    stream.receiveClose(
      .unavailable, [:], ConnectError(code: .unavailable, message: "disconnected"))
    // Then
    try await eventually(
      {
        (
          receivedDeletion, model.repositories.first?.path, model.reconnecting,
          model.terminalAttachment(path: "/repo", id: "deleted", agent: true)
        )
      }, until: { $0.0 && $0.1 == "/recovered" && !$0.2 && $0.3 != previous })
    model.unsubscribe(subscription)
    model.releaseAgentTerminal(path: "/repo", id: "deleted")
    await model.stop()
  }
}
