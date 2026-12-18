import Bonsplit
import SwiftUI

struct NodePane: View {
  @Bindable var model: AppModel
  let path: String
  let nodeID: String
  let focused: Bool
  var tabID: TabID?
  @State private var detail: Releash_Client_V1_WorkspaceNodeDetailDto?
  @State private var subscription: UUID?

  var body: some View {
    Group {
      if let detail {
        if case .command(let command) = detail.content.variant {
          CommandPane(model: model, path: path, detail: detail, command: command)
        } else if case .session(let session) = detail.content.variant {
          if detail.hasErrorReason {
            Text(detail.errorReason).foregroundStyle(.red).textSelection(.enabled)
          } else if session.sessionHandedOver {
            Text("Sessionは後の実行に引き継がれました").foregroundStyle(.secondary)
          } else {
            Text("Sessionを準備しています").foregroundStyle(.secondary)
          }
        } else {
          Text("Nodeの内容がありません").foregroundStyle(.secondary)
        }
      } else {
        ProgressView()
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
      .onAppear {
        if let subscription { model.unsubscribe(subscription) }
        subscription = model.subscribe("node-detail", [path, nodeID]) { payload in
          if case .nodeDetail(let value) = payload.value {
            detail = value.hasValue ? value.value : nil
            if let tabID, value.hasValue,
              case .session(let session) = value.value.content.variant, session.hasSessionID
            {
              let requested = model.panes.requestedSession(tabID, nodeID: nodeID)
              if let tab = model.panes.bindSession(tabID, sessionID: session.sessionID),
                requested
              {
                model.requestSessionOpen(session.sessionID, tab: tab)
              }
            }
          }
        }
      }
      .onDisappear {
        if let subscription { model.unsubscribe(subscription) }
        subscription = nil
      }
  }
}

struct CommandPane: View {
  @Bindable var model: AppModel
  let path: String
  let detail: Releash_Client_V1_WorkspaceNodeDetailDto
  let command: Releash_Client_V1_WorkspaceCommandNodeContentDto
  var attempts: [Releash_Client_V1_WorkspaceNodeAttemptDto] { detail.pastAttempts }
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: UIStyle.padding) {
        HStack(alignment: .top) {
          Text("COMMAND").font(.headline)
          VStack(alignment: .leading) {
            Text(command.displayCommand).font(.system(.body, design: .monospaced))
            Text(command.hasCwd ? command.cwd : "作業ディレクトリは未記録")
            Text(command.hasShell ? command.shell : "shellは未記録")
            if command.hasResult {
              Text("Exit code: \(command.result.exitCode) · \(command.result.duration) ms")
                .accessibilityIdentifier("command-result")
            }
          }.textSelection(.enabled)
          Spacer()
          if detail.capabilities.canRetry {
            Button("Retry") { model.retryNode(path: path, id: detail.id) }
          }
        }
        if detail.hasErrorReason {
          Text(detail.errorReason).foregroundStyle(.red).textSelection(.enabled)
        }
        Text("STDOUT").font(.headline)
        Text(command.result.stdout).font(.system(.body, design: .monospaced)).textSelection(
          .enabled
        ).accessibilityIdentifier("command-stdout")
        Text("STDERR").font(.headline)
        Text(command.result.stderr).font(.system(.body, design: .monospaced)).textSelection(
          .enabled
        ).accessibilityIdentifier("command-stderr")
        if !attempts.isEmpty {
          Text("過去の試行").font(.headline)
          ForEach(attempts, id: \.id) { attempt in
            Button {
              model.openNode(.command, id: attempt.id, title: attempt.title)
            } label: {
              Text(
                "\(Date(timeIntervalSince1970: attempt.updatedAt).formatted()) · \(attempt.errorReason)"
              )
            }
          }
        }
      }.padding(UIStyle.padding).frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}
