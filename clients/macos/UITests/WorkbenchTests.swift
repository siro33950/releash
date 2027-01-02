import Synchronization
import XCTest

final class WorkbenchTests: XCTestCase {
  var fixture: Fixture!
  var app: XCUIApplication!

  @MainActor override func setUp() async throws {
    fixture = try Fixture()
    app = XCUIApplication()
    app.launchEnvironment = fixture.environment
  }

  @MainActor override func tearDown() async throws {
    app?.terminate()
    try fixture?.cleanUp()
    app = nil
    fixture = nil
  }

  @MainActor func launch() {
    app.launch()
    XCTAssertTrue(app.buttons["Worktreeを作成"].waitForExistence(timeout: 30), app.debugDescription)
  }

  @MainActor func testServerStartsAndConnects() throws {
    XCTAssertFalse(try fixture.running())
    launch()
    XCTAssertTrue(try fixture.running())
  }

  @MainActor func testQuitAndRelaunchKeepsServerAndWorkflowRunning() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("relaunch-repository")
    let (client, headers) = try fixture.client()
    try fixture.writeWorkflow(
      "e2e-relaunch",
      """
      description: E2E fixture
      nodes:
        main:
          command:
            run: sleep 3600
      """)
    var request = Releash_Client_V1_StartWorkflowRequest()
    request.workflowName = "e2e-relaunch"
    request.worktreePath = repository.path
    let execution = try await client.startWorkflow(request: request, headers: headers).result.get()
    let server = try await client.getServerInfo(request: .init(), headers: headers).result.get()
    XCTAssertGreaterThan(server.pid, 0)

    func assertServerAndWorkflowContinue() async throws {
      XCTAssertTrue(try fixture.running())
      let (client, headers) = try fixture.client()
      let current = try await client.getServerInfo(request: .init(), headers: headers).result.get()
      XCTAssertEqual(current.pid, server.pid)
      XCTAssertEqual(current.processStartedAt, server.processStartedAt)
      XCTAssertEqual(current.daemonID, server.daemonID)
      try await fixture.waitForState(target: "workspaces") { payload in
        guard case .workspaces(let workspaces) = payload.value else { return false }
        return Fixture.hasRunningWorkflow(
          workspaces, repository: repository.path, executionID: execution.executionID)
      }
    }

    launch()
    let card = app.buttons["worktree:main"].firstMatch
    let visibleWorkflow = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "label CONTAINS %@", "e2e-relaunch"), object: card)
    let initial = await XCTWaiter.fulfillment(of: [visibleWorkflow], timeout: 30)
    XCTAssertEqual(initial, .completed, app.debugDescription)
    try await assertServerAndWorkflowContinue()

    app.terminate()
    XCTAssertEqual(app.state, .notRunning)
    try await assertServerAndWorkflowContinue()

    launch()
    let restoredWorkflow = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "label CONTAINS %@", "e2e-relaunch"), object: card)
    let restored = await XCTWaiter.fulfillment(of: [restoredWorkflow], timeout: 30)
    XCTAssertEqual(restored, .completed, app.debugDescription)
    let connection = app.menuButtons["footer-server"]
    XCTAssertTrue(connection.waitForExistence(timeout: 30), app.debugDescription)
    XCTAssertTrue(connection.label.contains("serving"), connection.label)
    try await assertServerAndWorkflowContinue()
  }

  @MainActor func testFooterShowsProviderUsageAndServerState() async throws {
    try fixture.cleanUp()
    fixture = try Fixture(providerUsage: true)
    app.launchEnvironment = fixture.environment
    try await fixture.startServer()
    let repository = try await fixture.repository("footer-repository")
    let (client, headers) = try fixture.client()
    var request = Releash_Client_V1_CreateAgentSessionRequest()
    request.provider = "claude"
    request.worktreePath = repository.path
    request.workspaceIdentity = repository.path
    request.rows = 24
    request.cols = 80
    request.callerRequestID = UUID().uuidString
    _ = try await client.createAgentSession(request: request, headers: headers).result.get()
    launch()
    let provider = app.buttons["footer-provider:claude"]
    XCTAssertTrue(provider.waitForExistence(timeout: 30), app.debugDescription)
    XCTAssertTrue(provider.label.contains("81% 5h"), provider.label)
    XCTAssertTrue(provider.label.contains("41% wk"), provider.label)
    XCTAssertTrue(provider.label.contains("使用率の警告"), provider.label)
    let server = app.menuButtons["footer-server"]
    XCTAssertTrue(server.waitForExistence(timeout: 30), app.debugDescription)
    XCTAssertTrue(server.label.contains("serving"), server.label)
    XCTAssertTrue(server.label.contains("compatible"), server.label)
    XCTAssertTrue(server.label.contains("v"), server.label)
  }

  @MainActor func testRepositoriesContainWorktreeCards() async throws {
    try await fixture.startServer()
    let (client, headers) = try fixture.client()
    try fixture.writeWorkflow(
      "e2e-running",
      """
      description: E2E fixture
      nodes:
        main:
          command:
            run: sleep 3600
      """)
    _ = try await fixture.repository(
      "first-repository", worktrees: ["feature-one"],
      workflows: ["e2e-running"], threads: ["worktree card context"])
    _ = try await fixture.repository("second-repository", worktrees: ["feature-two"])

    let first = fixture.directory.appendingPathComponent("first-repository")
    let second = fixture.directory.appendingPathComponent("second-repository")
    launch()
    let firstHeader = app.descendants(matching: .any).matching(
      NSPredicate(format: "identifier == %@", "repository:\(first.path)")
    ).element
    let secondHeader = app.descendants(matching: .any).matching(
      NSPredicate(format: "identifier == %@", "repository:\(second.path)")
    ).element
    let firstCard = app.buttons["worktree:feature-one"]
    let secondCard = app.buttons["worktree:feature-two"]
    for element in [firstHeader, secondHeader, firstCard, secondCard] {
      XCTAssertTrue(element.waitForExistence(timeout: 30), app.debugDescription)
    }
    XCTAssertTrue(firstHeader.label.hasPrefix("first-repository"))
    XCTAssertTrue(secondHeader.label.hasPrefix("second-repository"))
    XCTAssertEqual(firstCard.label, "feature-one")
    XCTAssertEqual(secondCard.label, "feature-two")
    XCTAssertGreaterThan(firstCard.frame.minY, firstHeader.frame.minY)
    XCTAssertLessThan(firstCard.frame.maxY, secondHeader.frame.minY)
    XCTAssertGreaterThan(secondCard.frame.minY, secondHeader.frame.minY)
    let execution = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "label CONTAINS %@", "e2e-running"),
      object: app.buttons["worktree:main"].firstMatch)
    XCTAssertEqual(XCTWaiter.wait(for: [execution], timeout: 30), .completed, app.debugDescription)
  }

  @MainActor func testFilesPanelOpensFileTabAndShowsDiff() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("file-repository")
    let path = repository.appendingPathComponent("file.swift")
    try "let before = 1\n".write(to: path, atomically: true, encoding: .utf8)
    let git = URL(fileURLWithPath: "/usr/bin/git")
    try fixture.process(git, ["add", "file.swift"], at: repository)
    try fixture.process(
      git,
      [
        "-c", "user.name=E2E", "-c", "user.email=e2e@example.invalid", "-c", "commit.gpgsign=false",
        "commit", "-m", "file",
      ], at: repository)
    try "let after = 2\n".write(to: path, atomically: true, encoding: .utf8)
    launch()
    app.buttons["worktree:main"].firstMatch.click()
    app.checkBoxes["ファイル"].click()
    let file = app.descendants(matching: .any).matching(identifier: "file:file.swift").firstMatch
    XCTAssertTrue(file.waitForExistence(timeout: 30), app.debugDescription)
    let central = app.scrollViews.containing(.menuButton, identifier: "開く").firstMatch
    let centralTabs = central.buttons.count
    file.click()
    XCTAssertTrue(
      app.buttons["file.swift"].firstMatch.waitForExistence(timeout: 10), app.debugDescription)
    let after = app.webViews.staticTexts.matching(NSPredicate(format: "value CONTAINS %@", "after"))
      .firstMatch
    let before = app.webViews.staticTexts.matching(
      NSPredicate(format: "value CONTAINS %@", "before")
    ).firstMatch
    XCTAssertTrue(after.waitForExistence(timeout: 30), app.debugDescription)
    XCTAssertTrue(before.waitForExistence(timeout: 10), app.debugDescription)
    let tab = app.buttons["file.swift"].firstMatch
    XCTAssertGreaterThanOrEqual(tab.frame.minX, file.frame.maxX)
    XCTAssertGreaterThanOrEqual(tab.frame.minX, central.frame.maxX)
    XCTAssertEqual(central.buttons.count, centralTabs)
    XCTAssertFalse(central.buttons["file.swift"].exists)
    let mode = app.descendants(matching: .any).matching(identifier: "file-mode").firstMatch
    mode.click()
    XCTAssertTrue(after.waitForExistence(timeout: 10), app.debugDescription)
    let removed = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "exists == false"), object: before)
    XCTAssertEqual(XCTWaiter.wait(for: [removed], timeout: 10), .completed, app.debugDescription)
    mode.click()
    XCTAssertTrue(before.waitForExistence(timeout: 10), app.debugDescription)

  }

  @MainActor func testSplitAndMoveTab() async throws {
    try await fixture.startServer()
    _ = try await fixture.repository("pane-repository")
    launch()
    app.buttons.matching(identifier: "worktree:main").firstMatch.click()
    let open = app.menuButtons["開く"].firstMatch
    XCTAssertTrue(open.waitForExistence(timeout: 30))
    open.click()
    open.menuItems["Terminal"].click()
    open.click()
    open.menuItems["Terminal"].click()
    let tab = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Terminal "))
      .firstMatch
    XCTAssertTrue(tab.waitForExistence(timeout: 10))
    let terminalTitle = tab.label
    let edge = open.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 5))
    tab.click()
    tab.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
      .click(forDuration: 0.5, thenDragTo: edge)
    XCTAssertTrue(
      app.menuButtons.matching(identifier: "開く").element(boundBy: 1).waitForExistence(timeout: 10),
      app.debugDescription)
    let moved = app.scrollViews.buttons[terminalTitle].firstMatch
    let retained = app.scrollViews.buttons["Terminal 2"].firstMatch
    let destination = app.scrollViews.containing(.button, identifier: terminalTitle)
      .containing(.button, identifier: "Terminal 2").firstMatch
    XCTAssertFalse(destination.exists)
    let source = app.scrollViews.containing(.button, identifier: terminalTitle)
      .menuButtons["開く"].firstMatch
    source.click()
    source.menuItems["Terminal"].click()
    moved.click()
    moved.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
      .click(
        forDuration: 0.5,
        thenDragTo: retained.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)))
    XCTAssertTrue(destination.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertEqual(app.menuButtons.matching(identifier: "開く").count, 2)

  }

  @MainActor func testCreateWorktreeFromBranch() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("creation-repository")
    try fixture.process(
      URL(fileURLWithPath: "/usr/bin/git"), ["branch", "created-branch"], at: repository)
    launch()
    app.buttons["Worktreeを作成"].click()
    let base = app.popUpButtons["base-branch-picker"]
    let selected = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value == %@", "main"), object: base)
    XCTAssertEqual(XCTWaiter.wait(for: [selected], timeout: 10), .completed, app.debugDescription)
    XCTAssertEqual(app.popUpButtons["repository-picker"].value as? String, "creation-repository")
    let search = app.textFields["worktree-source-search"]
    search.click()
    search.typeText("created")
    let branch = app.checkBoxes["worktree-source-item:branch:created-branch"]
    XCTAssertTrue(branch.waitForExistence(timeout: 10), app.debugDescription)
    branch.click()
    app.buttons["作成"].click()
    let card = app.buttons["worktree:created-branch"]
    XCTAssertTrue(card.waitForExistence(timeout: 30), app.debugDescription)
  }
}

extension WorkbenchTests {
  @MainActor func testTerminalShowsCommandOutput() async throws {
    try await fixture.startServer()
    _ = try await fixture.repository("terminal-repository")
    launch()
    let worktree = app.buttons.matching(identifier: "worktree:main").firstMatch
    guard worktree.waitForExistence(timeout: 30) else {
      XCTFail("Worktreeが表示されません")
      return
    }
    worktree.click()
    let open = app.menuButtons["開く"].firstMatch
    let ready = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "exists == true AND enabled == true"), object: open)
    guard await XCTWaiter.fulfillment(of: [ready], timeout: 30) == .completed else {
      XCTFail("開くメニューが有効になりません")
      return
    }
    open.click()
    let item = open.menuItems["Terminal"]
    guard item.waitForExistence(timeout: 10), item.isHittable else {
      XCTFail("Terminalメニューを選択できません")
      return
    }
    item.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click()
    let tab = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Terminal "))
      .firstMatch
    guard tab.waitForExistence(timeout: 30) else {
      XCTFail("Terminalタブが作られません")
      return
    }
    tab.click()
    let terminals = app.textViews.matching(
      NSPredicate(format: "identifier BEGINSWITH %@", "terminal:"))
    let terminal = terminals.firstMatch
    guard terminal.waitForExistence(timeout: 30), terminals.count == 1 else {
      XCTFail("作成したタブの端末ビューを取得できません")
      return
    }
    terminal.click()
    terminal.typeText("printf 'releash-%s\\n' terminal-output\n")
    let output = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value CONTAINS %@", "releash-terminal-output"),
      object: terminal)
    XCTAssertEqual(XCTWaiter.wait(for: [output], timeout: 30), .completed, app.debugDescription)
  }
}

extension WorkbenchTests {
  @MainActor func testThreadPanelRepliesResolvesAndSendsToSession() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("thread-panel-repository", threads: ["確認する本文"])
    var threadID = ""
    try await fixture.waitForState(target: "review-threads", args: [repository.path, "head"]) {
      payload in
      guard case .threadExcerpts(let value) = payload.value, let item = value.items.first else {
        return false
      }
      threadID = item.thread.id
      return true
    }
    let (client, headers) = try fixture.client()
    var request = Releash_Client_V1_CreateAgentSessionRequest()
    request.provider = "claude"
    request.workspaceIdentity = repository.path
    request.worktreePath = repository.path
    request.rows = 24
    request.cols = 80
    request.callerRequestID = UUID().uuidString
    let selection = try await client.createAgentSession(request: request, headers: headers).result
      .get().selection
    var rootID = ""
    try await fixture.waitForState(target: "workspaces") { payload in
      guard case .workspaces(let value) = payload.value,
        let worktree = value.repositories.items.flatMap(\.worktrees.items).first(where: {
          $0.path == repository.path
        }),
        let root = worktree.snapshot.nodes.items.first(where: {
          if case .node(let node) = $0.variant {
            return node.sessionID == selection.agentSessionID
          }
          return false
        })
      else { return false }
      rootID = root.node.id
      return true
    }
    launch()
    app.buttons["worktree:main"].firstMatch.click()
    app.checkBoxes["Node"].click()
    let root = app.descendants(matching: .any).matching(identifier: "root:\(rootID)").firstMatch
    XCTAssertTrue(root.waitForExistence(timeout: 30), app.debugDescription)
    root.click()
    let terminal = app.textViews["terminal:\(selection.agentSessionID)"]
    XCTAssertTrue(terminal.waitForExistence(timeout: 30), app.debugDescription)
    let ready = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value CONTAINS %@", "e2e-provider"), object: terminal)
    let readyResult = await XCTWaiter.fulfillment(of: [ready], timeout: 30)
    XCTAssertEqual(readyResult, .completed)

    app.checkBoxes["Thread"].click()
    let row = app.descendants(matching: .any).matching(identifier: "thread:\(threadID)").firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 30), app.debugDescription)
    let editor = app.descendants(matching: .any).matching(
      identifier: "thread-reply-content:\(threadID)"
    ).firstMatch
    XCTAssertTrue(editor.waitForExistence(timeout: 10), app.debugDescription)
    editor.click()
    editor.typeText("E2E reply")
    app.buttons["thread-reply-send:\(threadID)"].click()
    let reply = row.staticTexts.matching(NSPredicate(format: "value CONTAINS %@", "E2E reply"))
      .firstMatch
    XCTAssertTrue(reply.waitForExistence(timeout: 10), app.debugDescription)
    app.buttons["thread-resolve:\(threadID)"].click()
    let resolved = app.descendants(matching: .any).matching(
      identifier: "thread-resolved:\(threadID)"
    ).firstMatch
    XCTAssertTrue(resolved.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertFalse(editor.exists, app.debugDescription)
    app.buttons["thread-toggle:\(threadID)"].click()
    let check = app.checkBoxes["thread-check:\(threadID)"]
    XCTAssertTrue(check.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertTrue(reply.exists, app.debugDescription)
    check.click()
    let send = app.menuButtons["thread-send"]
    let canSend = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "enabled == true"), object: send)
    let canSendResult = await XCTWaiter.fulfillment(of: [canSend], timeout: 10)
    XCTAssertEqual(canSendResult, .completed, app.debugDescription)
    send.click()
    app.menuItems["thread-session:\(selection.agentSessionID)"].click()
    let received = XCTNSPredicateExpectation(
      predicate: NSPredicate(
        format: "value CONTAINS %@ AND value CONTAINS %@", "received-0:", threadID),
      object: terminal)
    let receivedResult = await XCTWaiter.fulfillment(of: [received], timeout: 30)
    XCTAssertEqual(receivedResult, .completed, app.debugDescription)
  }

  @MainActor func testSessionTabShowsProviderTUIAndAcceptsInput() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("session-tab-repository")
    var path = ""
    try await fixture.waitForState(target: "workspaces") { payload in
      guard case .workspaces(let value) = payload.value,
        let repo = value.repositories.items.first(where: { $0.path == repository.path }),
        let main = repo.branches.items.first(where: { $0.isMainWorktree })
      else { return false }
      path = main.worktreePath
      return true
    }
    let (client, headers) = try fixture.client()
    var request = Releash_Client_V1_CreateAgentSessionRequest()
    request.provider = "claude"
    request.workspaceIdentity = path
    request.worktreePath = path
    request.rows = 24
    request.cols = 80
    request.callerRequestID = UUID().uuidString
    let selection = try await client.createAgentSession(request: request, headers: headers).result
      .get().selection
    var rootID = ""
    try await fixture.waitForState(target: "workspaces") { payload in
      guard case .workspaces(let value) = payload.value,
        let worktree = value.repositories.items.flatMap(\.worktrees.items).first(where: {
          $0.path == path
        }),
        let root = worktree.snapshot.nodes.items.first(where: {
          if case .node(let node) = $0.variant {
            return node.id == selection.nodeID
          }
          return false
        }), case .node(let node) = root.variant
      else { return false }
      rootID = node.id
      return true
    }
    launch()
    let worktree = app.buttons["worktree:main"].firstMatch
    XCTAssertTrue(worktree.waitForExistence(timeout: 30), app.debugDescription)
    worktree.click()
    let panel = app.checkBoxes["Node"]
    XCTAssertTrue(panel.waitForExistence(timeout: 10), app.debugDescription)
    panel.click()
    let root = app.descendants(matching: .any).matching(identifier: "root:\(rootID)").firstMatch
    XCTAssertTrue(root.waitForExistence(timeout: 30), app.debugDescription)
    root.click()
    let terminal = app.textViews["terminal:\(selection.agentSessionID)"]
    XCTAssertTrue(terminal.waitForExistence(timeout: 30), app.debugDescription)
    let ready = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value CONTAINS %@", "e2e-provider"), object: terminal)
    let readyResult = await XCTWaiter.fulfillment(of: [ready], timeout: 30)
    XCTAssertEqual(readyResult, .completed)
    terminal.click()
    terminal.typeText("session-tab-input\n")
    let input = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value CONTAINS %@", "received-0:session-tab-input"),
      object: terminal)
    let inputResult = await XCTWaiter.fulfillment(of: [input], timeout: 30)
    XCTAssertEqual(inputResult, .completed)
  }

  @MainActor func testCommandTabShowsRootCommandOutputAndExitCode() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("command-tab-repository")
    let (client, headers) = try fixture.client()
    try fixture.writeWorkflow(
      "command-tab-e2e",
      """
      description: Command tab regression
      nodes:
        main:
          command:
            run: printf command-tab-output
      """)
    var start = Releash_Client_V1_StartWorkflowRequest()
    start.workflowName = "command-tab-e2e"
    start.worktreePath = repository.path
    let execution = try await client.startWorkflow(request: start, headers: headers).result.get()
    launch()
    let worktree = app.buttons["worktree:main"].firstMatch
    XCTAssertTrue(worktree.waitForExistence(timeout: 30), app.debugDescription)
    worktree.click()
    let panel = app.checkBoxes["Node"]
    XCTAssertTrue(panel.waitForExistence(timeout: 10), app.debugDescription)
    panel.click()
    let root = app.descendants(matching: .any).matching(identifier: "root:\(execution.executionID)")
      .firstMatch
    XCTAssertTrue(root.waitForExistence(timeout: 30), app.debugDescription)
    root.click()
    let output = app.staticTexts["command-stdout"]
    XCTAssertTrue(output.waitForExistence(timeout: 30), app.debugDescription)
    let received = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value CONTAINS %@", "command-tab-output"), object: output)
    let receivedResult = await XCTWaiter.fulfillment(of: [received], timeout: 30)
    XCTAssertEqual(receivedResult, .completed)
    let result = app.staticTexts["command-result"]
    XCTAssertTrue(result.waitForExistence(timeout: 30), app.debugDescription)
    XCTAssertTrue(
      (result.value as? String)?.contains("Exit code: 0") == true, result.debugDescription)
  }
}

extension WorkbenchTests {
  @MainActor func testNodePanelShowsNodeDetailAndOpensChildSession() async throws {
    try await fixture.startServer()
    let repository = try await fixture.repository("node-tree-repository")
    var path = ""
    try await fixture.waitForState(target: "workspaces") { payload in
      guard case .workspaces(let value) = payload.value,
        let repo = value.repositories.items.first(where: { $0.path == repository.path }),
        let main = repo.branches.items.first(where: { $0.isMainWorktree })
      else { return false }
      path = main.worktreePath
      return true
    }
    let (client, headers) = try fixture.client()
    try fixture.writeFacet("instructions", "node-tree-e2e", "Observe this workflow.")
    try fixture.writeWorkflow(
      "node-tree-e2e",
      """
      description: Node tree regression
      nodes:
        main:
          sequence:
            children:
              - observe: {next: exit}
        observe:
          session:
            provider: claude
            prompts:
              user: [instructions/node-tree-e2e.md]
      """)
    var request = Releash_Client_V1_StartWorkflowRequest()
    request.workflowName = "node-tree-e2e"
    request.worktreePath = path
    let execution = try await client.startWorkflow(request: request, headers: headers).result.get()
    var childID = ""
    var sessionID = ""
    try await fixture.waitForState(target: "workspaces") { payload in
      guard case .workspaces(let value) = payload.value,
        let tree = value.repositories.items.flatMap(\.worktrees.items).first(where: {
          $0.path == path
        }),
        let root = tree.snapshot.nodes.items.first,
        case .sequence(let sequence) = root.variant,
        let child = sequence.children.items.first, case .node(let node) = child.variant
      else { return false }
      childID = node.id
      return !childID.isEmpty
    }
    try await fixture.waitForState(target: "node-detail", args: [path, childID]) { payload in
      guard case .nodeDetail(let value) = payload.value, value.hasValue,
        case .session(let session) = value.value.content.variant, session.hasSessionID
      else { return false }
      sessionID = session.sessionID
      return !sessionID.isEmpty
    }
    launch()
    let card = app.buttons["worktree:main"].firstMatch
    XCTAssertTrue(card.waitForExistence(timeout: 30), app.debugDescription)
    card.click()
    let panel = app.checkBoxes["Node"]
    XCTAssertTrue(panel.waitForExistence(timeout: 10), app.debugDescription)
    panel.click()
    let root = app.descendants(matching: .any).matching(identifier: "root:\(execution.executionID)")
      .firstMatch
    XCTAssertTrue(root.waitForExistence(timeout: 30), app.debugDescription)
    let child = app.descendants(matching: .any).matching(identifier: "root:\(childID)").firstMatch
    XCTAssertTrue(child.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertTrue(["active", "attention", "idle"].contains(child.value as? String ?? ""))
    XCTAssertFalse(app.textViews["terminal:\(sessionID)"].exists)
    root.click()
    let title = app.staticTexts["node-detail-title"]
    XCTAssertTrue(title.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertEqual(title.value as? String, "node-tree-e2e")
    XCTAssertFalse(app.textViews["terminal:\(sessionID)"].exists)
    child.click()
    XCTAssertTrue(
      app.textViews["terminal:\(sessionID)"].waitForExistence(timeout: 30), app.debugDescription)
    let selected = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value == %@", "observe"), object: title)
    XCTAssertEqual(XCTWaiter.wait(for: [selected], timeout: 10), .completed, app.debugDescription)
  }
}

extension WorkbenchTests {
  // B-006: Source Control の主要経路を実サーバと実 Git で確認する。
  @MainActor func testSourceControlStagesAndCommitsFile() async throws {
    // Given
    try await fixture.startServer()
    let repository = try await fixture.repository("source-control-repository")
    let git = URL(fileURLWithPath: "/usr/bin/git")
    for setting in [
      ["config", "user.name", "Acceptance"],
      ["config", "user.email", "acceptance@example.invalid"],
      ["config", "commit.gpgsign", "false"],
    ] {
      try fixture.process(git, setting, at: repository)
    }
    let origin = fixture.directory.appendingPathComponent("origin.git")
    try fixture.process(git, ["init", "--bare", origin.path])
    try fixture.process(git, ["remote", "add", "origin", origin.path], at: repository)
    try fixture.process(git, ["push", "-u", "origin", "main"], at: repository)
    try "source control acceptance\n".write(
      to: repository.appendingPathComponent("file.txt"), atomically: true, encoding: .utf8)
    launch()
    app.buttons["worktree:main"].firstMatch.click()
    let sourceControl = app.checkBoxes["Source Control"]
    XCTAssertTrue(sourceControl.waitForExistence(timeout: 10), app.debugDescription)
    sourceControl.click()
    let file = app.buttons["file.txt"].firstMatch
    XCTAssertTrue(file.waitForExistence(timeout: 30), app.debugDescription)

    // When
    app.staticTexts["U"].firstMatch.click()
    // Then
    XCTAssertTrue(app.staticTexts["file-path"].waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertEqual(app.staticTexts["file-path"].value as? String, "file.txt")
    app.checkBoxes["Source Control"].click()
    XCTAssertTrue(file.waitForExistence(timeout: 10), app.debugDescription)

    // When
    file.hover()
    app.buttons["stage"].click()

    // Then
    let staged = app.staticTexts["STAGED CHANGES"].firstMatch
    XCTAssertTrue(staged.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertEqual(
      String(
        decoding: try fixture.process(git, ["diff", "--cached", "--name-only"], at: repository),
        as: UTF8.self
      ).trimmingCharacters(in: .whitespacesAndNewlines), "file.txt")
    XCTAssertEqual(
      String(
        decoding: try fixture.process(git, ["diff", "--name-only"], at: repository), as: UTF8.self),
      "")

    // When
    let message = app.textViews.firstMatch
    XCTAssertTrue(message.waitForExistence(timeout: 10), app.debugDescription)
    message.click()
    message.typeText("Source Control acceptance")
    app.buttons["Commit"].click()

    // Then
    let clean = app.staticTexts["Worktree に変更はありません"]
    XCTAssertTrue(clean.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertFalse(file.exists, app.debugDescription)
    XCTAssertEqual(message.value as? String, "")
    XCTAssertTrue(app.staticTexts["↑ 1"].exists, app.debugDescription)
    XCTAssertEqual(
      String(
        decoding: try fixture.process(git, ["log", "-1", "--format=%B"], at: repository),
        as: UTF8.self
      )
      .trimmingCharacters(in: .whitespacesAndNewlines), "Source Control acceptance")
    XCTAssertEqual(
      String(
        decoding: try fixture.process(git, ["show", "HEAD:file.txt"], at: repository), as: UTF8.self
      ),
      "source control acceptance\n")
  }
}

extension WorkbenchTests {
  @MainActor func testStartWorkflowAndApproveCommand() async throws {
    // Given
    try fixture.writeWorkflow(
      "approval-e2e",
      """
      description: Approval
      nodes:
        main:
          sequence: {children: [{report: {approval: true, next: exit}}]}
        report:
          command:
            run: printf approval-ready
      """)
    try await fixture.startServer()
    _ = try await fixture.repository("approval-repository")
    launch()
    let card = app.buttons["worktree:main"].firstMatch
    XCTAssertTrue(card.waitForExistence(timeout: 30), app.debugDescription)
    card.click()
    // When
    let open = app.menuButtons["開く"].firstMatch
    let ready = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "exists == true AND enabled == true"), object: open)
    guard await XCTWaiter.fulfillment(of: [ready], timeout: 30) == .completed else {
      return XCTFail("開くメニューが無効です: \(app.debugDescription)")
    }
    open.click()
    let workflow = open.menuItems["Workflow"]
    XCTAssertTrue(workflow.waitForExistence(timeout: 10), app.debugDescription)
    workflow.hover()
    let choice = app.menuItems["approval-e2e"].firstMatch
    XCTAssertTrue(choice.waitForExistence(timeout: 10), app.debugDescription)
    choice.click()
    // Then
    let visible = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "label CONTAINS %@", "approval-e2e"), object: card)
    let started = await XCTWaiter.fulfillment(of: [visible], timeout: 30)
    XCTAssertEqual(started, .completed, app.debugDescription)
    let panel = app.checkBoxes["Node"]
    XCTAssertTrue(panel.waitForExistence(timeout: 10), app.debugDescription)
    panel.click()
    let approve = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'approve:'"))
      .firstMatch
    XCTAssertTrue(approve.waitForExistence(timeout: 30), app.debugDescription)
    let workflowRow = app.buttons.matching(
      NSPredicate(format: "identifier BEGINSWITH 'root:' AND label CONTAINS 'approval-e2e'")
    ).firstMatch
    // When
    approve.click()
    // Then
    let completed = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value == 'idle'"), object: workflowRow)
    let result = await XCTWaiter.fulfillment(of: [completed], timeout: 30)
    XCTAssertEqual(result, .completed, app.debugDescription)
  }

  @MainActor func testRetryInterruptedCommandStartsNewAttempt() async throws {
    // Given
    try fixture.writeWorkflow(
      "retry-e2e",
      """
      description: Retry
      nodes:
        main:
          command:
            run: if test -f first-attempt; then printf retried-command > second-attempt; else touch first-attempt; exec sleep 3600; fi
      """)
    try await fixture.startServer()
    let repository = try await fixture.repository("retry-repository")
    let (client, headers) = try fixture.client()
    var start = Releash_Client_V1_StartWorkflowRequest()
    start.workflowName = "retry-e2e"
    start.worktreePath = repository.path
    let execution = try await client.startWorkflow(request: start, headers: headers).result.get()
    let marker = repository.appendingPathComponent("first-attempt")
    let first = XCTNSPredicateExpectation(
      predicate: NSPredicate { _, _ in
        FileManager.default.fileExists(atPath: marker.path)
      }, object: nil)
    guard await XCTWaiter.fulfillment(of: [first], timeout: 30) == .completed else {
      return XCTFail("最初の Command が起動していません: \(marker.path)")
    }
    var archive = Releash_Client_V1_ArchiveWorkspaceWorkflowExecutionRequest()
    archive.worktreePath = repository.path
    archive.executionID = execution.executionID
    _ = try await client.archiveWorkspaceWorkflowExecution(request: archive, headers: headers)
      .result.get()
    var restore = Releash_Client_V1_RestoreWorkspaceWorkflowExecutionRequest()
    restore.worktreePath = repository.path
    restore.executionID = execution.executionID
    _ = try await client.restoreWorkspaceWorkflowExecution(request: restore, headers: headers)
      .result.get()
    launch()
    let card = app.buttons["worktree:main"].firstMatch
    XCTAssertTrue(card.waitForExistence(timeout: 30), app.debugDescription)
    card.click()
    let panel = app.checkBoxes["Node"]
    XCTAssertTrue(panel.waitForExistence(timeout: 10), app.debugDescription)
    panel.click()
    let root = app.buttons["root:\(execution.executionID)"].firstMatch
    XCTAssertTrue(root.waitForExistence(timeout: 30), app.debugDescription)
    root.click()
    let retry = app.buttons["Retry"].firstMatch
    XCTAssertTrue(retry.waitForExistence(timeout: 30), app.debugDescription)
    // When
    retry.click()
    // Then
    let next = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "value == '2'"),
      object: app.buttons["past-attempts:\(execution.executionID)"].firstMatch)
    let second = repository.appendingPathComponent("second-attempt")
    let last = Mutex("未読")
    let output = XCTNSPredicateExpectation(
      predicate: NSPredicate { _, _ in
        do {
          let value = try String(contentsOf: second, encoding: .utf8)
          last.withLock { $0 = String(reflecting: value) }
          return value == "retried-command"
        } catch {
          last.withLock { $0 = error.localizedDescription }
          return false
        }
      }, object: nil)
    let result = await XCTWaiter.fulfillment(of: [next, output], timeout: 30)
    XCTAssertEqual(
      result, .completed,
      "attempt == 2, second-attempt == retried-command, 最後の読み取り: \(last.withLock { $0 })\n\(app.debugDescription)"
    )
  }
}
