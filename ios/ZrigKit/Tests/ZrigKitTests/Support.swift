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
    try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8))
}

func frame(_ text: String) throws -> HostFrame {
    try JSONDecoder().decode(HostFrame.self, from: Data(text.utf8))
}
