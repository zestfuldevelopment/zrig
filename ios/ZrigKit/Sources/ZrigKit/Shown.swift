// Text from outside, as it may be drawn (RIG-AUTH-003, RIG-REN-001). The rules
// are the terminal's (crates/zrig-terminal/src/text.rs), and both are held to
// fixtures/text/untrusted.json. Only the drawing changes: what is sent and what
// is compared stay the bytes that came.

/// Text that a provider, a tool, a person or the network wrote, made to look
/// like what it is. No view draws such text without passing it through here.
public enum Shown {
    /// What a person is about to approve: nothing is dropped, and everything
    /// that would not show is spelled out, as `<U+202E>`.
    public static func exact(_ text: String) -> String { exactLines(text).joined(separator: "\n") }

    /// Other text. Colour sequences are dropped and invisible characters spelled
    /// out, but the joiners that emoji and several scripts need stay.
    public static func text(_ text: String) -> String { lines(text).joined(separator: "\n") }

    /// One line inside a sentence of ours. ‹ and › delimit it there, so they
    /// cannot appear in it.
    public static func inline(_ text: String) -> String {
        var out = ""
        for scalar in text.unicodeScalars {
            if isVisible(scalar, exact: false) && scalar != "‹" && scalar != "›" {
                out.unicodeScalars.append(scalar)
            } else {
                spell(scalar, into: &out)
            }
        }
        return out
    }

    /// `inline`, between ‹ and › and at most `limit` characters of it.
    public static func quoted(_ text: String, limit: Int) -> String {
        let line = inline(text)
        return line.count > limit ? "‹\(line.prefix(limit))…›" : "‹\(line)›"
    }

    /// `shown`, to be drawn in the order it is stored, left to right, whatever
    /// letters it holds: for what a person approves, where the order that is read
    /// has to be the order that runs. `shown` comes from `exact`, which leaves
    /// nothing from outside that could end this. For the screen only: what is
    /// read aloud is `shown` itself.
    public static func inStoredOrder(_ shown: String) -> String {
        // A left-to-right mark, so that the line starts from the left, and an
        // override, which ends with the line.
        shown.split(separator: "\n", omittingEmptySubsequences: false)
            .map { "\u{200E}\u{202D}" + $0 }
            .joined(separator: "\n")
    }

    public static func exactLines(_ text: String) -> [String] { split(text, exact: true) }

    public static func lines(_ text: String) -> [String] { split(text, exact: false) }

    /// Combining marks kept on one base character. More can paint over other rows.
    private static let maxMarks = 8

    private static func spell(_ scalar: Unicode.Scalar, into out: inout String) {
        let hex = String(scalar.value, radix: 16, uppercase: true)
        out += "<U+" + String(repeating: "0", count: max(0, 4 - hex.count)) + hex + ">"
    }

    private static func isVisible(_ scalar: Unicode.Scalar, exact: Bool) -> Bool {
        // Default-ignorable letters and marks that draw nothing.
        switch scalar.value {
        case 0x034F, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x3164, 0xFFA0: return false
        default: break
        }
        switch scalar.properties.generalCategory {
        case .control, .lineSeparator, .paragraphSeparator, .unassigned, .surrogate: return false
        // Joiners shape emoji and several scripts and cannot reorder text.
        case .format: return !exact && (scalar.value == 0x200C || scalar.value == 0x200D)
        case .privateUse: return !exact
        case .spaceSeparator: return !exact || scalar == " "
        default:
            let selector = (0xFE00...0xFE0F).contains(scalar.value) || (0xE0100...0xE01EF).contains(scalar.value)
            return !(exact && selector)
        }
    }

    /// The bytes of a complete colour (SGR) sequence's scalars from `start`, or 0.
    private static func colourLength(_ scalars: [Unicode.Scalar], from start: Int) -> Int {
        guard start + 2 < scalars.count, scalars[start] == "\u{1b}", scalars[start + 1] == "[" else { return 0 }
        var end = start + 2
        while end < scalars.count, ("0"..."9").contains(scalars[end]) || scalars[end] == ";" || scalars[end] == ":" {
            end += 1
        }
        return end < scalars.count && scalars[end] == "m" ? end - start + 1 : 0
    }

    private static func split(_ text: String, exact: Bool) -> [String] {
        // By scalar: a Character would take a mark, or CR and LF, as one with
        // its neighbour.
        let scalars = Array(text.unicodeScalars)
        var lines: [String] = []
        var line = ""
        var marks = 0
        var next = 0
        while next < scalars.count {
            if !exact {
                let colour = colourLength(scalars, from: next)
                if colour > 0 {
                    next += colour
                    continue
                }
            }
            let scalar = scalars[next]
            next += 1
            let category = scalar.properties.generalCategory
            if category == .nonspacingMark || category == .enclosingMark {
                marks += 1
                if marks > maxMarks {
                    if exact { spell(scalar, into: &line) }
                    continue
                }
            } else {
                marks = 0
            }
            switch scalar {
            case "\n":
                lines.append(line)
                line = ""
            // A CRLF line ending; a lone CR would rewrite the line, so show it.
            case "\r" where !exact && next < scalars.count && scalars[next] == "\n": break
            case "\t" where !exact: line += "    "
            default:
                if isVisible(scalar, exact: exact) {
                    line.unicodeScalars.append(scalar)
                } else {
                    spell(scalar, into: &line)
                }
            }
        }
        if !line.isEmpty || lines.isEmpty { lines.append(line) }
        return lines
    }
}
