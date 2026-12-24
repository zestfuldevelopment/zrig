import SwiftUI
import ZrigKit

/// A question or approval. Its controls are exactly what the host offered, and
/// they are enabled only while this revision can be answered.
struct RequestCard: View {
    let request: SessionRequest
    let view: Checkpoint
    let send: (SessionIntent) -> Void

    @Environment(\.dynamicTypeSize) private var typeSize

    private var enabled: Bool {
        view.allows(.decide(request.id, revision: request.revision))
    }

    /// Open now, as far as anyone here can know.
    private var awaited: Bool { request.status == .pending && view.isCurrent }

    private func decide(_ answer: Answer) {
        send(.decide(request.id, revision: request.revision, digest: request.digest, answer: answer))
    }

    var body: some View {
        // A newer host asks with something that this app does not know. The access may hang on
        // that, so the card does not judge it. Once, because it takes a digest of the whole.
        let incomplete = !request.isUnderstood
        VStack(alignment: .leading, spacing: 8) {
            switch request.ask {
            case .approval(let approval):
                header(awaited ? "Approval needed" : "Approval")
                if incomplete { incompleteNote }
                if let reason = approval.reason {
                    OutsideWords(heading: "The provider's reason:", words: reason)
                        .accessibilityIdentifier("reason-\(request.id)")
                }
                OperationView(operation: approval.operation)
                let refusal = incomplete ? nil : self.refusal(approval)
                if let refusal {
                    alert(refusal).accessibilityIdentifier("refused-\(request.id)")
                }
                // Also where nothing can be allowed, as in the terminal.
                if approval.access == .neverSandboxed && request.status == .pending {
                    Text("This runs outside the sandbox")
                        .font(.footnote.weight(.semibold))
                        .accessibilityIdentifier("outside-\(request.id)")
                }
                // What cannot be allowed because it is new to this app can still be declined.
                let canChoose = refusal == nil || approval.access?.isNew == true
                if canChoose && request.status == .pending && !incomplete {
                    if let warning = view.sandboxWarning {
                        Text(warning)
                            .font(.footnote.weight(.semibold))
                            .accessibilityIdentifier("sandbox-\(request.id)")
                    }
                    // At these sizes the banner that says it scrolls.
                    if typeSize.isAccessibilitySize, let note = view.approverNote {
                        Text(note)
                            .font(.footnote.weight(.semibold))
                            .accessibilityIdentifier("approver-\(request.id)")
                    }
                    options(approval)
                }
            case .question(let questions):
                header("Question")
                if incomplete { incompleteNote }
                if request.status == .pending && !incomplete {
                    QuestionForm(requestID: request.id, questions: questions, enabled: enabled) {
                        decide(.answers($0))
                    }
                } else {
                    ForEach(questions) { Text(verbatim: Shown.text($0.prompt.text)) }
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

    private var incompleteNote: some View {
        let unknown = "This version of zrig does not know all of this request"
        let decide = SessionAction.decide(request.id, revision: request.revision)
        // Not if somebody has answered it, or nobody can any more.
        let elsewhere = view.controls.blocked.contains {
            $0.action == decide && $0.reason == .unsupportedRequest
        }
        return alert(
            elsewhere
                ? "\(unknown), so it cannot be answered here. A newer version can answer it."
                : "\(unknown)."
        )
        .accessibilityIdentifier("incomplete-\(request.id)")
    }

    private func alert(_ words: String) -> some View {
        Label {
            Text(verbatim: words)
        } icon: {
            Image(systemName: "exclamationmark.triangle")
        }
        .font(.footnote.weight(.semibold))
    }

    /// Why nothing here can be allowed, as far as this app can judge it.
    private func refusal(_ approval: Approval) -> String? {
        if approval.access == .expands {
            return "Refused: allowing this would give the provider more access"
        }
        guard let access = approval.access else { return noBasis }
        if access.isNew {
            let unknown = "This version of zrig does not know what allowing this adds to the provider's access"
            // Once somebody has answered, no version can.
            return request.status == .pending
                ? "\(unknown), so it cannot be allowed here. A newer version may be able to allow it."
                : "\(unknown)."
        }
        if request.status == .pending && !approval.staysWithin(view.state.run) {
            return "Cannot be allowed: it was judged under another sandbox state"
        }
        return nil
    }

    /// The host gave no basis. The run's version counts only where the request
    /// is from the run now showing.
    private var noBasis: String {
        let turn = view.state.turns.first { $0.id == request.turn }
        let current = turn.map { $0.run == view.state.run?.id } ?? (request.status == .pending)
        return noBasisRefusal(provider: current ? view.state.run?.provider : nil)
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
            OptionButton(option: option, offered: enabled && approval.offers(option)) {
                decide(.option(option.id))
            }
            .accessibilityIdentifier("option-\(request.id)-\(option.id)")
            // Asked anew, or offering something else: what was read is not this.
            .id([AnyHashable(request.revision), AnyHashable(option)])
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
        // The turn may still be running.
        case .interrupted?: why = "someone asked to stop the turn"
        case .turnEnded?: why = "the turn ended"
        case .provider?: why = "the provider closed it"
        case .runEnded?: why = "the provider run ended"
        case let other?: why = Shown.inline(other.rawValue)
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
                return Shown.inline(option.label.text)
            }
            return Shown.inline(id.text)
        case .answers(let answers):
            return answers.flatMap(\.values).map { Shown.inline($0.text) }.joined(separator: ", ")
        }
    }
}

/// One answer to an approval, and how long it holds. An Allow can be pressed
/// only while the line that says how long is on the screen: a scroll view takes a
/// tap on whatever part of a button shows, and at the large text sizes that can be
/// its name alone. `LineReading` has the rule for a line too tall to be on it whole
/// (RIG-AUTH-003).
private struct OptionButton: View {
    let option: ApprovalOption
    let offered: Bool
    let press: () -> Void
    /// What of that line has been on screen, and whether that is enough.
    @State private var reading = LineReading()
    @State private var readable = false

    var body: some View {
        // What holds back an Allow that could otherwise be pressed.
        let unread = offered && option.effect == .allow && !readable
        let name = Shown.inline(option.label.text)
        Button(action: press) {
            VStack {
                // Why it is off takes the place of its name, so that nothing moves
                // as it comes and goes, which would change what is on screen.
                ZStack {
                    Text(verbatim: name)
                        .opacity(unread ? 0 : 1)
                    if option.effect == .allow {
                        Text("Scroll to read")
                            .lineLimit(1)
                            .minimumScaleFactor(0.5)
                            .opacity(unread ? 1 : 0)
                    }
                }
                Text(option.consequence)
                    .font(.caption2)
                    .onGeometryChange(for: LineReading.Sight.self, of: Self.sight) { readable = reading.look($0) }
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
        .disabled(!offered || (option.effect == .allow && !readable))
        .accessibilityLabel(Text(verbatim: "\(name), \(option.consequence)"))
        .accessibilityHint(unread ? "Scroll to read how long this holds" : "")
    }

    nonisolated private static func sight(_ line: GeometryProxy) -> LineReading.Sight {
        // Without a scroll view around it, nothing of it is out of sight.
        let shown = line.bounds(of: .scrollView)
        return LineReading.Sight(
            height: Double(line.size.height),
            from: shown.map { Double($0.minY) } ?? -.infinity,
            to: shown.map { Double($0.maxY) } ?? .infinity)
    }
}

/// Words from outside, under our heading and behind a bar, so that they do not read as
/// something zrig says, however they are worded. VoiceOver reads the heading first.
struct OutsideWords: View {
    let heading: String
    let words: WireString

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(heading)
                .font(.caption)
                .foregroundStyle(.secondary)
            Text(verbatim: Shown.text(words.text))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 11)
                .overlay(alignment: .leading) {
                    Rectangle().fill(.secondary).frame(width: 3)
                }
        }
        .accessibilityElement(children: .combine)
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
            ForEach(questions) { Text(verbatim: Shown.text($0.prompt.text)) }
            Text("This asks for a secret. Answer it on the host.").font(.footnote)
        } else {
            ForEach(questions) { question in
                Text(verbatim: Shown.text(question.prompt.text))
                ForEach(question.options, id: \.self) { option in
                    Button {
                        toggle(option, in: question)
                    } label: {
                        HStack {
                            Image(systemName: (chosen[question.id] ?? []).contains(option) ? "checkmark.circle.fill" : "circle")
                            Text(verbatim: Shown.inline(option.text))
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
