// Why an approval for which the host gives no basis cannot be allowed
// (RIG-AUTH-003). The words are the terminal's, where they fit a phone.

/// `provider` is that of the run the request is from, and nil where that is not
/// known. A version that zrig has not checked is named, being the likely reason.
/// Both names come from outside: quoted, cut short and kept on one line, so that
/// neither can pass for words of ours.
public func noBasisRefusal(provider: RunProvider?) -> String {
    let cannot = "cannot tell whether this would widen access"
    guard let provider, !provider.isTested else { return "Refused: zrig \(cannot)" }
    guard let version = provider.version else {
        return "Refused: zrig does not know the provider's version, and \(cannot)"
    }
    return "Refused: zrig has not checked version \(Shown.quoted(version.text, limit: 24)) "
        + "on \(Shown.quoted(provider.host.text, limit: 24)), and \(cannot)"
}
