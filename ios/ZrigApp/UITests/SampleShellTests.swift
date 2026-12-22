import XCTest

/// Layout smoke test on sample data. The disconnect, reconnect and answer test
/// needs a host and is not this one.
final class SampleShellTests: XCTestCase {
    @MainActor
    func testApprovalControlsComeOnlyFromTypedRequests() {
        let app = XCUIApplication()
        app.launchArguments = ["--sample"]
        app.launch()

        XCTAssertTrue(app.staticTexts["sample-notice"].waitForExistence(timeout: 10))
        let allow = app.buttons["option-r1-allow"]
        XCTAssertTrue(allow.exists)
        // The approval-like message adds no buttons beyond the typed request's two.
        let options = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'option-'"))
        XCTAssertEqual(options.count, 2)
        attach(app, named: "sample-pending-approval")

        allow.tap()
        XCTAssertTrue(allow.waitForNonExistence(timeout: 5))
        XCTAssertEqual(options.count, 0)
    }

    @MainActor
    func testRevokedViewOffersNoActions() {
        let app = XCUIApplication()
        app.launchArguments = ["--sample-revoked"]
        app.launch()

        XCTAssertTrue(app.staticTexts["connection"].waitForExistence(timeout: 10))
        XCTAssertEqual(app.staticTexts["connection"].label, "Access revoked")
        XCTAssertFalse(app.buttons["option-r1-allow"].isEnabled)
        XCTAssertFalse(app.buttons["option-r1-deny"].isEnabled)
        XCTAssertFalse(app.buttons["interrupt"].isEnabled)
        XCTAssertFalse(app.buttons["send"].isEnabled)
        attach(app, named: "sample-revoked")
    }

    @MainActor
    private func attach(_ app: XCUIApplication, named name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
