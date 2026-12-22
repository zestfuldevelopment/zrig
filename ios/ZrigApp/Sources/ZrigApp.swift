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
        if ProcessInfo.processInfo.arguments.contains("--sample") {
            return SampleSession()
        }
        #endif
        return nil
    }
}
