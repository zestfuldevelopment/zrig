#!/usr/bin/env python3
"""The UI tests' times, and the app's pauses during them (RIG-REN-001).

    python3 -I ios/scripts/ui_record.py <xcodebuild log> <log show, ndjson>

Prints a ZRIG-TIME line for each test and a ZRIG-STALL line for each pause that
MainThreadWatch reported, with the test it began in. It judges nothing. A record
with no launch of the app in it says so: no pause would then show nothing.
"""
import datetime, json, re, sys

CASE = re.compile(r"Test Case '-\[\S+ (\w+)\]' (started|passed|failed|skipped)(?: \(([\d.]+) seconds\))?")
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
        elif match := re.fullmatch(r"main (silent|answered) pause=(\d+) (?:so_far|after)=([\d.]+)", message):
            length = float(match[3])
            what = "main thread silent" if match[1] == "answered" else "main thread silent, and not heard from again"
            # A later line about the same pause replaces the earlier one.
            found[process, int(match[2])] = (said - datetime.timedelta(seconds=length), length, what)
        elif match := re.fullmatch(r"app stopped for=([\d.]+)", message):
            length = float(match[1])
            found[process, "stopped", said] = (said - datetime.timedelta(seconds=length), length, "whole app stopped")
    return launches, sorted(found.values())


def report(test_lines, pause_lines):
    ran = tests(test_lines)
    launches, found = pauses(pause_lines)
    out = []
    for name, _, outcome, seconds in ran:
        took = "" if seconds is None else f" after {seconds:.0f} s"
        out.append(f"ZRIG-TIME: {name} {outcome}{took}")
    if not launches:
        out.append("ZRIG-STALL: no record: no launch of the app is in the simulator's log")
        return out
    for began, length, what in found:
        name = next(
            (name for name, start, _, seconds in reversed(ran)
             if start and start <= began and (seconds is None or began <= start + datetime.timedelta(seconds=seconds))),
            "outside any test")
        out.append(f"ZRIG-STALL: {name}: {what} for {length:.1f} s, from {began:%H:%M:%S}")
    longest = max((length for _, length, _ in found), default=0)
    out.append(
        f"ZRIG-STALL: {launches} launches watched, {len(found)} pauses over 2 s"
        + (f", the longest {longest:.1f} s" if found else ""))
    return out


if __name__ == "__main__":
    with open(sys.argv[1], errors="replace") as test_log, open(sys.argv[2], errors="replace") as pause_log:
        print("\n".join(report(test_log, pause_log)))
