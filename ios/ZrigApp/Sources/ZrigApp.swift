import SwiftUI
import ZrigKit

@main
struct ZrigApp: App {
    @State private var model = SessionModel(source: ZrigApp.source())

    var body: some Scene {
        WindowGroup {
            SessionScreen(model: model)
                .task { await model.follow() }
        }
    }

    /// No host connection exists yet: it needs the protocol and the host
    /// transport. Debug builds can show labelled sample data instead.
    private static func source() -> (any SessionSource)? {
        #if DEBUG
        let arguments = ProcessInfo.processInfo.arguments
        if arguments.contains("--sample") {
            return SampleSession()
        }
        if arguments.contains("--sample-revoked") {
            return SampleSession(connection: .revoked)
        }
        #endif
        return nil
    }
}
