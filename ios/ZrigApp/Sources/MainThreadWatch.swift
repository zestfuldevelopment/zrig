#if DEBUG
    import Foundation
    import os

    /// Says in the system log when the main thread, which draws the screen and
    /// takes every touch, answers nobody for more than two seconds. A thread of
    /// its own keeps watch, so a pause is reported while it lasts, and a stop of
    /// the whole app is told from one of the main thread alone. It changes
    /// nothing and fails nothing: `ios/scripts/sim-test.sh` reads the log after
    /// the UI tests and prints it. Debug builds only.
    enum MainThreadWatch {
        private static let limit = Duration.seconds(2)
        private static let step = 0.25

        static func start() {
            let thread = Thread { watch() }
            thread.name = "main-thread-watch"
            thread.qualityOfService = .userInitiated
            thread.start()
        }

        /// `ios/scripts/ui_record.py` reads these messages.
        private static func watch() {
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
                DispatchQueue.main.async { answer.signal() }
                var next = limit
                var said = false
                while answer.wait(timeout: .now() + step) == .timedOut {
                    tick()
                    // Said again while it lasts, in case the app is closed first.
                    if clock.now - asked > next {
                        if !said { pauses += 1 }
                        said = true
                        say("main silent pause=\(pauses) so_far=\(seconds(clock.now - asked))")
                        next += .seconds(5)
                    }
                }
                tick()
                let took = clock.now - asked
                if said || took > limit {
                    if !said { pauses += 1 }
                    say("main answered pause=\(pauses) after=\(seconds(took))")
                }
                Thread.sleep(forTimeInterval: step)
                tick()
            }
        }

        private static func seconds(_ duration: Duration) -> String {
            let parts = duration.components
            return String(format: "%.1f", Double(parts.seconds) + Double(parts.attoseconds) / 1e18)
        }
    }
#endif
