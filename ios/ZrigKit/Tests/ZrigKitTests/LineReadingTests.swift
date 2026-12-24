import Testing

@testable import ZrigKit

/// A line 150 points tall in a room `room` points tall, scrolled so that the room
/// begins `from` points below the line's top.
private func sight(_ from: Double, room: Double, height: Double = 150) -> LineReading.Sight {
    LineReading.Sight(height: height, from: from, to: from + room)
}

/// A function, because `#expect` cannot call a method that changes its value.
private func saw(_ reading: inout LineReading, _ sight: LineReading.Sight) -> Bool {
    reading.look(sight)
}

@Test("RIG-AUTH-003: a line that fits has to be whole on screen")
func aLineThatFits() {
    var reading = LineReading()
    #expect(!saw(&reading, sight(-200, room: 300)))
    // Its foot is below the room.
    #expect(!saw(&reading, sight(-200, room: 300, height: 250)))
    #expect(saw(&reading, sight(-20, room: 300)))
    // Seen once is not enough while it can be whole: scrolled half out, it is cut.
    #expect(!saw(&reading, sight(100, room: 300)))
    // A point of rounding is not a cut.
    #expect(saw(&reading, sight(0.5, room: 300)))
}

@Test("RIG-AUTH-003: a line taller than the room counts once every part has been on screen")
func aLineTallerThanTheRoom() {
    var reading = LineReading()
    // Scrolled up from below the line, 60 points at a time.
    #expect(!saw(&reading, sight(160, room: 75)))
    #expect(!saw(&reading, sight(110, room: 75)))
    #expect(!saw(&reading, sight(60, room: 75)))
    #expect(saw(&reading, sight(-10, room: 75)))
    // And it stays read, wherever the line is now.
    #expect(saw(&reading, sight(300, room: 75)))
}

@Test("RIG-AUTH-003: the beginning and the end of a tall line are not all of it")
func theBeginningAndTheEndAreNotAll() {
    var reading = LineReading()
    #expect(!saw(&reading, sight(-20, room: 60)))
    #expect(!saw(&reading, sight(110, room: 60)))
    // The middle, at last.
    #expect(saw(&reading, sight(35, room: 80)))
}

@Test("RIG-AUTH-003: what was read at one size of the words does not count at another")
func anotherSizeIsReadAgain() {
    var reading = LineReading()
    #expect(!saw(&reading, sight(0, room: 100)))
    #expect(saw(&reading, sight(60, room: 100)))
    // Its end alone, which would be all that was missing had the rest been kept.
    #expect(!saw(&reading, sight(140, room: 100, height: 200)))
    #expect(!saw(&reading, sight(0, room: 80, height: 200)))
    #expect(saw(&reading, sight(70, room: 80, height: 200)))
}

@Test("RIG-AUTH-003: a line that is nowhere near the screen has not been read")
func awayFromTheScreen() {
    var reading = LineReading()
    #expect(!saw(&reading, sight(400, room: 75)))
    #expect(!saw(&reading, sight(-400, room: 75)))
    #expect(!saw(&reading, LineReading.Sight(height: 150, from: 70, to: 70)))
}
