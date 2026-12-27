import AppKit
import Bonsplit
import Connect
import Foundation
import Observation
import SwiftProtobuf

@MainActor @Observable final class AppModel {
  let updater = AppUpdater()
  struct SourceControlDraft {
    var message = ""
    var operation: Releash_Client_V1_SourceControlOperation?
  }
  var sourceControlDrafts: [String: SourceControlDraft] = [:]
  var pendingRoots: [String: String] = [:]
  var repositories: [Releash_Client_V1_WorkspaceRepositoryList] = [] {
    didSet { updateSelectedBranch() }
  }
  var collapsed: [String: Bool] = [:]
  var selectedWorktree: String? {
    didSet {
      updateSelectedBranch()
      guard oldValue != selectedWorktree else { return }
      if let id = workflowNamesSubscription { unsubscribe(id) }
      workflowNames = []
      workflowNamesSubscription = selectedWorktree.map { path in
        subscribe("workflow-names", [path]) { [weak self] payload in
          if case .workflowNames(let list) = payload.value { self?.workflowNames = list.items }
        }
      }
    }
  }
  private(set) var selectedBranch: Releash_Client_V1_WorkspaceBranch?
  var layout: PaneLayout = .empty()
  var panes = PaneWorkspace()
  /// 右カラムのファイルタブの領域。
  ///
  /// 配置（分割、各領域のタブ、選択中のタブ、各タブの File 表示か Diff 表示かと比較の基準）は、
  /// worktree ごとに `fileLayoutDefaults` へ保存する。このアプリが所有し、サーバへは送らない。
  var filePanes = PaneWorkspace.forFiles()
  /// ファイルタブの領域の配置を保存する UserDefaults。
  var fileLayoutDefaults: UserDefaults = .standard
  var filesFocused = false
  var focusedPanes: PaneWorkspace { filesFocused ? filePanes : panes }
  struct Notice: Identifiable, Equatable {
    let id = UUID()
    let message: String
  }
  private(set) var notices: [Notice] = []
  @ObservationIgnored var waitForNoticeExpiry: @MainActor () async -> Void = {
    try? await Task.sleep(for: .seconds(4))
  }
  @ObservationIgnored var hoveredNotice: UUID?
  private var workspaceReadErrors: Set<String> = []
  var failure: String? {
    get { notices.last?.message }
    set {
      if let newValue { notify(newValue) } else { notices = [] }
    }
  }
  private func notify(_ message: String) {
    let notice = Notice(message: message)
    notices.removeAll { $0.message == message }
    notices.append(notice)
    let wait = waitForNoticeExpiry
    Task { [weak self] in
      await wait()
      while self?.hoveredNotice == notice.id { await wait() }
      self?.notices.removeAll { $0.id == notice.id }
    }
  }
  var connectionFailure: String?
  var connected = false
  var reconnecting = false
  var layoutLoaded = false
  @ObservationIgnored private var workflowNamesSubscription: UUID?
  var workflowNames: [String] = []
  var providerUsage: [Releash_Client_V1_ProviderUsageEntry] = []
  var hookHealth = Releash_Client_V1_ProviderHookHealthSnapshot()
  var hookSubscriptionFailure: String?
  var daemonInfo: Releash_Client_V1_GetServerInfoResponse?
  var releaseCompatibility: String?
  var serverOperation = false
  var providers: [Releash_Client_V1_AgentSessionProviderDto] = []
  @ObservationIgnored var confirmTerminalClose: () -> Bool = {
    let alert = NSAlert()
    alert.messageText = "実行中の処理を停止してTerminalを閉じますか？"
    alert.addButton(withTitle: "閉じる")
    alert.addButton(withTitle: "キャンセル")
    return alert.runModal() == .alertFirstButtonReturn
  }
  @ObservationIgnored private var terminals: [String: TerminalSession] = [:]
  @ObservationIgnored private var threadPanels: [String: ThreadPanelState] = [:]
  @ObservationIgnored private var workspaceState = Releash_Client_V1_WorkspaceStateDto()
  @ObservationIgnored private var cli: CLI?
  @ObservationIgnored private var policy: TransportPolicy?
  @ObservationIgnored private var streamTask: Task<Void, Never>?
  @ObservationIgnored private var heartbeatTask: Task<Void, Never>?
  @ObservationIgnored private var callbacks:
    [String: [UUID: (Releash_Client_V1_StatePayload) -> Void]] =
      [:]
  @ObservationIgnored private var subscriberKeys: [UUID: String] = [:]
  @ObservationIgnored private var lastPayloads: [String: Releash_Client_V1_StatePayload] = [:]
  @ObservationIgnored private var groupSubscriptions: [String: UUID] = [:]
  @ObservationIgnored private var rootSubscriptions: [UUID] = []
  @ObservationIgnored private var workspaceSubscription: UUID?
  @ObservationIgnored private var desiredTargets: [String: (String, [String])] = [:]
  @ObservationIgnored private var targets: [String: (String, [String])] = [:]
  @ObservationIgnored private var clientID: String?
  @ObservationIgnored private var subscriptionIDs = StateSubscriptionIDs()
  @ObservationIgnored private var host = ""
  @ObservationIgnored private(set) var client: (any Releash_Client_V1_ClientServiceClientInterface)?
  @ObservationIgnored private(set) var gitClient: (any Releash_Client_V1_GitServiceClientInterface)?
  @ObservationIgnored private(set) var headers: Headers = [:]
  @ObservationIgnored var pendingSaves: [String: Int] = [:]
  @ObservationIgnored private var saves: [String: Task<Void, Never>] = [:]
  @ObservationIgnored private var saveFailures: [String: any Error] = [:]
  @ObservationIgnored private var etags: [String: String] = [:]
  @ObservationIgnored private var pendingSessionSelections: [String: String] = [:]
  @ObservationIgnored private var staleSaves: Set<String> = []

  @ObservationIgnored private let httpClient: any HTTPClientInterface

  init(cli: CLI? = nil, httpClient: any HTTPClientInterface = URLSessionHTTPClient()) {
    self.cli = cli
    self.httpClient = httpClient
  }

  func stop() async {
    streamTask?.cancel()
    heartbeatTask?.cancel()
    await streamTask?.value
    heartbeatTask?.cancel()
    streamTask = nil
    clientID = nil
    subscriptionIDs.reset()
    targets = desiredTargets
  }

  func start() async {
    await stop()
    do {
      if cli == nil {
        let executable = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/releash")
        guard FileManager.default.isExecutableFile(atPath: executable.path) else {
          throw CLIFailure(message: "Bundled releash CLI is missing")
        }
        cli = CLI(executable: executable)
      }
      policy = try TransportPolicy()
      try await connect(startIfMissing: true)
      connectionFailure = nil
      for id in rootSubscriptions { unsubscribe(id) }
      rootSubscriptions = []
      rootSubscriptions.append(
        subscribe("workspaces") { [weak self] payload in
          guard case .workspaces(let value) = payload.value else { return }
          guard let self else { return }
          let paths = Set(value.repositories.items.map(\.path))
          for repo in repositories where !paths.contains(repo.path) {
            if let id = groupSubscriptions.removeValue(forKey: repo.path) { unsubscribe(id) }
            collapsed.removeValue(forKey: repo.path)
          }
          repositories = value.repositories.items
          openPendingRoot()
          syncNodeTabTitles()
          for repo in value.repositories.items where groupSubscriptions[repo.path] == nil {
            groupSubscriptions[repo.path] = self.subscribe("repository-group-state", [repo.path]) {
              [weak self] payload in
              if case .repositoryGroupState(let group) = payload.value {
                self?.collapsed[repo.path] = group.collapsed
              }
            }
          }
        })
      rootSubscriptions.append(
        subscribe("providers") { [weak self] payload in
          if case .providers(let list) = payload.value { self?.providers = list.items }
        })
      rootSubscriptions.append(
        subscribe("provider-usage") { [weak self] payload in
          if case .providerUsage(let value) = payload.value { self?.providerUsage = value.items }
        })
      rootSubscriptions.append(
        subscribe("provider-hook-health") { [weak self] payload in
          if case .providerHookHealth(let value) = payload.value {
            self?.hookHealth = value
            self?.hookSubscriptionFailure = nil
          }
        })
      rootSubscriptions.append(
        subscribe("daemon-info") { [weak self] payload in
          if case .daemonInfo(let value) = payload.value { self?.daemonInfo = value }
        })
      streamTask = Task { await recoverStream() }
    } catch { connectionFailure = failureMessage(error) }
  }
  private func connect(startIfMissing: Bool) async throws {
    guard let cli, let policy else { throw CLIFailure(message: "Connection is not initialized") }
    let (discovery, status) = try await cli.discoverWithStatus(startIfMissing: startIfMissing)
    releaseCompatibility = status.releaseCompatibility
    clearFooterState()
    host = "http://127.0.0.1:\(discovery.port)"
    headers = ["authorization": ["Bearer \(discovery.token)"]]
    let protocolClient = ProtocolClient(
      httpClient: httpClient,
      config: ProtocolClientConfig(host: host, codec: ProtoCodec(), timeout: policy.timeout))
    client = Releash_Client_V1_ClientServiceClient(client: protocolClient)
    gitClient = Releash_Client_V1_GitServiceClient(client: protocolClient)
  }
  private func subscriptionKey(_ target: String, _ args: [String]) -> String {
    ([target] + args).map { "\($0.utf8.count):\($0)" }.joined()
  }
  @discardableResult func subscribe(
    _ target: String, _ args: [String] = [],
    onValue: @escaping (Releash_Client_V1_StatePayload) -> Void
  ) -> UUID {
    let key = subscriptionKey(target, args)
    let id = UUID()
    subscriberKeys[id] = key
    callbacks[key, default: [:]][id] = onValue
    desiredTargets[key] = (target, args)
    if let payload = lastPayloads[key] { onValue(payload) }
    if targets[key] == nil {
      targets[key] = (target, args)
      if let clientID { perform { try await self.register(key, clientID: clientID) } }
    }
    return id
  }
  func restartSessionSubscription(_ sessionID: String) {
    let key = subscriptionKey("session-tab", [sessionID])
    guard targets[key] != nil, let clientID else { return }
    perform { try await self.register(key, clientID: clientID) }
  }
  func unsubscribe(_ subscriber: UUID) {
    guard let key = subscriberKeys.removeValue(forKey: subscriber) else { return }
    callbacks[key]?.removeValue(forKey: subscriber)
    guard callbacks[key]?.isEmpty == true else { return }
    desiredTargets.removeValue(forKey: key)
    targets.removeValue(forKey: key)
    callbacks.removeValue(forKey: key)
    lastPayloads.removeValue(forKey: key)
    guard let id = subscriptionIDs.remove(key), let client, clientID != nil else { return }
    perform { try await self.stopSubscription(id, client: client) }
  }
  private func stopSubscription(
    _ id: String, client: any Releash_Client_V1_ClientServiceClientInterface
  ) async throws {
    var request = Releash_Client_V1_StopStateSubscriptionRequest()
    request.subscriptionID = id
    _ = try await client.stopStateSubscription(request: request, headers: headers).result.get()
  }
  private func receive(_ payload: Releash_Client_V1_StatePayload, key: String) {
    if case .sessionTab(let tab) = payload.value, tab.hasSession,
      !tab.session.hasItem || tab.session.access == nil
    {
      failure = "Sessionの購読データが不正です"
      return
    }
    var cached = payload
    if case .directory(let delta) = payload.value, delta.delta {
      guard case .directory(var snapshot) = lastPayloads[key]?.value else {
        failure = "ディレクトリの初期状態を受信していません"
        return
      }
      var entries = Dictionary(uniqueKeysWithValues: snapshot.entries.map { ($0.path, $0) })
      for path in delta.removed { entries.removeValue(forKey: path) }
      for entry in delta.entries { entries[entry.path] = entry }
      snapshot.entries = Array(entries.values)
      snapshot.order = delta.order
      snapshot.removed = []
      snapshot.delta = false
      cached.directory = snapshot
    }
    if case .terminal = payload.value {} else { lastPayloads[key] = cached }
    for callback in callbacks[key]?.values ?? [:].values { callback(payload) }
  }
  private func register(_ key: String, clientID: String) async throws {
    guard let client, let (target, args) = targets[key] else { return }
    if target == "terminal", args.count == 2 {
      terminals[key]?.disconnect()
    }
    if target == "workspace-terminal", args.count == 2 {
      terminals[key]?.disconnect()
      var spawn = Releash_Client_V1_GetOrSpawnTerminalSurfaceRequest()
      spawn.owner.workspaceTerminal.workspacePath = args[0]
      spawn.owner.workspaceTerminal.terminalID = args[1]
      spawn.cwd = args[0]
      spawn.rows = UIStyle.terminalRows
      spawn.cols = UIStyle.terminalColumns
      _ = try await client.getOrSpawnTerminalSurface(request: spawn, headers: headers).result.get()
    }
    let reservation = subscriptionIDs.reserve(key)
    do {
      if let previous = reservation.previous {
        try await stopSubscription(previous, client: client)
      }
      guard self.clientID == clientID, targets[key] != nil,
        subscriptionIDs.key(for: reservation.id) == key
      else { return }
      var request = Releash_Client_V1_StartStateSubscriptionRequest()
      request.clientID = clientID
      request.target = target
      request.args = args
      request.subscriptionID = reservation.id
      _ = try await client.startStateSubscription(request: request, headers: headers).result.get()
      if subscriptionIDs.key(for: reservation.id) != key {
        try await stopSubscription(reservation.id, client: client)
      }
    } catch {
      if subscriptionIDs.key(for: reservation.id) == key {
        targets.removeValue(forKey: key)
        _ = subscriptionIDs.remove(key)
      }
      if key == subscriptionKey("provider-hook-health", []) {
        hookSubscriptionFailure = failureMessage(error)
        return
      }
      if key == subscriptionKey("provider-usage", []) {
        failure = failureMessage(error)
        return
      }
      if target == "terminal", args.count == 2,
        let connectError = error as? ConnectError, connectError.code == .notFound
      {
        desiredTargets.removeValue(forKey: key)
        failure = failureMessage(error)
        return
      }
      throw error
    }
  }

  private func recoverStream() async {
    guard let policy else { return }
    var attempt = 0
    while !Task.isCancelled {
      do {
        if attempt > 0 { try await connect(startIfMissing: false) }
        guard client != nil else { return }
        let id = UUID().uuidString
        let streamingClient = Releash_Client_V1_ClientServiceClient(
          client: ProtocolClient(
            httpClient: httpClient,
            config: ProtocolClientConfig(host: host, codec: ProtoCodec())))
        let stream = streamingClient.openStateStream(headers: headers)
        defer { stream.cancel() }
        var request = Releash_Client_V1_OpenStateStreamRequest()
        request.clientID = id
        try stream.send(request)
        let began = Date()
        func alive() {
          heartbeatTask?.cancel()
          heartbeatTask = Task {
            do {
              try await Task.sleep(for: .seconds(policy.silence))
              stream.cancel()
            } catch {}
          }
        }
        alive()
        for await result in stream.results() {
          if Task.isCancelled {
            stream.cancel()
            break
          }
          alive()
          switch result {
          case .message(let event):
            if case .ready = event.event, event.subscriptionID.isEmpty {
              clientID = id
              subscriptionIDs.reset()
              targets = desiredTargets
              connected = true
              reconnecting = false
              for key in targets.keys.sorted() { try await register(key, clientID: id) }
            } else if case .snapshot(let payload) = event.event {
              if let key = subscriptionIDs.key(for: event.subscriptionID) {
                receive(payload, key: key)
              }
            } else if case .change(let change) = event.event {
              if let key = subscriptionIDs.key(for: event.subscriptionID) {
                receive(change.payload, key: key)
              }
            } else if case .failure(let error) = event.event {
              if subscriptionIDs.key(for: event.subscriptionID)
                == subscriptionKey("provider-hook-health", [])
              {
                hookSubscriptionFailure = error.message
              } else {
                failure = error.message
              }
            }
          case .complete(_, let error, _): if let error { throw error }
          case .headers: break
          }
        }
        if Date().timeIntervalSince(began) * 1000
          >= Double(policy.options.Releash_Client_V1_connectionBackoff.resetAfterMs)
        {
          attempt = 0
        }
      } catch {
        if Task.isCancelled { return }
        failure = failureMessage(error)
        hookSubscriptionFailure = failureMessage(error)
      }
      guard !Task.isCancelled else { return }
      heartbeatTask?.cancel()
      clientID = nil
      for terminal in terminals.values { terminal.disconnect() }
      subscriptionIDs.reset()
      reconnecting = true
      do { try await Task.sleep(for: .seconds(policy.backoff(attempt: attempt))) } catch { return }
      attempt += 1
    }
  }
  private func clearFooterState() {
    providerUsage = []
    hookHealth = .init()
    hookSubscriptionFailure = nil
    daemonInfo = nil
    for target in ["provider-usage", "provider-hook-health", "daemon-info"] {
      lastPayloads.removeValue(forKey: subscriptionKey(target, []))
    }
  }

  func stopDaemon() async {
    guard let cli, !serverOperation else { return }
    serverOperation = true
    defer { serverOperation = false }
    await stop()
    do {
      try await cli.stopServer()
      connected = false
      reconnecting = false
      client = nil
      gitClient = nil
      clearFooterState()
      connectionFailure = "サーバは停止しています"
    } catch {
      failure = failureMessage(error)
      streamTask = Task { await recoverStream() }
    }
  }

  func restartDaemon() async {
    guard let cli, !serverOperation else { return }
    serverOperation = true
    defer { serverOperation = false }
    await stop()
    connected = false
    reconnecting = false
    clearFooterState()
    do {
      try await cli.restartServer()
      try await connect(startIfMissing: false)
      connectionFailure = nil
      streamTask = Task { await recoverStream() }
    } catch { connectionFailure = failureMessage(error) }
  }

  func failureMessage(_ error: Error) -> String {
    if let error = error as? ConnectError {
      let detail: Releash_Client_V1_CommandError? = error.unpackedDetails().first
      switch detail?.variant {
      case .message(let message) where !message.value.isEmpty: return message.value
      case .coded(let coded): return coded.message.isEmpty ? coded.code : coded.message
      default: break
      }
      if let message = error.message { return message }
    }
    return error.localizedDescription
  }
  func perform(_ operation: @escaping @MainActor () async throws -> Void) {
    Task { do { try await operation() } catch { failure = failureMessage(error) } }
  }
  private func updateSelectedBranch() {
    guard let path = selectedWorktree else {
      selectedBranch = nil
      return
    }
    selectedBranch = repositories.lazy.flatMap({ $0.branches.items }).first {
      $0.worktreePath == path
    }
  }

  func selectWorktree(_ path: String) {
    guard selectedWorktree != path || !layoutLoaded else { return }
    if let id = workspaceSubscription { unsubscribe(id) }
    stopTerminals()
    workspaceReadErrors = []
    selectedWorktree = path
    restoreFilePaneLayout(path)
    filesFocused = false
    layoutLoaded = false
    layout = .empty()

    workspaceSubscription = subscribe("workspace-state", [path, path]) { [weak self] payload in
      guard let self, case .workspaceState(let value) = payload.value, selectedWorktree == path
      else { return }
      receiveWorkspaceState(value, path: path)
    }
  }
  func deselectWorktree(_ path: String) {
    guard selectedWorktree == path else { return }
    if let id = workspaceSubscription { unsubscribe(id) }
    workspaceSubscription = nil
    stopTerminals()
    workspaceReadErrors = []
    selectedWorktree = nil
    layoutLoaded = false
    layout = .empty()

  }
  func receiveWorkspaceState(_ value: Releash_Client_V1_NullableWorkspaceStateDto, path: String) {
    guard selectedWorktree == path, pendingSaves[path, default: 0] == 0 else { return }
    let errors = Dictionary(
      (value.hasValue ? value.value.readFailures : []).map { ($0.referenceID, $0.message) },
      uniquingKeysWith: { _, latest in latest })
    let newErrors = errors.filter { !workspaceReadErrors.contains($0.key) }
    workspaceReadErrors = Set(errors.keys)
    if !newErrors.isEmpty { failure = Set(newErrors.values).sorted().joined(separator: "\n") }
    let previous = layoutLoaded ? layout : nil
    var received = previous ?? .empty()
    var unset = false
    etags[path] = value.hasValue ? value.value.etag : "0"
    if value.hasValue {
      workspaceState = value.value
      workspaceState.readFailures = []
      if value.value.hasPaneLayout {
        do {
          received = try PaneLayout(value.value.paneLayout)
        } catch { failure = failureMessage(error) }
      } else {
        unset = true
      }
    } else {
      unset = true
      workspaceState = Releash_Client_V1_WorkspaceStateDto()
      workspaceState.version = 1
      workspaceState.tabs.editors = Releash_Client_V1_ListWorkspaceTabEntryDto()
      workspaceState.layout.centerTab.value = .agent
      workspaceState.layout.activeView = "session"
      workspaceState.layout.leftNavCollapsed = false
      workspaceState.layout.rightCollapsed = true
      workspaceState.layout.rightBottomCollapsed = true
    }
    if unset, previous?.isEmpty != true { received = .empty() }
    if received.message != previous?.message {
      do {
        if (try? panes.layout()) != received { try panes.restore(received) }
      } catch {
        failure = failureMessage(error)
        return
      }
      layout = received
    }
    layoutLoaded = true
    syncTerminalTabs((try? panes.layout()) ?? layout)
    syncNodeTabTitles()
    openPendingRoot()
    if let sessionID = pendingSessionSelections[path], panes.selectSession(sessionID) {
      pendingSessionSelections.removeValue(forKey: path)
      savePaneLayout()
    }
  }
  func editLayout(_ edit: (inout PaneLayout) -> Void) {
    guard layoutLoaded, let path = selectedWorktree, let client else { return }
    let previous = layout
    edit(&layout)
    guard layout != previous || saveFailures[path] != nil else { return }
    var state = workspaceState
    state.paneLayout = layout.message
    workspaceState = state
    var request = Releash_Client_V1_SaveWorkspaceStateRequest()
    request.worktreeName = path
    request.state = state
    let prior = saves[path]
    pendingSaves[path, default: 0] += 1
    saves[path] = Task {
      await prior?.value
      if !staleSaves.contains(path) {
        var request = request
        request.state.etag = etags[path] ?? "0"
        do {
          let saved = try await client.saveWorkspaceState(request: request, headers: headers)
            .result.get()
          etags[path] = saved.state.etag
          saveFailures.removeValue(forKey: path)
        } catch let error as ConnectError where error.code == .aborted {
          saveFailures[path] = error
          staleSaves.insert(path)
        } catch {
          saveFailures[path] = error
          failure = failureMessage(error)
        }
      }
      pendingSaves[path, default: 0] -= 1
      if pendingSaves[path] == 0 {
        pendingSaves.removeValue(forKey: path)
        saves.removeValue(forKey: path)
        staleSaves.remove(path)
        if let clientID {
          let key = subscriptionKey("workspace-state", [path, path])
          do { try await register(key, clientID: clientID) } catch {
            failure = failureMessage(error)
          }
        }
      }
    }
  }
  /// worktree の Thread 面の状態。面を離れても、チェック、開いた Thread、書きかけの入力を保つ。
  func threadPanelState(_ worktree: String) -> ThreadPanelState {
    if let state = threadPanels[worktree] { return state }
    let state = ThreadPanelState()
    threadPanels[worktree] = state
    return state
  }
  func terminal(path: String, id: String, agent: Bool = false) -> TerminalSession {
    let key = subscriptionKey(agent ? "terminal" : "workspace-terminal", [path, id])
    if let session = terminals[key] { return session }
    let session = TerminalSession(model: self, path: path, id: id, agent: agent)
    terminals[key] = session
    return session
  }

  func releaseAgentTerminal(path: String, id: String) {
    let key = subscriptionKey("terminal", [path, id])
    terminals.removeValue(forKey: key)?.stop()
  }

  func syncTerminalTabs(_ layout: PaneLayout) {
    guard let path = selectedWorktree else { return }
    let ids = Set(layout.tabs.filter { $0.kind == .terminal }.map(\.id))
    for (key, session) in terminals where !session.agent && !ids.contains(session.id) {
      session.stop()
      terminals.removeValue(forKey: key)
    }
    for id in ids { _ = terminal(path: path, id: id) }
  }

  private func stopTerminals() {
    for session in terminals.values { session.stop() }
    terminals.removeAll()
  }

  func terminalAttachment(path: String, id: String, agent: Bool = false) -> String? {
    subscriptionIDs.id(for: subscriptionKey(agent ? "terminal" : "workspace-terminal", [path, id]))
  }

  func restartTerminalSubscription(path: String, id: String, agent: Bool = false) {
    guard let clientID else { return }
    let key = subscriptionKey(agent ? "terminal" : "workspace-terminal", [path, id])
    perform { try await self.register(key, clientID: clientID) }
  }

  func closeTerminal(_ tab: PaneTab) async -> Bool {
    guard let path = selectedWorktree, let client else { return false }
    let session = terminal(path: path, id: tab.id)
    guard session.exited || session.hasForegroundProcess != nil else {
      failure = "Terminalの状態を確認できません。接続の回復後に閉じてください。"
      return false
    }
    if session.hasForegroundProcess == true && !confirmTerminalClose() { return false }
    do {
      var request = Releash_Client_V1_KillTerminalSurfaceRequest()
      request.owner = session.owner
      _ = try await client.killTerminalSurface(request: request, headers: headers).result.get()
      session.stop()
      return true
    } catch {
      failure = failureMessage(error)
      return false
    }
  }

  func openPendingRoot() {
    guard layoutLoaded, let path = selectedWorktree, let pendingRoot = pendingRoots[path],
      let root = repositories.flatMap(\.worktrees.items).first(where: { $0.path == path })?.snapshot
        .nodes.items.first(where: { $0.rootID == pendingRoot })
    else { return }
    pendingRoots[path] = nil
    openRoot(root)
  }

  func openFile(_ path: String) {
    let base = UserDefaults.standard.string(forKey: "diffBase") ?? "head"
    filePanes.openFile(path, base: base)
    filesFocused = true
  }
  /// `filePanes` を、worktree に保存された配置で作り直す。保存が無いか読めなければ、空の配置にする。
  func restoreFilePaneLayout(_ worktree: String) {
    let restored = PaneWorkspace.forFiles()
    if let data = fileLayoutDefaults.data(forKey: "filePaneLayout:" + worktree) {
      do {
        try restored.restore(JSONDecoder().decode(PaneLayout.self, from: data))
      } catch {
        filePanes = PaneWorkspace.forFiles()
        return
      }
    }
    filePanes = restored
  }
  /// 選択中の worktree の `filePanes` の配置を保存する。worktree を選んでいなければ何もしない。
  func saveFilePaneLayout() {
    guard let worktree = selectedWorktree else { return }
    do {
      let data = try JSONEncoder().encode(filePanes.layout())
      fileLayoutDefaults.set(data, forKey: "filePaneLayout:" + worktree)
    } catch { failure = failureMessage(error) }
  }
  func savePaneLayout() {
    do {
      let value = try panes.layout()
      editLayout { $0 = value }
    } catch { failure = failureMessage(error) }
  }
  func setCollapsed(_ path: String, _ value: Bool) {
    guard let client else { return }
    var request = Releash_Client_V1_SaveRepositoryGroupStateRequest()
    request.repositoryPath = path
    request.collapsed = value
    perform {
      _ = try await client.saveRepositoryGroupState(request: request, headers: self.headers).result
        .get()
    }
  }
  func refresh() {
    guard let client else { return }
    perform {
      _ = try await client.refreshWorkspaces(request: .init(), headers: self.headers).result.get()
    }
  }
  @ObservationIgnored var chooseRepository: @MainActor () -> String? = {
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.canChooseFiles = false
    return panel.runModal() == .OK ? panel.url?.path : nil
  }
  func addRepository() {
    if let path = chooseRepository() { addRepository(path) }
  }
  func stageAll() {
    guard let path = selectedWorktree, let client = gitClient else { return }
    var request = Releash_Client_V1_GitStageRequest()
    request.repoPath = path
    request.paths = .init()
    perform {
      _ = try await client.gitStage(request: request, headers: self.headers).result.get()
    }
  }
  func unstageAll() {
    guard let path = selectedWorktree, let client = gitClient else { return }
    var request = Releash_Client_V1_GitUnstageRequest()
    request.repoPath = path
    request.paths = .init()
    perform {
      _ = try await client.gitUnstage(request: request, headers: self.headers).result.get()
    }
  }
  func createBranch(_ name: String, path: String) async throws {
    guard let client = gitClient else { throw CLIFailure(message: "サーバに接続されていません") }
    var request = Releash_Client_V1_GitCreateBranchRequest()
    request.repoPath = path
    request.branchName = name
    _ = try await client.gitCreateBranch(request: request, headers: headers).result.get()
  }
  func addRepository(_ path: String) {
    guard let client else { return }
    var request = Releash_Client_V1_AddRepoPathRequest()
    request.path = path
    perform {
      _ = try await client.addRepoPath(request: request, headers: self.headers).result.get()
    }
  }
}

extension AppModel {
  func openNode(_ kind: PaneTab.Kind, id: String, title: String, in pane: PaneID? = nil) {
    panes.openNode(kind, id: id, title: title, in: pane)
    savePaneLayout()
  }

  /// 開発者がこの画面から起動した Session のタブを選ぶ。タブはサーバが足して配信するので、
  /// まだ届いていなければ届いたときに選ぶ。
  func openSession(_ selection: Releash_Client_V1_SessionSelection, path: String) {
    if selectedWorktree == path, layoutLoaded, panes.selectSession(selection.agentSessionID) {
      pendingSessionSelections.removeValue(forKey: path)
      savePaneLayout()
    } else {
      pendingSessionSelections[path] = selection.agentSessionID
    }
  }

  private func syncNodeTabTitles() {
    let roots =
      repositories.flatMap(\.worktrees.items).first { $0.path == selectedWorktree }?.snapshot.nodes
      .items ?? []
    for root in roots { panes.renameNode(root.rootID, title: root.rootTabTitle) }
  }

  func startSession(provider: String, path: String, pane: PaneID? = nil) async throws {
    guard let client else { throw CLIFailure(message: "サーバに接続されていません") }
    var request = Releash_Client_V1_CreateAgentSessionRequest()
    request.provider = provider
    if let pane {
      guard selectedWorktree == path, layoutLoaded else {
        throw CLIFailure(message: "対象のworktreeの配置が読み込まれていません")
      }
      request.paneID = panes.paneIdentifier(pane)
      let current = try panes.layout()
      editLayout { $0 = current }
      while let save = saves[path] { await save.value }
      if let error = saveFailures[path] { throw error }
    }
    request.workspaceIdentity = path
    request.worktreePath = path
    request.rows = UIStyle.terminalRows
    request.cols = UIStyle.terminalColumns
    request.callerRequestID = UUID().uuidString
    let response = try await client.createAgentSession(request: request, headers: headers).result
      .get()
    openSession(response.selection, path: path)
  }

  func decideRepositoryTrust(_ path: String, trusted: Bool) async throws {
    guard let client else { throw CLIFailure(message: "サーバに接続されていません") }
    var request = Releash_Client_V1_DecideRepositoryTrustRequest()
    request.repoPath = path
    request.trusted = trusted
    _ = try await client.decideRepositoryTrust(request: request, headers: headers).result.get()
  }

  func startWorkflow(name: String, path: String) async throws {
    guard let client else { throw CLIFailure(message: "サーバに接続されていません") }
    var request = Releash_Client_V1_StartWorkflowRequest()
    request.workflowName = name
    request.worktreePath = path
    let execution = try await client.startWorkflow(request: request, headers: headers).result.get()
    pendingRoots[path] = execution.executionID
    openPendingRoot()
  }

  func openRoot(_ root: Releash_Client_V1_WorkspaceTreeItem) {
    guard let kind = root.rootKind else { return }
    if kind == .session {
      guard case .node(let node) = root.variant, !node.sessionHandedOver else { return }
      let visible = panes.controller.allPaneIds.compactMap {
        panes.controller.selectedTab(inPane: $0)?.id
      }
      let tab =
        node.hasSessionID
        ? panes.openSession(id: node.sessionID, nodeID: root.rootID, title: node.title)
        : panes.openPendingSession(id: root.rootID, title: node.title)
      if let tab, visible.contains(tab), let sessionID = panes.tab(tab)?.agentSessionID {
        restartSessionSubscription(sessionID)
      }
      savePaneLayout()
    } else {
      openNode(kind, id: root.rootID, title: root.rootTabTitle)
    }
  }
  func retryNode(path: String, id: String) {
    guard let client else { return }
    var request = Releash_Client_V1_RetryWorkspaceNodeRequest()
    request.worktreePath = path
    request.nodeID = id
    perform {
      _ = try await client.retryWorkspaceNode(request: request, headers: self.headers).result.get()
    }
  }
}
