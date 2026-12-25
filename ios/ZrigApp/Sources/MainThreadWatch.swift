#if DEBUG
    import Darwin
    import Foundation
    import Observation
    import os

    /// Says in the system log when the main thread, which draws the screen and
    /// takes every touch, answers nobody for more than two seconds. A thread of
    /// its own keeps watch, so a pause is reported while it lasts, and a stop of
    /// the whole app is told from one of the main thread alone. It changes
    /// nothing and fails nothing: `ios/scripts/sim-test.sh` reads the log after
    /// the UI tests and prints it. Debug builds only.
    ///
    /// It also says how much processor time the main thread used while it was
    /// silent. Much of it is our code at work, such as a layout that does not
    /// settle; little is a thread that waits, such as for a slow disk.
    enum MainThreadWatch {
        private static let limit = Duration.seconds(2)
        private static let step = 0.25

        /// Called on the main thread, which is the one that is watched.
        static func start() {
            let main = pthread_mach_thread_np(pthread_self())
            let thread = Thread { watch(main) }
            thread.name = "main-thread-watch"
            thread.qualityOfService = .userInitiated
            thread.start()
        }

        /// `ios/scripts/ui_record.py` reads these messages.
        private static func watch(_ main: mach_port_t) {
            let log = Logger(subsystem: "dev.zestful.zrig.mobile", category: "stall")
            func say(_ message: String) { log.notice("\(message, privacy: .public)") }
            let clock = ContinuousClock()
            say("watching")
            var pauses = 0
            var ran = clock.now

            // The watch itself runs every step. Where it did not, the whole app
            // was stopped, and that is not the main thread's doing.
            func tick() {
                let now = clock.now
                if now - ran > limit { say("app stopped for=\(seconds(now - ran))") }
                ran = now
            }

            while true {
                let answer = DispatchSemaphore(value: 0)
                let asked = clock.now
                let usedBefore = processorTime(main)
                func used() -> Double? {
                    guard let usedBefore, let now = processorTime(main) else { return nil }
                    return now - usedBefore
                }
                func cpu(_ used: Double?) -> String { used.map { String(format: " cpu=%.1f", $0) } ?? "" }
                DispatchQueue.main.async { answer.signal() }
                var next = limit
                var said = false
                while answer.wait(timeout: .now() + step) == .timedOut {
                    tick()
                    // Said again while it lasts, in case the app is closed first.
                    if clock.now - asked > next {
                        if !said { pauses += 1 }
                        said = true
                        say("main silent pause=\(pauses) so_far=\(seconds(clock.now - asked))\(cpu(used()))")
                        next += .seconds(5)
                    }
                }
                tick()
                let took = clock.now - asked
                if said || took > limit {
                    if !said { pauses += 1 }
                    let busy = used()
                    say("main answered pause=\(pauses) after=\(seconds(took))\(cpu(busy))")
                    if let busy { Task { @MainActor in Silences.shared.saw(busy) } }
                }
                Thread.sleep(forTimeInterval: step)
                tick()
            }
        }

        /// The processor time a thread has used, in seconds.
        private static func processorTime(_ thread: mach_port_t) -> Double? {
            var info = thread_basic_info()
            var count = mach_msg_type_number_t(MemoryLayout<thread_basic_info>.size / MemoryLayout<integer_t>.size)
            let result = withUnsafeMutablePointer(to: &info) { info in
                info.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                    thread_info(thread, thread_flavor_t(THREAD_BASIC_INFO), $0, &count)
                }
            }
            guard result == KERN_SUCCESS else { return nil }
            return Double(info.user_time.seconds + info.system_time.seconds)
                + Double(info.user_time.microseconds + info.system_time.microseconds) / 1_000_000
        }

        private static func seconds(_ duration: Duration) -> String {
            let parts = duration.components
            return String(format: "%.1f", Double(parts.seconds) + Double(parts.attoseconds) / 1e18)
        }
    }

    /// For a UI test on sample data: the most processor time the main thread used
    /// in one of its silences.
    @Observable @MainActor
    final class Silences {
        static let shared = Silences()
        private(set) var busiest = 0.0

        func saw(_ processorTime: Double) {
            busiest = max(busiest, processorTime)
        }
    }
#endif
