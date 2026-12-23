import SwiftUI
import ZrigKit

struct ItemRow: View {
    let item: Item
    /// Used only for a tool.
    let state: ToolState
    /// Whether this is how things stand. If not, nothing is said to be going on.
    let current: Bool

    var body: some View {
        if item.kind == .tool {
            ToolCard(item: item, state: state, current: current)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: speaker)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(verbatim: item.text.text)
                    .foregroundStyle(item.kind == .reasoning ? .secondary : .primary)
                if let dispatch = item.dispatch, dispatch.status != .acknowledged {
                    Text(dispatch.deliveryLabel(current: current)).font(.caption2)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var speaker: String {
        switch item.kind {
        case .userMessage: "You"
        case .agentMessage: "Assistant"
        case .reasoning: "Reasoning"
        case .notice: "Notice"
        default: item.kind.rawValue
        }
    }
}

/// What a tool does or asks to do, shown exactly.
struct OperationView: View {
    let operation: ToolOperation

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch operation {
            case .command(let command, let directory):
                Text(verbatim: command.text)
                if let directory {
                    Text(verbatim: "in \(directory)").foregroundStyle(.secondary)
                }
            case .fileChange(let changes):
                ForEach(changes, id: \.self) { change in
                    Text(verbatim: "\(change.change) \(change.path)").bold()
                    if let movedTo = change.movedTo {
                        Text(verbatim: "moves to \(movedTo)").bold()
                    }
                    Text(verbatim: change.diff.text)
                }
            case .tool(let name, let input):
                Text(verbatim: name.text).bold()
                Text(verbatim: input.text)
            }
        }
        .font(.system(.footnote, design: .monospaced))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct ToolCard: View {
    let item: Item
    let state: ToolState
    let current: Bool

    var body: some View {
        DisclosureGroup {
            VStack(alignment: .leading, spacing: 8) {
                switch item.operation {
                case .command(_, let directory):
                    // The command itself is on the card already.
                    if let directory {
                        Text(verbatim: "in \(directory)").font(.system(.footnote, design: .monospaced))
                    }
                case let operation?: OperationView(operation: operation)
                case nil: EmptyView()
                }
                if !item.text.text.isEmpty {
                    Divider()
                    Text(verbatim: item.text.text)
                        .font(.system(.footnote, design: .monospaced))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.subheadline.weight(.semibold))
                    // All of it: a shortened command can hide what matters.
                    if case .command(let command, _) = item.operation {
                        Text(verbatim: command.text).font(.system(.footnote, design: .monospaced))
                    }
                }
                Spacer()
                Text(status).font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(10)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
        .accessibilityIdentifier("tool-\(item.id)")
    }

    private var title: String {
        switch item.operation {
        case .command: "Command"
        case .fileChange: "File changes"
        case .tool(let name, _): name.text
        case nil: "Tool"
        }
    }

    private var status: String {
        let status =
            switch state {
            case .running: current ? "Running" : "Was running"
            case .waitingForApproval: current ? "Waiting for approval" : "Was waiting for approval"
            case .waitingForAnswer: current ? "Waiting for an answer" : "Was waiting for an answer"
            case .stillRunningTurnEnded:
                current ? "Still running, turn ended" : "Was still running, turn ended"
            case .ended(.completed): "Done"
            case .ended(.failed): "Failed"
            // Refused before it ran. The request says by whom, if by anyone.
            case .ended(.declined): "Not run"
            case .ended(.unresolved): "Unresolved"
            }
        return item.exitCode.map { "\(status), exit \($0)" } ?? status
    }
}
