import CoreText
import Foundation
import Testing
import ZrigKit

// The golden fixtures the Rust core also runs. This mirrors
// crates/zrig-core/tests/fixtures.rs.

private let directory = sharedPath("ZRIG_FIXTURES", "fixtures/protocol/v0")

private struct Fixture {
    var name: String
    var events: [JSONValue]
    var steps: [(String, JSONValue)]
}

private func load() throws -> [Fixture] {
    let directory = try #require(directory)
    let files = try FileManager.default.contentsOfDirectory(
        at: directory, includingPropertiesForKeys: nil
    )
    .filter { $0.pathExtension == "json" }
    .sorted { $0.lastPathComponent < $1.lastPathComponent }
    try #require(!files.isEmpty)
    return try files.map { file in
        let fixture = try StrictJSON.parse(Data(contentsOf: file))
        guard case .string(let name) = fixture["name"],
            case .array(let events) = fixture["events"],
            case .array(let steps) = fixture["steps"]
        else { throw FixtureError("\(file.lastPathComponent): not a fixture") }
        return Fixture(
            name: name, events: events,
            steps: try steps.map { step in
                guard case .object(let object) = step, object.count == 1,
                    let only = object.first
                else { throw FixtureError("\(name): a step needs one member") }
                return (only.key, only.value)
            })
    }
}

private struct FixtureError: Error, CustomStringConvertible {
    var description: String
    init(_ description: String) { self.description = description }
}

private func text(_ value: JSONValue?) throws -> String {
    guard case .string(let text) = value else { throw FixtureError("expected a string") }
    return text
}

@Test(
    "RIG-REN-001, RIG-EVT-001/002/003: every shared checkpoint matches")
func everyCheckpointMatches() throws {
    let fixtures = try load()
    // Comparisons of a replica's checkpoint, over all fixtures.
    var checkpoints = 0
    for fixture in fixtures {
        var log: [String: JSONValue] = [:]
        for event in fixture.events { log[try text(event["id"])] = event }
        #expect(log.count == fixture.events.count, "\(fixture.name): event IDs")
        var replicas: [SessionID: Replica] = [:]
        // Whether the client may send its unanswered commands again.
        var resend: [SessionID: Bool] = [:]
        var checks = 0

        func receive(_ value: JSONValue, _ at: String) throws {
            let frame = try HostFrame(value)
            let session: SessionID? =
                switch frame {
                case .attached(let body): body.session
                case .snapshot(let body): body.session
                case .event(let body): body.session
                case .result(let body): body.session
                case .welcome, .closed, .ping, .pong: nil
                case .other: throw FixtureError("\(at): unknown frame")
                }
            if let session {
                switch replicas[session, default: Replica(session: session)].receive(frame) {
                case .attached(let confirmed): resend[session] = confirmed
                case .stopped: resend[session] = false
                default: break
                }
            } else {
                for key in replicas.keys { replicas[key]?.receive(frame) }
            }
        }

        /// The replica an expectation names, as its viewer sees it, with only
        /// the members in `keep`.
        func checkpoint(_ expected: JSONValue, _ keep: Set<String>, _ at: String) throws -> JSONValue {
            let session = try #require(expected["session"], "\(at)")
            let viewer = try #require(expected["viewer"], "\(at)")
            let replica = try #require(replicas[try session.decode(SessionID.self)], "\(at)")
            guard
                case .object(var actual) = try JSONValue(
                    encoding: replica.checkpoint(for: try viewer.decode(ActorID.self)))
            else { throw FixtureError("\(at): not an object") }
            actual = actual.filter { keep.contains($0.key) }
            actual["session"] = session
            actual["viewer"] = viewer
            return .object(actual)
        }

        for (index, (kind, value)) in fixture.steps.enumerated() {
            let at = "\(fixture.name) step \(index + 1)"
            switch kind {
            case "attach":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let attach = replicas[session, default: Replica(session: session)].attach()
                #expect(try JSONValue(encoding: attach) == value, "\(at)")
                checks += 1
            case "frame":
                try receive(value, at)
            case "deliver":
                guard case .array(let ids) = value else { throw FixtureError("\(at): not a list") }
                for id in ids {
                    let event = try #require(log[try text(id)], "\(at)")
                    try receive(.object(["kind": .string("event"), "body": event]), at)
                }
            case "disconnect":
                let session = try value.decode(SessionID.self)
                try #require(replicas[session] != nil, "\(at)")
                replicas[session]?.disconnected()
            case "unreadable":
                let session = try value.decode(SessionID.self)
                try #require(replicas[session] != nil, "\(at)")
                replicas[session]?.unreadable()
            case "command":
                let viewer = try #require(value["viewer"], "\(at)").decode(ActorID.self)
                let expected = try #require(value["command"], "\(at)")
                let command = try expected.decode(Command.self)
                var replica = try #require(replicas[command.session], "\(at)")
                let new = replica.command(for: viewer, id: command.id, body: command.body)
                let made = try #require(new, "\(at)")
                replicas[command.session] = replica
                #expect(try JSONValue(encoding: made) == expected, "\(at)")
                checks += 1
            case "resend":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let allowed = try #require(resend[session], "\(at)")
                #expect(value["allowed"] == .bool(allowed), "\(at)")
                checks += 1
            case "reconnect":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let sync = try #require(replicas[session], "\(at)").checkpoint(for: ActorID("any")!).sync
                guard case .closed(let reason) = sync else { throw FixtureError("\(at): still connected") }
                #expect(value["allowed"] == .bool(!reason.isFinal), "\(at)")
                checks += 1
            case "tools_may_run":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let state = try #require(replicas[session], "\(at)").state
                let turns = state.turns.filter { state.toolsMayRun(in: $0.id) }.map(\.id.description)
                #expect(value["turns"] == .array(turns.map(JSONValue.string)), "\(at)")
                checks += 1
            case "total_usage":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let state = try #require(replicas[session], "\(at)").state
                let total = try state.totalUsage.map { try JSONValue(encoding: $0) }
                #expect(value["total"] == total, "\(at)")
                checks += 1
            case "status":
                #expect(try checkpoint(value, ["cursor", "sync", "actions"], at) == value, "\(at)")
                checks += 1
                checkpoints += 1
            case "controls":
                #expect(try checkpoint(value, ["actions", "blocked"], at) == value, "\(at)")
                checks += 1
                checkpoints += 1
            case "expect":
                let all: Set = ["cursor", "sync", "state", "actions", "blocked"]
                #expect(try checkpoint(value, all, at) == value, "\(at)")
                checks += 1
                checkpoints += 1
            case "offered":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                let id = try #require(value["request"], "\(at)").decode(RequestID.self)
                let request = try #require(replicas[session]?.state.requests.first { $0.id == id }, "\(at)")
                var ids: [String] = []
                if case .approval(let approval) = request.ask {
                    ids = approval.options.filter(approval.offers).map(\.id.description)
                }
                #expect(value["options"] == .array(ids.map(JSONValue.string)), "\(at)")
                checks += 1
            case "sends_again":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                var replica = try #require(replicas[session], "\(at)")
                let ids = try replica.resend().map { try JSONValue(encoding: $0.id) }
                replicas[session] = replica
                #expect(value["commands"] == .array(ids), "\(at)")
                checks += 1
            case "settled":
                let session = try #require(value["session"], "\(at)").decode(SessionID.self)
                var replica = try #require(replicas[session], "\(at)")
                let settled = try replica.settled().map { settled in
                    var members: [String: JSONValue] = ["status": .string("unknown")]
                    if let outcome = settled.outcome {
                        guard case .object(let known) = try JSONValue(encoding: outcome) else {
                            throw FixtureError("\(at): not an object")
                        }
                        members = known
                    }
                    members["command"] = try JSONValue(encoding: settled.command.id)
                    return JSONValue.object(members)
                }
                replicas[session] = replica
                #expect(value["commands"] == .array(settled), "\(at)")
                checks += 1
            default:
                throw FixtureError("\(at): unknown step \(kind)")
            }
        }
        #expect(checks > 0, "\(fixture.name) checks nothing")
    }
    try report(fixtures: fixtures.count, checkpoints: checkpoints)
}

/// Says how much was compared and where, in the file that ZRIG_REPLAY_REPORT
/// names. ios/scripts/sim-replay.sh asks for it, to know that this ran at all and
/// that it ran in a simulator, which is the only place where these are set.
private func report(fixtures: Int, checkpoints: Int) throws {
    let environment = ProcessInfo.processInfo.environment
    guard let path = environment["ZRIG_REPLAY_REPORT"], !path.isEmpty else { return }
    let line = [
        "fixtures=\(fixtures)", "checkpoints=\(checkpoints)",
        "device=\(environment["SIMULATOR_MODEL_IDENTIFIER"] ?? "none")",
        "ios=\(environment["SIMULATOR_RUNTIME_VERSION"] ?? "none")",
        "from=\(directory?.lastPathComponent ?? "none")",
    ].joined(separator: " ")
    try (line + "\n").write(toFile: path, atomically: true, encoding: .utf8)
}

private struct LogKey: Hashable {
    var session: SessionID
    var incarnation: IncarnationID
}

/// The committed events of each session and incarnation, by sequence. One that
/// starts from a snapshot cannot be replayed and is left out.
private func logs(_ fixture: Fixture) throws -> [LogKey: [UInt64: Event]] {
    var logs: [LogKey: [UInt64: Event]] = [:]
    for value in fixture.events {
        let event = try Event(value)
        let key = LogKey(session: event.session, incarnation: event.cursor.incarnation)
        #expect(logs[key]?[event.cursor.sequence] == nil, "\(fixture.name): two events at one place")
        logs[key, default: [:]][event.cursor.sequence] = event
    }
    return logs.filter { $0.value[1] != nil }
}

private func replay(_ log: [UInt64: Event], upTo sequence: UInt64) throws -> SessionState {
    var state = SessionState()
    for sequence in 1...sequence { state.apply(try #require(log[sequence])) }
    return state
}

@Test("RIG-EVT-002: a live replica equals an ordered replay")
func liveReplicasEqualAnOrderedReplay() throws {
    var checks = 0
    for fixture in try load() {
        let logs = try logs(fixture)
        for (kind, expected) in fixture.steps where kind == "expect" {
            guard expected["sync"]?["status"] == .string("live"), let cursor = expected["cursor"],
                let session = expected["session"]
            else { continue }
            let cursorValue = try cursor.decode(Cursor.self)
            let key = LogKey(
                session: try session.decode(SessionID.self), incarnation: cursorValue.incarnation)
            guard let log = logs[key] else { continue }
            let state = try JSONValue(encoding: replay(log, upTo: cursorValue.sequence))
            #expect(state == expected["state"], "\(fixture.name) at \(cursorValue.sequence)")
            checks += 1
        }
    }
    #expect(checks > 0)
}

@Test(
    "RIG-REC-001: a snapshot after any commit, and the rest, equal the whole log")
func aSnapshotAndTheRestEqualTheWholeLog() throws {
    func frame(_ kind: String, _ body: [String: JSONValue]) throws -> HostFrame {
        let value = JSONValue.object(["kind": .string(kind), "body": .object(body)])
        return try HostFrame(parsing: JSONEncoder().encode(value))
    }
    var checks = 0
    for fixture in try load() {
        for (key, log) in try logs(fixture) {
            let head = try #require(log.keys.max())
            let whole = try replay(log, upTo: head)
            for (sequence, last) in log where last.endsCommit {
                var replica = Replica(session: key.session)
                let number = JSONValue.integer(Int64(replica.attach().attach))
                let session = try JSONValue(encoding: key.session)
                replica.receive(
                    try frame(
                        "attached",
                        [
                            "session": session, "attach": number,
                            "incarnation": try JSONValue(encoding: key.incarnation),
                            "head": .integer(Int64(sequence)), "next": .string("snapshot"),
                        ]))
                let snapshot = try frame(
                    "snapshot",
                    [
                        "schema": .integer(0), "session": session, "attach": number,
                        "cursor": try JSONValue(encoding: last.cursor),
                        "event": try JSONValue(encoding: last.id),
                        "state": try JSONValue(encoding: replay(log, upTo: sequence)),
                    ])
                #expect(replica.receive(snapshot) == .applied(0), "\(fixture.name) at \(sequence)")
                for next in log.keys.sorted() where next > sequence {
                    replica.receive(.event(try #require(log[next])))
                }
                #expect(replica.sync == .live, "\(fixture.name) from \(sequence)")
                #expect(replica.state == whole, "\(fixture.name) from \(sequence)")
                checks += 1
            }
        }
    }
    #expect(checks > 0)
}

@Test("RIG-EVT-003: reading and writing a shared event keeps every member")
func everySharedEventSurvivesARewrite() throws {
    for fixture in try load() {
        for value in fixture.events {
            let event = try Event(value)
            #expect(try JSONValue(encoding: event) == value, "\(fixture.name)")
        }
    }
}

@Test("RIG-AUTH-003: this version gets a request's digest exactly when it knows all that is asked")
func digestsOfSharedRequests() throws {
    var known: [Bool: Int] = [:]
    for fixture in try load() {
        for value in fixture.events where value["kind"] == .string("request.opened") {
            guard let raw = value["body"]?["ask"], let ask = try? raw.decode(Ask.self) else { continue }
            let sent = try #require(try value["body"]?["digest"]?.decode(WireString.self))
            #expect(raw.digest == sent, "\(fixture.name)")
            let whole = try JSONValue(encoding: ask) == raw
            #expect((ask.digest == sent) == whole, "\(fixture.name)")
            known[whole, default: 0] += 1
        }
    }
    #expect(known[true] != nil && known[false] != nil)
}

@Test("RIG-AUTH-003: every reader works out the same digest from what it has read")
func sharedDigests() throws {
    for line in try wire("digests").joined() {
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        try #require(parts.count == 2)
        let ask = try json(parts[1]).decode(Ask.self)
        #expect(ask.digest == WireString(parts[0]), "\(line)")
    }
}

/// The lines of a raw-text file, in the groups that empty lines separate.
private func wire(_ name: String) throws -> [[String]] {
    let file = try #require(directory).appendingPathComponent("wire/\(name).txt")
    var groups: [[String]] = [[]]
    for line in try String(contentsOf: file, encoding: .utf8).split(separator: "\n", omittingEmptySubsequences: false) {
        if line.hasPrefix("#") { continue }
        if line.isEmpty {
            groups.append([])
        } else {
            groups[groups.count - 1].append(String(line))
        }
    }
    groups.removeAll(where: \.isEmpty)
    try #require(!groups.isEmpty, "\(name)")
    return groups
}

@Test("RIG-EVT-003: the shared raw text is read or refused as the contract says")
func sharedRawText() throws {
    for line in try wire("refused").joined() {
        #expect(throws: (any Error).self, "\(line)") { try HostFrame(parsing: Data(line.utf8)) }
    }
    for line in try wire("accepted").joined() {
        let read = try HostFrame(parsing: Data(line.utf8))
        guard case .event(let event) = read else { continue }
        var expected = try #require(StrictJSON.parse(Data(line.utf8))["body"])
        if case .object(var members) = expected {
            members["skippable"] = members["skippable"] ?? .bool(false)
            members["ends_commit"] = members["ends_commit"] ?? .bool(false)
            expected = .object(members)
        }
        #expect(try JSONValue(encoding: event) == expected, "\(line)")
    }
    for group in try wire("same") {
        let frames = try group.map { try HostFrame(parsing: Data($0.utf8)) }
        for other in frames { #expect(other == frames[0], "\(group[0])") }
    }
    for group in try wire("different") {
        let frames = try group.map { try HostFrame(parsing: Data($0.utf8)) }
        for (index, one) in frames.enumerated() {
            #expect(!frames[..<index].contains(one), "\(group[index])")
        }
    }
}

@Test("RIG-AUTH-003: each mode has the word that the shared example shows")
func eachModeHasTheWordOfTheExample() throws {
    let example = try #require(try load().first { $0.name == "fresh-start" })
    let modes = try example.events.compactMap { event -> RunMode? in
        guard try text(event["session"]) == "ses_1", try text(event["kind"]) == "run.starting" else { return nil }
        return try event["body"]?["mode"]?.decode(RunMode.self)
    }
    #expect(modes == [.edits, .readsAndEdits, .sandbox, RunMode(rawValue: "something new")])
}

// The table that says how text from outside is drawn, here as in the terminal.

private struct Drawn: Decodable {
    var name: String
    var `in`: String
    var exact: [String]
    var lines: [String]
    var inline: String
}

@Test("RIG-AUTH-003, RIG-REN-001: text from outside is drawn as the shared table says")
func drawnAsTheTableSays() throws {
    let file = try #require(sharedPath("ZRIG_TEXT_TABLE", "fixtures/text/untrusted.json"))
    let cases = try JSONDecoder().decode([Drawn].self, from: Data(contentsOf: file))
    try #require(!cases.isEmpty)
    for each in cases {
        // By scalar: Swift's `==` on String would take two spellings as one.
        func scalars(_ lines: [String]) -> [[Unicode.Scalar]] { lines.map { Array($0.unicodeScalars) } }
        #expect(scalars(Shown.exactLines(each.in)) == scalars(each.exact), "\(each.name): exact")
        #expect(scalars(Shown.lines(each.in)) == scalars(each.lines), "\(each.name): lines")
        #expect(scalars([Shown.inline(each.in)]) == scalars([each.inline]), "\(each.name): inline")
    }
}

@Test("RIG-REN-001: a quoted name is one line of at most the characters asked for")
func quotedNames() {
    #expect(Shown.quoted("ab", limit: 2) == "‹ab›")
    #expect(Shown.quoted("abc", limit: 2) == "‹ab…›")
    #expect(Shown.quoted("a\nb", limit: 20) == "‹a<U+000A>b›")
}

/// The text of one line in the order the text engine draws it, from the left,
/// without the marks that `inStoredOrder` adds.
private func drawn(_ line: String) -> String {
    let font = CTFontCreateWithName("Menlo" as CFString, 12, nil)
    let key = NSAttributedString.Key(kCTFontAttributeName as String)
    let typeset = CTLineCreateWithAttributedString(NSAttributedString(string: line, attributes: [key: font]))
    var placed: [(x: CGFloat, index: Int)] = []
    for run in CTLineGetGlyphRuns(typeset) as! [CTRun] {
        let count = CTRunGetGlyphCount(run)
        var positions = [CGPoint](repeating: .zero, count: count)
        var indices = [CFIndex](repeating: 0, count: count)
        CTRunGetPositions(run, CFRange(location: 0, length: 0), &positions)
        CTRunGetStringIndices(run, CFRange(location: 0, length: 0), &indices)
        placed += zip(positions, indices).map { pair in (x: pair.0.x, index: pair.1) }
    }
    let units = Array(line.utf16)
    let order = placed.sorted { $0.x < $1.x }.map { units[$0.index] }.filter { $0 != 0x200E && $0 != 0x202D }
    return String(decoding: order, as: UTF16.self)
}

@Test("RIG-AUTH-003: what is approved is drawn in the order it is stored")
func drawnInStoredOrder() {
    // Hebrew between punctuation, at the start of a line, and Arabic.
    let command = "cp (\u{5D0}\u{5D1}\u{5D2}) \"1\""
    for text in [command, "\u{5E9}\u{5DC} -- \u{5D0}.", "\u{645}\u{631} > x", "rm -rf build"] {
        #expect(drawn(Shown.inStoredOrder(Shown.exact(text))) == text)
    }
    // The check can tell: left to itself the engine turns the letters around.
    #expect(drawn(command) != command)
}

@Test("RIG-AUTH-003: text from outside cannot end the stored order")
func storedOrderCannotBeEnded() {
    // Every mark that could, and every character that ends a paragraph.
    let hostile = "a\u{202C}\u{2069}\u{2029}\u{85}\r\u{1C}\u{1D}\u{1E}b\n\u{202E}c\u{2067}\u{61C}\u{200F}"
    let out = Shown.inStoredOrder(Shown.exact(hostile))
    let controls: [ClosedRange<UInt32>] = [
        0x0D...0x0D, 0x1C...0x1E, 0x85...0x85, 0x61C...0x61C, 0x200E...0x200F, 0x2029...0x202E, 0x2066...0x2069,
    ]
    let left = out.unicodeScalars.map(\.value).filter { value in controls.contains { $0.contains(value) } }
    #expect(left == [0x200E, 0x202D, 0x200E, 0x202D])
}

