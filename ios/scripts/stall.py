#!/usr/bin/env python3
"""Throwaway for ZRIG-48: how long after each tap the app was asked for it."""
import json
import re
import sys


def trials(path):
    out, trial = [], None
    for line in open(path, errors="replace"):
        if m := re.match(r"ZRIG-TRIAL: (\d+) (.)", line):
            trial = {"sign": m[2], "taps": [], "record": ""}
            out.append(trial)
        elif trial and (m := re.match(r"ZRIG-TAP: \[(.)\] (\d+)", line)):
            trial["taps"].append((m[1], int(m[2])))
        elif trial and line.startswith("ZRIG-RECORD: "):
            trial["record"] = line
    return out


def report(cycle, path, store):
    for number, t in enumerate(trials(path)):
        asks = [(c, int(ms)) for ms, c in re.findall(r"\[(\d+) answer asks \d+,\d+ \[(.)\]\]", t["record"])]
        stalled = re.findall(r"main stalled ([^\]]+)\]", t["record"])
        same = [c for c, _ in asks] == [c for c, _ in t["taps"]][: len(asks)]
        lags = [round((a[1] - tap[1]) / 1000, 1) for a, tap in zip(asks, t["taps"])]
        row = {"cycle": cycle, "trial": number, "sign": t["sign"], "lags": lags, "taps": len(t["taps"]),
               "asked": len(asks), "in_order": same, "main_stalled": stalled}
        print("ZRIG-LAG:", json.dumps(row))
        with open(store, "a") as f:
            f.write(json.dumps(row) + "\n")


def summary(store):
    rows = [json.loads(line) for line in open(store)]
    for sign in "-?!":
        mine = [r for r in rows if r["sign"] == sign and r["in_order"] and r["asked"] >= 11]
        # teh ls XX a: the signs and the space after them are characters 7 to 9.
        at = [max(r["lags"][7:10]) for r in mine]
        other = [max(r["lags"][:7] + r["lags"][10:]) for r in mine]
        print(f"RESULT {sign}{sign}: {len(mine)} trials; over 10 s at the signs or the space after them: "
              f"{sum(x > 10 for x in at)} (worst {max(at, default=0)} s); over 10 s at another key: "
              f"{sum(x > 10 for x in other)} (worst {max(other, default=0)} s)")
    print(f"RESULT trials left out: {sum(not (r['in_order'] and r['asked'] >= 11) for r in rows)} of {len(rows)}; "
          f"with a stopped main thread: {sum(bool(r['main_stalled']) for r in rows)}")


if __name__ == "__main__":
    if sys.argv[1] == "summary":
        summary(sys.argv[2])
    else:
        report(int(sys.argv[1]), sys.argv[2], sys.argv[3])
