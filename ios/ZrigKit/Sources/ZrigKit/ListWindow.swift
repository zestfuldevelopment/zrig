/// Which entries of a session are on screen. The app's list is a plain one,
/// because a lazy one freezes (ZRIG-125), and a plain one builds all it holds: so
/// it holds few. The entries are given by their sequences, oldest first.
public struct ListWindow: Equatable, Sendable {
    /// What is shown of the newest entries, and what each step back or on adds.
    public static let step = 50
    /// The most entries in a row on screen.
    public static let most = 150

    /// The earliest entry of the row, by its sequence, once the reader has gone
    /// back. Nil while the newest are followed.
    public private(set) var from: UInt64?

    public init() {}

    /// What the list shows. Every index is one of the entries given.
    public struct Shown: Equatable, Sendable {
        /// Older entries that are on screen wherever the row is.
        public var above: [Int]
        /// The entries in a row.
        public var row: Range<Int>
        /// Newer entries that are on screen wherever the row is.
        public var below: [Int]
        /// How many older and newer entries are not on screen.
        public var earlier: Int
        public var later: Int
    }

    /// An entry that is `pinned` is shown wherever the row is: an open request
    /// and what belongs to it, and a tool that may still be running.
    public func shown(_ sequences: [UInt64], pinned: (Int) -> Bool) -> Shown {
        let row = row(sequences)
        let above = (0..<row.lowerBound).filter(pinned)
        let below = (row.upperBound..<sequences.count).filter(pinned)
        return Shown(
            above: above, row: row, below: below,
            earlier: row.lowerBound - above.count,
            later: sequences.count - row.upperBound - below.count)
    }

    /// One step back.
    public mutating func goEarlier(_ sequences: [UInt64]) {
        begin(at: row(sequences).lowerBound - Self.step, sequences)
    }

    /// One step on, towards the newest.
    public mutating func goLater(_ sequences: [UInt64]) {
        let row = row(sequences)
        // The row moves only once it is as long as it may be.
        begin(at: max(row.lowerBound, min(row.upperBound + Self.step, sequences.count) - Self.most), sequences)
    }

    /// The reader is not at the newest end: what is being read stays.
    public mutating func hold(_ sequences: [UInt64]) {
        if from == nil { begin(at: row(sequences).lowerBound, sequences) }
    }

    /// The reader is at the end of what is shown. If that is the newest entry,
    /// the newest are followed again, unless that would take away one of `keeping`,
    /// which the reader has unfolded.
    public mutating func reachedEnd(_ sequences: [UInt64], keeping: [UInt64] = []) {
        guard row(sequences).upperBound == sequences.count else { return }
        let newest = sequences.suffix(Self.step).first ?? 0
        if keeping.allSatisfy({ $0 >= newest }) { from = nil }
    }

    /// For another history, where the sequences mean other entries.
    public mutating func reset() {
        from = nil
    }

    private mutating func begin(at index: Int, _ sequences: [UInt64]) {
        guard !sequences.isEmpty else { return }
        from = sequences[min(max(0, index), sequences.count - 1)]
    }

    private func row(_ sequences: [UInt64]) -> Range<Int> {
        let newest = max(0, sequences.count - Self.step)
        guard let from else { return newest..<sequences.count }
        // Never less than the newest step, also if entries have gone.
        let lower = min(sequences.firstIndex { $0 >= from } ?? newest, newest)
        return lower..<min(sequences.count, lower + Self.most)
    }
}

extension SessionState {
    /// The items that are on screen however old they are: what an open request is
    /// about, and tools that may still be running.
    public var itemsAlwaysShown: Set<ItemID> {
        var shown = Set(requests.filter { $0.status == .pending }.compactMap(\.item))
        for item in items where item.kind == .tool && item.outcome?.mayStillRun ?? true {
            shown.insert(item.id)
        }
        return shown
    }
}
