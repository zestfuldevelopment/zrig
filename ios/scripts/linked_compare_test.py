#!/usr/bin/env python3
"""linked_compare.py on made-up records and screens (RIG-CMD-002, RIG-AUTH-002).

    python3 -I ios/scripts/linked_compare_test.py

It needs no Mac. The records are in the host's form and the views' lines in
theirs, with nothing from a real run.
"""
import contextlib, importlib.util, io, os, sys, unittest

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
  event 40: the phone revoked
The scripted provider counts 1 start(s) and 8 message(s), answer(s) or interrupt(s).
'''
SEEN_A = [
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
    "A3": "approval request:\n  answered by you:\n  (allow once)\n  \u2502 allow\n  the provider has not confirmed it\ntool [running] command\n  \u2502 make install",
    "A4": "  answered by \u2039Phone\u203a:\n  \u2502 8080\n  the provider got it\n",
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
        self.check(run("B", RECORD_B, SEEN_B[1:], {}),
                   "the phone showed None")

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

    def test_a_late_answer_the_host_turned_down_is_not_a_difference(self):
        # The other view had answered; the host's record says so and each view
        # keeps the answer that counted.
        record = RECORD_A.replace("  turn 3:", "".join(
            "  event %d: a command of the %s turned down, already_decided\n" % at_and_who
            for at_and_who in ((20, "phone"), (30, "terminal"))) + "  turn 3:")
        self.assertNotEqual(record, RECORD_A)
        screens = dict(SCREENS_A, A4=SCREENS_A["A4"].rstrip("\n")
                       + "\n* Your answer was not applied: another came first.\n"
                       + "  \u2039Phone\u203a answered:\n  \u2502 8080\n")
        self.check(run("A", record, SEEN_A, screens), None)

    def test_both_sides_are_printed(self):
        wrong = run("A", RECORD_A, [line.replace("8080,", "9090,") for line in SEEN_A], SCREENS_A)
        self.assertEqual(len(wrong), 1, wrong)
        self.assertIn('"8080" by the phone', wrong[0])
        self.assertIn("9090, chosen by Phone", wrong[0])


if __name__ == "__main__":
    unittest.main()
