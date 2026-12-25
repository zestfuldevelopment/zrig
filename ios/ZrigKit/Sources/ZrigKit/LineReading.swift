/// Whether a line that must be read before something is allowed has been on screen.
///
/// A line that fits in the room there is has to be whole on screen. A line that is
/// taller than that room can never be, so it counts once every part of it has been.
public struct LineReading: Sendable {
    /// What can be seen, in the line's own points: 0 is its top.
    public struct Sight: Equatable, Sendable {
        /// How tall the line is.
        public var height: Double
        /// The top and the bottom of the room it is shown in.
        public var from: Double
        public var to: Double

        public init(height: Double, from: Double, to: Double) {
            self.height = height
            self.from = from
            self.to = to
        }
    }

    /// The height that `seen` belongs to. Another height is another layout of the
    /// words, such as at another text size.
    private var height = 0.0
    /// The parts that have been on screen, apart from each other and in order.
    private var seen: [(from: Double, to: Double)] = []
    /// A point to spare, for rounding.
    private static let spare = 1.0

    public init() {}

    /// Takes in what can be seen now, and says whether that is enough to allow.
    public mutating func look(_ sight: Sight) -> Bool {
        let spare = Self.spare
        if abs(sight.height - height) > spare {
            height = sight.height
            seen = []
        }
        let part = (from: max(sight.from, 0), to: min(sight.to, sight.height))
        if part.to > part.from { add(part) }
        if sight.from <= spare, sight.to >= sight.height - spare { return true }
        guard sight.height > sight.to - sight.from + spare, let first = seen.first else { return false }
        return seen.count == 1 && first.from <= spare && first.to >= sight.height - spare
    }

    private mutating func add(_ part: (from: Double, to: Double)) {
        var joined = part
        var apart: [(from: Double, to: Double)] = []
        for other in seen {
            if other.to + Self.spare < joined.from || joined.to + Self.spare < other.from {
                apart.append(other)
            } else {
                joined = (min(joined.from, other.from), max(joined.to, other.to))
            }
        }
        seen = (apart + [joined]).sorted { $0.from < $1.from }
    }
}
