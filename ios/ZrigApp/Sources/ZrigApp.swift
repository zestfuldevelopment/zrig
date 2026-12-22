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

    /// Debug builds take a test host's address and device key from the launch
    /// environment, or show labelled sample data. There is no pairing yet, so a
    /// release build has no way to reach a host.
    private static func source() -> (any SessionSource)? {
        #if DEBUG
        let arguments = ProcessInfo.processInfo.arguments
        if arguments.contains("--sample") {
            return SampleSession()
        }
        if arguments.contains("--sample-revoked") {
            return SampleSession(revoked: true)
        }
        let environment = ProcessInfo.processInfo.environment
        if let port = environment["ZRIG_PORT"].flatMap(UInt16.init),
            let session = environment["ZRIG_SESSION"].flatMap(SessionID.init),
            let credential = DeviceCredential(
                port: port, deviceID: environment["ZRIG_DEVICE_ID"] ?? "",
                keyHex: environment["ZRIG_DEVICE_KEY"] ?? "")
        {
            return SessionClient(session: session, credential: credential)
        }
        #endif
        return nil
    }
}
