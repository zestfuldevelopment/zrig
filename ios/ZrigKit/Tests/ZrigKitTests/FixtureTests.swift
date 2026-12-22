import Foundation
import Testing
import ZrigKit

// The golden fixtures the Rust core also runs. This mirrors
// crates/zrig-core/tests/fixtures.rs. The fixtures are not on main yet, so these
// tests are reported as skipped until they are.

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
        let fixture = try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: file))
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
    "RIG-REN-001, RIG-EVT-001/002/003: every shared checkpoint matches",
    .enabled(if: directory != nil))
func everyCheckpointMatches() throws {
    for fixture in try load() {
        var log: [String: JSONValue] = [:]
        for event in fixture.events { log[try text(event["id"])] = event }
        #expect(log.count == fixture.events.count, "\(fixture.name): event IDs")
        var replicas: [SessionID: Replica] = [:]
        var checks = 0

        func receive(_ value: JSONValue, _ at: String) throws {
            let frame = try value.decode(HostFrame.self)
            let session: SessionID? =
                switch frame {
                case .attached(let body): body.session
                case .snapshot(let body): body.session
                case .event(let body): body.session
                case .result(let body): body.session
                case .welcome, .closed: nil
                case .other: throw FixtureError("\(at): unknown frame")
                }
            if let session {
                replicas[session, default: Replica(session: session)].receive(frame)
            } else {
                for key in replicas.keys { replicas[key]?.receive(frame) }
            }
        }

        for (index, (kind, value)) in fixture.steps.enumerated() {
            let at = "\(fixture.name) step \(index + 1)"
            switch kind {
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
            case "expect":
                guard case .object(var expected) = value,
                    let session = expected.removeValue(forKey: "session"),
                    let viewer = expected.removeValue(forKey: "viewer")
                else { throw FixtureError("\(at): incomplete expectation") }
                let replica = try #require(replicas[try session.decode(SessionID.self)], "\(at)")
                let actual = try JSONValue(
                    encoding: replica.checkpoint(for: try viewer.decode(ActorID.self)))
                #expect(actual == .object(expected), "\(at)")
                checks += 1
            default:
                throw FixtureError("\(at): unknown step \(kind)")
            }
        }
        #expect(checks > 0, "\(fixture.name) checks nothing")
    }
}

@Test("RIG-EVT-003: reading and writing a shared event keeps every member", .enabled(if: directory != nil))
func everySharedEventSurvivesARewrite() throws {
    for fixture in try load() {
        for value in fixture.events {
            let event = try value.decode(Event.self)
            #expect(try JSONValue(encoding: event) == value, "\(fixture.name)")
        }
    }
}
