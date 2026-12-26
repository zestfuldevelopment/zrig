import SwiftUI
import ZrigKit

struct ItemRow: View {
    let item: Item
    /// Used only for a tool.
    let state: ToolState
    /// Whether this is how things stand. If not, nothing is said to be going on.
    let current: Bool
    /// Whether a tool's card is unfolded.
    @Binding var unfolded: Bool

    var body: some View {
        if item.kind == .tool {
            ToolCard(item: item, state: state, current: current, unfolded: $unfolded)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: speaker)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(verbatim: Shown.text(item.text.text))
                    .foregroundStyle(item.kind == .reasoning ? .secondary : .primary)
                if let label = item.cutLabel {
                    Text(verbatim: label).font(.caption2)
                }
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
        case .notice, .limit: "Notice"
        default: Shown.inline(item.kind.rawValue)
        }
    }
}

/// A part of an operation, already spelled out by `Shown.exact`, drawn in the
/// order it runs.
private struct OperationText: View {
    let shown: String

    init(_ shown: String) { self.shown = shown }

    var body: some View {
        Text(verbatim: Shown.inStoredOrder(shown))
            // What VoiceOver reads is without the marks that order the drawing.
            .accessibilityLabel(Text(verbatim: shown))
            // So that a test notices a card that draws an operation some other way.
            .accessibilityIdentifier("stored-order")
    }
}

/// What a tool does or asks to do, shown exactly: nothing is left out, what
/// would not show is spelled out, and it reads in the order it runs.
struct OperationView: View {
    let operation: ToolOperation

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch operation {
            case .command(let command, let directory):
                OperationText(Shown.exact(command.text))
                if let directory {
                    OperationText("in \(Shown.exact(directory.text))").foregroundStyle(.secondary)
                }
            case .fileChange(let changes):
                ForEach(changes, id: \.self) { change in
                    OperationText("\(Shown.exact(change.change.text)) \(Shown.exact(change.path.text))").bold()
                    if let movedTo = change.movedTo {
                        OperationText("moves to \(Shown.exact(movedTo.text))").bold()
                    }
                    OperationText(Shown.exact(change.diff.text))
                }
            case .tool(let name, let input):
                OperationText(Shown.exact(name.text)).bold()
                OperationText(Shown.exact(input.text))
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
    @Binding var unfolded: Bool

    var body: some View {
        DisclosureGroup(isExpanded: $unfolded) {
            VStack(alignment: .leading, spacing: 8) {
                switch item.operation {
                case .command(_, let directory):
                    // The command itself is on the card already.
                    if let directory {
                        OperationText("in \(Shown.exact(directory.text))").font(.system(.footnote, design: .monospaced))
                    }
                case let operation?: OperationView(operation: operation)
                case nil: EmptyView()
                }
                if !item.text.text.isEmpty {
                    Divider()
                    Text(verbatim: Shown.text(item.text.text))
                        .font(.system(.footnote, design: .monospaced))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                // Beside the title, or under it if there is no room. Only these two
                // count: a long command leaves room beside the title.
                ViewThatFits(in: .horizontal) {
                    HStack {
                        titleText
                        Spacer()
                        statusText
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        titleText
                        statusText
                    }
                }
                // All of it: a shortened command can hide what matters.
                if case .command(let command, _) = item.operation {
                    OperationText(Shown.exact(command.text)).font(.system(.footnote, design: .monospaced))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // This is the label of a button, which would centre the lines of a long text.
            .multilineTextAlignment(.leading)
        }
        .padding(10)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
        .accessibilityIdentifier("tool-\(item.id)")
    }

    private var titleText: some View { OperationText(title).font(.subheadline.weight(.semibold)) }

    private var statusText: some View {
        Text(verbatim: status).font(.caption).foregroundStyle(.secondary)
    }

    private var title: String {
        switch item.operation {
        case .command: "Command"
        case .fileChange: "File changes"
        case .tool(let name, _): Shown.exact(name.text)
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
            case .ended: item.endLabel ?? ""
            }
        return item.exitCode.map { "\(status), exit \($0)" } ?? status
    }
}
