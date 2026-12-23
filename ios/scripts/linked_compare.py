"""The comparison at the end of a pass of M0's linked run (linked-run.py).

The host's record, as window 1 sums it up, against the text that the phone and
the terminal showed. linked_compare_test.py tries it on made-up records.
"""
import re


def compare(which, record, seen, screens):
    """What differs between the host's record and what the two views showed.

    which is the pass, A or B; record is window 1's text; seen the phone's
    ZRIG-SEEN lines; screens the terminal's screen at each point. Each thing
    that agrees is printed; each that does not is returned, with what both sides
    said.
    """
    wrong = []

    def check(holds, words, *found):
        if holds:
            print("compared: " + words)
        else:
            wrong.append(" | ".join((words,) + found))

    def said(pattern):
        return "the record: %s" % ([line.strip() for line in re.findall(pattern, record, re.M)] or "nothing")

    def at(point):
        start = "ZRIG-SEEN %s: " % point
        return [line[len(start):] for line in seen if line.startswith(start)]

    def cursor(point):
        found = re.search(r" cursor (\d+) ", screens.get(point, ""))
        return int(found.group(1)) if found else None

    # The third request of pass A is asked after the phone is revoked.
    requests = re.findall(r"^  (approval|question) (\S+): (.*)$", record, re.M)
    expected = 3 if which == "A" else 2
    check(len(requests) == expected, "the record has %d requests, of %d expected" % (len(requests), expected),
          said(r"^  (?:approval|question) .*$"))
    sightings = [m.groups() for m in (re.match(r"ZRIG-SEEN \S+: decision-(.+?): (.*)", line) for line in seen) if m]
    for number, (kind, ident, came) in enumerate(requests):
        answered = re.match(r'answered "(.*)" by the (phone|terminal)$', came)
        if not answered:
            check(False, "%s %s was answered by one of the two: the record says %s" % (kind, ident, came))
            continue
        answer, device = answered.groups()
        what = "%s %s, \"%s\" by the %s" % (kind, ident, answer, device)
        ever = [words for seen_ident, words in sightings if seen_ident == ident]
        if which == "A" and number == 2:
            check(device == "terminal" and not ever,
                  what + ", after the revocation: not answered by or shown to the phone",
                  "the phone showed %s" % (ever or "nothing"))
        else:
            # The phone has to show it at the step that asked, and nothing else
            # for it at any step.
            point = "%s%d" % (which, 3 + min(number, 1))
            words = answer + ", chosen by " + {"phone": "Phone", "terminal": "This computer"}[device]
            here = [line for line in at(point) if line.startswith("decision-%s: " % ident)]
            check(here == ["decision-%s: %s" % (ident, words)] and set(ever) == {words},
                  what + ", as the phone shows it",
                  "the phone at %s showed %s, at all steps %s" % (point, here or "nothing", sorted(set(ever)) or "nothing"))
        if which == "A" and number == 1:
            # The host was paused while both answered. A late answer can come
            # at A3 too, so only what followed the screen at A3 counts.
            at_a3, at_a4 = cursor("A3"), cursor("A4")
            late = [who for event, who in re.findall(
                r"^  event (\d+): a command of the (phone|terminal) turned down, already_decided$", record, re.M)
                if at_a3 is not None and at_a4 is not None and at_a3 < int(event) <= at_a4]
            check(late == [{"phone": "terminal", "terminal": "phone"}[device]],
                  what + ": the other view's answer reached the host too, and was turned down",
                  said(r"^  event .*$"), "the cursor at A3: %s, at A4: %s" % (at_a3, at_a4))
        if which == "A":
            screen = screens.get(("A3", "A4", "A6-end")[min(number, 2)], "")
            blocks = re.findall(r"^  answered by (.+):\n((?:  .*(?:\n|$))+)", screen, re.M)
            name, rows = blocks[-1] if blocks else ("nothing", "")
            # The screen has 24 rows, so earlier answers scroll away and cannot be
            # counted. What is last has to be new since the answer before.
            earlier = screens.get(("A3", "A4")[number - 1], "") if number else ""
            before = re.findall(r"^  answered by (.+):\n((?:  .*(?:\n|$))+)", earlier, re.M)
            check(name == {"phone": "\u2039Phone\u203a", "terminal": "you"}[device]
                  and [row.strip() for row in rows.split("\n") if row.strip().startswith("\u2502")] == ["\u2502 " + answer]
                  and blocks[-1:] != before[-1:],
                  what + ", as the terminal shows it",
                  "the terminal showed: answered by %s, %s" % (name, [row.strip() for row in rows.split("\n") if row.strip()]))

    check(re.search(r"^  turn 3: .*interrupted by the phone \(Some\(Acknowledged\)\)", record, re.M),
          "turn 3 interrupted by the phone, acknowledged, in the record", said(r"^  turn .*$"))
    after = at(which + "5")
    check(any(line.startswith("interrupt-status: Interrupt acknowledged") for line in after),
          "the phone showed the interrupt acknowledged",
          "the phone at %s5: %s" % (which, [line for line in after if "interrupt" in line] or "nothing"))
    if which == "A":
        check("Interrupt acknowledged" in screens.get("A5", ""), "the terminal showed the interrupt acknowledged",
              "the terminal: %s" % [line for line in screens.get("A5", "").split("\n") if "nterrupt" in line])

    revoked = re.search(r"^  event (\d+): the phone revoked", record, re.M)
    check(revoked, "the record has the phone revoked", said(r"^  event .*$"))
    later = [int(n) for n in re.findall(r"^  event (\d+): a command of the phone", record, re.M)
             if revoked and int(n) > int(revoked.group(1))]
    check(not later, "no command of the phone is in the record after its revocation", said(r"^  event .*$"))

    def cards(point):
        return [line for line in at(point) if line.startswith(("decision-", "tool-"))]

    for point in ("A6", "A6-later", "A6-again") if which == "A" else ("B6",):
        lines = at(point)
        check("connection: Access revoked" in lines and "button send enabled: false" in lines
              and "button interrupt enabled: false" in lines and not any(l.endswith("enabled: true") for l in lines),
              "%s: the phone showed Access revoked, with Send and Stop off" % point,
              "the phone: %s" % ([line for line in lines if line.startswith(("connection", "button"))] or "nothing"))
    if which == "A":
        check(cards("A6-later") == cards("A6") and cards("A6"),
              "the phone kept what it had and gained nothing while the terminal worked on",
              "at A6: %s" % cards("A6"), "later: %s" % cards("A6-later"))
        check(at("A6-again") and not cards("A6-again"), "started again, the phone showed nothing of the session",
              "the phone: %s" % cards("A6-again"))
    counts = re.search(r"counts (\d+) start\(s\) and (\d+) message", record)
    wanted = ("1", "8" if which == "A" else "6")
    check(counts and counts.groups() == wanted,
          "the provider counts %s start(s) and %s message(s), answer(s) or interrupt(s), of %s and %s expected"
          % ((counts.groups() if counts else ("?", "?")) + wanted))
    return wrong
