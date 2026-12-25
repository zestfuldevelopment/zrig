import XCTest

/// Long sessions and long commands (ZRIG-125), on sample data.
///
/// A layout that does not settle keeps the main thread at work. A runner's slow
/// disk only makes it wait, sometimes for most of a minute. So an app that is
/// slow to answer is waited for, and what fails a test is the processor time the
/// main thread used in one silence, which the app's watch measures.
final class LongSessionTests: XCTestCase {
    /// In seconds of processor time. The lazy list took more than 90.
    private static let busy = 20.0
    /// By the clock, for an app that has stopped altogether.
    private static let standstill: TimeInterval = 240
    private static let largest = [
        "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL",
    ]

    override func setUp() {
        // What XCTest reports while the app is silent is expected, and is not to
        // end the test.
        continueAfterFailure = true
    }

    @MainActor
    func testASwipePastALongCommandStillAnswers() {
        for command in ["unbroken-1024", "words-1024", "words-16384", "unbroken-16384"] {
            // One that fails is enough, and each may take minutes to do so.
            guard swipePast(["--sample-command-\(command)"], command) else { return }
        }
        _ = swipePast(["--sample-command-words-1024"] + Self.largest, "words-1024 at the largest size")
    }

    @MainActor
    func testALongSessionShowsItsNewestEntriesAndWhatIsOpen() {
        let app = launch(["--sample-history-200"])
        XCTAssertTrue(answers(app.staticTexts["Step 199."]))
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
        // Answered, it is open no longer, and its card still says what was chosen.
        allow.tap()
        XCTAssertTrue(app.staticTexts["decision-r1"].waitForExistence(timeout: 30), "the answered request left")
        // So does a tool that ends while somebody reads it.
        card("make watch", in: app).tap()
        app.buttons["sample-grow"].tap()
        let later = app.buttons.matching(NSPredicate(format: "label == 'Show later (20 more)'")).firstMatch
        XCTAssertTrue(answers(later))
        XCTAssertTrue(app.staticTexts["Watched."].exists, "the tool that ended left")
        assertNotBusy(app, "200 entries")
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
            XCTAssertTrue(answers(app.staticTexts["Step \(first - 50)."]))
            print("ZRIG-SIZE: 2000 entries: show earlier \(Date().timeIntervalSince(start)) s")
            XCTAssertTrue(app.staticTexts["Step \(first)."].isHittable, "the place was not kept")
            first -= 50
        }
        XCTAssertEqual(earlier.label, "Show earlier (1,750 more)")
        // No longer than its limit: what is newest has made room.
        XCTAssertFalse(app.staticTexts["Step 1999."].exists)
        XCTAssertEqual(app.buttons["later"].label, "Show later (100 more)")
        XCTAssertTrue(app.buttons["option-r1-allow"].exists)
        // Another history starts at its newest entries again.
        app.buttons["sample-history"].tap()
        let again = app.buttons.matching(NSPredicate(format: "label == 'Show earlier (1,950 more)'")).firstMatch
        XCTAssertTrue(answers(again), "the place in the old history was kept")
        assertNotBusy(app, "2,000 entries")
    }

    @MainActor
    func testNewMessagesTakeNothingAwayFromAReader() {
        let app = launch(["--sample-history-200"])
        card("make step-200", in: app).tap()
        let output = app.staticTexts["Done."]
        XCTAssertTrue(output.waitForExistence(timeout: 10))
        // Of 120 new messages the row takes 100.
        app.buttons["sample-grow"].tap()
        let later = app.buttons.matching(NSPredicate(format: "label == 'Show later (20 more)'")).firstMatch
        XCTAssertTrue(later.waitForExistence(timeout: 120))
        XCTAssertTrue(app.staticTexts["Step 151."].exists)
        XCTAssertTrue(output.exists)
    }

    @MainActor
    func testFoldingACardAgainLetsTheNewestBeFollowed() {
        let app = launch(["--sample-history-200"])
        let step = card("make step-200", in: app)
        step.tap()
        let output = app.staticTexts["Done."]
        XCTAssertTrue(output.waitForExistence(timeout: 10))
        step.tap()
        XCTAssertTrue(output.waitForNonExistence(timeout: 10))
        app.buttons["sample-grow"].tap()
        XCTAssertTrue(answers(app.staticTexts["New 120."]), "the newest are not followed")
        XCTAssertFalse(app.buttons["later"].exists)
    }

    @MainActor
    func testAHalfGivenAnswerStaysWhileItsCardMoves() {
        let app = launch(["--sample-history-200-question"])
        let answer = app.buttons["answer-r2"]
        app.buttons["choice-r2-release"].tap()
        XCTAssertTrue(answer.isEnabled)
        // Three steps back the question is newer than the row, and still there.
        let earlier = app.buttons["earlier"]
        for first in [103, 53, 3] {
            reach(earlier, in: app) { $0.swipeDown(velocity: .fast) }
            earlier.tap()
            XCTAssertTrue(answers(app.staticTexts["Step \(first)."]))
        }
        XCTAssertTrue(app.buttons["later"].exists)
        XCTAssertTrue(answer.isEnabled, "what was chosen is gone")
    }

    @MainActor
    private func swipePast(_ arguments: [String], _ name: String) -> Bool {
        let app = launch(arguments)
        for swipe in 1...2 {
            let start = Date()
            patiently { transcript(app).swipeDown(velocity: .slow) }
            guard assertNotBusy(app, name) else { return false }
            print("ZRIG-SIZE: \(name): swipe \(swipe) \(Date().timeIntervalSince(start)) s")
        }
        app.terminate()
        return true
    }

    /// While the app is silent XCTest gives up on a query and reports that. Here
    /// that is no failure: what follows says whether the app answered, and what
    /// kept it.
    @MainActor
    private func patiently<R>(_ work: () -> R) -> R {
        let options = XCTExpectedFailure.Options()
        options.isStrict = false
        options.issueMatcher = { issue in
            ["Failed to get matching snapshot", "main thread busy", "Timed out while"]
                .contains { issue.compactDescription.contains($0) }
        }
        return XCTExpectFailure("The app is silent", options: options, failingBlock: work)
    }

    /// Waits for `element`, which is to exist, until the standstill limit.
    @MainActor
    private func answers(_ element: XCUIElement) -> Bool {
        let end = Date().addingTimeInterval(Self.standstill)
        return patiently {
            var found = false
            repeat { found = element.waitForExistence(timeout: 10) } while !found && Date() < end
            return found
        }
    }

    @MainActor
    @discardableResult
    private func assertNotBusy(_ app: XCUIApplication, _ name: String) -> Bool {
        let measure = app.descendants(matching: .any)["busiest"].firstMatch
        guard answers(measure) else {
            XCTFail("\(name): no answer at all")
            return false
        }
        // The watch hands the app its number just after the silence ends.
        Thread.sleep(forTimeInterval: 1)
        let used = patiently { (measure.value as? String).flatMap(Double.init) }
        print("ZRIG-CPU: \(name): \(used.map { "\($0)" } ?? "unread") s")
        XCTAssertLessThan(
            used ?? .infinity, Self.busy, "\(name): the main thread's processor time in one silence")
        return (used ?? .infinity) < Self.busy
    }

    @MainActor
    private func launch(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = arguments
        let start = Date()
        app.launch()
        XCTAssertTrue(answers(app.staticTexts["sample-notice"]), "\(arguments): did not open")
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
