import AppKit
import ApplicationServices
import Connect
import Foundation
import SwiftProtobuf
import SwiftUI
import Synchronization
import WebKit
import XCTest

@testable import Releash

final class TestHTTPClient: HTTPClientInterface {
  struct InitialDelivery {
    var subscription: Releash_Client_V1_StartStateSubscriptionRequest
    var pending: [Releash_Client_V1_StatePayload] = []
  }
  struct State {
    var requests: [HTTPRequest<Data?>] = []
    var streams: [ResponseCallbacks] = []
    var subscriptions: [Releash_Client_V1_StartStateSubscriptionRequest] = []
    var initialDeliveries: [String: InitialDelivery] = [:]
    var deferredInitialTargets: Set<String> = []
    var repositories: [Releash_Client_V1_WorkspaceRepositoryList] = []
    var layouts: [String: Releash_Client_V1_WorkspaceStateDto] = [:]
    var providerUsage = Releash_Client_V1_ProviderUsageSnapshot()
    var hookHealth = Releash_Client_V1_ProviderHookHealthSnapshot()
    var executionOverview = Releash_Client_V1_ExecutionOverviewDto()
    var daemonInfo = Releash_Client_V1_GetServerInfoResponse()
    var desktopSettings = Releash_Client_V1_DesktopSettings()
    var loginRegistration = Releash_Client_V1_CheckLoginRegistrationResponse()
    var cliInstallResult = Releash_Client_V1_InstallCliResponse()
    var externalEditor = Releash_Client_V1_ExternalEditorState()
    var providerAvailability = Releash_Client_V1_ProviderAvailabilitySnapshotResponse()
    var terminalStartupCommand = ""
    var repositoryLayers: [String: Releash_Client_V1_RepositoryLayerView] = [:]
    var workflowNames = Releash_Client_V1_Liststring()
    var workflows = Releash_Client_V1_ListWorkflowSummaryDto()
    var workflowDetails: [String: Releash_Client_V1_NullableWorkflowDto] = [:]
    var facetDetails: [[String]: Releash_Client_V1_NullableFacetDto] = [:]
    var facets: [String: Releash_Client_V1_ListFacetSummaryDto] = [:]
    var diagnostics = Releash_Client_V1_DiagnosticReport()
    var workflowConfig = Releash_Client_V1_WorkflowSection()
    var releashBases: [String: Releash_Client_V1_Nullablestring] = [:]
    var branches: [String: Releash_Client_V1_ListBranchDto] = [:]
    var worktreeBases: [String: Releash_Client_V1_WorktreeBasesSnapshot] = [:]
    var availableBranches: [String: Releash_Client_V1_ListBranchStatus] = [:]
    var issueOptions: [String: Releash_Client_V1_IssueOptionsSnapshot] = [:]
    var issues: [String: Releash_Client_V1_IssuesSnapshot] = [:]
    var notionTasks: [String: Releash_Client_V1_NotionTasksSnapshot] = [:]
    var notionLabelOptions: [String: Releash_Client_V1_NotionLabelOptionsSnapshot] = [:]
    var notionConfigs: [String: Releash_Client_V1_NullableNotionRepoConfigView] = [:]
    var notionValidation = Releash_Client_V1_ValidateNotionConfigResponse()
    var deferNotionValidation = false
    var pendingNotionValidation: (@Sendable (HTTPResponse) -> Void)?
    var collapsed: [String: Bool] = [:]
    var terminalReplay = ""
    var artifacts: [String: Releash_Client_V1_WorkflowOutputView] = [:]
    var nodeDetails: [String: Releash_Client_V1_WorkspaceNodeDetailDto] = [:]
    var fileTabs: [[String]: Releash_Client_V1_FileTabView] = [:]
    var fileThreads: [[String]: Releash_Client_V1_FileThreadsSnapshot] = [:]
    var sessionTabs: [String: Releash_Client_V1_SessionTabSnapshot] = [:]
    var createdReviewThread = Releash_Client_V1_ReviewThreadDto()
    var reviewThreads: [String: Releash_Client_V1_ListReviewThreadDto] = [:]
    /// Thread の ID ごとの、対象の行の差分。`review-threads` の購読で Thread に添えて配信する。
    var threadLines: [String: [Releash_Client_V1_ThreadDiffLine]] = [:]
    var history = Releash_Client_V1_AgentSessionHistoryPageDto()
    var failedMethod: String?
    var failedMethodCode: Code = .internalError
    var failureDetail: ConnectError.Detail?
    var failedSubscriptionTargets: [String: Int] = [:]
    var subscriptionFailureCode: Code = .internalError
    var pendingCreation: (@Sendable (HTTPResponse) -> Void)?
    var deferCreation = false
    var deferSave = false
    var pendingSave: (@Sendable (HTTPResponse) -> Void)?
    var deferGitCommit = false
    var pendingGitCommit: (@Sendable (HTTPResponse) -> Void)?
    var deferGitPush = false
    var pendingGitPush: (@Sendable (HTTPResponse) -> Void)?
    var deferredTerminalMethod: String?
    var deferredSubscriptionTarget: String?
    var pendingTerminal: (@Sendable (HTTPResponse) -> Void)?
  }
  let state = Mutex(State())
  let discoveryFile = FileManager.default.temporaryDirectory.appendingPathComponent(
    UUID().uuidString)
  let fileLayoutDefaultsName = "TestHTTPClient.FileLayout." + UUID().uuidString
  deinit {
    try? FileManager.default.removeItem(at: discoveryFile)
    UserDefaults(suiteName: fileLayoutDefaultsName)?.removePersistentDomain(
      forName: fileLayoutDefaultsName)
  }

  func serverStatus(releaseCompatibility: String = "compatible") throws -> Data {
    try Data(
      #"{"port":12345,"token":"operator-test","daemon_id":"test","pid":1,"process_started_at":"1"}"#
        .utf8
    ).write(to: discoveryFile)
    return try JSONSerialization.data(withJSONObject: [
      "running": true, "compatibility": "compatible", "release_compatibility": releaseCompatibility,
      "discovery_file": discoveryFile.path,
      "server": ["daemonId": "test", "pid": 1, "processStartedAt": 1],
      "connection": ["port": 12345],
    ])
  }

  func unary(
    request: HTTPRequest<Data?>,
    onMetrics: @escaping @Sendable (HTTPMetrics) -> Void,
    onResponse: @escaping @Sendable (HTTPResponse) -> Void
  ) -> Cancelable {
    do {
      let method = request.url.lastPathComponent
      let failureCode: Code? = state.withLock { state in
        state.requests.append(request)
        if method == "StartStateSubscription",
          let subscription = try? Releash_Client_V1_StartStateSubscriptionRequest(
            serializedBytes: request.message ?? Data()),
          state.failedSubscriptionTargets[subscription.target, default: 0] > 0
        {
          state.failedSubscriptionTargets[subscription.target, default: 0] -= 1
          return state.subscriptionFailureCode
        }
        return state.failedMethod == method ? state.failedMethodCode : nil
      }
      if let failureCode {
        let detail = state.withLock { $0.failureDetail }
        onResponse(
          HTTPResponse(
            code: failureCode, headers: [:], message: nil, trailers: [:],
            error: ConnectError(
              code: failureCode, message: "\(method) failed", details: detail.map { [$0] } ?? []),
            tracingInfo: nil))
        return Cancelable(cancel: {})
      }
      if method == "GitCommit", state.withLock({ $0.deferGitCommit }) {
        state.withLock { $0.pendingGitCommit = onResponse }
        return Cancelable(cancel: {})
      }
      if method == "GitPush", state.withLock({ $0.deferGitPush }) {
        state.withLock { $0.pendingGitPush = onResponse }
        return Cancelable(cancel: {})
      }
      if method == "StartStateSubscription",
        let target = state.withLock({ $0.deferredSubscriptionTarget }),
        try Releash_Client_V1_StartStateSubscriptionRequest(
          serializedBytes: request.message ?? Data()
        ).target == target
      {
        state.withLock { $0.pendingTerminal = onResponse }
        return Cancelable(cancel: {})
      }
      if state.withLock({ $0.deferredTerminalMethod == method }) {
        state.withLock { $0.pendingTerminal = onResponse }
        return Cancelable(cancel: {})
      }
      if method == "CreateWorktrees", state.withLock({ $0.deferCreation }) {
        state.withLock { $0.pendingCreation = onResponse }
        return Cancelable(cancel: {})
      }
      if method == "ValidateNotionConfig", state.withLock({ $0.deferNotionValidation }) {
        state.withLock { $0.pendingNotionValidation = onResponse }
        return Cancelable(cancel: {})
      }
      if ["UpdateProviderExecutable", "ResetProviderExecutable", "RefreshProviderAvailability"]
        .contains(method), state.withLock({ $0.deferSave })
      {
        state.withLock { $0.pendingSave = onResponse }
        return Cancelable(cancel: {})
      }
      var savedWorkspaceState = Data()
      if method == "StartStateSubscription" {
        let subscription = try Releash_Client_V1_StartStateSubscriptionRequest(
          serializedBytes: request.message ?? Data())
        defer { state.withLock { $0.initialDeliveries[subscription.subscriptionID] = nil } }
        let (payload, stream) = state.withLock { state in
          state.initialDeliveries[subscription.subscriptionID] = InitialDelivery(
            subscription: subscription)
          var payload = Releash_Client_V1_StatePayload()
          if subscription.target == "workspace-terminal" || subscription.target == "terminal" {
            payload.terminal.snapshot.replay = state.terminalReplay
            payload.terminal.snapshot.cols = 80
            payload.terminal.snapshot.rows = 24
            payload.terminal.snapshot.processedReportUnits = 5000
            payload.terminal.snapshot.status.cwd = subscription.args[0]
            payload.terminal.snapshot.status.hasForegroundProcess_p = false
          } else if subscription.target == "node-detail" {
            if let value = state.nodeDetails[subscription.args[1]] {
              payload.nodeDetail.value = value
            }
          } else if subscription.target == "node-artifact" {
            if let value = state.artifacts[subscription.args[0]] {
              payload.workflowOutput.value = value
            }
          } else if subscription.target == "file-tab", let value = state.fileTabs[subscription.args]
          {
            payload.fileTab = value
          } else if subscription.target == "file-threads",
            let value = state.fileThreads[subscription.args]
          {
            payload.fileThreads = value
          } else if subscription.target == "session-tab" {
            payload.sessionTab = state.sessionTabs[subscription.args[0]] ?? .init()
          } else if subscription.target == "review-threads" {
            payload.threadExcerpts = testThreadExcerpts(
              state.reviewThreads[subscription.args[0]]?.items ?? [], lines: state.threadLines)
          } else if subscription.target == "session-history" {
            payload.sessionHistory = state.history
          } else if subscription.target == "workspaces" {
            payload.workspaces.repositories.items = state.repositories
          } else if subscription.target == "provider-usage" {
            payload.providerUsage = state.providerUsage
          } else if subscription.target == "provider-hook-health" {
            payload.providerHookHealth = state.hookHealth
          } else if subscription.target == "execution-overview" {
            payload.executionOverview = state.executionOverview
          } else if subscription.target == "daemon-info" {
            payload.daemonInfo = state.daemonInfo
          } else if subscription.target == "desktop-settings" {
            payload.desktopSettings = state.desktopSettings
          } else if subscription.target == "external-editor" {
            payload.externalEditor = state.externalEditor
          } else if subscription.target == "provider-availability" {
            payload.providerAvailability = state.providerAvailability
          } else if subscription.target == "terminal-startup-command" {
            payload.terminalStartupCommand.value = state.terminalStartupCommand
          } else if subscription.target == "repository-layer" {
            payload.repositoryLayer = state.repositoryLayers[subscription.args[0]] ?? .init()
          } else if subscription.target == "workflow-names" {
            payload.workflowNames = state.workflowNames
          } else if subscription.target == "workflows" {
            payload.workflows = state.workflows
          } else if subscription.target == "workflow" {
            payload.workflow = state.workflowDetails[subscription.args[0]] ?? .init()
          } else if subscription.target == "facet" {
            payload.facet = state.facetDetails[subscription.args] ?? .init()
          } else if subscription.target == "facets" {
            payload.facets = state.facets[subscription.args[0]] ?? .init()
          } else if subscription.target == "diagnostics" {
            payload.diagnostics = state.diagnostics
          } else if subscription.target == "workflow-config" {
            payload.workflowConfig = state.workflowConfig
          } else if subscription.target == "releash-base" {
            payload.releashBase = state.releashBases[subscription.args[0]] ?? .init()
          } else if subscription.target == "branches" {
            payload.branches = state.branches[subscription.args[0]] ?? .init()
          } else if subscription.target == "worktree-bases" {
            payload.worktreeBases = state.worktreeBases[subscription.args[0]] ?? .init()
          } else if subscription.target == "available-branches" {
            payload.branchStatus = state.availableBranches[subscription.args[0]] ?? .init()
          } else if subscription.target == "issue-options" {
            payload.issueOptions = state.issueOptions[subscription.args[0]] ?? .init()
          } else if subscription.target == "issues" {
            payload.issues = state.issues[subscription.args[0]] ?? .init()
          } else if subscription.target == "notion-tasks" {
            payload.notionTasks = state.notionTasks[subscription.args[0]] ?? .init()
          } else if subscription.target == "notion-label-options" {
            payload.notionLabelOptions = state.notionLabelOptions[subscription.args[0]] ?? .init()
          } else if subscription.target == "notion-config" {
            payload.notionConfig = state.notionConfigs[subscription.args[0]] ?? .init()
          } else if subscription.target == "repository-group-state" {
            payload.repositoryGroupState.collapsed =
              state.collapsed[subscription.args[0], default: false]
          } else if subscription.target == "workspace-state" {
            var nullable = Releash_Client_V1_NullableWorkspaceStateDto()
            if let layout = state.layouts[subscription.args[0]] { nullable.value = layout }
            payload.workspaceState = nullable
          }
          return (payload, state.streams.last)
        }
        var event = Releash_Client_V1_OpenStateStreamResponse()
        event.subscriptionID = subscription.subscriptionID
        event.snapshot = payload
        if let stream, !state.withLock({ $0.deferredInitialTargets.contains(subscription.target) })
        {
          try Self.send(event, on: stream)
        }
        while true {
          let pending = state.withLock { state in
            let pending = state.initialDeliveries[subscription.subscriptionID]?.pending ?? []
            if pending.isEmpty {
              state.initialDeliveries[subscription.subscriptionID] = nil
              state.subscriptions.append(subscription)
            } else {
              state.initialDeliveries[subscription.subscriptionID]?.pending.removeAll()
            }
            return pending
          }
          if pending.isEmpty { break }
          for payload in pending {
            event.snapshot = payload
            if let stream { try Self.send(event, on: stream) }
          }
        }
      } else if method == "SaveRepositoryGroupState" {
        let save = try Releash_Client_V1_SaveRepositoryGroupStateRequest(
          serializedBytes: request.message ?? Data())
        state.withLock { $0.collapsed[save.repositoryPath] = save.collapsed }
      } else if method == "SaveWorkspaceState" {
        let save = try Releash_Client_V1_SaveWorkspaceStateRequest(
          serializedBytes: request.message ?? Data())
        let saved: Releash_Client_V1_WorkspaceStateDto? = state.withLock { state in
          let current = state.layouts[save.worktreeName]?.etag ?? "0"
          guard save.state.etag == current else { return nil }
          var stored = save.state
          stored.etag = String((Int(current) ?? 0) + 1)
          state.layouts[save.worktreeName] = stored
          return stored
        }
        guard let saved else {
          onResponse(
            HTTPResponse(
              code: .aborted, headers: [:], message: nil, trailers: [:],
              error: ConnectError(code: .aborted, message: "stale workspace state"),
              tracingInfo: nil))
          return Cancelable(cancel: {})
        }
        savedWorkspaceState = try Releash_Client_V1_SaveWorkspaceStateResponse.with {
          $0.state = saved
        }.serializedData()
        if state.withLock({ $0.deferSave }) {
          state.withLock { $0.pendingSave = onResponse }
          return Cancelable(cancel: {})
        }
      }
      var response = savedWorkspaceState
      if ["CreateAgentSession", "RestoreAgentSession", "ResumeAgentSessionHistoryCandidate"]
        .contains(method)
      {
        var selection = Releash_Client_V1_SessionSelection()
        selection.agentSessionID = "agent-session"
        selection.nodeID = "session-tree"
        switch method {
        case "CreateAgentSession":
          response = try Releash_Client_V1_CreateAgentSessionResponse.with {
            $0.selection = selection
          }.serializedData()
        case "RestoreAgentSession":
          response = try Releash_Client_V1_RestoreAgentSessionResponse.with {
            $0.selection = selection
          }.serializedData()
        default:
          response = try Releash_Client_V1_ResumeAgentSessionHistoryCandidateResponse.with {
            $0.selection = selection
          }.serializedData()
        }
      } else if method == "StartWorkflow" {
        var result = Releash_Client_V1_StartWorkflowResponse()
        result.executionID = "workflow-execution"
        response = try result.serializedData()
      } else if method == "CreateReviewThread" {
        response = try Releash_Client_V1_CreateReviewThreadResponse.with { result in
          result.thread = state.withLock { $0.createdReviewThread }
        }.serializedData()
      } else if method == "ValidateNotionConfig" {
        response = try state.withLock { try $0.notionValidation.serializedData() }
      } else if method == "CheckLoginRegistration" {
        response = try state.withLock { try $0.loginRegistration.serializedData() }
      } else if method == "InstallCli" {
        response = try state.withLock { try $0.cliInstallResult.serializedData() }
      }
      onResponse(
        HTTPResponse(
          code: .ok, headers: ["content-type": ["application/proto"]], message: response,
          trailers: [:], error: nil, tracingInfo: .init(httpStatus: 200)))
    } catch {
      onResponse(Self.failure(error.localizedDescription))
    }
    return Cancelable(cancel: {})
  }
  func stream(request: HTTPRequest<Data?>, responseCallbacks: ResponseCallbacks)
    -> RequestCallbacks<Data>
  {
    state.withLock { state in
      state.requests.append(request)
      state.streams.append(responseCallbacks)
    }
    return RequestCallbacks(
      cancel: { Task { responseCallbacks.receiveClose(.canceled, [:], nil) } },
      sendData: { _ in
        responseCallbacks.receiveResponseHeaders(["content-type": ["application/connect+proto"]])
        var event = Releash_Client_V1_OpenStateStreamResponse()
        event.ready = .init()
        do { try Self.send(event, on: responseCallbacks) } catch {
          responseCallbacks.receiveClose(.internalError, [:], error)
        }
      }, sendClose: {})
  }
  static func failure(_ message: String) -> HTTPResponse {
    HTTPResponse(
      code: .internalError, headers: [:], message: nil, trailers: [:],
      error: ConnectError(code: .internalError, message: message), tracingInfo: nil)
  }
  static func send(_ event: Releash_Client_V1_OpenStateStreamResponse, on stream: ResponseCallbacks)
    throws
  {
    let bytes = try event.serializedData()
    let count = UInt32(bytes.count)
    var framed = Data([
      0, UInt8(truncatingIfNeeded: count >> 24), UInt8(truncatingIfNeeded: count >> 16),
      UInt8(truncatingIfNeeded: count >> 8), UInt8(truncatingIfNeeded: count),
    ])
    framed.append(bytes)
    stream.receiveResponseData(framed)
  }
  func publish(_ payload: Releash_Client_V1_StatePayload, target: String, args: [String]? = nil)
    throws
  {
    let (subscriptions, stream) = state.withLock { state in
      switch payload.value {
      case .desktopSettings(let value): state.desktopSettings = value
      case .executionOverview(let value): state.executionOverview = value
      case .daemonInfo(let value): state.daemonInfo = value
      case .workspaces(let value): state.repositories = value.repositories.items
      case .sessionHistory(let value): state.history = value
      case .externalEditor(let value): state.externalEditor = value
      case .providerAvailability(let value): state.providerAvailability = value
      case .terminalStartupCommand(let value): state.terminalStartupCommand = value.value
      case .workflowConfig(let value): state.workflowConfig = value
      case .releashBase(let value):
        if let path = args?.first { state.releashBases[path] = value }
      case .branches(let value):
        if let path = args?.first { state.branches[path] = value }
      case .notionConfig(let value):
        if let path = args?.first { state.notionConfigs[path] = value }
      case .workflowNames(let value): state.workflowNames = value
      case .workflows(let value): state.workflows = value
      case .workflow(let value):
        if let name = args?.first { state.workflowDetails[name] = value }
      case .facet(let value): if let args { state.facetDetails[args] = value }
      case .facets(let value):
        if let kind = args?.first { state.facets[kind] = value }
      case .diagnostics(let value): state.diagnostics = value
      case .nodeDetail(let value):
        if value.hasValue { state.nodeDetails[value.value.id] = value.value }
      case .fileTab(let value):
        if let args { state.fileTabs[args] = value }
      case .fileThreads(let value):
        if let args { state.fileThreads[args] = value }
      case .sessionTab(let value):
        if let id = args?.first { state.sessionTabs[id] = value }
      case .threadExcerpts(let value):
        if let path = args?.first {
          state.reviewThreads[path] = .with { $0.items = value.items.map(\.thread) }
          for item in value.items { state.threadLines[item.thread.id] = item.lines }
        }
      default: break
      }
      for (id, delivery) in state.initialDeliveries
      where delivery.subscription.target == target
        && (args == nil || delivery.subscription.args == args)
      {
        state.initialDeliveries[id]?.pending.append(payload)
      }
      return (
        state.subscriptions.filter { $0.target == target && (args == nil || $0.args == args) },
        state.streams.last
      )
    }
    guard let stream else { return }
    for subscription in subscriptions {
      var event = Releash_Client_V1_OpenStateStreamResponse()
      event.subscriptionID = subscription.subscriptionID
      event.snapshot = payload
      try Self.send(event, on: stream)
    }
  }
  func requests(_ method: String) -> [HTTPRequest<Data?>] {
    state.withLock { $0.requests.filter { $0.url.lastPathComponent == method } }
  }
}

func testProviderAvailability() -> Releash_Client_V1_ProviderAvailabilitySnapshotResponse {
  .with {
    $0.providers.items = [
      .with {
        $0.provider = "claude"
        $0.displayName = "Claude Code"
        $0.defaultExecutable = "claude"
        $0.configuredExecutable = "/custom/claude"
        $0.effectiveExecutable = "/custom/claude"
        $0.available = true
        $0.resolvedExecutable = "/resolved/claude"
      },
      .with {
        $0.provider = "codex"
        $0.displayName = "Codex"
        $0.defaultExecutable = "codex"
        $0.effectiveExecutable = "codex"
        $0.available = false
        $0.unavailableReason = "not_found"
      },
    ]
  }
}

func testReviewThread(_ id: String, resolved: Bool = false) -> Releash_Client_V1_ReviewThreadDto {
  var thread = Releash_Client_V1_ReviewThreadDto()
  thread.id = id
  thread.state.value = resolved ? .resolved : .open
  thread.canResolve = !resolved
  var comment = Releash_Client_V1_ReviewCommentDto()
  comment.id = "comment:\(id)"
  comment.content = "## \(id)\n\n- **確認**\n\n```swift\nlet value = 1\n```"
  comment.author.displayName = "Reviewer"
  comment.createdAt = 1_700_000_000
  thread.comments.items = [comment]
  return thread
}

func testThreadExcerpts(
  _ threads: [Releash_Client_V1_ReviewThreadDto],
  lines: [String: [Releash_Client_V1_ThreadDiffLine]] = [:]
) -> Releash_Client_V1_ThreadExcerptsSnapshot {
  .with {
    $0.items = threads.map { thread in
      .with {
        $0.thread = thread
        $0.lines = lines[thread.id] ?? []
      }
    }
  }
}

func waitCondition(_ file: StaticString, _ line: UInt) -> String {
  let path = String(describing: file)
  guard let source = try? String(contentsOfFile: path, encoding: .utf8) else {
    return "\(path):\(line)"
  }
  let lines = source.components(separatedBy: .newlines).dropFirst(Int(line) - 1)
  guard let first = lines.first else { return "\(path):\(line)" }
  let indentation = first.prefix(while: \.isWhitespace).count
  let body = lines.dropFirst().prefix { row in
    row.prefix(while: \.isWhitespace).count > indentation
  }
  return ([first] + body).joined(separator: "\n")
}

@discardableResult
@MainActor func eventually<State>(
  _ read: () -> State, timeout: Duration = .seconds(5), file: StaticString = #filePath,
  line: UInt = #line,
  until matches: (State) -> Bool
) async throws -> State {
  let deadline = ContinuousClock.now + timeout
  while true {
    let state = read()
    if matches(state) { return state }
    if ContinuousClock.now >= deadline {
      let message = "\(waitCondition(file, line)) 最後の状態: \(String(describing: state))"
      XCTFail(message, file: file, line: line)
      throw CLIFailure(message: message)
    }
    try await Task.sleep(for: .milliseconds(20))
  }
}

@MainActor func testModel(_ http: TestHTTPClient, onStop: (@Sendable () -> Void)? = nil)
  async throws -> AppModel
{
  let status = try http.serverStatus()
  let model = AppModel(
    cli: CLI(
      executable: URL(fileURLWithPath: "/test/releash"),
      run: { _, args in
        if args == ["server", "stop"], let onStop {
          onStop()
          return Data()
        }
        XCTAssertEqual(args, ["status", "--json"])
        return status
      }), httpClient: http)
  model.fileLayoutDefaults = try XCTUnwrap(UserDefaults(suiteName: http.fileLayoutDefaultsName))
  await model.start()
  try await eventually({ model.connected }, until: { $0 })
  return model
}

func testWorkflowSettings(_ http: TestHTTPClient) {
  http.state.withLock { state in
    state.workflows.items = [
      .with {
        $0.name = "builtin-flow"
        $0.origin = .user
        $0.files = [
          .with {
            $0.path = "builtin-flow.yml"
            $0.origin = .builtin
          }
        ]
        $0.description_p = "組み込みの定義"
        $0.origin = .builtin
        $0.sourceFormat.value = .yaml
      },
      .with {
        $0.name = "01_author-spec"
        $0.origin = .user
        $0.files = [
          .with {
            $0.path = "01_author-spec.lua"
            $0.origin = .user
          }
        ]
        $0.description_p = "利用者の定義"
        $0.isRunning = true
        $0.sourceFormat.value = .lua
      },
      .with {
        $0.name = "broken"
        $0.origin = .user
        $0.files = [
          .with {
            $0.path = "broken.yml"
            $0.origin = .user
          }
        ]
        $0.sourceFormat.value = .yaml
      },
    ]
    let nodes: [Releash_Client_V1_NodeDefinitionDto] = [
      .with {
        $0.name = "review"
        $0.kind.value = .session
        $0.session.provider.value = .codex
        $0.session.model = "test-model"
        $0.session.permission = "read-only"
        $0.session.facets.policy = "coding"
        $0.session.facets.knowledge.items = ["guide"]
        $0.session.facets.instruction = "implement"
        $0.artifact = "report"
        $0.input.items = [
          .with {
            $0.name = "source"
            $0.contract = "ReviewInput"
          }
        ]
        $0.completion.require.value = .approval
        $0.worktree.value = .isolated
      },
      .with {
        $0.name = "check"
        $0.kind.value = .command
        $0.command = "echo checked"
      },
      .with {
        $0.name = "parallel"
        $0.kind.value = .fanout
        $0.fanout.children.items = [.with { $0.name = "worker" }]
        $0.fanout.items.artifactField = "tasks"
      },
      .with {
        $0.name = "serial"
        $0.kind.value = .sequence
        $0.sequence.entry = "first"
        $0.sequence.children.items = [.with { $0.name = "first" }]
      },
    ]
    state.workflowNames.items = ["01_author-spec", "broken", "builtin-flow"]
    for summary in state.workflows.items {
      state.workflowDetails[summary.name] = .with {
        $0.value.name = summary.name
        $0.value.description_p = summary.description_p
        $0.value.origin = summary.origin
        $0.value.canOpenInEditor = summary.origin != .builtin
        $0.value.files = summary.files
        $0.value.sourceFormat = summary.sourceFormat
        if summary.name != "broken" { $0.value.nodes.items = nodes }
      }
    }
    for kind in ["policy", "knowledge", "instruction"] {
      state.facets[kind] = .with {
        $0.items = [
          .with {
            $0.kind = kind
            $0.origin = .user
            $0.path = "builtin-facet"
            $0.origin = .builtin
          },
          .with {
            $0.kind = kind
            $0.origin = .user
            $0.path = "coding"
          },
          .with {
            $0.kind = kind
            $0.origin = .user
            $0.path = "guide"
          },
          .with {
            $0.kind = kind
            $0.origin = .user
            $0.path = "implement"
          },
        ]
      }
    }
    state.diagnostics.items.items = [
      .with {
        $0.code = "WFE001"
        $0.file.origin = .user
        $0.file.path = "01_author-spec.lua"
        $0.workflowName = "01_author-spec"
        $0.severity.value = .error
        $0.stage.value = .parseShape
        $0.span.source = "01_author-spec.lua"
        $0.span.startLine = 2
        $0.span.startCol = 3
        $0.span.endLine = 4
        $0.span.endCol = 5
        $0.message = "定義のエラー"
      },
      .with {
        $0.code = "WFI000"
        $0.workflowName = "builtin-flow"
        $0.severity.value = .info
        $0.stage.value = .resolve
        $0.message = "組み込みの情報"
      },
      .with {
        $0.code = "WFS001"
        $0.workflowName = "broken"
        $0.severity.value = .error
        $0.stage.value = .parseShape
        $0.file.origin = .user
        $0.file.path = "broken.yml"
        $0.message = "ワークフロー 'broken' の読み込みに失敗: Permission denied (os error 13)"
      },
      .with {
        $0.code = "WFE003"
        $0.facetKind = "policy"
        $0.facetPath = "coding"
        $0.message = "Facetのエラー"
      },
    ]
    state.workflowDetails["01_author-spec"]?.value.diagnostics = [state.diagnostics.items.items[0]]
    state.workflowDetails["builtin-flow"]?.value.diagnostics = [state.diagnostics.items.items[1]]
    state.workflowDetails["broken"]?.value.diagnostics = [state.diagnostics.items.items[2]]
    state.diagnostics.workflows = state.workflows.items.map { row in
      .with {
        $0.name = row.name
        $0.origin = row.origin
        $0.files = row.files
      }
    }
    state.diagnostics.workflows[2].summary.errorCount = 1
    state.diagnostics.workflows[1].summary.errorCount = 1
    state.diagnostics.workflows[1].summary.infoCount = 2
    state.diagnostics.workflows[0].summary.infoCount = 1
    state.diagnostics.facets = [
      .with {
        $0.kind = "policy"
        $0.path = "coding"
        $0.summary.errorCount = 3
        $0.summary.infoCount = 4
      }
    ]
    let contents = [
      "builtin-facet": "組み込みFacet", "coding": "共有Facetの説明", "guide": "知識の説明", "implement": "指示の説明",
    ]
    for (kind, list) in state.facets {
      for row in list.items {
        state.facetDetails[[kind, row.path]] = .with {
          $0.value.kind = kind
          $0.value.path = row.path
          $0.value.origin = row.origin
          $0.value.canOpenInEditor = row.origin != .builtin
          $0.value.content = contents[row.path]!
        }
      }
    }
    state.facetDetails[["policy", "coding"]]?.value.usage = [
      .with {
        $0.workflowName = "01_author-spec"
        $0.nodeName = "review"
      },
      .with {
        $0.workflowName = "builtin-flow"
        $0.nodeName = "review"
      },
    ]
  }
}

@MainActor protocol FileViewerAcceptanceFixture {}

extension FileViewerAcceptanceFixture {
  func views<T: NSView>(_ root: NSView, _ type: T.Type) -> [T] {
    (root as? T).map { [$0] } ?? root.subviews.flatMap { views($0, type) }
  }

  // Shadow DOM を含む表示済みの要素を読み、製品の DOM 構造のクラス名には依存しない。
  private var dom: String {
    """
    const all = (selector, root = document) => [
      ...root.querySelectorAll(selector),
      ...[...root.querySelectorAll('*')].flatMap(e => e.shadowRoot ? all(selector, e.shadowRoot) : [])
    ];
    const visible = e => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
    const button = label => all('button').find(e => visible(e) && e.textContent.trim() === label);
    const input = () => all('textarea').find(visible);
    const text = () => all('body, [slot]').filter(visible).map(e => e.innerText).join('\\n');


    """
  }

  func js(_ web: WKWebView, _ source: String) async throws -> Any? {
    try await web.callAsyncJavaScript(dom + source, arguments: [:], in: nil, contentWorld: .page)
  }

  func wait(_ web: WKWebView, _ expression: String) async throws {
    let deadline = ContinuousClock.now + .seconds(5)
    while ContinuousClock.now < deadline {
      if try await js(web, "return Boolean(\(expression));") as? Bool == true { return }
      try await Task.sleep(for: .milliseconds(20))
    }
    let snapshot = try? await js(
      web,
      "return JSON.stringify({url:location.href,body:document.body?.innerHTML,shadows:all('*').filter(e=>e.shadowRoot).map(e=>e.shadowRoot.innerHTML.replaceAll(/<svg.*?<[/]svg>/gs,''))}).slice(0,4000);"
    )
    XCTFail("表示条件を満たしません: \(expression), DOM=\(snapshot ?? "unavailable")")
    throw NSError(domain: "FileViewerAcceptance", code: 1)
  }

  func check(
    _ web: WKWebView, _ expression: String, file: StaticString = #filePath,
    line: UInt = #line
  ) async throws {
    let result = try await js(web, "return Boolean(\(expression));") as? Bool
    XCTAssertEqual(result, true, expression, file: file, line: line)
  }

  func selectLines(_ web: WKWebView) async throws {
    _ = try await js(
      web,
      """
      const start = all('[data-column-number="2"]').find(visible);
      const end = all('[data-column-number="3"]').find(visible);
      for (const [type, element] of [['pointerdown', start], ['pointermove', end], ['pointerup', end]]) {
        const r = element.getBoundingClientRect();
        element.dispatchEvent(new PointerEvent(type, {
          bubbles: true, composed: true, pointerId: 1, pointerType: 'mouse',
          button: 0, buttons: type === 'pointerup' ? 0 : 1,
          clientX: r.x + r.width / 2, clientY: r.y + r.height / 2
        }));
      }
      """)
    try await wait(
      web,
      "[2, 3].every(line => all('[data-column-number=\"' + line + '\"][data-selected-line]').some(visible))"
    )
    try await check(
      web,
      "![1, 4].some(line => all('[data-column-number=\"' + line + '\"][data-selected-line]').some(visible))"
    )
  }

  func window<V: View>(_ view: V) -> NSWindow {
    let window = OffscreenWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.title = "FileViewerAcceptance-" + UUID().uuidString
    let content = NSHostingView(rootView: view)
    content.sizingOptions = []
    window.contentView = content
    content.layoutSubtreeIfNeeded()
    orderOffscreen(window)
    return window
  }

  func findElement(_ host: NSWindow, name: String, exact: Bool = true, role: String? = nil)
    -> AXUIElement?
  {
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
      var value: CFTypeRef?
      guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
        return nil
      }
      return value
    }
    func find(_ element: AXUIElement) -> AXUIElement? {
      if attribute(element, kAXRoleAttribute) as? String == "AXWebArea" { return nil }
      for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if let result = find(child) { return result }
      }
      if let role { return attribute(element, kAXRoleAttribute) as? String == role ? element : nil }
      if attribute(element, kAXIdentifierAttribute) as? String == name { return element }
      for key in [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute] {
        if let text = attribute(element, key) as? String,
          exact ? text == name : text.contains(name)
        {
          return element
        }
      }
      return nil
    }
    guard let window = try? accessibilityWindow(host) else { return nil }
    return find(window)
  }

  func pressCreate(_ host: NSWindow) throws {
    XCTAssertEqual(
      AXUIElementPerformAction(
        try XCTUnwrap(findElement(host, name: "file-create-thread")), kAXPressAction as CFString),
      .success)
  }

}
