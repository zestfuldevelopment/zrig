import Foundation
import ZrigKit

/// A file or directory another part of the repository owns. `variable` can point
/// at a copy that is not in this checkout yet.
func sharedPath(_ variable: String, _ repositoryPath: String) -> URL? {
    let url: URL
    if let override = ProcessInfo.processInfo.environment[variable], !override.isEmpty {
        url = URL(fileURLWithPath: override)
    } else {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { root.deleteLastPathComponent() }  // ios/ZrigKit/Tests/ZrigKitTests/<file>
        url = root.appendingPathComponent(repositoryPath)
    }
    return FileManager.default.fileExists(atPath: url.path) ? url : nil
}

func json(_ text: String) throws -> JSONValue {
    try StrictJSON.parse(Data(text.utf8))
}

/// The body of an event. A request gets the digest that its host would send.
func withDigest(_ body: String) throws -> String {
    guard let ask = try json(body)["ask"] else { return body }
    return body.replacingOccurrences(of: #""digest":"d""#, with: #""digest":"\#(ask.digest)""#)
}

func frame(_ text: String) throws -> HostFrame {
    try HostFrame(parsing: Data(text.utf8))
}
