// Diagnostic for ZRIG-48, never merged: a text field with none of the app's code.
import SwiftUI

@main
struct BareApp: App {
    var body: some Scene {
        WindowGroup { Bare() }
    }
}

private struct Bare: View {
    @State private var text = ""

    var body: some View {
        TextField("Bare", text: $text)
            .textFieldStyle(.roundedBorder)
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .padding()
    }
}
