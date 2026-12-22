import SwiftUI
import ZrigKit

/// A question or approval. Its buttons are exactly the options the host offered,
/// and they are enabled only while the projection allows that revision.
struct RequestCard: View {
    let request: PendingRequest
    let state: SessionViewState
    let send: (SessionIntent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(request.kind == .approval ? "Approval needed" : "Question")
                .font(.caption.weight(.semibold))
            Text(verbatim: request.prompt)
            if !request.scope.isEmpty {
                Text(verbatim: request.scope)
                    .font(.system(.footnote, design: .monospaced))
            }
            ForEach(request.options) { option in
                Button {
                    send(.decide(requestID: request.id, revision: request.revision, optionID: option.id))
                } label: {
                    Text(verbatim: option.label).frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .disabled(!state.allows(.decide(requestID: request.id, revision: request.revision)))
                .accessibilityIdentifier("option-\(request.id)-\(option.id)")
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(.orange))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("request-\(request.id)")
    }
}
