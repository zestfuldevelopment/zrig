import XCTest

/// The phone's side of M0's linked run (RIG-SES-001, RIG-REN-001, RIG-EVT-002,
/// RIG-CMD-002, RIG-CMD-003, RIG-AUTH-002). ios/scripts/linked-run.py runs it
/// against `zrig-demo linked`; without that it is skipped.
///
/// It judges little. At each point it writes down what the screen says, takes a
/// picture, and leaves a file named after the point. A file `go-<point>` from the
/// driver starts the next step.
final class LinkedRunTests: XCTestCase {
    private static let names = ["ZRIG_PORT", "ZRIG_SESSION", "ZRIG_DEVICE_ID", "ZRIG_DEVICE_KEY"]

    @MainActor
    func testPassA() throws {
        let app = try start()
        let connection = app.staticTexts["connection"]
        expect(connection, "label == 'Live'")
        seen(app, "A1")

        wait(for: "go-A2")
        send(app, "one")
        expect(card(app, "Running"), "exists == true")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10))
        mark("A2-gone")
        wait(for: "go-A2-back", seconds: 180)
        app.activate()
        expect(connection, "label == 'Live'")
        let deny = option(app, "deny")
        expect(deny, "exists == true")
        seen(app, "A2")

        mark("A3-ready")
        wait(for: "go-A3")
        // The terminal answers, and the card closes here too. Nothing is tapped:
        // a card that goes while XCUITest looks at it fails the test.
        decisions(app, 1)
        expect(deny, "exists == false")
        seen(app, "A3")

        wait(for: "go-A4")
        send(app, "two")
        type(app, "8080")
        mark("A4-ready")
        wait(for: "go-A4-now")
        // The host is paused: this answer and the terminal's both wait there,
        // and it takes one of them.
        tapIfThere(app.buttons["Answer"])
        mark("A4-tapped")
        decisions(app, 2)
        seen(app, "A4")

        wait(for: "go-A5")
        send(app, "three")
        expect(card(app, "Running"), "exists == true")
        tapIfThere(app.buttons["interrupt"])
        expect(app.staticTexts["interrupt-status"], "label BEGINSWITH 'Interrupt acknowledged'")
        seen(app, "A5")

        wait(for: "go-A6")
        expect(connection, "label == 'Access revoked'")
        seen(app, "A6")
        wait(for: "go-A6-end", seconds: 180)
        seen(app, "A6-later")
        app.terminate()
        app.launch()
        expect(connection, "label == 'Access revoked'")
        seen(app, "A6-again")
    }

    @MainActor
    func testPassB() throws {
        let app = try start()
        let connection = app.staticTexts["connection"]
        expect(connection, "label == 'Live'")
        seen(app, "B1")

        send(app, "one")
        expect(card(app, "Running"), "exists == true")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10))
        // Past the approval, so that the card comes by replay.
        Thread.sleep(forTimeInterval: 30)
        app.activate()
        expect(connection, "label == 'Live'")
        let allow = option(app, "allow")
        expect(allow, "exists == true")
        seen(app, "B2")

        tapIfThere(allow)
        decisions(app, 1)
        turnOver(app)
        seen(app, "B3")

        send(app, "two")
        type(app, "8080")
        tapIfThere(app.buttons["Answer"])
        decisions(app, 2)
        turnOver(app)
        seen(app, "B4")

        send(app, "three")
        expect(card(app, "Running"), "exists == true")
        tapIfThere(app.buttons["interrupt"])
        expect(app.staticTexts["interrupt-status"], "label BEGINSWITH 'Interrupt acknowledged'")
        seen(app, "B5")

        mark("B6-ready")
        wait(for: "go-B6")
        expect(connection, "label == 'Access revoked'")
        seen(app, "B6")
    }

    @MainActor
    private func start() throws -> XCUIApplication {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipUnless(
            Self.names.allSatisfy { environment[$0] != nil } && environment["ZRIG_LINKED"] != nil, "no host")
        let app = XCUIApplication()
        for name in Self.names { app.launchEnvironment[name] = environment[name] }
        app.launch()
        return app
    }

    private var marks: String { ProcessInfo.processInfo.environment["ZRIG_LINKED"] ?? "" }

    private func mark(_ name: String) {
        XCTAssertTrue(FileManager.default.createFile(atPath: "\(marks)/\(name)", contents: nil))
    }

    private func wait(for name: String, seconds: TimeInterval = 120) {
        let end = Date().addingTimeInterval(seconds)
        while !FileManager.default.fileExists(atPath: "\(marks)/\(name)") {
            guard Date() < end else { return XCTFail("no \(name) from the terminal's side") }
            Thread.sleep(forTimeInterval: 0.05)
        }
    }

    @MainActor
    private func expect(_ element: XCUIElement, _ condition: String) {
        let met = XCTNSPredicateExpectation(predicate: NSPredicate(format: condition), object: element)
        XCTAssertEqual(XCTWaiter.wait(for: [met], timeout: 60), .completed, "\(condition): \(element)")
    }

    @MainActor
    private func elements(_ app: XCUIApplication, _ prefix: String) -> XCUIElementQuery {
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", prefix))
    }

    @MainActor
    private func card(_ app: XCUIApplication, _ status: String) -> XCUIElement {
        elements(app, "tool-").matching(NSPredicate(format: "label CONTAINS %@", status)).firstMatch
    }

    @MainActor
    private func option(_ app: XCUIApplication, _ word: String) -> XCUIElement {
        app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'option-' AND label BEGINSWITH[c] %@", word)
        ).firstMatch
    }

    @MainActor
    private func send(_ app: XCUIApplication, _ text: String) {
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        enter(text, into: composer)
        // Send waits for the turn before to be over.
        let button = app.buttons["send"]
        expect(button, "enabled == true")
        button.tap()
    }

    @MainActor
    private func type(_ app: XCUIApplication, _ text: String) {
        let field = app.textFields["Other answer"]
        expect(field, "exists == true")
        enter(text, into: field)
    }

    /// Nothing is sent before the field holds what was typed.
    @MainActor
    private func enter(_ text: String, into field: XCUIElement) {
        field.tap()
        expect(field, "hasKeyboardFocus == true")
        field.typeText(text)
        expect(field, "value == '\(text)'")
    }

    /// The other side may have answered first, and then there is nothing to tap.
    @MainActor
    private func tapIfThere(_ element: XCUIElement) {
        if element.exists && element.isEnabled {
            element.tap()
        } else {
            print("ZRIG-SEEN: gone before the tap: \(element)")
        }
    }

    @MainActor
    private func decisions(_ app: XCUIApplication, _ count: Int) {
        let query = app.staticTexts.matching(NSPredicate(format: "identifier BEGINSWITH 'decision-'"))
        let end = Date().addingTimeInterval(60)
        while query.count < count && Date() < end { Thread.sleep(forTimeInterval: 0.2) }
        XCTAssertEqual(query.count, count, "answers shown")
    }

    @MainActor
    private func turnOver(_ app: XCUIApplication) {
        expect(app.staticTexts["Busy with the current turn"], "exists == false")
    }

    @MainActor
    private func seen(_ app: XCUIApplication, _ point: String) {
        for name in ["connection", "last-known", "interrupt-status", "sending", "problem", "notice", "notice-unknown"] {
            let text = app.staticTexts[name]
            if text.exists { print("ZRIG-SEEN \(point): \(name): \(text.label)") }
        }
        for prefix in ["tool-", "decision-"] {
            for element in elements(app, prefix).allElementsBoundByIndex {
                print("ZRIG-SEEN \(point): \(element.identifier): \(element.label)")
            }
        }
        for name in ["send", "interrupt"] where app.buttons[name].exists {
            print("ZRIG-SEEN \(point): button \(name) enabled: \(app.buttons[name].isEnabled)")
        }
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = point
        picture.lifetime = .keepAlways
        add(picture)
        mark(point)
    }
}
