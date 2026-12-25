#!/usr/bin/env python3
"""The UI tests' times, and the app's pauses during them (RIG-REN-001).

    python3 -I ios/scripts/ui_record.py <xcodebuild log> <log show, ndjson> [<file>]

Prints a ZRIG-TIME line for each test and a ZRIG-STALL line for each pause that
MainThreadWatch reported, with the test it began in. It judges nothing. A record
with no launch of the app in it says so: no pause would then show nothing.

A failed test whose record holds a loss of focus that no release explains gets a
ZRIG-FOCUS line, and its record goes to <file> (ZRIG-91).
"""
import datetime, json, re, sys

CASE = re.compile(r"Test Case '-\[\S+ (\w+)\]' (started|passed|failed|skipped)(?: \(([\d.]+) seconds\))?")
HISTORY = re.compile(r"ZRIG-HISTORY: -\[\S+ (\w+)\]: (.*)")
BEGAN = re.compile(r"Start Test at (\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d{3})")


def moment(text):
    """The simulator and xcodebuild both write the Mac's own time."""
    return datetime.datetime.strptime(text[:23], "%Y-%m-%d %H:%M:%S.%f")


def tests(lines):
    """[name, start or None, outcome, seconds] for each test, in order."""
    found, running = [], None
    for line in lines:
        case = CASE.search(line)
        if case and case[2] == "started":
            running = [case[1], None, "did not end", None]
            found.append(running)
        elif case and running and running[0] == case[1]:
            running[2], running[3] = case[2], float(case[3]) if case[3] else None
            running = None
        elif running and running[1] is None and (began := BEGAN.search(line)):
            running[1] = moment(began[1])
    return found


def pauses(lines):
    """Launches watched, and (began, seconds, what) for each pause."""
    launches, found = 0, {}
    for line in lines:
        try:
            entry = json.loads(line)
            message, process = entry["eventMessage"], entry["processID"]
            said = moment(entry["timestamp"])
        except (ValueError, KeyError, TypeError):
            continue  # The closing line of log show, and anything not an event.
        if message == "watching":
            launches += 1
        elif match := re.fullmatch(
            r"main (silent|answered) pause=(\d+) (?:so_far|after)=([\d.]+)(?: cpu=([\d.]+))?", message
        ):
            length = float(match[3])
            what = "main thread silent" if match[1] == "answered" else "main thread silent, and not heard from again"
            # The processor time tells a busy main thread from one that waits.
            used = "" if match[4] is None else f" (processor {float(match[4]):.1f} s)"
            # A later line about the same pause replaces the earlier one.
            found[process, int(match[2])] = (said - datetime.timedelta(seconds=length), length, what, used)
        elif match := re.fullmatch(r"app stopped for=([\d.]+)", message):
            length = float(match[1])
            found[process, "stopped", said] = (said - datetime.timedelta(seconds=length), length, "whole app stopped", "")
    return launches, sorted(found.values())


def losses(record):
    """The losses of focus in a sample's record that no release of the app explains."""
    lost, released = 0, False
    for entry in record.strip().removeprefix("[").removesuffix("]").split("]["):
        what = entry.partition(" ")[2]
        if what == "let go":
            released = True
        elif what.endswith("focus true"):
            released = False
        elif what.startswith(("focus false", "answer focus false")) and not released:
            lost += 1
    return lost


def lost_focus(lines):
    """(name, losses, line) for each failed test whose record holds such a loss."""
    records = ((HISTORY.match(line), line) for line in lines)
    return [(match[1], losses(match[2]), line.rstrip("\n")) for match, line in records if match and losses(match[2])]


def report(test_lines, pause_lines):
    test_lines = list(test_lines)
    ran = tests(test_lines)
    launches, found = pauses(pause_lines)
    out = [
        f"ZRIG-FOCUS: {name} failed, and its record holds {count} loss(es) of focus that no release explains"
        for name, count, _ in lost_focus(test_lines)
    ]
    for name, _, outcome, seconds in ran:
        took = "" if seconds is None else f" after {seconds:.0f} s"
        out.append(f"ZRIG-TIME: {name} {outcome}{took}")
    if not launches:
        out.append("ZRIG-STALL: no record: no launch of the app is in the simulator's log")
        return out
    for began, length, what, used in found:
        name = next(
            (name for name, start, _, seconds in reversed(ran)
             if start and start <= began and (seconds is None or began <= start + datetime.timedelta(seconds=seconds))),
            "outside any test")
        out.append(f"ZRIG-STALL: {name}: {what} for {length:.1f} s{used}, from {began:%H:%M:%S}")
    longest = max((length for _, length, _, _ in found), default=0)
    out.append(
        f"ZRIG-STALL: {launches} launches watched, {len(found)} pauses over 2 s"
        + (f", the longest {longest:.1f} s" if found else ""))
    return out


if __name__ == "__main__":
    with open(sys.argv[1], errors="replace") as test_log, open(sys.argv[2], errors="replace") as pause_log:
        lines = list(test_log)
        print("\n".join(report(lines, pause_log)))
    lost = lost_focus(lines)
    if lost and len(sys.argv) > 3:
        with open(sys.argv[3], "w") as kept:
            kept.writelines(line + "\n" for _, _, line in lost)
