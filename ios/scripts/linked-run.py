#!/usr/bin/env python3
"""The host and the terminal of M0's linked run, and the start of the phone's side.

    python3 -I ios/scripts/linked-run.py A|B <simulator ID> <output folder>

A has a terminal and the iPhone app on one session, B the app alone. It builds
what it needs from this checkout, drives the steps that LinkedRunTests.swift
waits for, and leaves in the output folder, which should be outside the
checkout: window 1's output, the terminal's screen at each point, the phone's
log and its pictures. At the end of a pass it compares the host's record, as
window 1 sums it up, with the text each view showed: for every request which
answer won and from which device, the interrupt, that nothing the phone sent
after it was revoked is there, and the provider's counts. It lists what it could
not compare as "to be looked at".

It exits non-zero when a step could not be taken (the phone's test fails, either
side never shows what the next step needs, or the host does not end with the
session's log summed up) and when the comparison finds a difference. The device
key is passed in the environment and written nowhere.
"""
import codecs, fcntl, json, os, pty, re, select, struct, subprocess, sys, termios, threading, time

if len(sys.argv) != 4 or sys.argv[1] not in ("A", "B"):
    sys.exit(__doc__)
which, udid, out = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
ios = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
checkout = os.path.dirname(ios)
os.makedirs(out, exist_ok=True)
build = ["-project", ios + "/ZrigApp/ZrigApp.xcodeproj", "-scheme", "ZrigApp",
         "-destination", "id=" + udid, "-derivedDataPath", out + "/derived", "-jobs", "4"]

def make(name, command, where):
    with open(os.path.join(out, name), "w") as log:
        if subprocess.run(command, cwd=where, stdout=log, stderr=subprocess.STDOUT).returncode:
            sys.exit("%s failed, see %s" % (" ".join(command[:2]), name))

make("cargo.log", ["cargo", "build", "--locked", "-j", "4", "-p", "zrig-cli", "-p", "zrig-demo"], checkout)
xcodegen = subprocess.run([ios + "/scripts/bootstrap.sh"], cwd=ios, check=True,
                          stdout=subprocess.PIPE, universal_newlines=True).stdout.split()[-1]
make("xcodegen.log", [xcodegen, "generate", "--spec", "ZrigApp/project.yml"], ios)
make("build.log", ["xcodebuild", "build-for-testing"] + build, ios)

WIDTH, HEIGHT = 80, 24
class Screen:
    """Enough of a terminal for the sequences zrig and cargo write."""

    def __init__(self):
        self.rows = [[" "] * WIDTH for _ in range(HEIGHT)]
        self.x = self.y = 0
        self.pending = ""
        self.decode = codecs.getincrementaldecoder("utf-8")("replace").decode

    def feed(self, data):
        text, i = self.pending + self.decode(data), 0
        while i < len(text):
            c = text[i]
            if c == "\x1b":
                m = re.compile(r"\x1b\[([0-9;?<>=]*)([@-~])").match(text, i)
                if not m:
                    if len(text) - i > 1 and text[i + 1] != "[":
                        i += 2
                        continue
                    break
                args, final, i = m.group(1), m.group(2), m.end()
                if args[:1] in ("?", "<", ">", "="):
                    continue
                n = [int(a or 0) for a in args.split(";")]
                if final == "H":
                    self.y = min(max(n[0], 1), HEIGHT) - 1
                    self.x = max(n[1] if len(n) > 1 else 1, 1) - 1
                elif final == "K" and n[0] == 2:
                    self.rows[self.y] = [" "] * WIDTH
                elif final == "J":
                    start = 0 if n[0] == 2 else self.y
                    for y in range(start, HEIGHT):
                        self.rows[y] = [" "] * WIDTH
                continue
            if c == "\r":
                self.x = 0
            elif c == "\n":
                if self.y == HEIGHT - 1:
                    self.rows = self.rows[1:] + [[" "] * WIDTH]
                else:
                    self.y += 1
            elif c >= " " and self.x < WIDTH:
                self.rows[self.y][self.x] = c
                self.x += 1
            i += 1
        self.pending = text[i:]

    def text(self):
        return "\n".join("".join(r).rstrip() for r in self.rows).rstrip()

marks = os.path.join(out, "marks-" + which)
os.makedirs(marks)
window1 = open(os.path.join(out, "window1-%s.txt" % which), "w")
said = []

host = subprocess.Popen([checkout + "/target/debug/zrig-demo", "linked", "--json"],
                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, universal_newlines=True)

def listen():
    for line in host.stdout:
        said.append(line)
        window1.write(line)
        window1.flush()

first = host.stdout.readline()
window1.write(first)
listener = threading.Thread(target=listen)
listener.start()
place = json.loads(first)
with open(place["phone_line"]) as f:
    phone = json.load(f)

def enter():
    host.stdin.write("\n")
    host.stdin.flush()

class Terminal:
    def __init__(self, session):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = "xterm-256color"
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", HEIGHT, WIDTH, 0, 0))
            program = checkout + "/target/debug/zrig"
            os.execv(program, [program, "attach", session])
        self.screen = Screen()

    def pump(self, seconds):
        end = time.time() + seconds
        while time.time() < end:
            if select.select([self.fd], [], [], 0.05)[0]:
                try:
                    self.screen.feed(os.read(self.fd, 65536))
                except OSError:
                    time.sleep(0.05)

    def key(self, data, seconds=0.5):
        os.write(self.fd, data)
        self.pump(seconds)

terminal = Terminal(place["session_folder"]) if which == "A" else None

def pump(seconds):
    if terminal:
        terminal.pump(seconds)
    else:
        time.sleep(seconds)

def shows(text, seconds=120):
    end = time.time() + seconds
    while text not in terminal.screen.text():
        if time.time() > end:
            raise RuntimeError("the terminal never showed: " + text)
        pump(0.2)

def reached(name, seconds=180):
    end = time.time() + seconds
    while not os.path.exists(os.path.join(marks, name)):
        if time.time() > end or test.poll() is not None:
            raise RuntimeError("the phone never reached " + name)
        pump(0.1)

def go(name):
    open(os.path.join(marks, name), "w").close()

screens = {}

def picture(point):
    screens[point] = terminal.screen.text()
    with open(os.path.join(out, "terminal-%s.txt" % point), "w") as f:
        f.write(screens[point] + "\n")

env = dict(os.environ, TEST_RUNNER_ZRIG_LINKED=marks)
for name, field in [("PORT", "port"), ("SESSION", "session"), ("DEVICE_ID", "device_id"), ("DEVICE_KEY", "key")]:
    env["TEST_RUNNER_ZRIG_" + name] = str(phone[field])
log = open(os.path.join(out, "phone-%s.log" % which), "w")
test = subprocess.Popen(
    ["xcodebuild", "test-without-building"] + build + ["-resultBundlePath", out + "/pass-%s.xcresult" % which,
     "-only-testing:ZrigAppUITests/LinkedRunTests/testPass" + which],
    env=env, stdout=log, stderr=subprocess.STDOUT)

def compare(record, seen):
    """What differs between the host's record and what the two views showed.

    record is window 1's text and seen the phone's ZRIG-SEEN lines. Each thing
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

    def had(lines, word):
        return "the phone: %s" % ([line[len("ZRIG-SEEN "):] for line in lines if word in line] or "nothing")

    # The third request of pass A is asked after the phone is revoked.
    requests = re.findall(r"^  (approval|question) (\S+): (.*)$", record, re.M)
    expected = 3 if which == "A" else 2
    check(len(requests) == expected, "the record has %d requests, of %d expected" % (len(requests), expected),
          said(r"^  (?:approval|question) .*$"))
    shown = dict(m.groups() for m in (re.match(r"ZRIG-SEEN \S+: decision-(.+?): (.*)", line) for line in seen) if m)
    for number, (kind, ident, came) in enumerate(requests):
        answered = re.match(r'answered "(.*)" by the (phone|terminal)$', came)
        if not answered:
            check(False, "%s %s was answered by one of the two: the record says %s" % (kind, ident, came))
            continue
        answer, device = answered.groups()
        what = "%s %s, \"%s\" by the %s" % (kind, ident, answer, device)
        phone = shown.get(ident)
        if which == "A" and number == 2:
            check(device == "terminal" and phone is None,
                  what + ", after the revocation: not answered by or shown to the phone",
                  "the phone showed %r" % phone)
        else:
            by = {"phone": "Phone", "terminal": "This computer"}[device]
            check(phone == answer + ", chosen by " + by,
                  what + ", as the phone shows it", "the phone showed %r" % phone)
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
    check(any("interrupt-status: Interrupt acknowledged" in line for line in seen),
          "the phone showed the interrupt acknowledged", had(seen, "interrupt-status"))
    if which == "A":
        check("Interrupt acknowledged" in screens.get("A5", ""), "the terminal showed the interrupt acknowledged",
              "the terminal: %s" % [line for line in screens.get("A5", "").split("\n") if "nterrupt" in line])

    revoked = re.search(r"^  event (\d+): the phone revoked", record, re.M)
    check(revoked, "the record has the phone revoked", said(r"^  event .*$"))
    later = [int(n) for n in re.findall(r"^  event (\d+): a command of the phone", record, re.M)
             if revoked and int(n) > int(revoked.group(1))]
    check(not later, "no command of the phone is in the record after its revocation", said(r"^  event .*$"))
    def at(point):
        start = "ZRIG-SEEN %s: " % point
        return [line[len(start):] for line in seen if line.startswith(start)]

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

def pass_a():
    reached("A1", 600)
    terminal.key(b"\x0f", 1)
    shows("zrig \u00b7 connected \u00b7 idle")
    picture("A1")
    go("go-A2")
    reached("A2-gone")
    shows("Press Tab to answer")
    go("go-A2-back")
    reached("A2")
    picture("A2")
    reached("A3-ready")
    terminal.key(b"\t", 0.5)
    terminal.key(b"1", 0.3)
    go("go-A3")
    terminal.key(b"\r", 1)
    reached("A3")
    pump(2)  # The phone may have seen the answer before the terminal drew it.
    picture("A3")
    go("go-A4")
    shows("Press Tab to answer")
    terminal.key(b"\t", 0.5)
    terminal.key(b"1", 0.5)
    terminal.key(b"9090", 0.5)
    reached("A4-ready")
    go("go-A4-now")
    reached("A4-tapped")
    terminal.key(b"\r", 1)
    reached("A4")
    pump(2)  # The phone may have seen the answer before the terminal drew it.
    picture("A4")
    go("go-A5")
    reached("A5")
    pump(3)
    picture("A5")
    enter()
    pump(2)
    go("go-A6")
    reached("A6")
    picture("A6")
    terminal.key(b"\x1b", 0.5)
    terminal.key(b"four", 0.3)
    terminal.key(b"\r", 0.3)
    shows("Press Tab to answer")
    terminal.key(b"\t", 0.5)
    terminal.key(b"1", 0.5)
    terminal.key(b"yes", 0.5)
    terminal.key(b"\r", 1)
    pump(3)
    picture("A6-end")
    go("go-A6-end")
    reached("A6-again")

def pass_b():
    reached("B6-ready", 900)
    enter()
    pump(2)
    go("go-B6")
    reached("B6")

status = 1
try:
    pass_a() if which == "A" else pass_b()
    status = test.wait(timeout=300)
    print("phone's test ended with", status)
except RuntimeError as why:
    print(why)
finally:
    # Revokes, or stops, whichever is still to come, and then the input ends.
    try:
        enter()
        time.sleep(1)
        host.stdin.close()
    except BrokenPipeError:
        pass
    try:
        print("host ended with", host.wait(timeout=20))
    except subprocess.TimeoutExpired:
        host.kill()
        print("host did not stop and was killed")
    listener.join(timeout=5)
    # A linked run ends with the session's log summed up, and judges nothing: 2.
    if host.returncode != 2 or "From the session's log:" not in "".join(said):
        print("the host did not end with the session's log summed up")
        status = 1
    if test.poll() is None:
        test.kill()
    if terminal:
        try:
            os.kill(terminal.pid, 15)
        except ProcessLookupError:
            pass

# A failed test's log may be read by others, so the key is taken out of it.
log.close()
path = os.path.join(out, "phone-%s.log" % which)
with open(path, errors="replace") as f:
    text = f.read().replace(str(phone["key"]), "<device key>")
with open(path, "w") as f:
    f.write(text)
seen = []
with open(path) as f:
    for line in f:
        if line.startswith("ZRIG-SEEN"):
            seen.append(line.rstrip())
        if line.startswith("ZRIG-SEEN") or "error: -[" in line:
            print(line.rstrip()[:300])
subprocess.run(["xcrun", "xcresulttool", "export", "attachments", "--path", out + "/pass-%s.xcresult" % which,
                "--output-path", out + "/phone-%s" % which], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
with open(os.path.join(out, "window1-%s.txt" % which)) as f:
    for words in compare(f.read(), seen):
        print("DIFFERS: " + words)
        status = 1
print("to be looked at: the phone's pictures in %s/phone-%s" % (out, which))
if which == "A":
    print("to be looked at: the terminal's screens, %s/terminal-*.txt" % out)
    print("to be looked at: A2, the phone caught up to the same messages, tool results and card as the terminal")
else:
    print("to be looked at: B2, the phone caught up and shows the approval card")
sys.exit(1 if status else 0)
