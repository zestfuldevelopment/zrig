import SwiftUI

extension View {
    /// What a person sends to an agent is what they typed, so iOS is asked not to
    /// correct or capitalize it. Every field of the app that takes such text has
    /// this, and the choice is made here only. It does not stop smart quotes and
    /// dashes (docs/design/mobile.md).
    func textAsTyped() -> some View {
        autocorrectionDisabled()
            .textInputAutocapitalization(.never)
    }
}
