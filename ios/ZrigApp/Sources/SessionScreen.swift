import SwiftUI
import ZrigKit

// Everything from the host is drawn with `Text(verbatim:)`: it is data, and is
// never parsed as markup or turned into a control (RIG-REN-002).

struct SessionScreen: View {
    let model: SessionModel
    @State private var draft = ""

    private var state: SessionViewState { model.state }

    var body: some View {
        VStack(spacing: 0) {
            banner
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(state.items) { item in
                        ItemRow(item: item)
                    }
                    ForEach(state.requests) { request in
                        RequestCard(request: request, state: state, send: model.send)
                    }
                }
                .padding()
            }
            .defaultScrollAnchor(.bottom)
            footer
        }
    }

    private var banner: some View {
        VStack(spacing: 2) {
            Text(connectionLabel)
                .font(.footnote.weight(.semibold))
                .accessibilityIdentifier("connection")
            if model.isSample {
                Text("Sample data, not connected to a host")
                    .font(.caption2)
                    .accessibilityIdentifier("sample-notice")
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 6)
        .background(state.connection == .live ? Color.green.opacity(0.15) : Color.orange.opacity(0.2))
    }

    private var connectionLabel: String {
        switch state.connection {
        case .disconnected: "Disconnected"
        case .connecting: "Connecting"
        case .catchingUp: "Catching up"
        case .live: "Live"
        case .revoked: "Access revoked"
        case .failed(let reason): "Failed: \(reason)"
        }
    }

    private var footer: some View {
        VStack(spacing: 8) {
            if let interrupt = state.interrupt {
                Text(interruptLabel(interrupt))
                    .font(.footnote)
                    .accessibilityIdentifier("interrupt-status")
            }
            HStack {
                TextField("Message", text: $draft, axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("composer")
                Button("Send") {
                    model.send(.submit(text: draft))
                    draft = ""
                }
                .disabled(!state.allows(.submit) || draft.isEmpty)
                .accessibilityIdentifier("send")
                Button("Stop", role: .destructive) {
                    model.send(.interrupt)
                }
                .disabled(!state.allows(.interrupt))
                .accessibilityIdentifier("interrupt")
            }
        }
        .padding()
    }

    private func interruptLabel(_ status: InterruptStatus) -> String {
        switch status {
        case .requested: "Interrupt requested"
        case .acknowledged: "Interrupt acknowledged"
        case .unresolved: "Interrupt unresolved"
        }
    }
}
