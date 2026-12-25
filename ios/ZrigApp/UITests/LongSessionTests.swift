import XCTest

/// Long sessions and long commands (ZRIG-125), on sample data. A list that stops
/// answering shows up as a query that does not return in time.
final class LongSessionTests: XCTestCase {
    /// Measured on GitHub's Macs: a swipe past a long command took 2 to 6 s with
    /// the plain list, and more than 180 s with the lazy one.
    private static let answers: TimeInterval = 30
    private static let largest = [
        "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL",
    ]

    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testASwipePastALongCommandStillAnswers() {
        for command in ["unbroken-1024", "words-1024", "words-16384", "unbroken-16384"] {
            swipePast(["--sample-command-\(command)"], command)
        }
        swipePast(["--sample-command-words-1024"] + Self.largest, "words-1024 at the largest size")
    }

    @MainActor
    func testALongSessionShowsItsNewestEntriesAndWhatIsOpen() {
        let app = launch(["--sample-history-200"])
        XCTAssertTrue(app.staticTexts["Step 199."].exists)
        XCTAssertTrue(app.staticTexts["Step 151."].exists)
        XCTAssertFalse(app.staticTexts["Step 149."].exists)
        XCTAssertEqual(app.buttons["earlier"].label, "Show earlier (150 more)")
        // Older than everything else, and still there.
        let allow = app.buttons["option-r1-allow"]
        XCTAssertTrue(allow.exists)
        XCTAssertTrue(card("make watch", in: app).exists)
        XCTAssertFalse(app.buttons["later"].exists)
        // A plain list builds what is far off the screen too. Built is not seen:
        // nothing can be allowed until its card has been scrolled to.
        XCTAssertFalse(allow.isHittable)
        XCTAssertFalse(allow.isEnabled, "Allow is on although nobody has seen it")
        reach(allow, in: app) { $0.swipeDown(velocity: .fast) }
        wait(for: [expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: allow)], timeout: 10)
    }

    @MainActor
    func testShowingEarlierEntriesKeepsThePlaceAndTheListStaysShort() {
        let app = launch(["--sample-history-2000"])
        let earlier = app.buttons["earlier"]
        // The first message of what is shown.
        var first = 1951
        for _ in 1...4 {
            reach(earlier, in: app) { $0.swipeDown(velocity: .fast) }
            let start = Date()
            earlier.tap()
            XCTAssertTrue(app.staticTexts["Step \(first - 50)."].waitForExistence(timeout: Self.answers))
            print("ZRIG-SIZE: 2000 entries: show earlier \(Date().timeIntervalSince(start)) s")
            XCTAssertTrue(app.staticTexts["Step \(first)."].isHittable, "the place was not kept")
            first -= 50
        }
        XCTAssertEqual(earlier.label, "Show earlier (1,750 more)")
        // No longer than its limit: what is newest has made room.
        XCTAssertFalse(app.staticTexts["Step 1999."].exists)
        XCTAssertEqual(app.buttons["later"].label, "Show later (100 more)")
        XCTAssertTrue(app.buttons["option-r1-allow"].exists)
    }

    @MainActor
    func testNewMessagesTakeNothingAwayFromAReader() {
        let app = launch(["--sample-history-200-growing"])
        card("make step-200", in: app).tap()
        let output = app.staticTexts["Done."]
        XCTAssertTrue(output.waitForExistence(timeout: 10))
        // The sample waits, then adds 120 messages. The row takes 100 of them.
        let later = app.buttons.matching(NSPredicate(format: "label == 'Show later (20 more)'")).firstMatch
        XCTAssertTrue(later.waitForExistence(timeout: 120))
        XCTAssertTrue(app.staticTexts["Step 151."].exists)
        XCTAssertTrue(output.exists)
    }

    @MainActor
    private func swipePast(_ arguments: [String], _ name: String) {
        let app = launch(arguments)
        for swipe in 1...2 {
            let start = Date()
            transcript(app).swipeDown(velocity: .slow)
            XCTAssertTrue(app.staticTexts["sample-notice"].waitForExistence(timeout: Self.answers), name)
            let took = Date().timeIntervalSince(start)
            print("ZRIG-SIZE: \(name): swipe \(swipe) \(took) s")
            XCTAssertLessThan(took, Self.answers, name)
        }
        app.terminate()
    }

    @MainActor
    private func launch(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = arguments
        let start = Date()
        app.launch()
        XCTAssertTrue(app.staticTexts["sample-notice"].waitForExistence(timeout: 90))
        print("ZRIG-SIZE: \(arguments.first ?? ""): open \(Date().timeIntervalSince(start)) s")
        return app
    }

    @MainActor
    private func transcript(_ app: XCUIApplication) -> XCUIElement {
        let scrolling = app.scrollViews.allElementsBoundByIndex
        return scrolling.max { $0.frame.height < $1.frame.height } ?? app
    }

    @MainActor
    private func card(_ command: String, in app: XCUIApplication) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", command)).firstMatch
    }

    @MainActor
    private func reach(_ element: XCUIElement, in app: XCUIApplication, by swipe: (XCUIElement) -> Void) {
        var swipes = 0
        while !element.isHittable, swipes < 30 {
            swipe(transcript(app))
            swipes += 1
        }
        XCTAssertTrue(element.isHittable)
    }
}
