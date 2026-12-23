import XCTest

/// Layout tests on sample data. The disconnect, reconnect and answer test needs a
/// host and is not one of these.
final class SampleShellTests: XCTestCase {
    @MainActor
    func testApprovalControlsComeOnlyFromTypedRequests() {
        let app = launch("--sample")

        let allow = app.buttons["option-r1-allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 10))
        // The approval-like message adds no buttons beyond the typed request's two.
        let options = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'option-'"))
        XCTAssertEqual(options.count, 2)
        // The sample run does not say who approves, and the app must not guess.
        XCTAssertEqual(app.staticTexts["approver"].label, "It is not known who approves requests")
        attach(app, named: "sample-pending")

        allow.tap()
        XCTAssertTrue(allow.waitForNonExistence(timeout: 5))
        XCTAssertEqual(options.count, 0)
        XCTAssertTrue(app.staticTexts["decision-r1"].waitForExistence(timeout: 5))
        attach(app, named: "sample-decided")
    }

    @MainActor
    func testQuestionNeedsAChoiceBeforeItCanBeAnswered() {
        let app = launch("--sample")

        let answer = app.buttons["answer-r2"]
        XCTAssertTrue(answer.waitForExistence(timeout: 10))
        XCTAssertFalse(answer.isEnabled)
        app.buttons["choice-r2-release"].tap()
        XCTAssertTrue(answer.isEnabled)
        answer.tap()
        XCTAssertTrue(app.staticTexts["decision-r2"].waitForExistence(timeout: 5))
    }

    /// Sample data: the message "keep" is not queued, and any other is queued and
    /// never answered.
    @MainActor
    func testTextThatWasNotQueuedStaysInTheComposer() {
        let app = launch("--sample-idle")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        let send = app.buttons["send"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))

        tap(composer, until: NSPredicate(format: "hasKeyboardFocus == true"), on: composer)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        composer.typeText("keep")
        tapSend(send)
        XCTAssertEqual(composer.value as? String, "keep")

        composer.typeText(" this")
        tapSend(send)
        // Queued, so the composer is empty again. An empty field has no value of
        // its own, or reports its placeholder.
        let empty = NSPredicate(format: "value == nil OR value == '' OR value == 'Message'")
        expectation(for: empty, evaluatedWith: composer)
        waitForExpectations(timeout: 10)

        // The keyboard went away with the queued message.
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 10))
        tap(composer, until: NSPredicate(format: "hasKeyboardFocus == true"), on: composer)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        composer.typeText("next")
        XCTAssertFalse(send.isEnabled)
        XCTAssertEqual(composer.value as? String, "next")
    }

    /// A question can be withdrawn while its answer is being typed. What is typed
    /// after that goes nowhere: not into the message box, and not to the host.
    @MainActor
    func testTypingStopsWhenItsQuestionIsWithdrawn() {
        let app = launch("--sample-vanishing")

        let field = app.textFields["Other answer"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        tap(field, until: NSPredicate(format: "hasKeyboardFocus == true"), on: field)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        field.typeText("1")
        XCTAssertEqual(field.value as? String, "1")
        tap(app.buttons["sample-withdraw"], until: NSPredicate(format: "exists == false"), on: field)

        // No field takes the keys: the keyboard left with the one that had them.
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 10))
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertEqual(composer.value(forKey: "hasKeyboardFocus") as? Bool, false)
        let value = composer.value as? String
        XCTAssertTrue(value == nil || value == "" || value == "Message", value ?? "")
        XCTAssertFalse(app.buttons["send"].isEnabled)
        attach(app, named: "sample-withdrawn-while-typing")
    }

    @MainActor
    func testRevokedViewOffersNoActions() {
        let app = launch("--sample-revoked")

        XCTAssertTrue(app.staticTexts["connection"].waitForExistence(timeout: 10))
        XCTAssertEqual(app.staticTexts["connection"].label, "Access revoked")
        XCTAssertFalse(app.buttons["option-r1-allow"].isEnabled)
        XCTAssertFalse(app.buttons["option-r1-deny"].isEnabled)
        XCTAssertFalse(app.buttons["interrupt"].isEnabled)
        XCTAssertFalse(app.buttons["send"].isEnabled)
        // Nothing helps after a revocation.
        XCTAssertFalse(app.buttons["retry"].exists)
        attach(app, named: "sample-revoked")
    }

    /// A loaded CI simulator now and then loses a synthesized tap. This taps
    /// again, but only while the app shows that the last tap had no effect.
    @MainActor
    private func tap(_ element: XCUIElement, until effect: NSPredicate, on observed: XCUIElement) {
        for _ in 1...3 {
            element.tap()
            let seen = XCTNSPredicateExpectation(predicate: effect, object: observed)
            if XCTWaiter().wait(for: [seen], timeout: 10) == .completed { return }
        }
        XCTFail("Three taps had no effect")
    }

    /// Returns once Send has run, which the app counts on sample data.
    @MainActor
    private func tapSend(_ send: XCUIElement) {
        let before = send.value as? String ?? ""
        XCTAssertTrue(before.hasPrefix("tapped "), before)
        tap(send, until: NSPredicate(format: "value != %@", before), on: send)
    }

    @MainActor
    private func launch(_ argument: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = [argument]
        app.launch()
        XCTAssertTrue(app.staticTexts["sample-notice"].waitForExistence(timeout: 10))
        return app
    }

    @MainActor
    private func attach(_ app: XCUIApplication, named name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
