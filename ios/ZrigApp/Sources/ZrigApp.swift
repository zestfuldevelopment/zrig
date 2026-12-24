import SwiftUI
import ZrigKit

@main
struct ZrigApp: App {
    @State private var model = ZrigApp.model()
    @Environment(\.scenePhase) private var phase
    #if DEBUG
        private static let vanishing = SampleSession(vanishing: true)
        @State private var withdrawTaps = 0
    #endif

    var body: some Scene {
        WindowGroup {
            SessionScreen(model: model)
                .task { await model.follow() }
                #if DEBUG
                    // Throwaway for ZRIG-48: says so if the main thread stopped, and,
                    // by a clock off that thread, whether the whole app did.
                    .task {
                        await Task.detached {
                            var last = ContinuousClock.now
                            while !Task.isCancelled {
                                try? await Task.sleep(for: .milliseconds(500))
                                let gap = ContinuousClock.now - last
                                if gap > .milliseconds(1500) { await model.record("process stalled \(gap)") }
                                last = .now
                            }
                        }.value
                    }
                    .task {
                        var last = ContinuousClock.now
                        while !Task.isCancelled {
                            try? await Task.sleep(for: .milliseconds(500))
                            let gap = ContinuousClock.now - last
                            if gap > .milliseconds(1500) { model.record("main stalled \(gap)") }
                            last = .now
                        }
                    }
                #endif
                .onChange(of: phase) { _, phase in
                    #if DEBUG
                        // For a failed UI test: whether the app went inactive.
                        model.record("scene \(phase)")
                    #endif
                    // `inactive` is a passing state, such as a notification pulled down.
                    if phase != .inactive { model.setActive(phase == .active) }
                }
                #if DEBUG
                    // For the UI test: the question goes away when it asks.
                    .overlay(alignment: .topLeading) {
                        if ProcessInfo.processInfo.arguments.contains("--sample-vanishing") {
                            Button("Withdraw") {
                                withdrawTaps += 1
                                Task { await Self.vanishing.withdrawQuestion() }
                            }
                            .accessibilityIdentifier("sample-withdraw")
                            .accessibilityValue("tapped \(withdrawTaps)")
                        }
                    }
                #endif
        }
    }

    private static func model() -> SessionModel {
        let source = source()
        #if DEBUG
        return SessionModel(source: source, isSample: source is SampleSession)
        #else
        return SessionModel(source: source)
        #endif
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
        if arguments.contains("--sample-idle") {
            return SampleSession(idle: true)
        }
        if arguments.contains("--sample-vanishing") {
            return vanishing
        }
        if arguments.contains("--sample-streaming") {
            return SampleSession(streaming: true)
        }
        if arguments.contains("--sample-unsettled") {
            return SampleSession(unsettled: true)
        }
        if arguments.contains("--sample-disconnected-idle") {
            return SampleSession(idle: true, disconnected: true)
        }
        if arguments.contains("--sample-disconnected") {
            return SampleSession(disconnected: true)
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
