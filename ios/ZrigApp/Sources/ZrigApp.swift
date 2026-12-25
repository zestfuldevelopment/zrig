import SwiftUI
import ZrigKit

@main
struct ZrigApp: App {
    @State private var model = ZrigApp.model()
    @Environment(\.scenePhase) private var phase
    #if DEBUG
        private static let vanishing = SampleSession(vanishing: true)
        @State private var withdrawTaps = 0
        @State private var historyTaps = 0
        @State private var growTaps = 0

        /// The long history of `--sample-history-200`, with `-question` for an open
        /// question after it. The tests' buttons act on it.
        private static let long: SampleSession? = {
            for argument in ProcessInfo.processInfo.arguments where argument.hasPrefix("--sample-history-") {
                let parts = argument.dropFirst("--sample-history-".count).split(separator: "-")
                if let size = parts.first.flatMap({ Int($0) }) {
                    return SampleSession(history: size, question: parts.last == "question")
                }
            }
            return nil
        }()

        init() { MainThreadWatch.start() }
    #endif

    var body: some Scene {
        WindowGroup {
            SessionScreen(model: model)
                .task { await model.follow() }
                .onChange(of: phase) { _, phase in
                    #if DEBUG
                        // For a failed UI test: whether the app went inactive.
                        model.record("scene \(phase)")
                    #endif
                    // `inactive` is a passing state, such as a notification pulled down.
                    if phase != .inactive { model.setActive(phase == .active) }
                }
                #if DEBUG
                    // For the UI tests: the question goes away, or comes again in
                    // another history, when a test asks.
                    .overlay(alignment: .topLeading) {
                        if ProcessInfo.processInfo.arguments.contains("--sample-vanishing") {
                            HStack {
                                Button("Withdraw") {
                                    withdrawTaps += 1
                                    Task { await Self.vanishing.withdrawQuestion() }
                                }
                                .accessibilityIdentifier("sample-withdraw")
                                .accessibilityValue("tapped \(withdrawTaps)")
                                Button("New history") {
                                    historyTaps += 1
                                    Task { await Self.vanishing.changeHistory() }
                                }
                                .accessibilityIdentifier("sample-history")
                                .accessibilityValue("tapped \(historyTaps)")
                            }
                        } else if let long = Self.long {
                            HStack {
                                Button("Grow") {
                                    growTaps += 1
                                    Task { await long.grow() }
                                }
                                .accessibilityIdentifier("sample-grow")
                                .accessibilityValue("tapped \(growTaps)")
                                Button("New history") {
                                    historyTaps += 1
                                    Task { await long.changeHistory() }
                                }
                                .accessibilityIdentifier("sample-history")
                                .accessibilityValue("tapped \(historyTaps)")
                            }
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
        if let long { return long }
        // For example --sample-command-words-1024 or --sample-command-unbroken-16384.
        for argument in arguments where argument.hasPrefix("--sample-command-") {
            let parts = argument.dropFirst("--sample-command-".count).split(separator: "-")
            if parts.count == 2, let length = Int(parts[1]) {
                return SampleSession(longCommand: .init(length: length, unbroken: parts[0] == "unbroken"))
            }
        }
        if arguments.contains("--sample-unchecked") {
            return SampleSession(unchecked: true)
        }
        if arguments.contains("--sample-newer-host") {
            return SampleSession(newer: true)
        }
        if arguments.contains("--sample-new-access") {
            return SampleSession(newAccess: true)
        }
        if arguments.contains("--sample-foreign") {
            return SampleSession(foreign: true)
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
        if arguments.contains("--sample-lasting") {
            return SampleSession(lasting: true)
        }
        if arguments.contains("--sample-scripts") {
            return SampleSession(scripts: true)
        }
        if arguments.contains("--sample-stop-refused") {
            return SampleSession(refusing: true)
        }
        if arguments.contains("--sample-ended") {
            return SampleSession(ended: true)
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
