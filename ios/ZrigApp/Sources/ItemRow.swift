import SwiftUI
import ZrigKit

struct ItemRow: View {
    let item: ConversationItem

    var body: some View {
        switch item {
        case .message(let id, let role, let text):
            VStack(alignment: .leading, spacing: 2) {
                Text(role == .user ? "You" : "Assistant")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(verbatim: text)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("message-\(id)")
        case .tool(let call):
            ToolCard(call: call)
        case .unsupported(let id, let type):
            Label {
                Text(verbatim: "Unsupported event: \(type)")
            } icon: {
                Image(systemName: "questionmark.diamond")
            }
            .font(.footnote)
            .accessibilityIdentifier("unsupported-\(id)")
        }
    }
}

struct ToolCard: View {
    let call: ToolCall

    var body: some View {
        DisclosureGroup {
            VStack(alignment: .leading, spacing: 8) {
                Text(verbatim: call.input)
                if !call.output.isEmpty {
                    Divider()
                    Text(verbatim: call.output)
                }
            }
            .font(.system(.footnote, design: .monospaced))
            .frame(maxWidth: .infinity, alignment: .leading)
        } label: {
            HStack {
                Text(verbatim: call.name).font(.subheadline.weight(.semibold))
                Spacer()
                Text(status).font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(10)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
        .accessibilityIdentifier("tool-\(call.id)")
    }

    private var status: String {
        switch call.status {
        case .running: "Running"
        case .succeeded: "Done"
        case .failed: "Failed"
        case .unresolved: "Unresolved"
        }
    }
}
