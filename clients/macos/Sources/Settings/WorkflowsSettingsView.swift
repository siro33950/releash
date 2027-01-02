import Connect
import SwiftProtobuf
import SwiftUI

extension Releash_Client_V1_WorkflowSummaryDto {
  fileprivate var rowID: String { "\(origin.rawValue)/\(name)" }
}

private func fileNames(_ files: [Releash_Client_V1_OriginFile]) -> String {
  files.map(\.path).joined(separator: ", ")
}

private func layerFiles(_ files: [Releash_Client_V1_OriginFile]) -> String {
  files.map { "\(String(describing: $0.origin)) の \($0.path)" }.joined(separator: ", ")
}

private enum WorkflowSettingsRoute: Hashable {
  case workflow(String)
  case prompt(String, String)
}

struct WorkflowsSettingsView: View {
  var model: AppModel
  @State var state = WorkflowsSettingsState()
  @State private var path: [WorkflowSettingsRoute] = []
  @State private var selected: String?
  @State private var mode = "定義"
  @State private var kind = "system"

  var body: some View {
    NavigationStack(path: $path) {
      VStack {
        Picker("Worktree", selection: $selected) {
          Text("選択なし").tag(String?.none)
          ForEach(model.repositories.flatMap(\.worktrees.items), id: \.path) { tree in
            Text(tree.path).tag(Optional(tree.path))
          }
        }
        .accessibilityIdentifier("settings-workflows-worktree")
        ForEach(state.diagnostics.items.items.filter { !$0.hasFile }, id: \.message) { item in
          Text(item.message)
        }
        Picker("表示", selection: $mode) {
          Text("定義").tag("定義")
          Text("Prompts").tag("Prompts")
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier("settings-workflows-mode")
        if mode == "Prompts" {
          Picker("種類", selection: $kind) {
            ForEach(["system", "user"], id: \.self) { Text($0).tag($0) }
          }
          .pickerStyle(.segmented)
          .accessibilityIdentifier("settings-prompt-kind")
        }
        List {
          if mode == "定義" {
            ForEach(state.workflows.items, id: \.rowID) { workflow in
              NavigationLink(value: WorkflowSettingsRoute.workflow(workflow.name)) {
                VStack(alignment: .leading) {
                  Text(workflow.name).font(.headline)
                  HStack {
                    Text(String(describing: workflow.origin))
                    Text(fileNames(workflow.files))
                    if workflow.duplicated { Text("名前が重複") }
                    if !workflow.hiddenBy.isEmpty { Text("優先: \(layerFiles(workflow.hiddenBy))") }
                    if workflow.isRunning { Text("実行中") }
                    DiagnosticCounts(
                      summary: state.diagnostics.workflows.first {
                        $0.name == workflow.name && $0.origin == workflow.origin
                      }?.summary)
                  }.foregroundStyle(.secondary)
                }
              }
              .disabled(!workflow.hiddenBy.isEmpty)
              .accessibilityIdentifier("settings-workflow-\(workflow.name)")
            }
          } else {
            ForEach(state.prompts.items, id: \.path) { prompt in
              NavigationLink(value: WorkflowSettingsRoute.prompt(prompt.kind, prompt.path)) {
                VStack(alignment: .leading) {
                  Text(prompt.path).font(.headline)
                  HStack {
                    Text(prompt.kind)
                    Text(String(describing: prompt.origin))
                    if !prompt.hiddenFiles.isEmpty {
                      Text("\(layerFiles(prompt.hiddenFiles)) より優先")
                    }
                    DiagnosticCounts(
                      summary: state.diagnostics.prompts.first {
                        $0.kind == prompt.kind && $0.path == prompt.path
                      }?.summary)
                  }.foregroundStyle(.secondary)
                }
              }
              .accessibilityIdentifier("settings-prompt-\(prompt.kind)-\(prompt.path)")
            }
          }
        }
        Button("定義のフォルダを外部エディタで開く") {
          Task { await state.openDirectory(model) }
        }
        .disabled(!model.connected || state.saving.contains(.directory))
        .accessibilityIdentifier("settings-open-workflows-directory")
        DiagnosticCounts(summary: state.diagnostics.total, includesInfo: true)
          .foregroundStyle(.secondary)
      }
      .padding()
      .navigationDestination(for: WorkflowSettingsRoute.self) { route in
        switch route {
        case .workflow(let name):
          WorkflowSettingsDetail(
            model: model, worktree: selected, name: name, back: { path.removeAll() })
        case .prompt(let kind, let key):
          PromptSettingsDetail(
            model: model, worktree: selected, kind: kind, key: key, back: { path.removeAll() })
        }
      }
    }
    .onAppear {
      state.subscribe(model)
    }
    .onDisappear { state.unsubscribe(model) }
    .modifier(RepositoryTrustPrompt(model: model, worktree: selected))
    .onChange(of: model.repositories.flatMap(\.worktrees.items).map(\.path)) { _, paths in
      if let selected, !paths.contains(selected) { self.selected = nil }
    }
    .onChange(of: selected) { _, value in
      path.removeAll()
      state.unsubscribe(model)
      state = WorkflowsSettingsState()
      state.worktree = value
      state.subscribe(model)
      state.selectPromptKind(mode == "Prompts" ? kind : nil, model)
    }
    .onChange(of: mode == "Prompts" ? kind : nil, initial: true) { _, value in
      state.selectPromptKind(value, model)
    }
  }
}

private struct WorkflowSettingsDetail: View {
  var model: AppModel
  let worktree: String?
  let name: String
  let back: () -> Void
  @State private var state = WorkflowsSettingsState()

  var body: some View {
    VStack(spacing: 0) {
      SettingsDetailHeader(title: name, back: back) {
        if state.workflow?.value.canOpenInEditor == true {
          Button("外部エディタで開く") { Task { await state.openWorkflow(name, model) } }
            .disabled(!model.connected || state.saving.contains(.workflow))
            .accessibilityIdentifier("settings-open-workflow-in-editor")
        }
      }
      Form {
        if let workflow = state.workflow, workflow.hasValue {
          Section {
            Text(String(describing: workflow.value.origin))
            Text(fileNames(workflow.value.files))
            if workflow.value.duplicated { Text("名前が重複") }
            Text(workflow.value.description_p)
          }
          WorkflowDiagnostics(items: workflow.value.diagnostics)
          Section("Node") {
            ForEach(workflow.value.nodes.items, id: \.name) { node in
              WorkflowNodeRow(node: node)
            }
          }
        }
      }
      .formStyle(.grouped)
    }
    .navigationBarBackButtonHidden(true)
    .onAppear {
      state.worktree = worktree
      state.selectWorkflow(name, model)
    }
    .onDisappear { state.unsubscribe(model) }
  }
}

private struct PromptSettingsDetail: View {
  var model: AppModel
  let worktree: String?
  let kind: String
  let key: String
  let back: () -> Void
  @State private var state = WorkflowsSettingsState()

  var body: some View {
    VStack(spacing: 0) {
      SettingsDetailHeader(title: "\(kind) / \(key)", back: back) {
        if state.prompt?.canOpenInEditor == true {
          Button("外部エディタで開く") { Task { await state.openPrompt(key, model) } }
            .disabled(!model.connected || state.saving.contains(.prompt))
            .accessibilityIdentifier("settings-open-prompt-in-editor")
        }
      }
      Form {
        Section {
          LabeledContent("パス", value: key)
          LabeledContent("種類", value: kind)
          if let prompt = state.prompt {
            Text(String(describing: prompt.origin))
            Text(prompt.content).textSelection(.enabled)
          }
        }
        WorkflowDiagnostics(
          items: state.diagnostics.items.items.filter {
            $0.promptKind == kind && $0.promptPath == key
          }
        )
        Section("参照元") {
          ForEach(
            Array(
              (state.prompt?.usage ?? []).enumerated()),
            id: \.offset
          ) { _, usage in
            NavigationLink(value: WorkflowSettingsRoute.workflow(usage.workflowName)) {
              Text("\(usage.workflowName) / \(usage.nodeName)")
            }
            .accessibilityIdentifier(
              "settings-prompt-usage-\(usage.workflowName)-\(usage.nodeName)")
          }
        }
      }
      .formStyle(.grouped)
    }
    .navigationBarBackButtonHidden(true)
    .onAppear {
      state.worktree = worktree
      state.subscribe(model)
      state.selectPrompt(kind, key, model)
    }
    .onDisappear { state.unsubscribe(model) }
  }
}

private struct WorkflowNodeRow: View {
  let node: Releash_Client_V1_NodeDefinitionDto
  @State private var expanded = false

  var body: some View {
    DisclosureGroup(isExpanded: $expanded) {
      if node.hasCommand { LabeledContent("run", value: node.command.run) }
      if node.hasSession {
        LabeledContent("provider", value: String(describing: node.session.provider.value))
        if node.session.hasModel { LabeledContent("model", value: node.session.model) }
        if node.session.hasPermission {
          LabeledContent("permission", value: node.session.permission)
        }
        ForEach(node.session.prompts.system.items, id: \.self) { promptLink("system", $0) }
        ForEach(node.session.prompts.user.items, id: \.self) { promptLink("user", $0) }
      }
      if node.hasFanout { children(node.fanout.children.items) }
      if node.hasSequence { children(node.sequence.children.items) }
      if node.hasArtifact { LabeledContent("artifact", value: node.artifact) }
      ForEach(node.input.items, id: \.name) { input in
        LabeledContent("input", value: input.name)
        if input.hasContract { LabeledContent("contract", value: input.contract) }
      }
    } label: {
      Text("\(node.name) / \(String(describing: node.kind.value))")
        .accessibilityIdentifier("settings-workflow-node-\(node.name)")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { expanded.toggle() }
    }
  }

  private func children(_ entries: [Releash_Client_V1_ChildEntryDto]) -> some View {
    ForEach(entries, id: \.name) { child in
      LabeledContent("子Node", value: child.name)
      if child.approval { LabeledContent("\(child.name).approval", value: "true") }
      if child.isolated { LabeledContent("\(child.name).isolated", value: "true") }
    }
  }

  private func promptLink(_ kind: String, _ key: String) -> some View {
    NavigationLink(value: WorkflowSettingsRoute.prompt(kind, key)) { Text("\(kind): \(key)") }
  }
}

private struct DiagnosticCounts: View {
  let summary: Releash_Client_V1_DiagnosticSummary?
  var includesInfo = false

  var body: some View {
    if let summary {
      HStack {
        if includesInfo || summary.errorCount > 0 { Text("error: \(summary.errorCount)") }
        if includesInfo { Text("info: \(summary.infoCount)") }
      }
    }
  }
}

private struct WorkflowDiagnostics: View {
  let items: [Releash_Client_V1_DiagnosticItem]
  var body: some View {
    Section("診断") {
      ForEach(Array(items.enumerated()), id: \.offset) { _, item in
        VStack(alignment: .leading) {
          Text(
            "\(item.code) / \(String(describing: item.severity.value)) / \(stage(item.stage.value))"
          )
          if item.hasSpan {
            Text(
              "\(item.span.source):\(item.span.startLine):\(item.span.startCol)–\(item.span.endLine):\(item.span.endCol)"
            )
          }
          if item.hasFile { Text("\(String(describing: item.file.origin)) / \(item.file.path)") }
          if item.hasPromptPath { Text(item.promptPath) }
          Text(item.message)
        }
        .accessibilityIdentifier("settings-diagnostic-\(item.code)")
      }
    }
  }

  private func stage(_ value: Releash_Client_V1_DiagnosticStage.Value) -> String {
    switch value {
    case .unspecified: String(value.rawValue)
    case .parseShape: "parse_shape"
    case .resolve: "resolve"
    case .name: "name"
    case .UNRECOGNIZED(let rawValue): String(rawValue)
    }
  }
}

@Observable @MainActor final class WorkflowsSettingsState: SettingsSaving {
  enum Field { case workflow, prompt, directory }
  var worktree: String?
  private var target: [String] { worktree.map { [$0] } ?? [] }
  var workflows = Releash_Client_V1_ListWorkflowSummaryDto()
  var workflow: Releash_Client_V1_NullableWorkflowDto?
  var prompt: Releash_Client_V1_PromptDto?
  var prompts = Releash_Client_V1_ListPromptSummaryDto()
  var diagnostics = Releash_Client_V1_DiagnosticReport()
  var saving: Set<Field> = []
  @ObservationIgnored private var subscriptions: [UUID] = []
  @ObservationIgnored private var workflowSubscription: UUID?
  @ObservationIgnored private var promptSubscription: UUID?

  func subscribe(_ model: AppModel) {
    guard subscriptions.isEmpty else { return }
    subscriptions = [
      model.subscribe("workflows", target) { [weak self] payload in
        if case .workflows(let value) = payload.value { self?.workflows = value }
      },
      model.subscribe("diagnostics", target) { [weak self] payload in
        if case .diagnostics(let value) = payload.value { self?.diagnostics = value }
      },
    ]
  }

  func selectWorkflow(_ name: String, _ model: AppModel) {
    if let id = workflowSubscription { model.unsubscribe(id) }
    workflow = nil
    workflowSubscription = model.subscribe("workflow", [name] + target) { [weak self] payload in
      if case .workflow(let value) = payload.value { self?.workflow = value }
    }
  }

  func selectPrompt(_ kind: String, _ path: String, _ model: AppModel) {
    if let id = promptSubscription { model.unsubscribe(id) }
    prompt = nil
    promptSubscription = model.subscribe("prompt", [kind, path] + target) { [weak self] payload in
      if case .prompt(let value) = payload.value {
        self?.prompt = value.hasValue ? value.value : nil
      }
    }
  }

  func selectPromptKind(_ kind: String?, _ model: AppModel) {
    if let id = promptSubscription { model.unsubscribe(id) }
    prompts = .init()
    promptSubscription = nil
    guard let kind else { return }
    promptSubscription = model.subscribe("prompts", [kind] + target) { [weak self] payload in
      if case .prompts(let value) = payload.value { self?.prompts = value }
    }
  }

  func unsubscribe(_ model: AppModel) {
    for id in subscriptions { model.unsubscribe(id) }
    if let id = workflowSubscription { model.unsubscribe(id) }
    if let id = promptSubscription { model.unsubscribe(id) }
    subscriptions = []
    workflowSubscription = nil
    promptSubscription = nil
  }

  func openWorkflow(_ name: String, _ model: AppModel) async {
    await saveSetting(.workflow, model) { client, headers in
      var request = Releash_Client_V1_OpenWorkflowInEditorRequest()
      if let worktree { request.worktreePath = worktree }
      request.name = name
      _ = try await client.openWorkflowInEditor(request: request, headers: headers).result.get()
    }
  }

  func openPrompt(_ key: String, _ model: AppModel) async {
    await saveSetting(.prompt, model) { client, headers in
      var request = Releash_Client_V1_OpenPromptInEditorRequest()
      if let worktree { request.worktreePath = worktree }
      request.path = key
      _ = try await client.openPromptInEditor(request: request, headers: headers).result.get()
    }
  }

  func openDirectory(_ model: AppModel) async {
    await saveSetting(.directory, model) { client, headers in
      _ = try await client.openWorkflowDirectoryInEditor(request: .init(), headers: headers).result
        .get()
    }
  }
}
