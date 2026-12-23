import XCTest

/// Against a real host on this machine. Skipped unless the host's address and
/// device key are in the environment, which `ios/scripts/host-test.sh` arranges.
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
        attach(app, named: "host-connected")

        // A quiet session long enough for the host to give up on a client that
        // does not answer its pings. It has to be the same connection after.
        if let idle = environment["ZRIG_IDLE"].flatMap(TimeInterval.init) {
            Thread.sleep(forTimeInterval: idle)
            XCTAssertEqual(connection.label, "Live")
            let report = connection.value as? String ?? ""
            XCTAssertTrue(report.hasPrefix("attached 1,"), "did not stay connected: \(report)")
        }

        let composer = app.descendants(matching: .any)["composer"].firstMatch
        composer.tap()
        composer.typeText("install")
        app.buttons["send"].tap()

        // Away during the tool call: its card is up, and it has not finished.
        let tool = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'tool-'"))
            .firstMatch
        XCTAssertTrue(tool.waitForExistence(timeout: 15))
        attach(app, named: "host-tool-running")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10))
        Thread.sleep(forTimeInterval: 3)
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

        let yes = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'option-' AND identifier ENDSWITH '-yes'")
        ).firstMatch
        XCTAssertTrue(yes.waitForExistence(timeout: 15))
        // Each thing once, replayed or not.
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == 'install'")).count, 1)
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == 'Stand-in request. Nothing is run.'")).count, 1)
        attach(app, named: "host-reconnected")

        // The tool's output arrives in pieces, so one replayed twice would show.
        tool.tap()
        let output = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'compiling'"))
        XCTAssertTrue(output.firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(output.count, 1)
        XCTAssertEqual(
            output.firstMatch.label.trimmingCharacters(in: .whitespacesAndNewlines), "compiling\nlinking")
        attach(app, named: "host-tool-output")
        yes.tap()

        let decision = app.staticTexts.matching(NSPredicate(format: "identifier BEGINSWITH 'decision-'")).firstMatch
        XCTAssertTrue(decision.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Installed."].waitForExistence(timeout: 15))
        XCTAssertFalse(yes.exists)
        attach(app, named: "host-answered")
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
