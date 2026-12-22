import Foundation
import Testing
import ZrigKit

private func drain(_ decoder: inout FrameDecoder) throws -> [String] {
    var frames: [String] = []
    while let frame = try decoder.next() {
        frames.append(String(decoding: frame, as: UTF8.self))
    }
    return frames
}

@Test("Frames survive every split across reads")
func splitReads() throws {
    let stream =
        try encodeFrame(Data("{\"a\":1}".utf8), limit: 100)
        + encodeFrame(Data("{\"b\":2}".utf8), limit: 100)
    for cut in 0...stream.count {
        var decoder = FrameDecoder()
        decoder.append(stream.prefix(cut))
        var frames = try drain(&decoder)
        decoder.append(stream.dropFirst(cut))
        frames += try drain(&decoder)
        #expect(frames == ["{\"a\":1}", "{\"b\":2}"], "split at \(cut)")
    }
}

@Test("A bad length fails from the header and stays failed")
func badLength() {
    let cases: [(Data, FrameError)] = [
        (Data([0, 0, 0, 0]), .empty),
        (Data([0, 0, 0x10, 0x01]), .tooLarge(length: 4097, limit: 4096)),
        (Data("GET ".utf8), .tooLarge(length: 0x4745_5420, limit: 4096)),
    ]
    for (header, expected) in cases {
        var decoder = FrameDecoder()
        decoder.append(header)
        #expect(throws: expected) { try drain(&decoder) }
        decoder.append(Data([0, 0, 0, 1, 0x31]))
        #expect(throws: expected) { try drain(&decoder) }
    }
}

@Test("The limit can rise between two frames of one read")
func raisedLimit() throws {
    let small = Data("{}".utf8)
    let large = Data(repeating: 0x20, count: FrameLimit.beforeAuthentication + 1)
    var decoder = FrameDecoder()
    decoder.append(try encodeFrame(small, limit: 100) + encodeFrame(large, limit: FrameLimit.fromHost))
    let first = try decoder.next()
    #expect(first == small)
    decoder.limit = FrameLimit.fromHost
    let second = try decoder.next()
    #expect(second == large)
}

@Test("Outbound frames are limited too")
func outboundLimit() {
    #expect(throws: FrameError.empty) { try encodeFrame(Data(), limit: 10) }
    #expect(throws: FrameError.tooLarge(length: 11, limit: 10)) {
        try encodeFrame(Data(count: 11), limit: 10)
    }
}
