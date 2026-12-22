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

        allow.tap()
        XCTAssertTrue(allow.waitForNonExistence(timeout: 5))
        XCTAssertEqual(options.count, 0)
    }
}
