import Connect
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class WorkspaceActionsTests: XCTestCase {
  @MainActor func test_セッション開始_pane指定時だけ復元元のIDを送る() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    try model.panes.restore(
      .split(
        id: "split", axis: .horizontal, ratio: 0.5,
        first: .pane(id: "first", tabs: [], active: nil),
        second: .pane(id: "second", tabs: [], active: nil)))
    let second = try XCTUnwrap(model.panes.controller.allPaneIds.last)
    // When
    try await model.startSession(provider: "codex", path: "/repo/a", pane: second)
    try await model.startSession(provider: "codex", path: "/repo/a")
    // Then
    let requests = try http.requests("CreateAgentSession").map {
      try Releash_Client_V1_CreateAgentSessionRequest(serializedBytes: XCTUnwrap($0.message))
    }
    XCTAssertEqual(requests.count, 2)
    XCTAssertEqual(requests[0].paneID, "second")
    XCTAssertFalse(requests[1].hasPaneID)
    await model.stop()
  }

  @MainActor func test_セッション開始_分割で作ったpaneの保存用IDを送る() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    try await eventually({ model.layoutLoaded }, until: { $0 })
    try model.panes.restore(.pane(id: "first", tabs: [], active: nil))
    let first = try XCTUnwrap(model.panes.controller.allPaneIds.first)
    let second = try XCTUnwrap(model.panes.controller.splitPane(first, orientation: .vertical))
    model.panes.controller.focusPane(first)
    guard case .split(_, _, _, _, .pane(let paneID, _, _)) = try model.panes.layout() else {
      XCTFail("分割したpaneが保存用レイアウトにない")
      await model.stop()
      return
    }
    http.state.withLock { $0.deferSave = true }
    // When
    let launch = Task {
      try await model.startSession(provider: "codex", path: "/repo/a", pane: second)
    }
    let (pending, layout, requested) = try await eventually(
      {
        http.state.withLock { state in
          (
            state.pendingSave, state.layouts["/repo/a"],
            state.requests.contains { $0.url.lastPathComponent == "CreateAgentSession" }
          )
        }
      }, until: { $0.0 != nil })
    XCTAssertFalse(requested)
    let release = try XCTUnwrap(pending)
    let state = try XCTUnwrap(layout)
    let saved = try Releash_Client_V1_SaveWorkspaceStateResponse.with { $0.state = state }
      .serializedData()
    http.state.withLock {
      $0.pendingSave = nil
      $0.deferSave = false
    }
    release(
      HTTPResponse(
        code: .ok, headers: ["content-type": ["application/proto"]], message: saved, trailers: [:],
        error: nil, tracingInfo: .init(httpStatus: 200)))
    try await launch.value
    // Then
    let request = try Releash_Client_V1_CreateAgentSessionRequest(
      serializedBytes: XCTUnwrap(http.requests("CreateAgentSession").last?.message))
    XCTAssertEqual(request.paneID, paneID)
    await model.stop()
  }

  @MainActor func test_セッション開始_配置の保存失敗時は作成せず成功後に再試行できる() async throws {
    for code in [Code.internalError, .aborted] {
      // Given
      let http = TestHTTPClient()
      let model = try await testModel(http)
      model.selectWorktree("/repo/a")
      try await eventually({ model.layoutLoaded }, until: { $0 })
      let pane = try XCTUnwrap(model.panes.controller.allPaneIds.first)
      _ = try XCTUnwrap(model.panes.controller.splitPane(pane, orientation: .vertical))
      http.state.withLock {
        $0.failedMethod = "SaveWorkspaceState"
        $0.failedMethodCode = code
      }
      model.savePaneLayout()
      try await eventually({ model.pendingSaves["/repo/a"] }, until: { $0 == nil })
      // When
      do {
        try await model.startSession(provider: "codex", path: "/repo/a", pane: pane)
        XCTFail("配置の保存失敗時にSessionを作成した")
      } catch {
        // Then
        XCTAssertEqual((error as? ConnectError)?.code, code)
      }
      XCTAssertTrue(http.requests("CreateAgentSession").isEmpty)
      http.state.withLock { $0.failedMethod = nil }
      let retryPane = try XCTUnwrap(model.panes.controller.allPaneIds.first)
      try await model.startSession(provider: "codex", path: "/repo/a", pane: retryPane)
      XCTAssertEqual(http.requests("CreateAgentSession").count, 1)
      await model.stop()
    }
  }

  @MainActor func testLaunchFailureDisplaysServerReasonWithoutOpeningTabs() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var detail = Releash_Client_V1_CommandError()
    detail.message.value = "開始できない理由"
    let packed = ConnectError.Detail(
      type: Releash_Client_V1_CommandError.protoMessageName, payload: try detail.serializedData())
    for method in ["CreateAgentSession", "StartWorkflow"] {
      for serverDetail in [nil, packed] {
        http.state.withLock {
          $0.failedMethod = method
          $0.failureDetail = serverDetail
        }
        do {
          if method == "CreateAgentSession" {
            try await model.startSession(provider: "codex", path: "/repo/a")
          } else {
            try await model.startWorkflow(name: "review", path: "/repo/a")
          }
          XCTFail("Expected launch failure")
        } catch {
          XCTAssertEqual(
            model.failureMessage(error), serverDetail == nil ? "\(method) failed" : "開始できない理由")
        }
        XCTAssertTrue(model.panes.controller.allTabIds.isEmpty)
      }
    }
    await model.stop()
  }

  @MainActor func testRepositoryActionsAndReadAndOperationFailures() async throws {
    let http = TestHTTPClient()
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = "/repo"
    repository.status.error = "repository read failed"
    http.state.withLock { $0.repositories = [repository] }
    let model = try await testModel(http)
    let repositories = try await eventually({ model.repositories }, until: { $0.count == 1 })
    let sidebar = SidebarView(model: model, creating: .constant(false))
    XCTAssertEqual(sidebar.repositoryFailure(repositories[0]), "repository read failed")
    XCTAssertNil(sidebar.repositoryFailure(.init()))
    model.addRepository("/added/repo")
    model.refresh()
    let (addRequests, _) = try await eventually(
      { (http.requests("AddRepoPath"), http.requests("RefreshWorkspaces")) },
      until: {
        !$0.0.isEmpty && !$0.1.isEmpty
      })
    XCTAssertEqual(
      try Releash_Client_V1_AddRepoPathRequest(
        serializedBytes: XCTUnwrap(addRequests.first?.message)
      ).path, "/added/repo")
    http.state.withLock { $0.failedMethod = "RefreshWorkspaces" }
    model.refresh()
    try await eventually(
      { model.failure }, until: { $0?.contains("RefreshWorkspaces failed") == true })
    await model.stop()
  }

  @MainActor func testCardLaunchesDeletionConfirmationAndRowsUseWorktree() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = "/repo"
    var branch = Releash_Client_V1_WorkspaceBranch()
    branch.worktreePath = "/repo/a"
    for force in [false, true] {
      branch.removalRequiresForce = force
      let card = WorktreeCard(model: model, repository: repository, branch: branch)
      XCTAssertTrue(card.canRemove)
      XCTAssertEqual(card.removalButtonTitle, force ? "強制削除" : "削除")
      XCTAssertEqual(
        card.removalTitle, force ? "変更またはロックがあるWorktreeを強制削除しますか？" : "Worktreeを削除しますか？")
      model.selectWorktree(branch.worktreePath)
      card.remove()
      let (removalRequests, _) = try await eventually(
        {
          (http.requests("RemoveWorktree"), model.selectedWorktree)
        }, until: { $0.0.count == (force ? 2 : 1) && $0.1 == nil })
      let removal = try Releash_Client_V1_RemoveWorktreeRequest(
        serializedBytes: XCTUnwrap(removalRequests.last?.message))
      XCTAssertEqual(removal.repoPath, "/repo")
      XCTAssertEqual(removal.worktreePath, "/repo/a")
      XCTAssertEqual(removal.force, force)
    }
    branch.removalRequiresForce = false
    branch.isMainWorktree = true
    XCTAssertFalse(WorktreeCard(model: model, repository: repository, branch: branch).canRemove)
    branch.isMainWorktree = false
    branch.isDeleting = true
    XCTAssertFalse(WorktreeCard(model: model, repository: repository, branch: branch).canRemove)
    branch.isDeleting = false
    for isWorkflow in [false, true] {
      var execution = Releash_Client_V1_WorktreeExecutionSummary()
      execution.isWorkflow = isWorkflow
      var worktree = Releash_Client_V1_WorkspaceWorktreeList()
      worktree.path = branch.worktreePath
      worktree.executions = [execution]
      repository.worktrees.items = [worktree]
      let card = WorktreeCard(model: model, repository: repository, branch: branch)
      XCTAssertEqual(card.worktree?.executions.first?.isWorkflow, isWorkflow)
      model.selectWorktree("/repo/b")
      model.selectWorktree(branch.worktreePath)
      XCTAssertEqual(model.selectedWorktree, "/repo/a")
    }
    var provider = Releash_Client_V1_AgentSessionProviderDto()
    provider.value = .codex
    try await eventually({ model.layoutLoaded }, until: { $0 })
    try await model.startSession(provider: provider.wireName, path: branch.worktreePath)
    var root = Releash_Client_V1_WorkspaceTreeItem()
    root.sequence.id = "workflow-execution"
    root.sequence.title = "review"
    var tree = Releash_Client_V1_WorkspaceWorktreeList()
    tree.path = branch.worktreePath
    tree.snapshot.nodes.items = [root]
    repository.worktrees.items = [tree]
    model.repositories = [repository]
    try await model.startWorkflow(name: "review", path: branch.worktreePath)
    XCTAssertTrue(try model.panes.layout().tabs.isEmpty)
    let (sessions, workflows) = try await eventually(
      {
        (http.requests("CreateAgentSession"), http.requests("StartWorkflow"))
      }, until: { !$0.0.isEmpty && !$0.1.isEmpty })
    let session = try Releash_Client_V1_CreateAgentSessionRequest(
      serializedBytes: XCTUnwrap(sessions.last?.message))
    XCTAssertEqual(session.provider, "codex")
    XCTAssertEqual(session.workspaceIdentity, "/repo/a")
    XCTAssertEqual(session.worktreePath, "/repo/a")
    XCTAssertEqual(session.rows, UIStyle.terminalRows)
    XCTAssertEqual(session.cols, UIStyle.terminalColumns)
    XCTAssertFalse(session.callerRequestID.isEmpty)
    let workflow = try Releash_Client_V1_StartWorkflowRequest(
      serializedBytes: XCTUnwrap(workflows.last?.message))
    XCTAssertEqual(workflow.workflowName, "review")
    XCTAssertEqual(workflow.worktreePath, "/repo/a")
    XCTAssertFalse(workflow.hasRequest)
    await model.stop()
  }

  @MainActor func testUnknownRemovalRequirementUsesNormalConfirmationAndPreservesWorktreeOnFailure()
    async throws
  {
    let http = TestHTTPClient()
    var repository = Releash_Client_V1_WorkspaceRepositoryList()
    repository.path = "/repo"
    var branch = Releash_Client_V1_WorkspaceBranch()
    branch.worktreePath = "/repo/a"
    branch.dirtyCountError = "status unavailable"
    repository.branches.items = [branch]
    var detail = Releash_Client_V1_CommandError()
    detail.message.value = "worktree has 1 uncommitted change(s). Use force to remove."
    let packed = ConnectError.Detail(
      type: Releash_Client_V1_CommandError.protoMessageName, payload: try detail.serializedData())
    http.state.withLock {
      $0.repositories = [repository]
      $0.failedMethod = "RemoveWorktree"
      $0.failureDetail = packed
    }
    let model = try await testModel(http)
    try await eventually({ model.repositories.first?.branches.items.count }, until: { $0 == 1 })
    model.selectWorktree(branch.worktreePath)
    let (_, observedRepository) = try await eventually(
      { (model.layoutLoaded, model.repositories.first) }, until: { $0.0 })
    let received = try XCTUnwrap(observedRepository)
    let card = WorktreeCard(model: model, repository: received, branch: received.branches.items[0])
    XCTAssertFalse(card.branch.hasRemovalRequiresForce)
    XCTAssertTrue(card.canRemove)
    XCTAssertEqual(card.removalTitle, "Worktreeを削除しますか？")
    XCTAssertEqual(card.removalButtonTitle, "削除")

    card.remove()

    let (_, removals, paths, selection) = try await eventually(
      {
        (
          model.failure, http.requests("RemoveWorktree"),
          model.repositories.first?.branches.items.map(\.worktreePath), model.selectedWorktree
        )
      }, until: { $0.0 == detail.message.value })
    let removal = try Releash_Client_V1_RemoveWorktreeRequest(
      serializedBytes: XCTUnwrap(removals.last?.message))
    XCTAssertEqual(removal.repoPath, repository.path)
    XCTAssertEqual(removal.worktreePath, branch.worktreePath)
    XCTAssertFalse(removal.force)
    XCTAssertEqual(
      paths, [branch.worktreePath])
    XCTAssertEqual(selection, branch.worktreePath)
    await model.stop()
  }

  @MainActor func testCreationInputClosureAndFailureUseSelectedBranches() async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    var form = CreateWorktreeForm()
    var dismissed = false
    XCTAssertFalse(form.canSubmit)
    form.repository = "/repo"
    form.submit(model: model) { dismissed = true }
    XCTAssertFalse(form.canSubmit)
    XCTAssertFalse(dismissed)
    XCTAssertTrue(http.requests("CreateWorktrees").isEmpty)
    form.selected.set(.issue(1205), branch: "feat/issues/1205", selected: true)
    form.selected.set(.issue(1204), branch: "feat/issues/1204", selected: true)
    form.baseBranch = "origin/main"
    XCTAssertTrue(form.canSubmit)
    http.state.withLock { $0.deferCreation = true }
    form.submit(model: model) { dismissed = true }
    XCTAssertTrue(dismissed)
    XCTAssertNil(model.failure)
    let (pending, creations) = try await eventually(
      { (http.state.withLock { $0.pendingCreation }, http.requests("CreateWorktrees")) },
      until: { $0.0 != nil })
    let request = try Releash_Client_V1_CreateWorktreesRequest(
      serializedBytes: XCTUnwrap(creations.last?.message))
    XCTAssertEqual(request.repoPath, "/repo")
    XCTAssertEqual(request.baseBranch, "origin/main")
    XCTAssertEqual(request.branches, ["feat/issues/1204", "feat/issues/1205"])
    http.state.withLock {
      $0.pendingCreation = nil
      $0.deferCreation = false
    }
    try XCTUnwrap(pending)(TestHTTPClient.failure("creation failed"))
    try await eventually({ model.failure }, until: { $0?.contains("creation failed") == true })
    form.baseBranch = ""
    form.submit(model: model) {}
    let headRequests = try await eventually(
      { http.requests("CreateWorktrees") },
      until: {
        $0.count == 2
      })
    let headRequest = try Releash_Client_V1_CreateWorktreesRequest(
      serializedBytes: XCTUnwrap(headRequests.last?.message))
    XCTAssertFalse(headRequest.hasBaseBranch)
    await model.stop()
  }
}
