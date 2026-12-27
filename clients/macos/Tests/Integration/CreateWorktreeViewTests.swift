import AppKit
import SwiftUI
import XCTest

@testable import Releash

final class CreateWorktreeViewTests: IntegrationTestCase {
  private let size = NSSize(
    width: UIStyle.worktreeDialogWidth, height: UIStyle.worktreeDialogHeight)

  @MainActor private func preparedModel(_ http: TestHTTPClient) async throws -> AppModel {
    func repository(_ path: String, _ name: String) -> Releash_Client_V1_WorkspaceRepositoryList {
      .with {
        $0.path = path
        $0.name = name
        $0.branches.items = [
          .with {
            $0.name = "main"
            $0.worktreePath = path
            $0.isMainWorktree = true
          }
        ]
      }
    }
    http.state.withLock { state in
      state.repositories = [repository("/other", "other"), repository("/repo", "releash")]
      state.worktreeBases["/repo"] = .with {
        $0.branches = ["develop", "main", "origin/main"]
        $0.defaultBranch = "main"
      }
      state.availableBranches["/repo"] = .with {
        $0.items = ["feature", "fix/sidebar"].map { name in .with { $0.name = name } }
      }
      state.issueOptions["/repo"] = .with {
        $0.labels = ["bug"]
        $0.milestones = ["v1"]
      }
      state.issues["/repo"] = .with {
        $0.issues.items = [
          .with {
            $0.number = 7
            $0.title = "サイドバーを直す"
            $0.defaultBranchName = "feat/issues/7"
          }
        ]
      }
      state.notionTasks["/repo"] = .with {
        $0.page.tasks.items = [
          .with {
            $0.id = "task-1"
            $0.title = "文言を見直す"
            $0.branchName = "feat/task-1"
          }
        ]
      }
      state.notionLabelOptions["/repo"] = .with {
        $0.options = [
          .with {
            $0.propertyName = "Assignee"
            $0.choices = [
              .with {
                $0.label = "Alice"
                $0.value = "user-1"
              }
            ]
          }
        ]
      }
    }
    let model = try await testModel(http)
    model.selectedWorktree = "/repo"
    return model
  }

  private func arguments(_ http: TestHTTPClient, _ target: String) -> [[String]] {
    http.state.withLock { $0.subscriptions.filter { $0.target == target }.map(\.args) }
  }

  @MainActor func testDialogStartsFromSelectedRepositoryAndCreatesCheckedBranch() async throws {
    let http = TestHTTPClient()
    let model = try await preparedModel(http)
    let host = await ViewHarness(CreateWorktreeView(model: model), size: size)
    defer { host.close() }

    try await eventuallyView(
      host,
      reading: {
        (
          branches: arguments(http, "available-branches"),
          labels: arguments(http, "notion-label-options")
        )
      },
      until: { observed in
        host.element("repository-picker")?.value == "releash"
          && host.element("base-branch-picker")?.value == "main"
          && host.element("worktree-source-item:branch:feature") != nil
          && host.element("作成")?.enabled == false
          && host.element("base-branch-picker")?.enabled == false
          && observed.branches == [["/repo"]]
          && observed.labels.isEmpty
      })

    try await host.press("worktree-source-item:branch:feature")
    try await host.press("作成")

    let (recordedRequests, failure) = try await eventually(
      { (http.requests("CreateWorktrees"), model.failure) }, until: { $0.0.count == 1 })
    let request = try Releash_Client_V1_CreateWorktreesRequest(
      serializedBytes: XCTUnwrap(recordedRequests.last?.message))
    XCTAssertEqual(request.repoPath, "/repo")
    XCTAssertEqual(request.branches, ["feature"])
    XCTAssertEqual(request.baseBranch, "main")
    XCTAssertNil(failure)
    await model.stop()
  }

  @MainActor func testSwitchingSourceClearsChecksAndSearchReachesServer() async throws {
    let http = TestHTTPClient()
    let model = try await preparedModel(http)
    let host = await ViewHarness(CreateWorktreeView(model: model), size: size)
    defer { host.close() }
    try await host.press("worktree-source-item:branch:feature")
    try await eventuallyView(host) { host.element("作成")?.enabled == true }

    try await host.press("GitHub Issue")
    try await eventuallyView(host) {
      host.element("worktree-source-item:issue:7")?.value == "0"
        && host.element("作成")?.enabled == false
        && host.element("base-branch-picker")?.enabled == true
        && host.element("worktree-source-item:branch:feature") == nil
        && host.element("worktree-source-filter:Label")?.value == "すべて"
        && host.element("worktree-source-filter:Milestone")?.value == "すべて"
    }
    try await host.focusTextField()
    try await host.setTextField("サイドバー")
    try await eventually(
      { self.arguments(http, "issues").last },
      until: {
        $0 == ["/repo", "100", "search=サイドバー"]
      })

    try await host.press("Notion task")
    try await eventuallyView(
      host, reading: { arguments(http, "notion-label-options") },
      until: { observed in
        host.element("worktree-source-item:task:task-1") != nil
          && host.element("worktree-source-filter:Assignee")?.value == "すべて"
          && observed == [["/repo"]]
      })
    try await eventually(
      { self.arguments(http, "notion-tasks").last },
      until: {
        $0 == ["/repo", "100", "title=サイドバー"]
      })
    await model.stop()
  }

  @MainActor func testRepositoriesArrivingAfterOpenSelectTheDefaultRepository() async throws {
    let http = TestHTTPClient()
    let model = try await preparedModel(http)
    let repositories = try await eventually({ model.repositories }, until: { $0.count == 2 })
    model.repositories = []
    let host = await ViewHarness(CreateWorktreeView(model: model), size: size)
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("repository-picker")?.value == "選択してください"
    }

    model.repositories = repositories

    try await eventuallyView(host) {
      host.element("repository-picker")?.value == "releash"
        && host.element("worktree-source-item:branch:feature") != nil
    }
    await model.stop()
  }

  @MainActor func testIssueReadFailureKeepsSelectedFilter() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await preparedModel(http)
    var form = CreateWorktreeForm()
    form.repository = "/repo"
    form.source = .issue
    form.label = "bug"
    let host = await ViewHarness(CreateWorktreeView(model: model, form: form), size: size)
    defer { host.close() }
    try await eventuallyView(host) {
      host.element("worktree-source-item:issue:7") != nil
        && host.element("worktree-source-filter:Label")?.value == "bug"
    }

    try await eventually({ self.arguments(http, "issue-options") }, until: { $0 == [["/repo"]] })
    var payload = Releash_Client_V1_StatePayload()
    // When
    payload.issueOptions.readError = "options unavailable"
    try http.publish(payload, target: "issue-options")
    // Then
    try await eventuallyView(host) {
      host.element("worktree-source-failure") != nil
        && host.element("worktree-source-filter:Label")?.value == "bug"
    }
    // When
    payload.issueOptions = try XCTUnwrap(http.state.withLock { $0.issueOptions["/repo"] })
    try http.publish(payload, target: "issue-options")
    // Then
    try await eventuallyView(host) { host.element("worktree-source-failure") == nil }
    // When
    payload.issues.readError = "gh: could not resolve host"
    try http.publish(payload, target: "issues")
    // Then
    try await eventuallyView(
      host, reading: { arguments(http, "issues") },
      until: { observed in
        host.element("worktree-source-failure") != nil
          && host.element("worktree-source-item:issue:7") == nil
          && host.element("worktree-source-filter:Label")?.value == "bug"
          && observed == [["/repo", "100", "label=bug"]]
      })
    await model.stop()
  }

  @MainActor func testBaseWithoutDefaultBranchStartsFromHeadAndReadFailureIsShown() async throws {
    let http = TestHTTPClient()
    let model = try await preparedModel(http)
    http.state.withLock { state in
      state.worktreeBases["/repo"] = .with { $0.branches = ["topic"] }
      state.notionTasks["/repo"] = .with { $0.readError.message = "Notion の設定がありません" }
    }
    var form = CreateWorktreeForm()
    form.source = .notion
    let host = await ViewHarness(CreateWorktreeView(model: model, form: form), size: size)
    defer { host.close() }

    try await eventuallyView(host) {
      host.element("base-branch-picker")?.value == "今の HEAD"
        && host.element("worktree-source-failure") != nil
        && host.texts().contains("Notion の設定がありません")
    }
    await model.stop()
  }

  @MainActor func testSearchKeepsRowsUntilTheNewResultArrives() async throws {
    for source in [CreateWorktreeForm.Source.issue, .notion] {
      // Given
      let http = TestHTTPClient()
      let model = try await preparedModel(http)
      var form = CreateWorktreeForm()
      form.repository = "/repo"
      form.source = source
      let host = await ViewHarness(CreateWorktreeView(model: model, form: form), size: size)
      defer { host.close() }
      let row = "worktree-source-item:" + (source == .issue ? "issue:7" : "task:task-1")
      let target = source == .issue ? "issues" : "notion-tasks"
      let args = ["/repo", "100", source == .issue ? "search=fix" : "title=fix"]
      try await eventuallyView(host) { host.element(row) != nil }
      http.state.withLock { $0.deferredInitialTargets = [target] }
      // When
      try await host.focusTextField()
      try await host.setTextField("fix")
      try await eventually({ self.arguments(http, target).last }, until: { $0 == args })
      // Then
      await host.refresh()
      XCTAssertNotNil(host.element(row))
      var payload = Releash_Client_V1_StatePayload()
      if source == .issue {
        payload.issues.issues = .init()
      } else {
        payload.notionTasks.page = .init()
      }
      try http.publish(payload, target: target, args: args)
      try await eventuallyView(host) { host.element(row) == nil }
      await model.stop()
    }
  }

  @MainActor func testPageSwitchKeepsSelectionAndReplacesRows() async throws {
    for source in [CreateWorktreeForm.Source.issue, .notion] {
      // Given
      let http = TestHTTPClient()
      let model = try await preparedModel(http)
      var form = CreateWorktreeForm()
      form.repository = "/repo"
      form.source = source
      let host = await ViewHarness(CreateWorktreeView(model: model, form: form), size: size)
      defer { host.close() }
      let target = source == .issue ? "issues" : "notion-tasks"
      let first = "worktree-source-item:" + (source == .issue ? "issue:7" : "task:task-1")
      try await host.press(first)
      try await eventuallyView(host) { host.element(first)?.value == "1" }
      var payload = Releash_Client_V1_StatePayload()
      try http.state.withLock { state in
        state.deferredInitialTargets = [target]
        if source == .issue {
          payload.issues = try XCTUnwrap(state.issues["/repo"])
          payload.issues.hasMore_p = true
          payload.issues.nextCursor = "second"
        } else {
          payload.notionTasks = try XCTUnwrap(state.notionTasks["/repo"])
          payload.notionTasks.page.hasMore_p = true
          payload.notionTasks.page.nextCursor = "second"
        }
      }
      // When
      try http.publish(payload, target: target)
      try await eventuallyView(host) { host.element("worktree-page-next")?.enabled == true }
      try await host.press("worktree-page-next")
      try await eventually(
        { self.arguments(http, target).last },
        until: {
          $0 == ["/repo", "100", "cursor=second"]
        })
      // Then
      try await eventuallyView(host) { host.element(first)?.value == "1" }
      // When
      var failure = Releash_Client_V1_StatePayload()
      if source == .issue {
        failure.issues.readError = "offline"
      } else {
        failure.notionTasks.readError.message = "offline"
      }
      try http.publish(failure, target: target, args: ["/repo", "100", "cursor=second"])
      // Then
      try await eventuallyView(host) {
        host.element("worktree-source-failure") != nil
          && host.element(first)?.value == "1"
      }
      // When
      let original = payload
      payload = .init()
      if source == .issue {
        payload.issues.hasMore_p = false
        payload.issues.issues.items.append(
          .with {
            $0.number = 1
            $0.defaultBranchName = "feat/issues/1"
          })
        XCTAssertEqual(arguments(http, "issue-options"), [["/repo"]])
      } else {
        payload.notionTasks.page.hasMore_p = false
        payload.notionTasks.page.tasks.items.append(
          .with {
            $0.id = "last"
            $0.branchName = "last"
          })
      }
      try http.publish(payload, target: target, args: ["/repo", "100", "cursor=second"])
      let last = "worktree-source-item:" + (source == .issue ? "issue:1" : "task:last")
      try await host.press(last)
      // Then
      try await eventuallyView(host) {
        host.element(last)?.value == "1" && host.element(first) == nil
      }
      try await host.press("worktree-page-previous")
      try await eventually(
        { self.arguments(http, target).last }, until: { $0 == ["/repo", "100"] })
      try http.publish(original, target: target, args: ["/repo", "100"])
      try await eventuallyView(host) {
        host.element(first)?.value == "1" && host.element(last) == nil
      }
      await model.stop()
    }
  }

  @MainActor func testOnlyNextButtonRequestsNextPageWithTheSameFilters() async throws {
    for source in [CreateWorktreeForm.Source.issue, .notion] {
      // Given
      let http = TestHTTPClient()
      let model = try await preparedModel(http)
      var form = CreateWorktreeForm()
      form.repository = "/repo"
      form.source = source
      form.search = "fix"
      let target = source == .issue ? "issues" : "notion-tasks"
      let filter = source == .issue ? "search=fix" : "title=fix"
      let host = await ViewHarness(CreateWorktreeView(model: model, form: form), size: size)
      defer { host.close() }
      try await eventually(
        { self.arguments(http, target).last },
        until: {
          $0 == ["/repo", "100", filter]
        })
      var payload = Releash_Client_V1_StatePayload()
      if source == .issue {
        payload.issues.issues.items = (1...100).map { number in
          .with {
            $0.number = UInt64(number)
            $0.defaultBranchName = "feat/issues/\(number)"
          }
        }
        payload.issues.hasMore_p = true
        payload.issues.nextCursor = "second"
      } else {
        payload.notionTasks.page.tasks.items = (1...100).map { number in
          .with {
            $0.id = "task-\(number)"
            $0.branchName = "feat/task-\(number)"
          }
        }
        payload.notionTasks.page.hasMore_p = true
        payload.notionTasks.page.nextCursor = "second"
      }
      try http.publish(payload, target: target)
      let row = "worktree-source-item:" + (source == .issue ? "issue:2" : "task:task-2")
      try await eventuallyView(
        host, reading: { arguments(http, target) },
        until: { observed in
          host.element(row) != nil
            && observed == [["/repo", "100", filter]]
        })
      // When
      try host.scrollToEnd(containing: row)
      await host.refresh()
      XCTAssertEqual(self.arguments(http, target), [["/repo", "100", filter]])
      try await host.press("worktree-page-next")
      // Then
      try await eventually(
        { self.arguments(http, target).last },
        until: {
          $0 == ["/repo", "100", filter, "cursor=second"]
        })
      await model.stop()
    }
  }
}
