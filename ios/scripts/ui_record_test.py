#!/usr/bin/env python3
"""ui_record.py on made-up logs (RIG-REN-001).

    python3 -I ios/scripts/ui_record_test.py

It needs no Mac.
"""
import importlib.util, json, os, sys, unittest

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location(
    "ui_record", os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_record.py"))
ui_record = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui_record)

TESTS = """\
Test Case '-[ZrigAppUITests.SampleShellTests testTyping]' started.
    t =     0.00s Start Test at 2026-01-02 10:00:00.000
    t =     1.00s Set Up
Test Case '-[ZrigAppUITests.SampleShellTests testTyping]' passed (100.500 seconds).
Test Case '-[ZrigAppUITests.SampleShellTests testEnding]' started.
    t =     0.00s Start Test at 2026-01-02 10:02:00.000
""".splitlines()


def said(at, message, process=7):
    return json.dumps({"timestamp": f"2026-01-02 {at}.000000+0000", "processID": process, "eventMessage": message})


class Report(unittest.TestCase):
    def test_times_and_each_pause_in_its_test(self):
        record = [
            said("10:00:01", "watching"),
            said("10:00:30", "main silent pause=1 so_far=2.0"),
            said("10:00:35", "main silent pause=1 so_far=7.0"),
            said("10:00:52", "main answered pause=1 after=24.0 cpu=21.5"),
            said("10:02:01", "watching", process=8),
            said("10:02:09", "app stopped for=4.0", process=8),
            # The test ended, or the log did, before this one was over.
            said("10:02:20", "main silent pause=1 so_far=2.0", process=8),
            '{"count":6,"finished":1}',
        ]
        self.assertEqual(ui_record.report(TESTS, record), [
            "ZRIG-TIME: testTyping passed after 100 s",
            "ZRIG-TIME: testEnding did not end",
            "ZRIG-STALL: testTyping: main thread silent for 24.0 s (processor 21.5 s), from 10:00:28",
            "ZRIG-STALL: testEnding: whole app stopped for 4.0 s, from 10:02:05",
            "ZRIG-STALL: testEnding: main thread silent, and not heard from again for 2.0 s, from 10:02:18",
            "ZRIG-STALL: 2 launches watched, 3 pauses over 2 s, the longest 24.0 s",
        ])

    def test_a_loss_of_focus_that_no_release_explains_is_said_and_kept(self):
        def history(name, *entries):
            record = "".join(f"[{number} {entry}]" for number, entry in enumerate(entries))
            return f"ZRIG-HISTORY: -[ZrigAppUITests.SampleShellTests {name}]: {record}"

        caller = "focus false, enabled true, on screen true, from UIKitCore -[UITextView resignFirstResponder]"
        lines = [
            history("testReleased", "focus true", "send[a]", "let go", "update 2", caller),
            history("testLost", "focus true", "draft[a]", caller, "send[a]"),
            # A release explains one loss, and not a later one.
            history("testLostLater", "focus true", "let go", caller, "answer focus true", "answer " + caller),
            history("testNeverFocused", "screen appears"),
        ]
        self.assertEqual(
            [(name, count) for name, count, _ in ui_record.lost_focus(lines)],
            [("testLost", 1), ("testLostLater", 1)])
        self.assertEqual(
            ui_record.report(lines, [said("10:00:01", "watching")])[0],
            "ZRIG-FOCUS: testLost failed, and its record holds 1 loss(es) of focus that no release explains")

    def test_no_pause_is_said_only_of_a_watched_app(self):
        self.assertEqual(
            ui_record.report([], [said("10:00:01", "watching")]),
            ["ZRIG-STALL: 1 launches watched, 0 pauses over 2 s"])
        self.assertEqual(
            ui_record.report([], []),
            ["ZRIG-STALL: no record: no launch of the app is in the simulator's log"])


if __name__ == "__main__":
    unittest.main()
