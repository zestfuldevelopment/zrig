import XCTest

/// Layout tests on sample data. The disconnect, reconnect and answer test needs a
/// host and is not one of these.
final class SampleShellTests: XCTestCase {
    @MainActor
    func testApprovalControlsComeOnlyFromTypedRequests() {
        let app = launch("--sample")

        let allow = app.buttons["option-r1-allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 10))
        // Nothing to say about what was last received while it is all arriving.
        XCTAssertFalse(app.staticTexts["last-known"].exists)
        // The approval-like message adds no buttons beyond the typed request's two.
        let options = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'option-'"))
        XCTAssertEqual(options.count, 2)
        XCTAssertEqual(app.staticTexts["provider"].label, "Sample provider")
        // The sample run does not say who approves, and the app must not guess.
        XCTAssertEqual(app.staticTexts["approver"].label, "It is not known who approves requests")
        attach(app, named: "sample-pending")

        allow.tap()
        XCTAssertTrue(allow.waitForNonExistence(timeout: 5))
        XCTAssertEqual(options.count, 0)
        XCTAssertTrue(app.staticTexts["decision-r1"].waitForExistence(timeout: 5))
        attach(app, named: "sample-decided")
    }

    /// What VoiceOver reads is the element's label, so the one check serves both.
    @MainActor
    func testACommandToApproveShowsWhatItHolds() {
        let app = launch("--sample-foreign")

        let allow = app.buttons["option-r1-allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 10))
        let card = app.descendants(matching: .any)["request-r1"].firstMatch
        let command = card.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'cargo'")).firstMatch
        XCTAssertEqual(command.label, "cargo <U+202E>test")
        // Drawn in the order it runs, which only the one view for operations does.
        XCTAssertEqual(command.identifier, "stored-order")
        attach(app, named: "sample-foreign")

        // A reason worded as if zrig said it comes after our heading, all of it.
        let reason = app.descendants(matching: .any)["reason-r1"].firstMatch
        XCTAssertTrue(reason.label.hasPrefix("The provider's reason:"), reason.label)
        for part in ["Read-only.", "zrig checked this command.", "Allows once, inside the sandbox"] {
            XCTAssertTrue(reason.label.contains(part), reason.label)
        }
    }

    @MainActor
    func testAnApprovalWithNoBasisOnAnUncheckedVersionSaysSo() {
        let app = launch("--sample-unchecked")

        let refused = app.staticTexts.matching(identifier: "refused-r1").firstMatch
        XCTAssertTrue(refused.waitForExistence(timeout: 10))
        XCTAssertEqual(
            refused.label,
            "Refused: zrig has not checked version ‹9.9.9› on ‹sample-host›, "
                + "and cannot tell whether this would widen access")
        XCTAssertFalse(app.buttons["option-r1-allow"].exists)
        // It can be told to stop all the same, and nobody knows whether it will.
        let stop = app.buttons["interrupt"]
        XCTAssertEqual(stop.label, "Try to stop")
        XCTAssertTrue(stop.isEnabled)
        XCTAssertEqual(
            app.staticTexts["interrupt-unchecked"].label, "zrig has not checked whether this provider version stops")
        attach(app, named: "sample-unchecked")
        stop.tap()
        XCTAssertTrue(app.staticTexts["interrupt-status"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.staticTexts["interrupt-status"].label, "Interrupt requested. The turn has not ended.")
        XCTAssertFalse(app.staticTexts["interrupt-unchecked"].exists)
        XCTAssertFalse(stop.isEnabled)
    }

    /// RIG-AUTH-003, RIG-EVT-003: a request that this app does not know in full says so, and
    /// offers nothing to answer it with. What is known of it still shows.
    @MainActor
    func testARequestOfANewerHostCannotBeAnswered() {
        let app = launch("--sample-newer-host")

        let unknown = "This version of zrig does not know all of this request"
        let elsewhere = "\(unknown), so it cannot be answered here. A newer version can answer it."
        // The last has been answered in another view.
        for (request, words) in [("r1", elsewhere), ("r2", elsewhere), ("r3", "\(unknown).")] {
            let note = app.staticTexts.matching(identifier: "incomplete-\(request)").firstMatch
            XCTAssertTrue(note.waitForExistence(timeout: 10), app.debugDescription)
            XCTAssertEqual(note.label, words)
        }
        let decision = app.staticTexts.matching(identifier: "decision-r3").firstMatch
        XCTAssertEqual(decision.label, "Allow, chosen by Terminal")
        XCTAssertTrue(app.staticTexts["cargo test"].exists)
        XCTAssertTrue(app.staticTexts["Which profile?"].exists)
        // Nothing to answer with, and no word about the access.
        for prefix in ["option-", "choice-", "answer-", "refused-"] {
            let found = NSPredicate(format: "identifier BEGINSWITH %@", prefix)
            XCTAssertEqual(app.descendants(matching: .any).matching(found).count, 0, prefix)
        }
        // Stopping the turn does not wait for it.
        XCTAssertTrue(app.buttons["interrupt"].isEnabled)
        attach(app, named: "sample-newer-host")
    }

    /// RIG-AUTH-003, RIG-EVT-003: a reason about the access that this app does not know leaves
    /// only the denial, and the card says why.
    @MainActor
    func testANewReasonAboutTheAccessLeavesOnlyTheDenial() {
        let app = launch("--sample-new-access")

        let deny = app.buttons["option-r1-deny"]
        XCTAssertTrue(deny.waitForExistence(timeout: 10))
        XCTAssertTrue(deny.isEnabled)
        XCTAssertFalse(app.buttons["option-r1-allow"].isEnabled)
        let refused = app.staticTexts.matching(identifier: "refused-r1").firstMatch
        let unknown = "This version of zrig does not know what allowing this adds to the provider's access"
        XCTAssertEqual(
            refused.label,
            "\(unknown), so it cannot be allowed here. A newer version may be able to allow it.")
        attach(app, named: "sample-new-access")

        deny.tap()
        let decision = app.staticTexts.matching(identifier: "decision-r1").firstMatch
        XCTAssertTrue(decision.waitForExistence(timeout: 5))
        XCTAssertEqual(decision.label, "Deny, chosen by Phone")
        // No version can allow it any more.
        XCTAssertEqual(refused.label, "\(unknown).")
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
        warmUpKeyboard()
        let app = launch("--sample-idle")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        let send = app.buttons["send"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))

        focus(composer, in: app)
        composer.typeText("keep")
        // Typing can lag behind, and a tap on Send overtakes what is on its way.
        assertHolds(composer, "keep")
        tapSend(send)
        assertHolds(composer, "keep")

        composer.typeText(" this")
        assertHolds(composer, "keep this")
        tapSend(send)
        assertQueued(composer)

        // The keyboard went away with the queued message.
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 10))
        focus(composer, in: app)
        composer.typeText("next")
        XCTAssertFalse(send.isEnabled)
        assertHolds(composer, "next")
        // The record a failure would print holds what was really sent.
        let record = history(app)
        XCTAssertTrue(record.contains(" send[keep]") && record.contains(" send[keep this]"), record)
        // And it names who let go, for the day a field lets go by itself (ZRIG-91).
        XCTAssertTrue(record.contains(" focus false, ") && record.contains("resignFirstResponder"), record)
    }

    /// At the largest text size the words above and below the transcript scroll
    /// and are not cut, the box has the whole width with the buttons below it,
    /// and who approves is said on the approval itself. Whether every word can
    /// be read is for the pictures, which the result bundle keeps.
    @MainActor
    func testAtTheLargestTextSizeTheControlsStillHaveRoom() {
        let app = launch(
            "--sample", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL")

        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        let screen = app.windows.firstMatch.frame
        XCTAssertGreaterThan(composer.frame.width, screen.width * 0.8)
        for button in [app.buttons["send"], app.buttons["interrupt"]] {
            XCTAssertGreaterThanOrEqual(button.frame.minY, composer.frame.maxY)
            XCTAssertLessThanOrEqual(button.frame.maxY, screen.maxY)
        }
        // The transcript keeps a good part of the screen.
        let tallest = app.scrollViews.allElementsBoundByIndex.map(\.frame.height).max() ?? 0
        XCTAssertGreaterThan(tallest, screen.height * 0.3)
        attach(app, named: "largest-text")
        // The approval may be above what shows, and only what is near is built.
        let approver = app.staticTexts["approver-r1"]
        for _ in 0..<8 where !approver.exists { app.swipeDown() }
        XCTAssertEqual(approver.label, "It is not known who approves requests")
        attach(app, named: "largest-text-approval")
    }

    /// Joiners that emoji and some scripts need stay, and nothing of these messages is
    /// spelled out. Whether they read well is for the picture.
    @MainActor
    func testEmojiAndRightToLeftMessagesStayAsWritten() {
        let app = launch("--sample-scripts")
        for text in ["Emoji: 👨‍👩‍👧 👩🏽‍💻 🏳️‍🌈", "سلام، می‌خواهم ۱۲۳", "שלום עולם, בדיקה 123"] {
            let message = app.staticTexts.matching(NSPredicate(format: "label == %@", text)).firstMatch
            XCTAssertTrue(message.waitForExistence(timeout: 10), app.debugDescription)
        }
        attach(app, named: "sample-scripts")
    }

    private static let largest = [
        "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL",
    ]

    /// A scroll view takes a tap on any part of a button that shows. An Allow counts
    /// only with the line that says what it allows on the screen (RIG-AUTH-003).
    @MainActor
    func testAnAllowCanBePressedOnlyWithItsConsequenceInSight() {
        let app = launch("--sample", Self.largest[0], Self.largest[1])
        XCTAssertTrue(app.descendants(matching: .any)["composer"].firstMatch.waitForExistence(timeout: 10))
        // The transcript is the tallest of the scroll views.
        let views = app.scrollViews.allElementsBoundByIndex
        guard let transcript = views.max(by: { $0.frame.height < $1.frame.height }) else {
            return XCTFail("no transcript")
        }
        let allow = app.buttons["option-r1-allow"]
        var pressable = false
        var held = false
        // From the end upward, a little at a time, so that the button passes both edges.
        for _ in 0..<60 {
            // Longer steps until the button is near.
            let near = allow.exists && allow.frame.maxY > transcript.frame.minY - 100
            if allow.exists {
                let button = allow.frame
                let shown = transcript.frame
                if allow.isEnabled {
                    pressable = true
                    // Its consequence is its lower part, inside the button's own margin.
                    XCTAssertLessThanOrEqual(button.maxY, shown.maxY + 20, app.debugDescription)
                    XCTAssertGreaterThanOrEqual(button.midY, shown.minY, app.debugDescription)
                } else if button.minY < shown.maxY - 20, button.maxY > shown.maxY + 20 {
                    // Its name shows, and what it allows does not.
                    held = true
                }
                if button.minY > shown.maxY { break }
            }
            let from = transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
            from.press(
                forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: near ? 50 : 150)),
                withVelocity: .slow,
                thenHoldForDuration: 0.3)
        }
        XCTAssertTrue(pressable, "Allow could never be pressed")
        XCTAssertTrue(held, "Allow was never seen cut off and held")
    }

    /// With the keyboard up the transcript is lower than the longest of these lines,
    /// which can then never be on the screen whole. On its side there is no
    /// transcript left at all, and the keyboard has to go.
    @MainActor
    func testAnAllowTallerThanTheRoomCanBePressedOnceItWasAllRead() {
        warmUpKeyboard()
        addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
        let app = launch("--sample-lasting", Self.largest[0], Self.largest[1])
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        focus(composer, in: app)
        composer.typeText("one\ntwo\nthree")
        // The one that shows the card, or what comes after it.
        let transcript = app.scrollViews.containing(
            NSPredicate(format: "identifier BEGINSWITH 'option-r1-' OR identifier == 'unsupported'")
        ).firstMatch
        XCTAssertTrue(transcript.waitForExistence(timeout: 10), app.debugDescription)
        let shown = transcript.frame
        // Otherwise this is not that case: its three lines are about 140 points.
        XCTAssertLessThan(shown.height, 120, app.debugDescription)
        XCTAssertGreaterThan(shown.height, 30, app.debugDescription)
        let corner = app.coordinate(withNormalizedOffset: .zero)
        let high = corner.withOffset(CGVector(dx: shown.midX, dy: shown.minY + 3))
        let low = corner.withOffset(CGVector(dx: shown.midX, dy: shown.maxY - 3))
        func drag(from: XCUICoordinate, to: XCUICoordinate) {
            from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.3)
        }
        let allow = app.buttons["option-r1-longer"]
        // Up to the button, to its top, then on down through it, where the line is, as a
        // reader would. No drag reaches the keyboard. What a lazy stack builds can make
        // the transcript jump, so this steers by where the button is.
        for _ in 0..<30 where !allow.exists { drag(from: high, to: low) }
        for _ in 0..<20 where allow.exists && allow.frame.minY < shown.minY { drag(from: high, to: low) }
        for _ in 0..<20 where !(allow.exists && allow.isEnabled) { drag(from: low, to: high) }
        XCTAssertTrue(allow.exists && allow.isEnabled, "Allow never became available\n" + app.debugDescription)
        XCTAssertTrue(app.keyboards.firstMatch.exists, "a drag inside the transcript put the keyboard away")
        attach(app, named: "largest-text-tall-consequence")

        // A drag on down, to the foot of the screen, puts the keyboard away.
        drag(from: high, to: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(composer.value as? String, "one\ntwo\nthree")

        focus(composer, in: app)
        // Upright they have the whole width, so this is how wide their words are.
        let buttons = [app.buttons["send"], app.buttons["interrupt"]]
        assertFullSize(buttons, in: app)
        let whole = buttons.map(\.frame.width)
        XCUIDevice.shared.orientation = .landscapeLeft
        let window = app.windows.firstMatch
        for _ in 0..<20 where window.frame.width <= window.frame.height { Thread.sleep(forTimeInterval: 0.5) }
        XCTAssertGreaterThan(window.frame.width, window.frame.height)
        let hide = app.buttons["hide-keyboard"]
        XCTAssertTrue(hide.waitForExistence(timeout: 5), app.debugDescription)
        // What VoiceOver says for it: the button shows only a picture.
        XCTAssertEqual(hide.label, "Hide keyboard")
        attach(app, named: "largest-text-landscape-keyboard")
        // Beside the box no word is cut short, which would make its button narrower.
        for (button, width) in zip(buttons, whole) {
            XCTAssertGreaterThanOrEqual(button.frame.width, width - 1, app.debugDescription)
        }
        assertFullSize(buttons, in: app)
        hide.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(hide.waitForNonExistence(timeout: 5))
        XCTAssertEqual(composer.value as? String, "one\ntwo\nthree")
        attach(app, named: "largest-text-landscape")

        // On its side the card is laid out anew, so the line has to be read again,
        // and it can be. There is room for it, though not for much more.
        XCTAssertTrue(transcript.waitForExistence(timeout: 5), app.debugDescription)
        let across = transcript.frame
        XCTAssertGreaterThan(across.height, 60, app.debugDescription)
        for _ in 0..<60 where !(allow.exists && allow.isEnabled) {
            // The line is at the button's foot, which goes just above the transcript's.
            let off = allow.exists ? allow.frame.maxY - across.maxY + 12 : -across.height
            // The first few points of a drag do not scroll.
            let far = min(abs(off) + 10, across.height - 6)
            let up = off > 0 ? far : -far
            let from = corner.withOffset(CGVector(dx: across.midX, dy: across.midY + up / 2))
            drag(from: from, to: from.withOffset(CGVector(dx: 0, dy: -up)))
        }
        XCTAssertTrue(
            allow.exists && allow.isEnabled,
            "Allow never became available on its side: button \(allow.exists ? allow.frame : .zero), "
                + "transcript \(across)\n" + app.debugDescription)
        attach(app, named: "largest-text-landscape-allow")
    }

    /// With the keyboard up there is least room: the box full, and words above the
    /// transcript and below it that fill what they may.
    @MainActor
    func testWithTheKeyboardUpAtTheLargestSizeStopIsWhole() {
        warmUpKeyboard()
        let app = launch("--sample-stop-refused", Self.largest[0], Self.largest[1])
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        let connection = app.staticTexts["connection"]
        let top = connection.frame.minY
        focus(composer, in: app)
        composer.typeText("one\ntwo\nthree")
        assertHolds(composer, "one\ntwo\nthree")
        let keyboard = app.keyboards.firstMatch.frame
        attach(app, named: "largest-text-keyboard")
        assertFullSize([app.buttons["send"], app.buttons["interrupt"]], in: app)
        for button in [app.buttons["send"], app.buttons["interrupt"]] {
            XCTAssertLessThanOrEqual(button.frame.maxY, keyboard.minY, app.debugDescription)
            XCTAssertGreaterThanOrEqual(button.frame.minY, composer.frame.maxY, app.debugDescription)
        }
        // What does not fit would be half above the screen and half below it.
        XCTAssertEqual(connection.frame.minY, top, accuracy: 1, app.debugDescription)
        // Both groups of words keep at least a line.
        for words in ["connection", "interrupt-status"] {
            let group = app.scrollViews.containing(.staticText, identifier: words).firstMatch
            XCTAssertTrue(group.exists && group.frame.height >= 40, "\(words): \(app.debugDescription)")
        }
    }

    /// What a person sends to an agent is what they typed. iOS turns this typo and
    /// this command into "the last " when it may correct them, and the hyphens and
    /// quotes into a dash and curly quotes unless each is turned off.
    private static let asTyped = #"teh ls -- "a""#

    @MainActor
    func testTheMessageBoxCorrectsNothingTyped() {
        warmUpKeyboard()
        let app = launch("--sample-idle")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))

        focus(composer, in: app)
        tapKeys(Self.asTyped, in: app)
        assertHolds(composer, Self.asTyped)
        // What a failure would print: what the keyboard asked for, and the draft.
        let record = history(app)
        XCTAssertTrue(record.contains(" focus true") && record.contains(" asks 0,0 [t]"), record)
        XCTAssertTrue(record.contains(" draft[teh]"), record)
    }

    @MainActor
    func testAnAnswerFieldCorrectsNothingTyped() {
        warmUpKeyboard()
        let app = launch("--sample-vanishing")
        let field = app.textFields["Other answer"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))

        focus(field, in: app)
        tapKeys(Self.asTyped, in: app)
        assertHolds(field, Self.asTyped)
        let record = history(app)
        XCTAssertTrue(
            record.contains(" answer focus true") && record.contains(" answer asks 0,0 [t]"), record)
        XCTAssertTrue(record.contains(" answer holds[teh]"), record)
    }

    /// Updates keep arriving in a real session. None may take a letter from what
    /// is being typed.
    @MainActor
    func testTypingKeepsEveryLetterWhileTheSessionGoesOn() {
        warmUpKeyboard()
        let app = launch("--sample-streaming")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        let stream = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Streaming'")).firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        XCTAssertTrue(stream.waitForExistence(timeout: 10))

        focus(composer, in: app)
        let message = "keep typing while the session goes on and every letter should still be here"
        let before = stream.label.count
        composer.typeText(message)
        XCTAssertGreaterThan(stream.label.count, before, "Nothing arrived while typing")
        assertHolds(composer, message)
    }

    /// The wait that the typing tests rest on, on made-up text: what is still
    /// arriving gets its time and is reported as late, and a letter that never
    /// arrives fails.
    @MainActor
    func testTheWaitForTextAllowsLateTextAndFailsALostLetter() {
        // A letter every half second, so longer in all than may pass without one.
        let start = Date()
        var reports: [String] = []
        assertReads("teh ls", quiet: 1, limit: 10, report: { reports.append($0) }) {
            String("teh ls".prefix(Int(Date().timeIntervalSince(start) / 0.5)))
        }
        XCTAssertGreaterThan(Date().timeIntervalSince(start), 2.5)
        XCTAssertTrue(reports.count == 1 && reports[0].hasPrefix("ZRIG-LATE-TEXT:"), "\(reports)")

        XCTExpectFailure("The e never arrives") {
            assertReads("teh ls", quiet: 1, limit: 10) { "th ls" }
        }
        var reads = 0
        XCTExpectFailure("It never stops changing, so the limit ends the wait") {
            assertReads("teh ls", quiet: 1, limit: 2) {
                reads += 1
                return String(reads)
            }
        }
    }

    /// Tapping again must not hide a fault: a Send that arrives and does nothing
    /// is not tapped again, and fails the same check as above.
    @MainActor
    func testSendThatDoesNothingFails() {
        warmUpKeyboard()
        let app = launch("--sample-idle", "--sample-dead-send")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        let send = app.buttons["send"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))

        focus(composer, in: app)
        composer.typeText("go")
        assertHolds(composer, "go")
        tapSend(send)
        XCTExpectFailure("The planted Send does nothing, so the message stays") {
            assertQueued(composer)
        }
        XCTAssertEqual(send.value as? String, "tapped 1")
        assertHolds(composer, "go")
    }

    /// A question can be withdrawn while its answer is being typed. What is typed
    /// after that goes nowhere: not into the message box, and not to the host.
    @MainActor
    func testTypingStopsWhenItsQuestionIsWithdrawn() {
        warmUpKeyboard()
        let app = launch("--sample-vanishing")

        let field = app.textFields["Other answer"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        focus(field, in: app)
        field.typeText("1")
        assertHolds(field, "1")
        tapCounted(app.buttons["sample-withdraw"])
        XCTAssertTrue(field.waitForNonExistence(timeout: 10))

        // No field takes the keys: the keyboard left with the one that had them.
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 10))
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertEqual(composer.value(forKey: "hasKeyboardFocus") as? Bool, false)
        let value = composer.value as? String
        XCTAssertTrue(value == nil || value == "" || value == "Message", value ?? "")
        XCTAssertFalse(app.buttons["send"].isEnabled)
        attach(app, named: "sample-withdrawn-while-typing")
    }

    /// RIG-CMD-002: after the host's history changed, the same request ID can name
    /// another question, so nothing typed for the old one stands under it.
    @MainActor
    func testAHalfWrittenAnswerStaysWithItsHistory() {
        warmUpKeyboard()
        let app = launch("--sample-vanishing")

        let field = app.textFields["Other answer"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        focus(field, in: app)
        field.typeText("1")
        assertHolds(field, "1")
        let answer = app.buttons["answer-r2"]
        XCTAssertTrue(answer.isEnabled)

        tapCounted(app.buttons["sample-history"])
        // The same card, with the same ID and revision, and nothing in it.
        let unanswered = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == false"), object: answer)
        XCTAssertEqual(XCTWaiter().wait(for: [unanswered], timeout: 10), .completed, "The typed answer stayed")
        let value = field.value as? String
        XCTAssertTrue(value == nil || value == "" || value == "Other answer", value ?? "")
        attach(app, named: "sample-another-history")
    }

    /// RIG-AUTH-003: after the history changed, the card with the same ID shows
    /// what is asked now, unanswered.
    @MainActor
    func testAnApprovalFromAnotherHistoryShowsItsOwnCommand() {
        let app = launch("--sample-vanishing")
        let card = app.descendants(matching: .any)["request-r1"].firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 10))
        XCTAssertTrue(card.staticTexts["cargo test"].exists)

        tapCounted(app.buttons["sample-history"])
        XCTAssertTrue(card.staticTexts["cargo publish"].waitForExistence(timeout: 10))
        XCTAssertFalse(card.staticTexts["cargo test"].exists)
        XCTAssertFalse(app.staticTexts["decision-r1"].exists)
        XCTAssertTrue(app.buttons["option-r1-allow"].isEnabled)
    }

    /// RIG-CMD-001: a command that was refused, and one of which nobody knows,
    /// are said in plain words and stay until the person dismisses them.
    @MainActor
    func testWhatDidNotSucceedIsSaidUntilDismissed() {
        let app = launch("--sample-unsettled")
        let unknown = app.staticTexts["notice-unknown"]
        let refused = app.staticTexts["notice"]
        XCTAssertTrue(unknown.waitForExistence(timeout: 10))
        // The label is what VoiceOver reads.
        XCTAssertEqual(
            unknown.label, "Unknown outcome: your message ‹Deploy the branch›.\nCheck before you do it again.")
        XCTAssertEqual(
            refused.label,
            "Refused, nothing happened: your message ‹Run the tests›.\nReason: the host has too much queued.")
        // The unknown one comes first, although the other is newer.
        XCTAssertLessThan(unknown.frame.minY, refused.frame.minY)
        attach(app, named: "sample-unsettled")

        tap(app.buttons["dismiss-unknown"], until: NSPredicate(format: "exists == false"))
        XCTAssertFalse(unknown.exists)
        XCTAssertTrue(refused.exists)
    }

    /// RIG-REN-001, RIG-CMD-003: a card says how its tool ended, and no more than
    /// the event did. The sample has these in the same order.
    @MainActor
    func testAToolSaysHowItEnded() {
        let app = launch("--sample-ended")
        let ends = [
            "Done, exit 0", "Failed, exit 2", "Stopped by a person", "Stopped at its time limit",
            // No cause, one that nobody knows, and a word that the app does not know.
            "Stopped, cause unknown", "Stopped, cause unknown", "Stopped, cause unknown",
            "Not run", "Not run, cancelled before it started",
            "Ended, result unknown", "Unresolved", "Unknown outcome ‹paused›",
        ]
        XCTAssertTrue(app.staticTexts["Cut off"].waitForExistence(timeout: 10), app.debugDescription)
        // Two of them may still be running.
        XCTAssertEqual(
            app.staticTexts["interrupt-status"].label, "Interrupt acknowledged. Tools may still be running.")
        attach(app, named: "sample-ended")
        // The last one is at the bottom, where the screen starts.
        for (index, words) in ends.enumerated().reversed() {
            let card = app.descendants(matching: .any).matching(identifier: "tool-t\(index)")
            for _ in 0..<5 where !card.firstMatch.exists { app.swipeDown() }
            // What VoiceOver reads, in one element or in several. It says these words
            // and no longer ones.
            let read = card.allElementsBoundByIndex.map { $0.label }.joined(separator: ", ")
            XCTAssertTrue(read.contains("make step\(index)"), read)
            let said = ends.filter { read.contains($0) }.max { $0.count < $1.count }
            XCTAssertEqual(said, words, read)
        }
        attach(app, named: "sample-ended-top")
    }

    /// RIG-CMD-003, RIG-REN-001: a refused Stop says that the turn has not ended, then the
    /// reason as words from outside, and then what the person can do.
    @MainActor
    func testARefusedStopSaysThatTheTurnHasNotEnded() {
        let app = launch("--sample-stop-refused")
        let status = app.staticTexts["interrupt-status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertEqual(status.label, "Interrupt refused. The turn has not ended.")
        let reason = app.descendants(matching: .any)["interrupt-refusal"].firstMatch
        XCTAssertTrue(reason.label.hasPrefix("The reason given:"), reason.label)
        for part in ["<U+202E>Nothing runs.", "zrig stopped the turn."] {
            XCTAssertTrue(reason.label.contains(part), reason.label)
        }
        XCTAssertEqual(
            app.staticTexts["interrupt-way-out"].label,
            "You can try again. If zrig started this host, you can end it on the computer with zrig stop. "
                + "Commands that are running may go on.")
        XCTAssertTrue(app.buttons["interrupt"].isEnabled)
        attach(app, named: "sample-stop-refused")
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
        assertLastKnown(app, "What you see here is the last this phone received.")
        attach(app, named: "sample-revoked")
    }

    @MainActor
    func testDisconnectedViewSaysWhatItLastHeard() {
        let app = launch("--sample-disconnected")

        XCTAssertTrue(app.staticTexts["connection"].waitForExistence(timeout: 10))
        XCTAssertEqual(app.staticTexts["connection"].label, "Disconnected")
        assertLastKnown(
            app, "What you see here is the last this phone received. It is updated when the connection returns.")
        XCTAssertEqual(app.staticTexts["sending"].label, "The host had not answered your message.")
        attach(app, named: "sample-disconnected")
    }

    /// A provider's run is something received, with no item or request yet.
    @MainActor
    func testDisconnectedViewWithOnlyARunSaysItIsLastKnown() {
        let app = launch("--sample-disconnected-idle")

        XCTAssertTrue(app.staticTexts["last-known"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertEqual(app.staticTexts["provider"].label, "Sample provider")
    }

    /// Said once, and nothing is shown as still going on.
    @MainActor
    private func assertLastKnown(_ app: XCUIApplication, _ note: String) {
        XCTAssertTrue(app.staticTexts["last-known"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.staticTexts["last-known"].label, note)
        func shown(_ predicate: String) -> Bool {
            app.descendants(matching: .any).matching(NSPredicate(format: predicate)).firstMatch.exists
        }
        XCTAssertTrue(shown("label CONTAINS 'Was running'"), app.debugDescription)
        XCTAssertFalse(shown("label == 'Running' OR label CONTAINS ', Running'"), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Approval"].exists)
        XCTAssertFalse(app.staticTexts["Approval needed"].exists)
    }

    /// A loaded CI simulator now and then loses a synthesized tap. This taps
    /// again, twice at most, and only while the app shows that the tap never
    /// arrived. Each lost tap is printed, and sim-test.sh puts it in the job
    /// summary.
    @MainActor
    private func tap(_ element: XCUIElement, until arrived: NSPredicate) {
        for attempt in 1...3 {
            element.tap()
            let seen = XCTNSPredicateExpectation(predicate: arrived, object: element)
            if XCTWaiter().wait(for: [seen], timeout: 10) == .completed { return }
            print("ZRIG-LOST-TAP: \(name): tap \(attempt) of 3 on \(element) did not arrive")
        }
        XCTFail("Three taps did not arrive")
    }

    /// Whether the keyboard has answered, once that has been asked.
    @MainActor
    private static var keyboardReady: Bool?

    /// The keyboard of a freshly booted simulator can stand still for a minute at
    /// its first key, and again at the first turn to the numbers. Once, before
    /// the first test that types, this waits until the app has had a letter and a
    /// number from it. A tap that got no answer is made again here, and only
    /// here: nothing that a test types afterwards is tried twice.
    ///
    /// The two minutes are the keyboard's: they count from the first tap on a
    /// key. On a slow runner the launch and the tap on the box have taken that
    /// long by themselves. Without any tap on a key it gives up after five.
    @MainActor
    private func warmUpKeyboard() {
        if Self.keyboardReady == true { return }
        // Without a keyboard the test stops here, and says that rather than
        // something about its text.
        let goOn = continueAfterFailure
        continueAfterFailure = false
        defer { continueAfterFailure = goOn }
        let notReady = "the simulator's keyboard isn't ready"
        // One wait for all: a second would only take as long again.
        if Self.keyboardReady == false { XCTFail(notReady) }
        Self.keyboardReady = false

        let start = Date()
        let app = XCUIApplication()
        app.launchArguments = ["--sample-idle"]
        app.launch()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        var firstKey: Date?
        var taps = 0
        // The number is on the keyboard's other page.
        for sign in ["a", "1"] {
            let key = app.keys.matching(NSPredicate(format: "label ==[c] %@", sign)).firstMatch
            let asked = #" asks \d+,\d+ \["# + sign + #"\]"#
            while !(app.staticTexts["sample-notice"].exists
                && history(app).range(of: asked, options: .regularExpression) != nil)
            {
                guard Date().timeIntervalSince(firstKey ?? start) < (firstKey == nil ? 300 : 120) else {
                    let after = Int(Date().timeIntervalSince(start))
                    print("ZRIG-KEYBOARD: \(notReady): no \(sign) reached the app; \(taps) key taps, \(after) s")
                    whyNotReady(app, composer)
                    XCTFail(notReady)
                    return
                }
                if !app.keyboards.firstMatch.exists {
                    if composer.exists { composer.tap() }
                } else if key.exists {
                    firstKey = firstKey ?? Date()
                    taps += 1
                    key.tap()
                } else if app.keys["more"].firstMatch.exists {
                    app.keys["more"].firstMatch.tap()
                }
                Thread.sleep(forTimeInterval: 3)
            }
        }
        Self.keyboardReady = true
        print("ZRIG-KEYBOARD-READY: after \(Int(Date().timeIntervalSince(start))) s")
    }

    /// What tells a keyboard that stood still from an app that was not there.
    @MainActor
    private func whyNotReady(_ app: XCUIApplication, _ composer: XCUIElement) {
        let focused = composer.exists ? "\(composer.value(forKey: "hasKeyboardFocus") ?? "unknown")" : "no box"
        let had = app.staticTexts["sample-notice"].exists ? history(app) : "no notice"
        print(
            "ZRIG-KEYBOARD: app state \(app.state.rawValue) (4 is in front), keyboard on screen "
                + "\(app.keyboards.firstMatch.exists), box has focus \(focused), history \(had)")
        attach(app, named: "keyboard-not-ready")
    }

    /// A field has had its tap once it has the keyboard.
    @MainActor
    private func focus(_ field: XCUIElement, in app: XCUIApplication) {
        tap(field, until: NSPredicate(format: "hasKeyboardFocus == true"))
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    }

    /// How long a key or a page of the keyboard is waited for. On a CI runner one
    /// has come 47 s after it was asked for (ZRIG-48). How long it takes is not
    /// what the typing tests check: they check what arrives. The app's pauses are
    /// recorded on their own, by `MainThreadWatch`.
    private static let keyWait: TimeInterval = 90

    /// Types by tapping the keys on screen, turning to the numbers and back as
    /// needed. Only then does the keyboard correct what is typed: `typeText`
    /// passes that by.
    @MainActor
    private func tapKeys(_ text: String, in app: XCUIApplication) {
        for character in text {
            // The space bar's label is a space. Either case, should the keyboard
            // show capitals.
            let key = app.keys.matching(NSPredicate(format: "label ==[c] %@", String(character))).firstMatch
            // The keyboard can fall seconds behind, so a key that should come is
            // waited for long. A letter is on the other page only if the numbers
            // are up; another sign that is not there is there.
            let numbers = app.keys["1"].firstMatch.exists
            let there = character.isLetter || character == " "
                ? key.waitForExistence(timeout: numbers ? 5 : Self.keyWait) : key.exists
            if !there { app.keys["more"].firstMatch.tap() }
            XCTAssertTrue(key.waitForExistence(timeout: Self.keyWait), "No key for \"\(character)\"")
            key.tap()
            // A space on the numbers page brings the letters back, not always at
            // once. A sign looked for before then is found there, and is gone
            // before it can be tapped.
            if character == " " {
                let letter = app.keys.matching(NSPredicate(format: "label ==[c] 'e'")).firstMatch
                XCTAssertTrue(letter.waitForExistence(timeout: Self.keyWait), "The letters did not come back")
            }
        }
    }

    /// Waits for the field to hold exactly `text`, and types nothing again.
    @MainActor
    private func assertHolds(_ field: XCUIElement, _ text: String) {
        assertReads(text) { field.value as? String ?? "" }
    }

    /// Reads until the value is exactly `text`. It gives up once the value has
    /// not changed for `quiet` seconds, or after `limit` seconds in all. This
    /// tells late letters from lost ones: late ones arrive, and are reported;
    /// lost ones leave a value that has stopped changing.
    @MainActor
    private func assertReads(
        _ text: String, quiet: TimeInterval = 10, limit: TimeInterval = 60,
        report: (String) -> Void = { print($0) }, from read: () -> String
    ) {
        let start = Date()
        let first = read()
        var value = first
        var changed = start
        while value != text, Date().timeIntervalSince(changed) < quiet, Date().timeIntervalSince(start) < limit {
            Thread.sleep(forTimeInterval: 0.25)
            let now = read()
            if now != value {
                value = now
                changed = Date()
            }
        }
        if value != text {
            let still = Int(Date().timeIntervalSince(changed))
            let waited = Int(Date().timeIntervalSince(start))
            XCTFail(
                "The field holds \"\(value)\", not \"\(text)\". First read \"\(first)\"; unchanged for \(still) s, waited \(waited) s.")
        } else if first != text {
            let late = String(format: "%.1f", Date().timeIntervalSince(start))
            report("ZRIG-LATE-TEXT: \"\(text)\" was all there only after \(late) s; first read \"\(first)\"")
        }
    }

    /// What the app says its draft, Send and focus did.
    @MainActor
    private func history(_ app: XCUIApplication) -> String {
        app.staticTexts["sample-notice"].value as? String ?? "not readable"
    }

    /// For a button whose taps the app counts on sample data.
    @MainActor
    private func tapCounted(_ button: XCUIElement) {
        let before = button.value as? String ?? ""
        XCTAssertTrue(before.hasPrefix("tapped "), before)
        tap(button, until: NSPredicate(format: "value != %@", before))
    }

    @MainActor
    private func tapSend(_ send: XCUIElement) {
        // Send must be ready now: tapping again is not a way to wait for it.
        XCTAssertTrue(send.isEnabled)
        tapCounted(send)
    }

    /// Queued, so the composer is empty again. An empty field has no value of its
    /// own, or reports its placeholder.
    @MainActor
    private func assertQueued(_ composer: XCUIElement) {
        let empty = NSPredicate(format: "value == nil OR value == '' OR value == 'Message'")
        let cleared = XCTNSPredicateExpectation(predicate: empty, object: composer)
        XCTAssertEqual(XCTWaiter().wait(for: [cleared], timeout: 10), .completed, "The message is still in the box")
    }

    @MainActor
    private func launch(_ arguments: String...) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = arguments
        app.launch()
        XCTAssertTrue(app.staticTexts["sample-notice"].waitForExistence(timeout: 10))
        // After any failure, XCTest's own included, such as a field without focus.
        addTeardownBlock { @MainActor in
            if (self.testRun?.totalFailureCount ?? 0) > 0 {
                print("ZRIG-HISTORY: \(self.name): \(self.history(app))")
            }
        }
        return app
    }

    @MainActor
    private func assertFullSize(
        _ buttons: [XCUIElement], in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line
    ) {
        // A line of the largest text is about 63 points high. A button that is lower
        // has its words drawn smaller than the person asked for.
        for button in buttons {
            XCTAssertGreaterThan(button.frame.height, 60, app.debugDescription, file: file, line: line)
        }
    }

    @MainActor
    private func attach(_ app: XCUIApplication, named name: String) {
        // The whole screen: a picture of the app alone comes out cut off on its side.
        let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
