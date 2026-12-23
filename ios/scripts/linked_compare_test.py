#!/usr/bin/env python3
"""linked_compare.py on made-up records and screens (RIG-CMD-002, RIG-AUTH-002).

    python3 -I ios/scripts/linked_compare_test.py

It needs no Mac. The records are in the host's form and the views' lines in
theirs, with nothing from a real run.
"""
import contextlib, importlib.util, io, os, shutil, signal, subprocess, sys, tempfile, unittest

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location(
    "linked_compare", os.path.join(os.path.dirname(os.path.abspath(__file__)), "linked_compare.py"))
linked_compare = importlib.util.module_from_spec(spec)
spec.loader.exec_module(linked_compare)

RECORD_A = '''Session s1.

From the session's log:
  approval req-1: answered "allow" by the terminal
  question req-2: answered "8080" by the phone
  question req-3: answered "yes" by the terminal
  turn 1: Completed
  turn 2: Completed
  turn 3: Interrupted, interrupted by the phone (Some(Acknowledged))
  turn 4: Completed
  event 12: a command of the phone turned down, already_decided
  event 30: a command of the terminal turned down, already_decided
  event 40: the phone revoked
The scripted provider counts 1 start(s) and 8 message(s), answer(s) or interrupt(s).
'''
SEEN_A = [
    "ZRIG-SEEN A1: connection: Live",
    "ZRIG-SEEN A2: connection: Live",
    "ZRIG-SEEN A3: decision-req-1: allow, chosen by This computer",
    "ZRIG-SEEN A4: decision-req-2: 8080, chosen by Phone",
    "ZRIG-SEEN A5: interrupt-status: Interrupt acknowledged; the turn was interrupted",
    "ZRIG-SEEN A6: connection: Access revoked",
    "ZRIG-SEEN A6: tool-t1: make test completed",
    "ZRIG-SEEN A6: decision-req-2: 8080, chosen by Phone",
    "ZRIG-SEEN A6: button send enabled: false",
    "ZRIG-SEEN A6: button interrupt enabled: false",
    "ZRIG-SEEN A6-later: connection: Access revoked",
    "ZRIG-SEEN A6-later: tool-t1: make test completed",
    "ZRIG-SEEN A6-later: decision-req-2: 8080, chosen by Phone",
    "ZRIG-SEEN A6-later: button send enabled: false",
    "ZRIG-SEEN A6-later: button interrupt enabled: false",
    "ZRIG-SEEN A6-again: connection: Access revoked",
    "ZRIG-SEEN A6-again: button send enabled: false",
    "ZRIG-SEEN A6-again: button interrupt enabled: false",
]
SCREENS_A = {
    "A1": "zrig \u00b7 connected \u00b7 idle",
    "A2": "approval request:",
    "A6": "! the phone is revoked",
    "A3": "zrig \u00b7 connected \u00b7 idle \u00b7 cursor 20 \u00b7 s1\napproval request:\n  answered by you:\n  (allow once)\n  \u2502 allow\n  the provider has not confirmed it\ntool [running] command\n  \u2502 make install",
    "A4": "zrig \u00b7 connected \u00b7 idle \u00b7 cursor 35 \u00b7 s1\n  answered by \u2039Phone\u203a:\n  \u2502 8080\n  the provider got it\n",
    "A5": "! Interrupt acknowledged; the turn was interrupted.",
    "A6-end": "  answered by you:\n  \u2502 yes\n",
}
RECORD_B = '''From the session's log:
  approval req-1: answered "allow" by the phone
  question req-2: answered "8080" by the phone
  turn 3: Interrupted, interrupted by the phone (Some(Acknowledged))
  event 30: the phone revoked
The scripted provider counts 1 start(s) and 6 message(s), answer(s) or interrupt(s).
'''
SEEN_B = [
    "ZRIG-SEEN B1: connection: Live",
    "ZRIG-SEEN B2: connection: Live",
    "ZRIG-SEEN B3: decision-req-1: allow, chosen by Phone",
    "ZRIG-SEEN B4: decision-req-2: 8080, chosen by Phone",
    "ZRIG-SEEN B5: interrupt-status: Interrupt acknowledged",
    "ZRIG-SEEN B6: connection: Access revoked",
    "ZRIG-SEEN B6: button send enabled: false",
    "ZRIG-SEEN B6: button interrupt enabled: false",
]

def run(which, record, seen, screens):
    with contextlib.redirect_stdout(io.StringIO()):
        return linked_compare.compare(which, record, seen, screens)


def changed(text, old, new):
    assert old in text, old
    return text.replace(old, new)


def changed_line(lines, start, old, new):
    """The lines, with old replaced in those that begin with start."""
    changes = [changed(line, old, new) if line.startswith(start) else line for line in lines]
    assert changes != lines, start
    return changes


class CompareTests(unittest.TestCase):
    def check(self, wrong, word):
        """Nothing is wrong, or one of the things said to be wrong holds word."""
        if word is None:
            self.assertEqual(wrong, [])
        else:
            self.assertTrue(any(word in one for one in wrong), "%r is in none of %r" % (word, wrong))

    def test_A_as_expected(self):
        self.check(run("A", RECORD_A, SEEN_A, SCREENS_A),
                   None)

    def test_B_as_expected(self):
        self.check(run("B", RECORD_B, SEEN_B, {}),
                   None)

    def test_phone_names_the_other_device(self):
        self.check(run("A", RECORD_A, [l.replace("This computer", "Phone") for l in SEEN_A], SCREENS_A),
                   "approval req-1")

    def test_phone_shows_another_answer(self):
        self.check(run("A", RECORD_A, [l.replace("8080,", "9090,") for l in SEEN_A], SCREENS_A),
                   "question req-2")

    def test_phone_shows_no_answer(self):
        self.check(run("B", RECORD_B, [l for l in SEEN_B if "B3: decision" not in l], {}),
                   "the phone at B3 showed nothing")

    def test_terminal_names_the_other_device(self):
        self.check(run("A", RECORD_A, SEEN_A, dict(SCREENS_A, A3=SCREENS_A["A3"].replace("by you", "by \u2039Phone\u203a"))),
                   "approval req-1")

    def test_terminal_shows_another_answer(self):
        self.check(run("A", RECORD_A, SEEN_A, dict(SCREENS_A, A4=SCREENS_A["A4"].replace("8080", "9090"))),
                   "question req-2")

    def test_terminal_shows_no_answer(self):
        self.check(run("A", RECORD_A, SEEN_A, dict(SCREENS_A, A4="")),
                   "answered by nothing")

    def test_phone_answers_after_revocation(self):
        self.check(run("A", RECORD_A.replace('"yes" by the terminal', '"yes" by the phone'), SEEN_A, SCREENS_A),
                   "after the revocation")

    def test_phone_shown_the_later_answer(self):
        self.check(run("A", RECORD_A, SEEN_A + ["ZRIG-SEEN A6: decision-req-3: yes, chosen by This computer"], SCREENS_A),
                   "after the revocation")

    def test_phone_command_after_revocation(self):
        self.check(run("A", RECORD_A.replace("event 12:", "event 41:"), SEEN_A, SCREENS_A),
                   "after its revocation")

    def test_one_message_too_many(self):
        self.check(run("B", RECORD_B.replace("6 message", "7 message"), SEEN_B, {}),
                   "7 message")

    def test_not_interrupted(self):
        self.check(run("B", RECORD_B.replace(", interrupted by the phone (Some(Acknowledged))", ""), SEEN_B, {}),
                   "turn 3")

    def test_send_still_on(self):
        self.check(run("A", RECORD_A, SEEN_A + ["ZRIG-SEEN A6-later: connection: Access revoked", "ZRIG-SEEN A6: button interrupt enabled: true"], SCREENS_A),
                   "Send and Stop off")

    def test_no_summary(self):
        self.check(run("A", "", SEEN_A, SCREENS_A),
                   "0 requests")

    def test_other_stranger_for_the_terminal(self):
        self.check(run("A", RECORD_A, [l.replace("This computer", "Stranger") for l in SEEN_A], SCREENS_A),
                   "approval req-1")

    def test_text_between_answer_and_name(self):
        self.check(run("B", RECORD_B, [l.replace("8080, chosen by Phone", "8080, chosen by X, chosen by Phone") for l in SEEN_B], {}),
                   "question req-2")

    def test_terminal_names_a_stranger(self):
        self.check(run("A", RECORD_A, SEEN_A, dict(SCREENS_A, A4=SCREENS_A["A4"].replace("Phone", "Stranger"))),
                   "question req-2")

    def test_terminal_has_an_extra_answer_row(self):
        self.check(run("A", RECORD_A, SEEN_A, dict(SCREENS_A, A4=SCREENS_A["A4"] + "  \u2502 9090\n")),
                   "question req-2")

    def test_later_shows_Live(self):
        self.check(run("A", RECORD_A, [l.replace("A6-later: connection: Access revoked", "A6-later: connection: Live") for l in SEEN_A], SCREENS_A),
                   "A6-later: the phone")

    def test_again_says_nothing(self):
        self.check(run("A", RECORD_A, [l for l in SEEN_A if "A6-again" not in l], SCREENS_A),
                   "A6-again")

    def test_no_button_lines(self):
        self.check(run("B", RECORD_B, [l for l in SEEN_B if "button" not in l], {}),
                   "Send and Stop off")

    def test_a_card_lost_later(self):
        self.check(run("A", RECORD_A, [l for l in SEEN_A if "A6-later: decision" not in l], SCREENS_A),
                   "gained nothing")

    def test_a_card_after_relaunch(self):
        self.check(run("A", RECORD_A, SEEN_A + ["ZRIG-SEEN A6-again: tool-t1: make test"], SCREENS_A),
                   "nothing of the session")

    def test_the_loser_is_told_and_the_views_show_the_winner(self):
        screens = dict(SCREENS_A, A4=SCREENS_A["A4"].rstrip("\n")
                       + "\n* Your answer was not applied: another came first.\n"
                       + "  \u2039Phone\u203a answered:\n  \u2502 8080\n")
        self.check(run("A", RECORD_A, SEEN_A, screens), None)

    def test_the_terminal_can_win_the_race(self):
        record = changed(RECORD_A, 'answered "8080" by the phone', 'answered "9090" by the terminal')
        record = changed(record, "event 30: a command of the terminal", "event 30: a command of the phone")
        seen = [line.replace("8080, chosen by Phone", "9090, chosen by This computer") for line in SEEN_A]
        screens = dict(SCREENS_A, A4="zrig \u00b7 cursor 35 \u00b7\n  answered by you:\n  \u2502 9090\n  the provider got it\n")
        self.check(run("A", record, seen, screens), None)

    def test_only_one_answer_reached_the_host(self):
        record = changed(RECORD_A, "  event 30: a command of the terminal turned down, already_decided\n", "")
        self.check(run("A", record, SEEN_A, SCREENS_A), "reached the host too")

    def test_a_refusal_before_the_pause_does_not_count(self):
        record = changed(RECORD_A, "event 30:", "event 15:")
        self.check(run("A", record, SEEN_A, SCREENS_A), "reached the host too")

    def test_a_refusal_of_the_side_that_won(self):
        record = changed(RECORD_A, "event 30: a command of the terminal", "event 30: a command of the phone")
        self.check(run("A", record, SEEN_A, SCREENS_A), "reached the host too")

    def test_a_refusal_for_another_reason(self):
        record = changed(RECORD_A, "terminal turned down, already_decided", "terminal turned down, not_connected")
        self.check(run("A", record, SEEN_A, SCREENS_A), "reached the host too")

    def test_no_cursor_on_the_screen_at_A3(self):
        screens = dict(SCREENS_A, A3=changed(SCREENS_A["A3"], "cursor 20", "cursor"))
        self.check(run("A", RECORD_A, SEEN_A, screens), "at A3: None")

    def test_a_refusal_after_A4_does_not_count(self):
        record = changed(RECORD_A, "event 30:", "event 36:")
        self.check(run("A", record, SEEN_A, SCREENS_A), "reached the host too")

    def test_the_phone_showed_nothing_at_A4(self):
        seen = [line for line in SEEN_A if not line.startswith("ZRIG-SEEN A4:")]
        self.check(run("A", RECORD_A, seen, SCREENS_A), "question req-2")

    def test_the_phone_showed_another_answer_at_an_earlier_step(self):
        seen = ["ZRIG-SEEN A3: decision-req-2: 9090, chosen by This computer"] + SEEN_A
        self.check(run("A", RECORD_A, seen, SCREENS_A), "question req-2")

    def test_the_phone_showed_another_answer_and_then_the_winner(self):
        seen = changed_line(SEEN_A, "ZRIG-SEEN A4: decision-req-2", "8080,", "9090,")
        self.check(run("A", RECORD_A, seen, SCREENS_A), "question req-2")

    def test_the_interrupt_is_shown_at_its_own_step(self):
        seen = [line.replace("A5: interrupt-status", "A6: interrupt-status") for line in SEEN_A]
        self.check(run("A", RECORD_A, seen, SCREENS_A), "showed the interrupt acknowledged")

    def test_nothing_seen_at_a_point(self):
        for point in ("A1", "A2", "A3", "A4", "A5", "A6", "A6-later", "A6-again"):
            with self.subTest(point):
                seen = [line for line in SEEN_A if not line.startswith("ZRIG-SEEN %s: " % point)]
                self.check(run("A", RECORD_A, seen, SCREENS_A), "nothing at %s" % point)
        for point in ("B1", "B2", "B3", "B4", "B5", "B6"):
            with self.subTest(point):
                seen = [line for line in SEEN_B if not line.startswith("ZRIG-SEEN %s: " % point)]
                self.check(run("B", RECORD_B, seen, {}), "nothing at %s" % point)

    def test_no_screen_at_a_point(self):
        for point in ("A1", "A2", "A3", "A4", "A5", "A6", "A6-end"):
            with self.subTest(point):
                screens = {name: text for name, text in SCREENS_A.items() if name != point}
                self.check(run("A", RECORD_A, SEEN_A, screens), "none at %s" % point)

    def test_the_phone_shows_an_answer_before_it_was_asked(self):
        seen = SEEN_A + ["ZRIG-SEEN A3: decision-req-2: 8080, chosen by Phone"]
        self.check(run("A", RECORD_A, seen, SCREENS_A), "question req-2")

    def test_both_sides_are_printed(self):
        wrong = run("A", RECORD_A, [line.replace("8080,", "9090,") for line in SEEN_A], SCREENS_A)
        self.assertEqual(len(wrong), 1, wrong)
        self.assertIn('"8080" by the phone', wrong[0])
        self.assertIn("9090, chosen by Phone", wrong[0])


class KeyTests(unittest.TestCase):
    KEY = "0123456789abcdef" * 4

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.out = folder.name
        self.log = os.path.join(self.out, "phone.log")
        self.stopped = []
        for number in linked_compare.ENDINGS:
            self.addCleanup(signal.signal, number, signal.getsignal(number))

    def write(self, name, data):
        path = os.path.join(self.out, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def stop(self):
        self.stopped.append(True)
        return []

    def run_and_end(self, end, stop=None):
        """A run that writes the key into its log and then ends as end does."""
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            with linked_compare.key_kept_out(self.KEY, self.log, self.out, stop or self.stop):
                self.write("phone.log", ("env KEY=%s\nmore\n" % self.KEY).encode())
                end()
        return said.getvalue()

    def assert_taken_out(self):
        with open(self.log) as f:
            self.assertEqual(f.read(), "env KEY=<device key>\nmore\n")

    def test_the_key_goes_out_of_the_log_however_the_run_ends(self):
        def raising(error):
            def end():
                raise error
            return end
        for error in (RuntimeError(), OSError(), KeyboardInterrupt(), SystemExit(1),
                      subprocess.TimeoutExpired("xcodebuild", 300)):
            with self.subTest(type(error).__name__):
                with self.assertRaises(type(error)):
                    self.run_and_end(raising(error))
                self.assert_taken_out()
        self.run_and_end(lambda: None)
        self.assert_taken_out()
        self.assertEqual(len(self.stopped), 6)

    def test_a_signal_to_end_unwinds_the_run(self):
        linked_compare.end_by_exception()
        for number in (signal.SIGTERM, signal.SIGHUP):
            with self.subTest(number):
                with self.assertRaises(SystemExit):
                    self.run_and_end(lambda: os.kill(os.getpid(), number))
                self.assert_taken_out()

    def test_the_key_goes_out_even_if_the_test_cannot_be_stopped(self):
        def stop():
            raise OSError("cannot stop")
        with self.assertRaises(OSError):
            self.run_and_end(lambda: None, stop)
        self.assert_taken_out()

    def test_a_second_ctrl_c_while_stopping_is_held_off(self):
        def stop():
            os.kill(os.getpid(), signal.SIGINT)
            return []
        before = signal.getsignal(signal.SIGINT)
        self.run_and_end(lambda: None, stop)
        self.assert_taken_out()
        self.assertEqual(signal.getsignal(signal.SIGINT), before)

    def test_the_folders_that_keep_the_key_are_removed(self):
        kept = [os.path.join(self.out, "pass.xcresult"), os.path.join(self.out, "derived", "Logs")]
        for folder in kept:
            self.write(os.path.join(folder, "Data", "data.0"), b"KEY=" + self.KEY.encode())
        said = self.run_and_end(lambda: None, lambda: kept)
        self.assertEqual([os.path.exists(folder) for folder in kept], [False, False])
        self.assertIn("was not found", said)

    def test_a_folder_left_with_the_key_is_said(self):
        self.write("pass.xcresult/data.0", b"KEY=" + self.KEY.encode())
        said = self.run_and_end(lambda: None)
        self.assertIn("THE DEVICE KEY IS IN", said)
        self.assertIn("stays on this Mac", said)
        self.assertNotIn(self.KEY, said)

    def test_what_cannot_be_read_is_said(self):
        self.write("derived/data.1", b"\x28\xb5\x2f\xfd packed")
        os.symlink(os.path.join(self.out, "gone"), os.path.join(self.out, "link"))
        self.assertIn("1 file(s) could not be read", linked_compare.about_folder(self.out, self.KEY, None))

    @unittest.skipUnless(shutil.which("zstd"), "needs zstd")
    def test_a_compressed_file_is_read(self):
        packed = subprocess.run([shutil.which("zstd"), "-qc"], input=self.KEY.encode(), stdout=subprocess.PIPE,
                                check=True).stdout
        self.write("pass.xcresult/data.0", packed)
        self.assertIn("THE DEVICE KEY IS IN",
                      linked_compare.about_folder(self.out, self.KEY, shutil.which("zstd")))


if __name__ == "__main__":
    unittest.main()
