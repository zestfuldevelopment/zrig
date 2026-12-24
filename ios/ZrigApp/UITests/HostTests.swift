import XCTest

/// Against a real host on this machine: the `demo` example of `zrig-host`, with
/// its scripted provider. Skipped unless the host's address and device key are in
/// the environment, which `ios/scripts/host-test.sh` arranges.
final class HostTests: XCTestCase {
    private static let names = ["ZRIG_PORT", "ZRIG_SESSION", "ZRIG_DEVICE_ID", "ZRIG_DEVICE_KEY"]

    @MainActor
    func testDisconnectReconnectAndAnswer() throws {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipUnless(Self.names.allSatisfy { environment[$0] != nil }, "no host")
        let app = XCUIApplication()
        for name in Self.names { app.launchEnvironment[name] = environment[name] }
        app.launch()

        let connection = app.staticTexts["connection"]
        XCTAssertTrue(connection.waitForExistence(timeout: 15))
        expect(connection, "label == 'Live'")
        XCTAssertFalse(app.staticTexts["sample-notice"].exists)
        // The demo host says that its provider is scripted.
        let provider = app.staticTexts["provider"]
        XCTAssertTrue(provider.waitForExistence(timeout: 10))
        XCTAssertEqual(provider.label, "Scripted provider")
        attach(app, named: "host-connected")

        // A quiet session long enough for the host to give up on a client that
        // does not answer its pings. It has to be the same connection after.
        if let idle = environment["ZRIG_IDLE"].flatMap(TimeInterval.init) {
            Thread.sleep(forTimeInterval: idle)
            XCTAssertEqual(connection.label, "Live")
            let report = connection.value as? String ?? ""
            XCTAssertTrue(report.hasPrefix("attached 1,"), "did not stay connected: \(report)")
        }

        hold()
        mark("attached")
        // Another view of the session may send the message instead.
        let sent = environment["ZRIG_SENT"]
        let message = sent ?? "install"
        if sent == nil {
            let composer = app.descendants(matching: .any)["composer"].firstMatch
            composer.tap()
            composer.typeText(message)
            // All of it, before Send: a tap overtakes letters still on their way.
            expect(composer, "value == 'install'")
            app.buttons["send"].tap()
        }

        // Away during the tool call: the card of `make test` says it is running.
        let cards = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'tool-'"))
        let running = cards.matching(NSPredicate(format: "label CONTAINS 'Running'")).firstMatch
        XCTAssertTrue(running.waitForExistence(timeout: 60), app.debugDescription)
        attach(app, named: "host-tool-running")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10))
        mark("gone")
        Thread.sleep(forTimeInterval: environment["ZRIG_AWAY"].flatMap(Double.init) ?? 3)
        app.activate()

        expect(connection, "value BEGINSWITH 'attached 2,'")
        expect(connection, "label == 'Live'")
        let report = connection.value as? String ?? ""
        // With a slowed host, events arrive while the app is away, and they have
        // to be replayed.
        if environment["ZRIG_EXPECT_MISSED"] != nil {
            XCTAssertFalse(report.hasSuffix("behind 0"), "nothing was missed: \(report)")
        }
        let resumed = XCTAttachment(string: report)
        resumed.name = "host-resume"
        resumed.lifetime = .keepAlways
        add(resumed)

        let allow = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'option-' AND label BEGINSWITH[c] 'allow'")
        ).firstMatch
        XCTAssertTrue(allow.waitForExistence(timeout: 30), app.debugDescription)
        // Each thing once, replayed or not.
        for text in [
            message, "I'll run the tests first.", "The tests are running.", "Half of them are done.",
            "The last ones are running.",
        ] {
            XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == %@", text)).count, 1, text)
        }
        // The command that needs approval has not started running.
        let install = cards.matching(NSPredicate(format: "label CONTAINS 'make install'")).firstMatch
        expect(install, "label CONTAINS 'Waiting for approval'")
        attach(app, named: "host-reconnected")
        mark("back")
        hold()
        allow.tap()

        let decision = app.staticTexts.matching(NSPredicate(format: "identifier BEGINSWITH 'decision-'")).firstMatch
        XCTAssertTrue(decision.waitForExistence(timeout: 15))
        mark("answered")
        let last = app.staticTexts.matching(NSPredicate(format: "label == 'That was the last step.'"))
        XCTAssertTrue(last.firstMatch.waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertEqual(last.count, 1)
        XCTAssertFalse(allow.exists)
        expect(install, "label CONTAINS 'Done'")
        attach(app, named: "host-answered")
        mark("done")
        hold()

        // Another view sends once more, and the phone stops that turn while its
        // request is open.
        if let again = environment["ZRIG_STOP"] {
            XCTAssertTrue(app.staticTexts[again].waitForExistence(timeout: 60), app.debugDescription)
            XCTAssertTrue(allow.waitForExistence(timeout: 60), app.debugDescription)
            mark("stopping")
            hold()
            app.buttons["interrupt"].tap()
            expect(app.staticTexts["interrupt-status"], "exists == true")
            expect(allow, "exists == false")
            attach(app, named: "host-stopped-at-end")
            mark("stopped")
            hold()
        }
    }

    /// Skipped while the host does not let this phone interrupt.
    @MainActor
    func testStopEndsTheTurn() throws {
        let app = try launch()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        composer.tap()
        composer.typeText("stop this")
        expect(composer, "value == 'stop this'")
        app.buttons["send"].tap()
        XCTAssertTrue(app.staticTexts["stop this"].waitForExistence(timeout: 15))
        let stop = app.buttons["interrupt"]
        let offered = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: stop)
        try XCTSkipUnless(
            XCTWaiter.wait(for: [offered], timeout: 5) == .completed, "the host does not let this phone interrupt")
        stop.tap()

        let status = app.staticTexts["interrupt-status"]
        XCTAssertTrue(status.waitForExistence(timeout: 15), app.debugDescription)
        expect(stop, "enabled == false")
        attach(app, named: "host-stopped")
    }

    /// Interrupting while a request is open: it can no longer be answered, the
    /// card says why, and the command it was about does not read as running.
    @MainActor
    func testStopWithARequestOpen() throws {
        let app = try launch()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        composer.tap()
        composer.typeText("ask, then stop")
        expect(composer, "value == 'ask, then stop'")
        app.buttons["send"].tap()
        let allow = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'option-' AND label BEGINSWITH[c] 'allow'")
        ).firstMatch
        XCTAssertTrue(allow.waitForExistence(timeout: 90), app.debugDescription)
        let stop = app.buttons["interrupt"]
        try XCTSkipUnless(stop.isEnabled, "the host does not let this phone interrupt")
        stop.tap()

        expect(app.staticTexts["interrupt-status"], "exists == true")
        expect(allow, "exists == false")
        let why = app.staticTexts.matching(
            NSPredicate(format: "label == 'Withdrawn without an answer: someone asked to stop the turn'"))
        XCTAssertTrue(why.firstMatch.waitForExistence(timeout: 15), app.debugDescription)
        attach(app, named: "host-stopped-with-request")
    }

    /// The app, attached to the host and live. Skips without one.
    @MainActor
    private func launch() throws -> XCUIApplication {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipUnless(Self.names.allSatisfy { environment[$0] != nil }, "no host")
        let app = XCUIApplication()
        for name in Self.names { app.launchEnvironment[name] = environment[name] }
        app.launch()
        let connection = app.staticTexts["connection"]
        XCTAssertTrue(connection.waitForExistence(timeout: 15))
        expect(connection, "label == 'Live'")
        return app
    }

    /// Tells whoever is recording how far the test has got, with an empty file in
    /// `ZRIG_MARKS`.
    private func mark(_ step: String) {
        if let directory = ProcessInfo.processInfo.environment["ZRIG_MARKS"] {
            XCTAssertTrue(FileManager.default.createFile(atPath: "\(directory)/\(step)", contents: nil))
        }
    }

    /// Waits `ZRIG_PAUSE` seconds, so that whoever watches can see the screen.
    private func hold() {
        if let seconds = ProcessInfo.processInfo.environment["ZRIG_PAUSE"].flatMap(Double.init) {
            Thread.sleep(forTimeInterval: seconds)
        }
    }

    @MainActor
    private func expect(_ element: XCUIElement, _ condition: String) {
        let met = XCTNSPredicateExpectation(predicate: NSPredicate(format: condition), object: element)
        XCTAssertEqual(XCTWaiter.wait(for: [met], timeout: 20), .completed, condition)
    }

    @MainActor
    private func attach(_ app: XCUIApplication, named name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
