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
  case facet(String, String)
}

struct WorkflowsSettingsView: View {
  var model: AppModel
  @State var state = WorkflowsSettingsState()
  @State private var path: [WorkflowSettingsRoute] = []
  @State private var selected: String?
  @State private var mode = "定義"
  @State private var kind = "policy"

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
          Text("Facet").tag("Facet")
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier("settings-workflows-mode")
        if mode == "Facet" {
          Picker("種類", selection: $kind) {
            ForEach(["policy", "knowledge", "instruction"], id: \.self) { Text($0).tag($0) }
          }
          .pickerStyle(.segmented)
          .accessibilityIdentifier("settings-facet-kind")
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
            ForEach(state.facets.items, id: \.path) { facet in
              NavigationLink(value: WorkflowSettingsRoute.facet(facet.kind, facet.path)) {
                VStack(alignment: .leading) {
                  Text(facet.path).font(.headline)
                  HStack {
                    Text(facet.kind)
                    Text(String(describing: facet.origin))
                    if !facet.hiddenFiles.isEmpty { Text("\(layerFiles(facet.hiddenFiles)) より優先") }
                    DiagnosticCounts(
                      summary: state.diagnostics.facets.first {
                        $0.kind == facet.kind && $0.path == facet.path
                      }?.summary)
                  }.foregroundStyle(.secondary)
                }
              }
              .accessibilityIdentifier("settings-facet-\(facet.kind)-\(facet.path)")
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
        case .facet(let kind, let key):
          FacetSettingsDetail(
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
      state.selectFacetKind(mode == "Facet" ? kind : nil, model)
    }
    .onChange(of: mode == "Facet" ? kind : nil, initial: true) { _, value in
      state.selectFacetKind(value, model)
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

private struct FacetSettingsDetail: View {
  var model: AppModel
  let worktree: String?
  let kind: String
  let key: String
  let back: () -> Void
  @State private var state = WorkflowsSettingsState()

  var body: some View {
    VStack(spacing: 0) {
      SettingsDetailHeader(title: "\(kind) / \(key)", back: back) {
        if state.facet?.canOpenInEditor == true {
          Button("外部エディタで開く") { Task { await state.openFacet(key, model) } }
            .disabled(!model.connected || state.saving.contains(.facet))
            .accessibilityIdentifier("settings-open-facet-in-editor")
        }
      }
      Form {
        Section {
          LabeledContent("パス", value: key)
          LabeledContent("種類", value: kind)
          if let facet = state.facet {
            Text(String(describing: facet.origin))
            Text(facet.content).textSelection(.enabled)
          }
        }
        WorkflowDiagnostics(
          items: state.diagnostics.items.items.filter {
            $0.facetKind == kind && $0.facetPath == key
          }
        )
        Section("参照元") {
          ForEach(
            Array(
              (state.facet?.usage ?? []).enumerated()),
            id: \.offset
          ) { _, usage in
            NavigationLink(value: WorkflowSettingsRoute.workflow(usage.workflowName)) {
              Text("\(usage.workflowName) / \(usage.nodeName)")
            }
            .accessibilityIdentifier("settings-facet-usage-\(usage.workflowName)-\(usage.nodeName)")
          }
        }
      }
      .formStyle(.grouped)
    }
    .navigationBarBackButtonHidden(true)
    .onAppear {
      state.worktree = worktree
      state.subscribe(model)
      state.selectFacet(kind, key, model)
    }
    .onDisappear { state.unsubscribe(model) }
  }
}

private struct WorkflowNodeRow: View {
  let node: Releash_Client_V1_NodeDefinitionDto
  @State private var expanded = false

  var body: some View {
    DisclosureGroup(isExpanded: $expanded) {
      if node.hasCommand { LabeledContent("command", value: node.command) }
      if node.hasSession {
        LabeledContent("provider", value: String(describing: node.session.provider.value))
        if node.session.hasModel { LabeledContent("model", value: node.session.model) }
        if node.session.hasPermission {
          LabeledContent("permission", value: node.session.permission)
        }
        if node.session.facets.hasPolicy { facetLink("policy", node.session.facets.policy) }
        ForEach(node.session.facets.knowledge.items, id: \.self) { facetLink("knowledge", $0) }
        if node.session.facets.hasInstruction {
          facetLink("instruction", node.session.facets.instruction)
        }
      }
      if node.hasFanout {
        ForEach(node.fanout.children.items, id: \.name) { LabeledContent("子Node", value: $0.name) }
        if node.fanout.hasItems {
          LabeledContent("items", value: node.fanout.items.textFormatString())
        }
      }
      if node.hasSequence {
        if node.sequence.hasEntry { LabeledContent("entry", value: node.sequence.entry) }
        ForEach(node.sequence.children.items, id: \.name) {
          LabeledContent("子Node", value: $0.name)
        }
      }
      if node.hasArtifact { LabeledContent("artifact", value: node.artifact) }
      ForEach(node.input.items, id: \.name) { input in
        LabeledContent("input", value: input.name)
        if input.hasContract { LabeledContent("contract", value: input.contract) }
      }
      if node.hasCompletion {
        if node.completion.hasRequire {
          LabeledContent("require", value: String(describing: node.completion.require.value))
        }
      }
      if node.hasWorktree {
        LabeledContent("worktree", value: String(describing: node.worktree.value))
      }
    } label: {
      Text("\(node.name) / \(String(describing: node.kind.value))")
        .accessibilityIdentifier("settings-workflow-node-\(node.name)")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { expanded.toggle() }
    }
  }

  private func facetLink(_ kind: String, _ key: String) -> some View {
    NavigationLink(value: WorkflowSettingsRoute.facet(kind, key)) { Text("\(kind): \(key)") }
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
          if item.hasFacetPath { Text(item.facetPath) }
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
    case .typecheck: "typecheck"
    case .controlFlow: "control_flow"
    case .UNRECOGNIZED(let rawValue): String(rawValue)
    }
  }
}

@Observable @MainActor final class WorkflowsSettingsState: SettingsSaving {
  enum Field { case workflow, facet, directory }
  var worktree: String?
  private var target: [String] { worktree.map { [$0] } ?? [] }
  var workflows = Releash_Client_V1_ListWorkflowSummaryDto()
  var workflow: Releash_Client_V1_NullableWorkflowDto?
  var facet: Releash_Client_V1_FacetDto?
  var facets = Releash_Client_V1_ListFacetSummaryDto()
  var diagnostics = Releash_Client_V1_DiagnosticReport()
  var saving: Set<Field> = []
  @ObservationIgnored private var subscriptions: [UUID] = []
  @ObservationIgnored private var workflowSubscription: UUID?
  @ObservationIgnored private var facetSubscription: UUID?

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

  func selectFacet(_ kind: String, _ path: String, _ model: AppModel) {
    if let id = facetSubscription { model.unsubscribe(id) }
    facet = nil
    facetSubscription = model.subscribe("facet", [kind, path] + target) { [weak self] payload in
      if case .facet(let value) = payload.value { self?.facet = value.hasValue ? value.value : nil }
    }
  }

  func selectFacetKind(_ kind: String?, _ model: AppModel) {
    if let id = facetSubscription { model.unsubscribe(id) }
    facets = .init()
    facetSubscription = nil
    guard let kind else { return }
    facetSubscription = model.subscribe("facets", [kind] + target) { [weak self] payload in
      if case .facets(let value) = payload.value { self?.facets = value }
    }
  }

  func unsubscribe(_ model: AppModel) {
    for id in subscriptions { model.unsubscribe(id) }
    if let id = workflowSubscription { model.unsubscribe(id) }
    if let id = facetSubscription { model.unsubscribe(id) }
    subscriptions = []
    workflowSubscription = nil
    facetSubscription = nil
  }

  func openWorkflow(_ name: String, _ model: AppModel) async {
    await saveSetting(.workflow, model) { client, headers in
      var request = Releash_Client_V1_OpenWorkflowInEditorRequest()
      if let worktree { request.worktreePath = worktree }
      request.name = name
      _ = try await client.openWorkflowInEditor(request: request, headers: headers).result.get()
    }
  }

  func openFacet(_ key: String, _ model: AppModel) async {
    await saveSetting(.facet, model) { client, headers in
      var request = Releash_Client_V1_OpenFacetInEditorRequest()
      if let worktree { request.worktreePath = worktree }
      request.path = key
      _ = try await client.openFacetInEditor(request: request, headers: headers).result.get()
    }
  }

  func openDirectory(_ model: AppModel) async {
    await saveSetting(.directory, model) { client, headers in
      _ = try await client.openWorkflowDirectoryInEditor(request: .init(), headers: headers).result
        .get()
    }
  }
}
