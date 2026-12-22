import SwiftUI
import ZrigKit

struct ItemRow: View {
    let item: Item

    var body: some View {
        if item.kind == .tool {
            ToolCard(item: item)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: speaker)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(verbatim: item.text.text)
                    .foregroundStyle(item.kind == .reasoning ? .secondary : .primary)
                if let dispatch = item.dispatch, dispatch.status != .acknowledged {
                    Text(dispatch.deliveryLabel).font(.caption2)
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

    var body: some View {
        DisclosureGroup {
            VStack(alignment: .leading, spacing: 8) {
                if let operation = item.operation {
                    OperationView(operation: operation)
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
                Text(title).font(.subheadline.weight(.semibold))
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
            switch item.outcome {
            case nil: "Running"
            case .completed: "Done"
            case .failed: "Failed"
            case .declined: "Declined"
            case .unresolved: "Unresolved"
            }
        return item.exitCode.map { "\(status), exit \($0)" } ?? status
    }
}
