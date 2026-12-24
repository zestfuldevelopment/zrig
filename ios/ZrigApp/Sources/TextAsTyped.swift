import SwiftUI
import UIKit

// What a person sends to an agent is what they typed. SwiftUI has no setting for
// smart quotes and dashes, so the two fields that take such text are UIKit's.
// What iOS may not change is chosen here only (RIG-REN-001).

@MainActor
private protocol Typed: AnyObject {
    var autocorrectionType: UITextAutocorrectionType { get set }
    var autocapitalizationType: UITextAutocapitalizationType { get set }
    var smartQuotesType: UITextSmartQuotesType { get set }
    var smartDashesType: UITextSmartDashesType { get set }
    var smartInsertDeleteType: UITextSmartInsertDeleteType { get set }
}

extension UITextView: Typed {}
extension UITextField: Typed {}

@MainActor
private func keepAsTyped(_ field: some Typed) {
    field.autocorrectionType = .no
    field.autocapitalizationType = .none
    field.smartQuotesType = .no
    field.smartDashesType = .no
    // It adds and removes spaces around what is pasted or cut.
    field.smartInsertDeleteType = .no
}

#if DEBUG
    extension EnvironmentValues {
        /// For a failed UI test on sample data: each change the keyboard asks of
        /// a field, before it is made, the field's focus, and what an answer
        /// field then held. So a lost letter shows on which side it was lost.
        /// The model records what the message box held.
        @Entry var recordTyping: (String) -> Void = { _ in }
    }

    /// What tells why a field let the keyboard go (ZRIG-91): whether it could still
    /// be typed in, whether it was still on screen, and who called. Nothing but the
    /// call stack names the caller.
    @MainActor
    private func whyFocusWasLost(_ field: UIView, enabled: Bool) -> String {
        let callers = Thread.callStackSymbols.dropFirst(2).prefix(24).map { line in
            // "3   UIKitCore   0x… name + 12": the library and the name.
            let parts = line.split(separator: " ")
            let name = parts.dropFirst(3).dropLast(2).joined(separator: " ").prefix(80)
            return "\(parts.dropFirst().first ?? "?") \(name)"
        }
        return "enabled \(enabled), on screen \(field.window != nil), from \(callers.joined(separator: " < "))"
    }
#endif

/// The message box: it grows with its text, and scrolls past eight lines, or past
/// as many as fit in `tallest`.
struct MessageBox: View {
    @Binding var text: String
    /// Each change lets go of the keyboard.
    let release: Int
    let tallest: CGFloat

    var body: some View {
        GrowingText(text: $text, release: release, tallest: tallest)
            .overlay(alignment: .topLeading) {
                if text.isEmpty {
                    Text("Message")
                        .foregroundStyle(Color(.placeholderText))
                        .padding(GrowingText.inset)
                        .allowsHitTesting(false)
                        // The box itself is named for VoiceOver.
                        .accessibilityHidden(true)
                }
            }
            .background(RoundedRectangle(cornerRadius: 6).strokeBorder(Color(.systemGray4)))
    }
}

private struct GrowingText: UIViewRepresentable {
    static let inset: CGFloat = 6

    @Binding var text: String
    let release: Int
    let tallest: CGFloat

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        keepAsTyped(view)
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(
            top: Self.inset, left: Self.inset, bottom: Self.inset, right: Self.inset)
        view.textContainer.lineFragmentPadding = 0
        view.accessibilityLabel = "Message"
        view.accessibilityIdentifier = "composer"
        view.delegate = context.coordinator
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.parent = self
        #if DEBUG
            context.coordinator.record = context.environment.recordTyping
        #endif
        // Only what the app itself changed, such as clearing a queued message.
        if view.text != text { view.text = text }
        if context.coordinator.release != release {
            context.coordinator.release = release
            // Not inside this update: letting go reports the focus back.
            Task { @MainActor in view.resignFirstResponder() }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, let font = uiView.font else { return nil }
        let wanted = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        // Fewer lines at the accessibility sizes, where eight would fill the screen.
        let usual: CGFloat = uiView.traitCollection.preferredContentSizeCategory.isAccessibilityCategory ? 3 : 8
        // Never less than a line, which is what is being typed.
        let lines = max(1, min(usual, ((tallest - 2 * Self.inset) / font.lineHeight).rounded(.down)))
        let most = (font.lineHeight * lines + 2 * Self.inset).rounded(.up)
        uiView.isScrollEnabled = wanted > most
        return CGSize(width: width, height: min(wanted, most))
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: GrowingText
        var release: Int

        init(_ parent: GrowingText) {
            self.parent = parent
            release = parent.release
        }

        func textViewDidChange(_ view: UITextView) { parent.text = view.text }

        #if DEBUG
            var record: (String) -> Void = { _ in }

            func textView(_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String)
                -> Bool
            {
                record("asks \(range.location),\(range.length) [\(text)]")
                return true
            }

            func textViewDidBeginEditing(_ view: UITextView) { record("focus true") }
            func textViewDidEndEditing(_ view: UITextView) {
                record("focus false, \(whyFocusWasLost(view, enabled: view.isEditable))")
            }
        #endif
    }
}

/// A question's field for an answer of one's own.
struct AnswerField: UIViewRepresentable {
    let placeholder: String
    @Binding var text: String

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextField {
        let field = UITextField()
        keepAsTyped(field)
        field.borderStyle = .roundedRect
        field.font = .preferredFont(forTextStyle: .body)
        field.adjustsFontForContentSizeCategory = true
        field.placeholder = placeholder
        field.delegate = context.coordinator
        field.addTarget(context.coordinator, action: #selector(Coordinator.changed), for: .editingChanged)
        // Long text scrolls in the field and does not widen the card.
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateUIView(_ field: UITextField, context: Context) {
        context.coordinator.parent = self
        #if DEBUG
            context.coordinator.record = context.environment.recordTyping
        #endif
        if field.text != text { field.text = text }
        field.isEnabled = context.environment.isEnabled
        field.textColor = context.environment.isEnabled ? .label : .tertiaryLabel
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextField, context: Context) -> CGSize? {
        let size = uiView.intrinsicContentSize
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil }
        return CGSize(width: width ?? size.width, height: size.height)
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: AnswerField

        init(_ parent: AnswerField) { self.parent = parent }

        @objc func changed(_ field: UITextField) {
            parent.text = field.text ?? ""
            #if DEBUG
                record("answer holds[\(parent.text)]")
            #endif
        }

        #if DEBUG
            var record: (String) -> Void = { _ in }

            func textField(
                _ field: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String
            ) -> Bool {
                record("answer asks \(range.location),\(range.length) [\(string)]")
                return true
            }

            func textFieldDidBeginEditing(_ field: UITextField) { record("answer focus true") }
            func textFieldDidEndEditing(_ field: UITextField) {
                record("answer focus false, \(whyFocusWasLost(field, enabled: field.isEnabled))")
            }
        #endif

        func textFieldShouldReturn(_ field: UITextField) -> Bool {
            field.resignFirstResponder()
            return false
        }
    }
}
