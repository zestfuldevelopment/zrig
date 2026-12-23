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

        composer.tap()
        composer.typeText("keep")
        send.tap()
        XCTAssertEqual(composer.value as? String, "keep")

        composer.typeText(" this")
        send.tap()
        // Queued, so the composer is empty again. An empty field has no value of
        // its own, or reports its placeholder.
        let empty = NSPredicate(format: "value == nil OR value == '' OR value == 'Message'")
        expectation(for: empty, evaluatedWith: composer)
        waitForExpectations(timeout: 5)

        composer.typeText("next")
        XCTAssertFalse(send.isEnabled)
        XCTAssertEqual(composer.value as? String, "next")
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
