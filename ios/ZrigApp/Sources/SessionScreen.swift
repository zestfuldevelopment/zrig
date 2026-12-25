import SwiftUI
import UIKit
import ZrigKit

// Everything from the host is drawn with `Text(verbatim:)`: it is data, and is
// never parsed as markup or turned into a control (RIG-REN-002). It goes through
// `Shown` first, so that nothing in it is hidden or turns the text around.

/// Items and requests, merged in the order they were committed.
private enum Entry: Identifiable {
    case item(Item)
    case request(SessionRequest)

    var sequence: UInt64 {
        switch self {
        case .item(let item): item.sequence
        case .request(let request): request.sequence
        }
    }

    // A new revision is a new card, so nothing chosen for the old one carries over.
    var id: String {
        switch self {
        case .item(let item): "item-\(item.id)"
        case .request(let request): "request-\(request.id)-\(request.revision)"
        }
    }
}

struct SessionScreen: View {
    /// More would push the session off the screen. The rest follow as these are
    /// dismissed.
    private static let noticesShown = 2

    @Bindable var model: SessionModel
    /// Each change lets go of the keyboard.
    @State private var released = 0
    /// Whether the keyboard is up.
    @State private var typing = false
    #if DEBUG
        /// For the UI test on sample data: how often Send has run.
        @State private var sendTaps = 0
    #endif

    private var view: Checkpoint { model.view }

    /// Which entries the list holds (ZRIG-125).
    @State private var window = ListWindow()
    /// The tool cards that have been unfolded.
    @State private var unfolded: Set<ItemID> = []
    /// What the person answered or unfolded while it was on screen only because
    /// it was open. It stays when it is open no longer.
    @State private var kept: Set<String> = []
    /// Whether the end of the list is in sight.
    @State private var atEnd = true
    /// For VoiceOver, where reading goes on after more entries were added.
    @AccessibilityFocusState private var voiceOver: String?

    private var timeline: [Entry] {
        (view.state.items.map(Entry.item) + view.state.requests.map(Entry.request))
            .sorted { $0.sequence < $1.sequence }
    }

    /// A line of the list. All are one `ForEach`, so that an entry which moves in
    /// or out of the row stays the same view, with what was chosen and typed on it.
    private enum Line: Identifiable {
        /// `outside` the row, where it is shown only because of what it is.
        case entry(Entry, outside: Bool)
        case leftOut(String)
        /// The button that leads on to newer entries, and the last one before it.
        case later(Int, after: String)

        var id: String {
            switch self {
            case .entry(let entry, _): entry.id
            case .leftOut(let id): id
            case .later: "later"
            }
        }
    }

    private func onScreen(_ entries: [Entry]) -> ListWindow.Shown {
        let open = view.state.itemsAlwaysShown
        return window.shown(entries.map(\.sequence)) { index in
            if kept.contains(entries[index].id) { return true }
            switch entries[index] {
            case .item(let item): return open.contains(item.id)
            case .request(let request): return request.status == .pending
            }
        }
    }

    private func sequences() -> [UInt64] { timeline.map(\.sequence) }

    private func unfoldedSequences() -> [UInt64] {
        view.state.items.filter { unfolded.contains($0.id) }.map(\.sequence)
    }

    private func unfolding(_ item: Item, _ entry: String, outside: Bool) -> Binding<Bool> {
        Binding(
            get: { unfolded.contains(item.id) },
            set: { open in
                if open {
                    // What is about to be read stays where it is.
                    window.hold(sequences())
                    unfolded.insert(item.id)
                    if outside { kept.insert(entry) }
                } else {
                    unfolded.remove(item.id)
                    // The end may be in sight all along, and then nothing else
                    // says that the row can go on.
                    if atEnd { window.reachedEnd(sequences(), keeping: unfoldedSequences()) }
                }
            })
    }

    /// The height the screen has, which the keyboard takes its part of.
    @State private var room: CGFloat = 0
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var heightClass

    /// A phone on its side: little height, and width to spare.
    private var low: Bool { heightClass == .compact }

    /// At the accessibility text sizes the words around the transcript are more
    /// than the screen has room for. Each group of them then keeps at most a share
    /// of it and scrolls, so that none is cut off and the transcript keeps the rest.
    /// With the keyboard up a group takes less still, down to a line, before Send
    /// or Stop is cut. A phone on its side does so at every text size.
    private func share(_ part: CGFloat) -> CGFloat? {
        typeSize.isAccessibilitySize || low ? room * part : nil
    }

    var body: some View {
        VStack(spacing: 0) {
            banner
            ScrollViewReader { scroll in
            ScrollView {
                list(scroll)
                    .padding()
                    // In another history the same request ID can be another question,
                    // so no card keeps what was chosen or typed on it.
                    .id(model.update.history)
            }
            .defaultScrollAnchor(.bottom)
            // Outside the content that another history replaces: inside it, the
            // change would never be seen.
            .onChange(of: model.update.history) {
                window.reset()
                unfolded = []
                kept = []
            }
            // With the box full and the keyboard up there is little room to read in.
            // A drag gives it back, and what was typed stays in the box.
            .scrollDismissesKeyboard(.interactively)
            }
            footer
        }
        .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { room = $0 }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            typing = true
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            typing = false
        }
        #if DEBUG
            .environment(\.recordTyping, model.record)
            // For a failed UI test: whether the screen or the box was built again.
            .onAppear { model.record("screen appears") }
            .onDisappear { model.record("screen goes") }
        #endif
    }

    /// Plain, not lazy: the lazy list stops answering over a tall card and over a
    /// long history. So it holds only what `window` says.
    private func list(_ scroll: ScrollViewProxy) -> some View {
        let entries = timeline
        let shown = onScreen(entries)
        var lines: [Line] = shown.above.map { .entry(entries[$0], outside: true) }
        if !shown.above.isEmpty && shown.earlier > 0 { lines.append(.leftOut("left-out-above")) }
        lines += shown.row.map { .entry(entries[$0], outside: false) }
        if !shown.below.isEmpty && shown.later > 0 { lines.append(.leftOut("left-out-below")) }
        if shown.later > 0 { lines.append(.later(shown.later, after: entries[shown.row.upperBound - 1].id)) }
        lines += shown.below.map { .entry(entries[$0], outside: true) }
        return VStack(alignment: .leading, spacing: 12) {
            if shown.earlier > 0 {
                Button("Show earlier (\(shown.earlier) more)") {
                    let first = entries[shown.row.lowerBound].id
                    window.goEarlier(entries.map(\.sequence))
                    keep(first, at: .top, scroll)
                }
                .frame(maxWidth: .infinity)
                .accessibilityIdentifier("earlier")
            }
            ForEach(lines) { line in
                row(line, scroll)
            }
            ForEach(view.state.unsupported, id: \.first) { unsupported in
                Label {
                    Text(verbatim: "Unsupported event: \(Shown.inline(unsupported.kind.text)) (\(unsupported.count))")
                } icon: {
                    Image(systemName: "questionmark.diamond")
                }
                .font(.footnote)
                .accessibilityIdentifier("unsupported")
            }
            // Whether the reader is at the end. Away from it, what is being read
            // stays while the session goes on.
            Color.clear
                .frame(height: 1)
                .onGeometryChange(
                    for: Bool.self,
                    of: { marker in
                        guard let seen = marker.bounds(of: .scrollView) else { return true }
                        return seen.maxY + 40 >= marker.size.height
                    },
                    action: { inSight in
                        atEnd = inSight
                        if inSight {
                            window.reachedEnd(sequences(), keeping: unfoldedSequences())
                        } else {
                            window.hold(sequences())
                        }
                    })
        }
    }

    @ViewBuilder
    private func row(_ line: Line, _ scroll: ScrollViewProxy) -> some View {
        switch line {
        case .later(let count, let last):
            Button("Show later (\(count) more)") {
                window.goLater(sequences())
                keep(last, at: .bottom, scroll)
            }
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("later")
        case .leftOut:
            Text("Some entries are left out here.")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity)
        case .entry(let entry, let outside):
            Group {
                switch entry {
                case .item(let item):
                    ItemRow(
                        item: item, state: view.state.toolState(item), current: view.isCurrent,
                        unfolded: unfolding(item, entry.id, outside: outside))
                case .request(let request):
                    RequestCard(request: request, view: view) { intent in
                        if outside { kept.insert(entry.id) }
                        model.send(intent)
                    }
                }
            }
            .accessibilityFocused($voiceOver, equals: line.id)
        }
    }

    /// After entries were added on one side, the one that was there stays in place.
    private func keep(_ id: String, at anchor: UnitPoint, _ scroll: ScrollViewProxy) {
        Task { @MainActor in
            scroll.scrollTo(id, anchor: anchor)
            voiceOver = id
        }
    }

    private var banner: some View {
        VStack(spacing: 2) {
            Scrolls(past: share(0.25), spacing: 2) {
                Text(view.connectionLabel)
                    .font(.footnote.weight(.semibold))
                    .accessibilityIdentifier("connection")
                    #if DEBUG
                        // For the UI test: that the app really did attach again.
                        .accessibilityValue("attached \(model.update.attaches), behind \(model.update.behind)")
                    #endif
                if let note = view.lastKnownNote {
                    Text(note)
                        .font(.caption2)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal)
                        .accessibilityIdentifier("last-known")
                }
                if view.canRetry {
                    Button("Try again", action: model.retry)
                        .font(.footnote)
                        .accessibilityIdentifier("retry")
                }
                // The host's own name for what is behind the session, so that a
                // scripted provider is not taken for a real one.
                if let run = view.state.run {
                    Text(verbatim: Shown.inline(run.label.text))
                        .font(.caption2)
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                        .accessibilityIdentifier("provider")
                }
                if let note = view.approverNote {
                    Text(note).font(.caption2).accessibilityIdentifier("approver")
                }
                if view.state.run?.status == .ended {
                    Text("The provider has stopped").font(.caption2)
                    if let detail = view.state.run?.detail {
                        Text(verbatim: Shown.text(detail.text)).font(.caption2)
                    }
                }
                if let provider = view.state.run?.provider, !provider.isTested {
                    Text("This provider version is untested on this host").font(.caption2)
                }
                if model.isSample {
                    SampleNotice(model: model)
                }
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 6)
        .background(view.sync == .live ? Color.green.opacity(0.15) : Color.orange.opacity(0.2))
    }

    /// What became of Stop, why it was refused, and what the person can do.
    @ViewBuilder
    private func interruption(_ stop: InterruptWords) -> some View {
        Text(stop.status)
            .font(.footnote)
            .multilineTextAlignment(.center)
            .accessibilityIdentifier("interrupt-status")
        if let refusal = stop.refusal {
            // Mostly the provider's, but its adapter can refuse as well.
            OutsideWords(heading: "The reason given:", words: refusal)
                .font(.footnote)
                // More would push the session off the screen, except where this scrolls.
                .lineLimit(typeSize.isAccessibilitySize ? nil : 6)
                .accessibilityIdentifier("interrupt-refusal")
        }
        if let wayOut = stop.wayOut {
            Text(wayOut)
                .font(.footnote)
                .multilineTextAlignment(.center)
                .accessibilityIdentifier("interrupt-way-out")
        }
    }

    private var interruptible: TurnID? {
        for case .interrupt(let turn) in view.controls.actions { return turn }
        return nil
    }

    private var footer: some View {
        VStack(spacing: 8) {
            Scrolls(past: share(0.15), spacing: 8) {
                ForEach(model.notices.prefix(Self.noticesShown), id: \.command.id) { notice in
                    NoticeRow(notice: notice) { model.dismiss(notice) }
                }
                if model.notices.count > Self.noticesShown {
                    Text("And \(model.notices.count - Self.noticesShown) more")
                        .font(.caption2)
                        .accessibilityIdentifier("more-notices")
                }
                if model.update.sending {
                    Text(
                        view.isCurrent
                            ? "Waiting for the host to answer your message"
                            : "The host had not answered your message."
                    )
                    .font(.caption2)
                    .accessibilityIdentifier("sending")
                }
                if let problem = model.update.problem {
                    Text(problem.label).font(.footnote).accessibilityIdentifier("problem")
                }
                if let stop = view.interruptWords {
                    interruption(stop)
                }
                if let label = view.submitBlockedLabel {
                    Text(label).font(.caption2).foregroundStyle(.secondary)
                }
            }
            // At the accessibility sizes the box has the whole width, and the
            // buttons go below it, unless the phone is on its side. The box is the
            // same view either way.
            let controls =
                typeSize.isAccessibilitySize && !low
                ? AnyLayout(VStackLayout(spacing: 8)) : AnyLayout(HStackLayout())
            controls {
                // Its share of what there is, so that with the keyboard up there is
                // still a transcript to read, and to drag the keyboard away by.
                MessageBox(text: $model.draft, release: released, tallest: room * 0.3)
                #if DEBUG
                    .onAppear { model.record("box appears") }
                    .onDisappear { model.record("box goes") }
                #endif
                HStack {
                    // On its side at the large text sizes, no transcript is left to
                    // drag the keyboard away by.
                    if low && typing {
                        Button {
                            #if DEBUG
                                model.record("let go")
                            #endif
                            // Whichever field has it, the box or an answer's.
                            UIApplication.shared.sendAction(
                                #selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                        } label: {
                            Image(systemName: "keyboard.chevron.compact.down")
                        }
                        .accessibilityLabel("Hide keyboard")
                        .accessibilityIdentifier("hide-keyboard")
                    }
                    Button("Send") {
                        #if DEBUG
                            sendTaps += 1
                            // For the UI test: a Send that arrives and does nothing.
                            if model.isSample, ProcessInfo.processInfo.arguments.contains("--sample-dead-send") { return }
                        #endif
                        let sending = model.submitDraft()
                        // What was just sent is at the newest end.
                        window.reset()
                        Task {
                            await sending.value
                            // Queued, so make room to read what comes back.
                            if model.draft.isEmpty {
                                #if DEBUG
                                    model.record("let go")
                                #endif
                                released += 1
                            }
                        }
                    }
                    .disabled(!view.allows(.submit) || model.draftIsBlank || model.update.sending)
                    .accessibilityIdentifier("send")
                    #if DEBUG
                        .accessibilityValue(model.isSample ? "tapped \(sendTaps)" : "")
                    #endif
                    Button("Stop", role: .destructive) {
                        if let turn = interruptible { model.send(.interrupt(turn)) }
                    }
                    .disabled(interruptible == nil)
                    .accessibilityIdentifier("interrupt")
                }
                // No word on a button is cut short. On its side the buttons take the
                // width they need and the box has the rest. Where even the whole width
                // is too narrow, their words shrink to fit. They never do for want of
                // height: they keep a whole line, and the words above give way.
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .fixedSize(horizontal: false, vertical: true)
                .layoutPriority(low ? 1 : 0)
            }
        }
        .padding(.horizontal)
        .padding(.vertical, low ? 8 : 16)
    }
}

/// Its views as they are, or, given a height they may not pass, in a scroll view
/// that is as tall as they are up to that height.
private struct Scrolls<Content: View>: View {
    let most: CGFloat?
    let spacing: CGFloat
    let content: Content
    @State private var height: CGFloat = 0
    /// What is kept of the words however short the room is: about a line, to read
    /// and to scroll by.
    @ScaledMetric(relativeTo: .footnote) private var line: CGFloat = 16

    init(past most: CGFloat?, spacing: CGFloat, @ViewBuilder content: () -> Content) {
        self.most = most
        self.spacing = spacing
        self.content = content()
    }

    var body: some View {
        if let most {
            ScrollView {
                VStack(spacing: spacing) { content }
                    .frame(maxWidth: .infinity)
                    .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { height = $0 }
            }
            // Not a set height: where the box and the buttons need the room,
            // these words give it up and scroll.
            .frame(minHeight: min(height, most, line), maxHeight: min(height, most))
            // So that it is seen to have more.
            .scrollIndicatorsFlash(onAppear: true)
        } else {
            content
        }
    }
}

/// What became of a command that did not simply succeed (RIG-CMD-001).
private struct NoticeRow: View {
    let notice: Settled
    let dismiss: () -> Void

    var body: some View {
        HStack(alignment: .top) {
            // Quotes the person's message and the host's reason: data, not markup.
            Text(verbatim: notice.words)
                .font(.footnote.weight(notice.outcome == nil ? .semibold : .regular))
                .frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(notice.outcome == nil ? "notice-unknown" : "notice")
            Button("Dismiss", action: dismiss)
                .font(.footnote)
                .accessibilityIdentifier(notice.outcome == nil ? "dismiss-unknown" : "dismiss")
        }
        // VoiceOver says it when it appears, and not only when it is reached.
        .onAppear { AccessibilityNotification.Announcement(notice.words).post() }
    }
}

/// A view of its own, so that what it holds for the UI test follows the history
/// without the rest of the screen being drawn again.
private struct SampleNotice: View {
    let model: SessionModel

    var body: some View {
        Text("Sample data, not connected to a host")
            .font(.caption2)
            .accessibilityIdentifier("sample-notice")
        #if DEBUG
            .accessibilityValue(
                model.sampleHistory.isEmpty ? "none" : model.sampleHistory.map { "[\($0)]" }.joined())
            .overlay(alignment: .trailing) {
                Color.clear.frame(width: 1, height: 1)
                    .accessibilityElement()
                    .accessibilityIdentifier("busiest")
                    .accessibilityValue(String(format: "%.1f", Silences.shared.busiest))
            }
        #endif
    }
}
