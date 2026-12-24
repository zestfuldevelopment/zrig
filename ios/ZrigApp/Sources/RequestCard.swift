import SwiftUI
import ZrigKit

/// A question or approval. Its controls are exactly what the host offered, and
/// they are enabled only while this revision can be answered.
struct RequestCard: View {
    let request: SessionRequest
    let view: Checkpoint
    let send: (SessionIntent) -> Void

    private var enabled: Bool {
        view.allows(.decide(request.id, revision: request.revision))
    }

    /// Open now, as far as anyone here can know.
    private var awaited: Bool { request.status == .pending && view.isCurrent }

    private func decide(_ answer: Answer) {
        send(.decide(request.id, revision: request.revision, digest: request.digest, answer: answer))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            switch request.ask {
            case .approval(let approval):
                header(awaited ? "Approval needed" : "Approval")
                if let reason = approval.reason {
                    Text(verbatim: reason.text)
                }
                OperationView(operation: approval.operation)
                if let refusal = refusal(approval) {
                    Label(refusal, systemImage: "exclamationmark.triangle")
                        .font(.footnote.weight(.semibold))
                        .accessibilityIdentifier("refused-\(request.id)")
                } else if request.status == .pending {
                    if approval.access == .neverSandboxed {
                        Text("This runs outside the sandbox")
                            .font(.footnote.weight(.semibold))
                            .accessibilityIdentifier("outside-\(request.id)")
                    }
                    if let warning = view.sandboxWarning {
                        Text(warning)
                            .font(.footnote.weight(.semibold))
                            .accessibilityIdentifier("sandbox-\(request.id)")
                    }
                    options(approval)
                }
            case .question(let questions):
                header("Question")
                if request.status == .pending {
                    QuestionForm(requestID: request.id, questions: questions, enabled: enabled) {
                        decide(.answers($0))
                    }
                } else {
                    ForEach(questions) { Text(verbatim: $0.prompt.text) }
                }
            }
            outcome
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(awaited ? .orange : .gray))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("request-\(request.id)")
    }

    /// Why nothing here can be chosen.
    private func refusal(_ approval: Approval) -> String? {
        if approval.access == .expands {
            return "Refused: allowing this would give the provider more access"
        }
        guard let access = approval.access else { return noBasis }
        if !access.isWithin {
            return "Refused: the host cannot say whether this would widen access"
        }
        if request.status == .pending && !approval.staysWithin(view.state.run) {
            return "Cannot be allowed: it was judged under another sandbox state"
        }
        return nil
    }

    /// The host gave no basis. A version that zrig has not checked is named,
    /// being the likely reason, where the request is from the run now showing.
    private var noBasis: String {
        let cannot = "cannot tell whether this would widen access"
        let turn = view.state.turns.first { $0.id == request.turn }
        let current = turn.map { $0.run == view.state.run?.id } ?? (request.status == .pending)
        guard current, let provider = view.state.run?.provider, !provider.isTested else {
            return "Refused: zrig \(cannot)"
        }
        guard let version = provider.version else {
            return "Refused: zrig does not know the provider's version, and \(cannot)"
        }
        return "Refused: zrig has not checked version \(version.text) on \(provider.host.text), and \(cannot)"
    }

    private func header(_ title: String) -> some View {
        Text(title).font(.caption.weight(.semibold))
    }

    @ViewBuilder
    private func options(_ approval: Approval) -> some View {
        if approval.options.isEmpty {
            Text("This cannot be answered from here").font(.footnote)
        }
        ForEach(approval.options) { option in
            Button {
                decide(.option(option.id))
            } label: {
                VStack {
                    Text(verbatim: option.label.text)
                    Text(option.consequence).font(.caption2)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            .disabled(!enabled || !approval.offers(option))
            .accessibilityIdentifier("option-\(request.id)-\(option.id)")
        }
    }

    /// The decision, whether the provider got it, and why a request ended
    /// without one. What the operation then did is on its tool card.
    @ViewBuilder
    private var outcome: some View {
        if let decision = request.decision {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: "\(choice(decision.answer)), chosen by \(view.actorName(decision.by))")
                    .accessibilityIdentifier("decision-\(request.id)")
                if let dispatch = decision.dispatch {
                    Text(dispatch.deliveryLabel(current: view.isCurrent)).foregroundStyle(.secondary)
                }
            }
            .font(.footnote)
        } else if request.status == .withdrawn {
            Text(withdrawn).font(.footnote)
        }
    }

    private var withdrawn: String {
        // The terminal's words for why.
        let why: String
        switch request.reason {
        case .expandsAccess?: return "Refused by the host: it would have widened access, or might have"
        case .notAnswerable?: return "Refused by the host: it could not be answered here"
        case .interrupted?: why = "the turn was interrupted"
        case .turnEnded?: why = "the turn ended"
        case .provider?: why = "the provider closed it"
        case .runEnded?: why = "the provider run ended"
        case let other?: why = other.rawValue
        case nil: why = "no reason given"
        }
        return "Withdrawn without an answer: \(why)"
    }

    private func choice(_ answer: Answer) -> String {
        switch answer {
        case .option(let id):
            if case .approval(let approval) = request.ask,
                let option = approval.options.first(where: { $0.id == id })
            {
                return option.label.text
            }
            return id.text
        case .answers(let answers):
            return answers.flatMap(\.values).map(\.text).joined(separator: ", ")
        }
    }
}

struct QuestionForm: View {
    let requestID: RequestID
    let questions: [Question]
    let enabled: Bool
    let answer: ([QuestionAnswer]) -> Void

    @State private var chosen: [WireString: [WireString]] = [:]
    @State private var typed: [WireString: String] = [:]

    private func values(_ question: Question) -> [WireString] {
        let text = typed[question.id] ?? ""
        let picked = chosen[question.id] ?? []
        if text.isEmpty { return picked }
        return question.multiple ? picked + [WireString(text)] : [WireString(text)]
    }

    var body: some View {
        // Answers are stored in the log, so a secret is never typed here.
        if questions.contains(where: \.secret) {
            ForEach(questions) { Text(verbatim: $0.prompt.text) }
            Text("This asks for a secret. Answer it on the host.").font(.footnote)
        } else {
            ForEach(questions) { question in
                Text(verbatim: question.prompt.text)
                ForEach(question.options, id: \.self) { option in
                    Button {
                        toggle(option, in: question)
                    } label: {
                        HStack {
                            Image(systemName: (chosen[question.id] ?? []).contains(option) ? "checkmark.circle.fill" : "circle")
                            Text(verbatim: option.text)
                        }
                    }
                    .disabled(!enabled)
                    .accessibilityIdentifier("choice-\(requestID)-\(option)")
                }
                if question.freeText {
                    AnswerField(
                        placeholder: "Other answer",
                        text: Binding(
                            get: { typed[question.id] ?? "" },
                            set: { typed[question.id] = $0 })
                    )
                    .disabled(!enabled)
                }
            }
            Button("Answer") {
                answer(questions.map { QuestionAnswer(question: $0.id, values: values($0)) })
            }
            .buttonStyle(.borderedProminent)
            .disabled(!enabled || questions.contains { values($0).isEmpty })
            .accessibilityIdentifier("answer-\(requestID)")
        }
    }

    private func toggle(_ option: WireString, in question: Question) {
        var picked = chosen[question.id] ?? []
        if let index = picked.firstIndex(of: option) {
            picked.remove(at: index)
        } else if question.multiple {
            picked.append(option)
        } else {
            picked = [option]
            typed[question.id] = nil
        }
        chosen[question.id] = picked
    }
}
