import AppKit
import ApplicationServices
import Connect
import SwiftProtobuf
import SwiftUI
import XCTest

@testable import Releash

final class PullRequestAcceptanceTests: IntegrationTestCase {
  @MainActor func test_PR作成欄_baseとdraftと作成ボタンが同じ行に並ぶ() async throws {
    // Given
    try await withPanel { http, _, host in
      // When
      try await creationForm(http, host)
      // Then
      let title = try screenFrame(find("Title", host, role: kAXStaticTextRole))
      let input = try screenFrame(find("Title", host, editable: true))
      XCTAssertLessThan(title.maxY, input.minY)
      let base = try frame("base", host)
      let draft = try frame("draft で作る", host)
      let create = try frame("PR を作成", host)
      XCTAssertEqual(base.midY, draft.midY, accuracy: 8)
      XCTAssertEqual(draft.midY, create.midY, accuracy: 8)
      XCTAssertGreaterThan(create.minX, draft.maxX)
      XCTAssertEqual(
        create.maxX, host.window.contentLayoutRect.width - UIStyle.spacing, accuracy: 12)
      try attachPanel(host, name: "PR creation layout")
    }
  }

  @MainActor func test_PR表示_件数と操作を右端に置きComment本文を名前にそろえる() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.failed = 1
    pr.checks.listed = [
      .with {
        $0.name = "CI build"
        $0.bucket = .fail
        $0.failureSeconds = 240
        $0.logJobID = 123
      }
    ]
    pr.comments = [comment("Reviewer", body: "Review text", secondsAgo: 3600)]
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      try await eventuallyView(host) {
        guard let input = lookup("pr-comment", host, editable: true),
          let value = attribute(input, "AXFrame")
        else { return false }
        var rect = CGRect.zero
        return AXValueGetValue(value as! AXValue, .cgRect, &rect) && rect.height > 48
      }
      let count = try frame("失敗 1", host)
      let log = try frame("ログを開く", host)
      let author = try frame("Reviewer", host)
      let body = try frame("Review text", host)
      XCTAssertEqual(body.minX, author.minX, accuracy: 2)
      XCTAssertGreaterThan(count.minX, host.window.contentLayoutRect.width * 0.8)
      XCTAssertEqual(log.maxX, count.maxX, accuracy: 12)
      let input = try screenFrame(find("pr-comment", host, editable: true))
      let submit = try screenFrame(find("Comment", host, role: kAXButtonRole))
      XCTAssertGreaterThan(input.height, 48)
      XCTAssertEqual(submit.maxX, input.maxX, accuracy: 4)
      XCTAssertEqual(
        attribute(try find("pr-comment", host, editable: true), kAXPlaceholderValueAttribute)
          as? String,
        "Comment を書く…（Markdown）")
      try attachPanel(host, name: "PR content layout")
    }
  }

  @MainActor func test_B002_B004_PRを選ぶと作成欄が出る() async throws {
    // Given
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.absent = .init() }, http: http)
      // Then
      try await eventuallyView(host) {
        host.element("このブランチの PR はありません") != nil
      }
      for label in ["Title", "Description（任意）", "base", "draft で作る", "PR を作成"] {
        XCTAssertNotNil(host.element(label), host.debugDump())
      }
    }
  }

  @MainActor func test_B003_Worktreeを替えるとPR無しの表示に替わる() async throws {
    // Given
    try await withPanel { http, model, host in
      try await host.press("PR")
      try await deliver(.with { $0.present = pullRequest() }, http: http)
      try await eventuallyView(host) { host.element("Thread 面を作り直す") != nil }
      // When
      model.selectWorktree("/repo/b")
      try await deliver(.with { $0.absent = .init() }, http: http, path: "/repo/b")
      // Then
      try await eventuallyView(host) {
        host.element("このブランチの PR はありません") != nil
          && host.element("Thread 面を作り直す") == nil
      }
    }
  }

  @MainActor func test_B006_Titleが空なら作成できない() async throws {
    // Given
    try await withPanel { http, _, host in
      try await host.press("PR")
      try await deliver(.with { $0.absent = .init() }, http: http)
      // When / Then
      try await eventuallyView(host) { host.element("PR を作成") != nil }
      XCTAssertFalse(try XCTUnwrap(host.element("PR を作成")).enabled)
    }
  }

  @MainActor func test_B014_見出しにタイトルと番号が出て状態の文字は出ない() async throws {
    // Given
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.present = pullRequest() }, http: http)
      // Then
      try await eventuallyView(host) { host.element("Thread 面を作り直す") != nil }
      XCTAssertNotNil(host.element("#2128"), host.debugDump())
      XCTAssertFalse(host.texts().contains("Open"), host.debugDump())
    }
  }

  @MainActor func test_B023_失敗と取消と実行中のcheckを表示する() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.failed = 1
    pr.checks.cancelled = 1
    pr.checks.pending = 1
    pr.checks.listed = [
      .with {
        $0.name = "build failed"
        $0.bucket = .fail
        $0.failureSeconds = 240
      },
      .with {
        $0.name = "build cancelled"
        $0.bucket = .cancel
      },
      .with {
        $0.name = "build running"
        $0.bucket = .pending
        $0.startedAt = UInt64(Date().timeIntervalSince1970) - 360
      },
    ]
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.present = pr }, http: http)
      // Then
      try await eventuallyView(host) { host.element("build running") != nil }
      for text in ["build failed", "build cancelled", "4 分で失敗", "実行中 6 分"] {
        XCTAssertNotNil(host.element(text), host.debugDump())
      }
      let icons = try ["build failed", "build cancelled", "build running"].map {
        try checkIcon(beside: $0, host).pixels
      }
      for left in icons.indices {
        for right in icons.indices where right > left {
          XCTAssertNotEqual(icons[left], icons[right], "分類ごとのアイコンを区別できない")
        }
      }
    }
  }

  @MainActor func test_B024_B025_通過とskipはたたまれ通過の行を開閉できる() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.passed = 7
    pr.checks.skipped = 2
    pr.checks.passedNames = (1...7).map { "passed-check-\($0)" }
    pr.checks.skippedNames = (1...2).map { "skipped-check-\($0)" }
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.present = pr }, http: http)
      // Then
      try await eventuallyView(host) { host.element("通過した 7 件") != nil }
      XCTAssertNotNil(host.element("skip した 2 件"), host.debugDump())
      for name in pr.checks.passedNames + pr.checks.skippedNames {
        XCTAssertNil(host.element(name), host.debugDump())
      }
      // When
      try await host.press("通過した 7 件")
      // Then
      try await eventuallyView(host) {
        pr.checks.passedNames.allSatisfy { host.element($0) != nil }
      }
      // When
      try await host.press("通過した 7 件")
      // Then
      try await eventuallyView(host) {
        host.element("通過した 7 件") != nil
          && pr.checks.passedNames.allSatisfy { host.element($0) == nil }
      }
    }
  }

  @MainActor func test_B027_外部サービスの失敗にはログを開く操作が出ない() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.failed = 1
    pr.checks.listed = [
      .with {
        $0.name = "external-service"
        $0.bucket = .fail
      }
    ]
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.present = pr }, http: http)
      // Then
      try await eventuallyView(host) { host.element("external-service") != nil }
      XCTAssertNil(host.element("ログを開く"), host.debugDump())
    }
  }

  @MainActor func test_B031_Commentが空なら投稿できない() async throws {
    // Given
    try await withPanel { http, _, host in
      try await host.press("PR")
      try await deliver(.with { $0.present = pullRequest() }, http: http)
      // When / Then
      try await eventuallyView(host) { host.element("Comment") != nil }
      let comment = try XCTUnwrap(
        elements(host).first {
          attribute($0, kAXRoleAttribute) as? String == kAXButtonRole
            && (attribute($0, kAXTitleAttribute) as? String
              ?? attribute($0, kAXDescriptionAttribute) as? String) == "Comment"
        })
      XCTAssertEqual(attribute(comment, kAXEnabledAttribute) as? Bool, false)
    }
  }

  @MainActor func test_B035_内容を取得できない理由がPRの面に出る() async throws {
    // Given
    try await withPanel { http, _, host in
      // When
      try await host.press("PR")
      try await deliver(.with { $0.readError = "GitHub authentication expired" }, http: http)
      // Then
      try await eventuallyView(host) {
        host.element("GitHub authentication expired") != nil
      }
    }
  }

  @MainActor func test_B001_PRのアイコンがSourceControlとThreadの間に出る() async throws {
    // Given / When
    try await withPanel { _, _, host in
      // Then
      try await eventuallyView(host) { host.element("PR") != nil }
      let pr = try frame("PR", host)
      XCTAssertLessThan(try frame("Source Control", host).maxX, pr.midX)
      XCTAssertLessThan(pr.midX, try frame("Thread", host).minX)
      try assertIcon("git-pull-request", host: host, region: pr)
    }
  }

  @MainActor func test_B005_baseはmainが選ばれoriginのブランチを選べる() async throws {
    // Given
    try await withPanel { http, _, host in
      // When
      try await creationForm(http, host)
      // Then
      try await eventuallyView(host) { host.element("base")?.value == "main" }
      XCTAssertEqual(try value("base", host), "main")
      try await host.menu("base") { menu in
        XCTAssertEqual(
          Set(menu.items.filter { !$0.isSeparatorItem }.map(\.title)), ["main", "develop"])
      }
    }
  }

  @MainActor func test_B007_選んだbaseと入力内容で作成を要求しできたPRに替わる() async throws {
    // Given
    try await withPanel { http, model, host in
      try await creationForm(http, host)
      try await edit("Title", text: "New PR title", host)
      try await edit("Description（任意）", text: "New PR description", host)
      try await host.menu("base", selection: ["develop"])
      // When
      try await pressButton("PR を作成", host)
      // Then
      let request = try await creationRequest(http)
      XCTAssertEqual(request.worktreePath, "/repo/a")
      XCTAssertEqual(request.base, "develop")
      XCTAssertEqual(request.title, "New PR title")
      XCTAssertEqual(request.body, "New PR description")
      var created = pullRequest()
      created.title = "New PR title"
      created.body = "New PR description"
      try await deliver(.with { $0.present = created }, http: http)
      try await assertDetail(created, host)
    }
  }

  @MainActor func test_B008_draftで作成を要求しDraftアイコンを表示する() async throws {
    // Given
    try await withPanel { http, model, host in
      try await creationForm(http, host)
      try await edit("Title", text: "Draft PR", host)
      try await host.press("draft で作る")
      // When
      try await pressButton("PR を作成", host)
      // Then
      let request = try await creationRequest(http)
      XCTAssertTrue(request.draft)
      var pr = pullRequest()
      pr.state = .draft
      pr.title = "Draft PR"
      try await deliver(.with { $0.present = pr }, http: http)
      try await eventuallyView(host) {
        host.element(pr.title) != nil && host.element("PR を作成") == nil
      }
      try assertIcon("git-pull-request-draft", host: host, region: header(pr, host), color: .gray)
    }
  }

  @MainActor func test_B010_作成を拒まれた理由が出て入力内容が残る() async throws {
    try await assertCreationFailure("GitHub refused PR creation")
  }

  @MainActor func test_B013_見出し本文CHECKS_COMMENTSの順で下端に投稿欄が出る() async throws {
    // Given
    let pr = pullRequest()
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      let names = [pr.title, pr.body, "CHECKS", "COMMENTS"]
      let rows = try names.map { try screenFrame(find($0, host)) }
      for index in 1..<rows.count { XCTAssertLessThan(rows[index - 1].midY, rows[index].midY) }
      let composer = try screenFrame(find("Comment", host, editable: true))
      let button = try screenFrame(find("Comment", host, role: kAXButtonRole))
      XCTAssertGreaterThan(composer.midY, try XCTUnwrap(rows.last).midY)
      XCTAssertGreaterThan(button.midY, try XCTUnwrap(rows.last).midY)
    }
  }

  @MainActor func test_B015_PRの状態ごとに見出しのアイコンと色が替わる() async throws {
    for (state, icon, color) in [
      (Releash_Client_V1_PullRequestState.open, "git-pull-request", Color.green),
      (.draft, "git-pull-request-draft", .gray), (.merged, "git-merge", .purple),
      (.closed, "git-pull-request-closed", .red),
    ] {
      // Given
      var pr = pullRequest()
      pr.state = state
      try await withPanel { http, _, host in
        // When
        try await show(pr, http, host)
        // Then
        try assertIcon(icon, host: host, region: header(pr, host), color: color)
      }
    }
  }

  @MainActor func test_B016_ブラウザで開く操作でPRのURLを開く() async throws {
    // Given
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    var opened: [URL] = []
    let host = await ViewHarness(
      RightPanelView(expanded: .constant(true), model: model)
        .environment(
          \.openURL,
          OpenURLAction { url in
            opened.append(url)
            return .handled
          }))
    defer { host.close() }
    let pr = pullRequest()
    try await show(pr, http, host)
    // When
    try await host.press("ブラウザで開く")
    // Then
    XCTAssertEqual(opened.map(\.absoluteString), [pr.url])
    await model.stop()
  }

  @MainActor func test_B017_Markdownの箇条書きがリストとして表示される() async throws {
    // Given
    var pr = pullRequest()
    pr.body = "- first item\n- second item"
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      try await eventuallyView(host) { host.element("second item") != nil }
      XCTAssertNotNil(host.element("first item"))
      XCTAssertFalse(host.texts().contains(pr.body))
      let list = elements(host).contains {
        attribute($0, kAXRoleAttribute) as? String == kAXListRole
      }
      XCTAssertTrue(
        list || host.texts().contains { $0.contains("•") || $0.contains("◦") }, host.debugDump())
    }
  }

  @MainActor func test_B018_B019_Closedから作成欄を開いて作成したPRに替わる() async throws {
    // Given
    var closed = pullRequest()
    closed.state = .closed
    closed.canCreateNew = true
    try await withPanel { http, _, host in
      try await show(closed, http, host)
      try await deliverBases(http)
      // When
      try await host.press("新しい PR を作る")
      // Then
      try await eventuallyView(host) { host.element("Title") != nil }
      for label in ["Description（任意）", "base", "draft で作る", "PR を作成"] {
        XCTAssertNotNil(host.element(label))
      }
      try await edit("Title", text: "Replacement PR", host)
      // When
      try await pressButton("PR を作成", host)
      _ = try await creationRequest(http)
      var created = pullRequest()
      created.number = 2129
      created.title = "Replacement PR"
      try await deliver(.with { $0.present = created }, http: http)
      // Then
      try await assertDetail(created, host)
      XCTAssertNotNil(host.element("#2129"))
      XCTAssertNil(host.element("#2128"))
    }
  }

  @MainActor func test_B020_Open_Draft_Mergedには新しいPRを作る操作が無い() async throws {
    for state in [Releash_Client_V1_PullRequestState.open, .draft, .merged] {
      // Given
      var pr = pullRequest()
      pr.state = state
      pr.canCreateNew = false
      try await withPanel { http, _, host in
        // When
        try await show(pr, http, host)
        // Then
        XCTAssertNil(host.element("新しい PR を作る"), host.debugDump())
      }
    }
  }

  @MainActor func test_B021_CHECKSの見出しの右に分類ごとの件数が出る() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.failed = 1
    pr.checks.cancelled = 1
    pr.checks.pending = 1
    pr.checks.skipped = 2
    pr.checks.passed = 7
    pr.checks.listed = [
      .with {
        $0.name = "failed"
        $0.bucket = .fail
      },
      .with {
        $0.name = "cancelled"
        $0.bucket = .cancel
      },
      .with {
        $0.name = "pending"
        $0.bucket = .pending
      },
    ]
    pr.checks.skippedNames = ["skip one", "skip two"]
    pr.checks.passedNames = (1...7).map { "pass \($0)" }
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      for label in ["失敗 1", "取り消し 1", "実行中 1", "skip 2", "通過 7"] {
        try assertCount(label, heading: "CHECKS", host)
      }
    }
  }

  @MainActor func test_B022_通過18件だけなら他の分類の件数は出ない() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.passed = 18
    pr.checks.passedNames = (1...18).map { "pass \($0)" }
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      try assertCount("通過 18", heading: "CHECKS", host)
      for label in ["失敗 0", "取り消し 0", "実行中 0", "skip 0"] {
        XCTAssertNil(host.element(label), host.debugDump())
      }
    }
  }

  @MainActor func test_B026_失敗jobのログを中央タブに開く() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.failed = 1
    pr.checks.listed = [
      .with {
        $0.name = "CI build"
        $0.bucket = .fail
        $0.logJobID = 123
      }
    ]
    try await withPanel(central: true) { http, _, host in
      try await show(pr, http, host)
      // When
      try await host.press("ログを開く")
      try await waitForSubscription("check-log", args: ["/repo/a", "123"], http)
      try http.publish(
        .with { $0.checkLog.log = "CI build failed: acceptance log" },
        target: "check-log", args: ["/repo/a", "123"])
      // Then
      try await eventuallyView(host) {
        host.texts().contains { $0.contains("CI build failed: acceptance log") }
      }
      let log = try frame("CI build failed: acceptance log", host)
      XCTAssertLessThan(log.midX, host.window.contentLayoutRect.width / 2)
    }
  }

  @MainActor func test_B029_人のCommentに頭文字と相対時刻と整形されたコードを表示する() async throws {
    // Given
    var pr = pullRequest()
    pr.comments = [comment("Alice", body: "`let value = 1`", secondsAgo: 2400)]
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      for text in ["A", "Alice", "40 分前", "let value = 1"] {
        XCTAssertNotNil(host.element(text), host.debugDump())
      }
      XCTAssertNil(host.element("bot"))
      XCTAssertNil(host.element("`let value = 1`"))
      try assertMonospaced("let value = 1", host)
    }
  }

  @MainActor func test_B030_botのCommentに絵のアイコンと名前の右のbot印が出る() async throws {
    // Given
    var pr = pullRequest()
    var bot = comment("review-bot", body: "Automated review", secondsAgo: 7200)
    bot.bot = true
    pr.comments = [bot]
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      for text in ["review-bot", "2 時間前", "Automated review", "bot"] {
        XCTAssertNotNil(host.element(text), host.debugDump())
      }
      let author = try frame("review-bot", host)
      try assertIcon(
        "bot", host: host,
        region: NSRect(x: 0, y: author.minY - 8, width: author.minX, height: author.height + 16))
      XCTAssertGreaterThan(try frame("bot", host).midX, author.maxX)
    }
  }

  @MainActor func test_B032_Commentを投稿すると末尾に出て入力欄が空に戻る() async throws {
    // Given
    var pr = pullRequest()
    pr.comments = [comment("Alice", body: "existing comment", secondsAgo: 3600)]
    try await withPanel { http, _, host in
      try await show(pr, http, host)
      try await edit("Comment", text: "posted comment", host)
      // When
      try await pressButton("Comment", host)
      // Then
      try await eventually { !http.requests("PostPullRequestComment").isEmpty }
      let request = try Releash_Client_V1_PostPullRequestCommentRequest(
        serializedBytes: XCTUnwrap(http.requests("PostPullRequestComment").last?.message))
      XCTAssertEqual(request.worktreePath, "/repo/a")
      XCTAssertEqual(request.number, 2128)
      XCTAssertEqual(request.body, "posted comment")
      pr.comments.append(comment("Alice", body: "posted comment", secondsAgo: 0))
      try await deliver(.with { $0.present = pr }, http: http)
      try await eventuallyView(host) { host.element("posted comment") != nil }
      XCTAssertGreaterThan(
        try screenFrame(find("posted comment", host)).midY,
        try screenFrame(find("existing comment", host)).midY)
      try await eventuallyView(host) { currentValue("Comment", host, editable: true) == "" }
    }
  }

  @MainActor func test_B033_Comment投稿を拒まれると理由が出て文が残る() async throws {
    // Given
    try await withPanel { http, model, host in
      try await show(pullRequest(), http, host)
      try await edit("Comment", text: "retained comment", host)
      http.state.withLock { $0.deferredTerminalMethod = "PostPullRequestComment" }
      // When
      try await pressButton("Comment", host)
      try await reject(http, reason: "GitHub refused comment")
      // Then
      try await eventually { model.failure == "GitHub refused comment" }
      XCTAssertEqual(try value("Comment", host, editable: true), "retained comment")
    }
  }

  @MainActor func test_B028_届いたCommentを届いた順に並べ件数を見出しの右に出す() async throws {
    // Given
    var pr = pullRequest()
    pr.comments = [
      comment("First", body: "old comment", secondsAgo: 10800),
      comment("Reviewer", body: "review body", secondsAgo: 7200),
      comment("Last", body: "new comment", secondsAgo: 3600),
    ]
    try await withPanel { http, _, host in
      // When
      try await show(pr, http, host)
      // Then
      try await eventuallyView(host) { host.element("new comment") != nil }
      let frames = try ["old comment", "review body", "new comment"].map {
        try screenFrame(find($0, host))
      }
      XCTAssertLessThan(frames[0].midY, frames[1].midY)
      XCTAssertLessThan(frames[1].midY, frames[2].midY)
      try assertCount("3", heading: "COMMENTS", host)
    }
  }

  @MainActor func test_B034_checkの更新が届くと操作なしで表示が替わる() async throws {
    // Given
    var pr = pullRequest()
    pr.checks.passed = 7
    pr.checks.pending = 1
    pr.checks.passedNames = (1...7).map { "passed \($0)" }
    pr.checks.listed = [
      .with {
        $0.name = "running check"
        $0.bucket = .pending
        $0.startedAt = UInt64(Date().timeIntervalSince1970) - 300
      }
    ]
    try await withPanel { http, _, host in
      try await show(pr, http, host)
      try await eventuallyView(host) { host.element("running check") != nil }
      try assertCount("通過 7", heading: "CHECKS", host)
      // When
      pr.checks.passed = 8
      pr.checks.pending = 0
      pr.checks.passedNames.append("running check")
      pr.checks.listed = []
      try await deliver(.with { $0.present = pr }, http: http)
      // Then
      try await eventuallyView(host) {
        host.element("running check") == nil && host.element("通過 8") != nil
      }
      try assertCount("通過 8", heading: "CHECKS", host)
    }
  }

  @MainActor private func show(
    _ pr: Releash_Client_V1_PullRequestView, _ http: TestHTTPClient, _ host: ViewHarness
  ) async throws {
    try await host.press("PR")
    try await deliver(.with { $0.present = pr }, http: http)
    try await eventuallyView(host) {
      host.element(pr.title) != nil && host.element("PR を作成") == nil
    }
  }

  @MainActor private func creationForm(_ http: TestHTTPClient, _ host: ViewHarness) async throws {
    try await host.press("PR")
    try await deliver(.with { $0.absent = .init() }, http: http)
    try await deliverBases(http)
    try await eventuallyView(host) { host.element("PR を作成") != nil }
  }

  @MainActor private func deliverBases(_ http: TestHTTPClient) async throws {
    try await waitForSubscription("pull-request-bases", args: ["/repo/a"], http)
    try http.publish(
      .with {
        $0.pullRequestBases.branches = ["develop", "main"]
        $0.pullRequestBases.defaultBranch = "main"
      }, target: "pull-request-bases", args: ["/repo/a"])
  }

  @MainActor private func creationRequest(_ http: TestHTTPClient) async throws
    -> Releash_Client_V1_CreatePullRequestRequest
  {
    try await eventually { !http.requests("CreatePullRequest").isEmpty }
    return try .init(serializedBytes: XCTUnwrap(http.requests("CreatePullRequest").last?.message))
  }

  @MainActor private func assertDetail(
    _ pr: Releash_Client_V1_PullRequestView, _ host: ViewHarness
  ) async throws {
    try await eventuallyView(host) {
      host.element(pr.title) != nil && host.element("PR を作成") == nil
    }
    for text in [pr.body, "CHECKS", "COMMENTS"] {
      XCTAssertNotNil(host.element(text), host.debugDump())
    }
    XCTAssertNil(host.element("PR を作成"))
  }

  @MainActor private func assertCreationFailure(_ reason: String) async throws {
    // Given
    try await withPanel { http, model, host in
      try await creationForm(http, host)
      try await edit("Title", text: "Retained title", host)
      try await edit("Description（任意）", text: "Retained description", host)
      http.state.withLock { $0.deferredTerminalMethod = "CreatePullRequest" }
      // When
      try await pressButton("PR を作成", host)
      try await reject(http, reason: reason)
      // Then
      try await eventually { model.failure == reason }
      XCTAssertEqual(try value("Title", host, editable: true), "Retained title")
      XCTAssertEqual(try value("Description（任意）", host, editable: true), "Retained description")
    }
  }

  @MainActor private func reject(_ http: TestHTTPClient, reason: String) async throws {
    try await eventually { http.state.withLock { $0.pendingTerminal != nil } }
    let callback = try XCTUnwrap(
      http.state.withLock { state in
        defer { state.pendingTerminal = nil }
        return state.pendingTerminal
      })
    callback(
      HTTPResponse(
        code: .failedPrecondition, headers: [:], message: nil, trailers: [:],
        error: ConnectError(code: .failedPrecondition, message: reason), tracingInfo: nil))
  }

  private func comment(_ author: String, body: String, secondsAgo: UInt64)
    -> Releash_Client_V1_PullRequestComment
  {
    .with {
      $0.author = author
      $0.body = body
      $0.writtenAt = UInt64(Date().timeIntervalSince1970) - secondsAgo
    }
  }

  @MainActor private func waitForSubscription(
    _ target: String, args: [String], _ http: TestHTTPClient
  ) async throws {
    try await eventually {
      http.state.withLock { $0.subscriptions.contains { $0.target == target && $0.args == args } }
    }
  }

  @MainActor private func lookup(
    _ name: String, _ host: ViewHarness, role: String? = nil, editable: Bool = false
  ) -> AXUIElement? {
    elements(host).first { element in
      let actualRole = attribute(element, kAXRoleAttribute) as? String
      let matches = [
        kAXIdentifierAttribute, kAXTitleAttribute, kAXDescriptionAttribute,
        kAXValueAttribute, kAXPlaceholderValueAttribute,
      ].contains {
        attribute(element, $0) as? String == name
      }
      return matches && (role == nil || role == actualRole)
        && (!editable || [kAXTextFieldRole, kAXTextAreaRole].contains(actualRole ?? ""))
    }
  }

  @MainActor private func find(
    _ name: String, _ host: ViewHarness, role: String? = nil, editable: Bool = false
  ) throws -> AXUIElement {
    try XCTUnwrap(
      lookup(name, host, role: role, editable: editable), name + ": " + host.debugDump())
  }

  @MainActor private func value(
    _ name: String, _ host: ViewHarness, editable: Bool = false
  ) throws -> String {
    try XCTUnwrap(attribute(find(name, host, editable: editable), kAXValueAttribute) as? String)
  }

  @MainActor private func currentValue(
    _ name: String, _ host: ViewHarness, editable: Bool = false
  ) -> String? {
    lookup(name, host, editable: editable).flatMap { attribute($0, kAXValueAttribute) as? String }
  }

  @MainActor private func edit(_ name: String, text: String, _ host: ViewHarness) async throws {
    try await eventuallyView(host) {
      guard let element = lookup(name, host, editable: true) else { return false }
      AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
      return host.isEditing(element)
    }
    let editor = try XCTUnwrap(host.window.firstResponder as? NSTextView)
    editor.insertText(
      text, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
    XCTAssertTrue(host.window.makeFirstResponder(nil))
    try await eventuallyView(host) { currentValue(name, host, editable: true) == text }
  }

  @MainActor private func pressButton(_ name: String, _ host: ViewHarness) async throws {
    try await eventuallyView(host) {
      guard let button = lookup(name, host, role: kAXButtonRole) else { return false }
      return attribute(button, kAXEnabledAttribute) as? Bool == true
    }
    let button = try find(name, host, role: kAXButtonRole)
    XCTAssertEqual(AXUIElementPerformAction(button, kAXPressAction as CFString), .success)
    await host.refresh()
  }

  @MainActor private func attachPanel(_ host: ViewHarness, name: String) throws {
    let view = try XCTUnwrap(host.window.contentView)
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
    view.cacheDisplay(in: view.bounds, to: bitmap)
    let image = NSImage(size: bitmap.size)
    image.addRepresentation(bitmap)
    let attachment = XCTAttachment(image: image)
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor private func screenFrame(_ element: AXUIElement) throws -> NSRect {
    let value = try XCTUnwrap(attribute(element, "AXFrame"))
    var rect = CGRect.zero
    XCTAssertTrue(AXValueGetValue(value as! AXValue, .cgRect, &rect))
    return rect
  }

  @MainActor private func frame(_ name: String, _ host: ViewHarness) throws -> NSRect {
    try contentRect(of: find(name, host), in: host.window)
  }

  @MainActor private func header(_ pr: Releash_Client_V1_PullRequestView, _ host: ViewHarness)
    throws -> NSRect
  {
    let title = try frame(pr.title, host)
    return NSRect(
      x: 0, y: title.minY - 8, width: host.window.contentLayoutRect.width,
      height: title.height + 16)
  }

  @MainActor private func assertCount(_ label: String, heading: String, _ host: ViewHarness) throws
  {
    let title = try frame(heading, host)
    let count = try frame(label, host)
    XCTAssertGreaterThan(count.midX, title.maxX)
    XCTAssertLessThan(abs(count.midY - title.midY), max(title.height, count.height))
  }

  @MainActor private func assertIcon(
    _ name: String, host: ViewHarness, region: NSRect, color: Color? = nil
  ) throws {
    host.window.appearance = NSAppearance(named: .aqua)
    let view = try XCTUnwrap(host.window.contentView)
    view.layoutSubtreeIfNeeded()
    host.window.displayIfNeeded()
    let region = region.integral.intersection(view.bounds)
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: region))
    view.cacheDisplay(in: region, to: bitmap)
    let actual = try IconRaster(bitmap: bitmap)
    let svg = try XCTUnwrap(LucideAcceptanceReference.svg[name])
    let image = try XCTUnwrap(NSImage(data: Data(svg.utf8)))
    var matched = false
    for size in 10...24 {
      let reference = try IconRaster(
        image: image, size: size,
        scale: CGFloat(bitmap.pixelsWide) / region.width)
      if actual.find(reference, color: color) != nil {
        matched = true
        break
      }
    }
    XCTAssertTrue(matched, "Missing icon: " + name)
  }

  @MainActor private func checkIcon(beside name: String, _ host: ViewHarness) throws -> IconRaster {
    let row = try frame(name, host)
    let view = try XCTUnwrap(host.window.contentView)
    host.window.appearance = NSAppearance(named: .aqua)
    view.layoutSubtreeIfNeeded()
    host.window.displayIfNeeded()
    let region = NSRect(x: 0, y: row.minY - 2, width: row.minX, height: row.height + 4)
      .integral.intersection(view.bounds)
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: region))
    view.cacheDisplay(in: region, to: bitmap)
    let icon = try IconRaster(bitmap: bitmap)
    let background = try XCTUnwrap(icon.pixels.first)
    XCTAssertTrue(
      icon.pixels.contains { pixel in
        let difference = pixel - background
        return (difference * difference).sum() > 0.03
      }, "Missing classification icon beside " + name)
    return icon
  }

  @MainActor private func assertMonospaced(_ text: String, _ host: ViewHarness) throws {
    let element = try find(text, host)
    var range = CFRange(location: 0, length: text.utf16.count)
    let parameter = try XCTUnwrap(AXValueCreate(.cfRange, &range))
    var output: CFTypeRef?
    XCTAssertEqual(
      AXUIElementCopyParameterizedAttributeValue(
        element,
        kAXAttributedStringForRangeParameterizedAttribute as CFString, parameter, &output), .success
    )
    let rendered = try XCTUnwrap(output as? NSAttributedString)
    let font = try XCTUnwrap(
      rendered.attribute(
        NSAttributedString.Key("AXFont"),
        at: 0, effectiveRange: nil) as? [String: Any])
    let name = try XCTUnwrap(font["AXFontName"] as? String)
    XCTAssertTrue(try XCTUnwrap(NSFont(name: name, size: 12)).isFixedPitch)
  }

  private func pullRequest() -> Releash_Client_V1_PullRequestView {
    .with {
      $0.number = 2128
      $0.title = "Thread 面を作り直す"
      $0.body = "PR body"
      $0.url = "https://github.com/example/repository/pull/2128"
      $0.state = .open
    }
  }

  @MainActor private func withPanel(
    central: Bool = false,
    _ body: (TestHTTPClient, AppModel, ViewHarness) async throws -> Void
  ) async throws {
    let http = TestHTTPClient()
    let model = try await testModel(http)
    model.selectWorktree("/repo/a")
    let host = await ViewHarness(
      HStack {
        if central { WorkspacePaneView(model: model).frame(width: 600) }
        RightPanelView(expanded: .constant(true), model: model).frame(width: 500)
      }, size: NSSize(width: central ? 1100 : 500, height: 1000))
    do {
      try await body(http, model, host)
    } catch {
      host.close()
      await model.stop()
      throw error
    }
    host.close()
    await model.stop()
  }

  @MainActor private func deliver(
    _ snapshot: Releash_Client_V1_PullRequestSnapshot, http: TestHTTPClient,
    path: String = "/repo/a"
  ) async throws {
    try await eventually {
      http.state.withLock {
        $0.subscriptions.contains { $0.target == "pull-request" && $0.args == [path] }
      }
    }
    try http.publish(.with { $0.pullRequest = snapshot }, target: "pull-request", args: [path])
  }

  @MainActor private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
      return nil
    }
    return value
  }

  @MainActor private func elements(_ host: ViewHarness) -> [AXUIElement] {
    let app = AXUIElementCreateApplication(ProcessInfo.processInfo.processIdentifier)
    let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
    guard
      let window = windows.first(where: {
        attribute($0, kAXTitleAttribute) as? String == host.window.title
      })
    else { return [] }
    var visited: [AXUIElement] = []
    func collect(_ element: AXUIElement) -> [AXUIElement] {
      guard !visited.contains(where: { CFEqual($0, element) }) else { return [] }
      visited.append(element)
      return [element]
        + (attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap(collect)
    }
    return collect(window)
  }
}
