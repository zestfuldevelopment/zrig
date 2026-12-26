import Testing

@testable import ZrigKit

private func entries(_ count: Int) -> [UInt64] {
    (0..<count).map { UInt64($0) * 3 + 5 }
}

private func row(_ window: ListWindow, _ count: Int, pinned: Set<Int> = []) -> ListWindow.Shown {
    window.shown(entries(count), pinned: pinned.contains)
}

@Test("RIG-REN-001: the newest entries are shown, and how many are not is counted")
func theNewestAreShown() {
    #expect(row(ListWindow(), 0).row == 0..<0)
    #expect(row(ListWindow(), 50).row == 0..<50)
    #expect(row(ListWindow(), 50).earlier == 0)
    let long = row(ListWindow(), 200)
    #expect(long.row == 150..<200)
    #expect(long.earlier == 150)
    #expect(long.later == 0)
    // New ones take the place of the oldest while the newest are followed.
    #expect(row(ListWindow(), 201).row == 151..<201)
}

@Test("RIG-AUTH-003: what is open is on screen wherever the row is")
func theOpenAreShown() {
    let old = row(ListWindow(), 200, pinned: [3, 4, 160])
    #expect(old.above == [3, 4])
    #expect(old.below == [])
    #expect(old.earlier == 148)

    var window = ListWindow()
    for _ in 1...4 { window.goEarlier(entries(400)) }
    let back = row(window, 400, pinned: [2, 399])
    #expect(back.row == 150..<300)
    #expect(back.above == [2])
    #expect(back.below == [399])
    #expect(back.earlier == 149)
    #expect(back.later == 99)
}

@Test("RIG-REN-001: going back adds a step each time, and the row never grows past its limit")
func goingBack() {
    var window = ListWindow()
    let all = entries(2000)
    window.goEarlier(all)
    #expect(row(window, 2000).row == 1900..<2000)
    window.goEarlier(all)
    #expect(row(window, 2000).row == 1850..<2000)
    window.goEarlier(all)
    #expect(row(window, 2000).row == 1800..<1950)
    #expect(row(window, 2000).later == 50)
    for _ in 1...50 {
        window.goEarlier(all)
        #expect(row(window, 2000).row.count <= ListWindow.most)
    }
    #expect(row(window, 2000).row == 0..<150)
    #expect(row(window, 2000).earlier == 0)
    // And on again, to the newest.
    for _ in 1...37 { window.goLater(all) }
    #expect(row(window, 2000).row == 1850..<2000)
    window.reachedEnd(all)
    #expect(window.from == nil)
    #expect(row(window, 2000).row == 1950..<2000)
}

@Test("RIG-REN-001: what somebody has gone back to stays while the session goes on")
func theSessionGoesOn() {
    var window = ListWindow()
    window.hold(entries(200))
    #expect(row(window, 200).row == 150..<200)
    // Newer entries join below, and nothing leaves at the top.
    #expect(row(window, 260).row == 150..<260)
    #expect(row(window, 500).row == 150..<300)
    #expect(row(window, 500).later == 200)
    // The end of what is shown is not the newest: the row stays.
    window.reachedEnd(entries(500))
    #expect(row(window, 500).row == 150..<300)
    // Holding again changes nothing.
    window.hold(entries(500))
    #expect(row(window, 500).row == 150..<300)
    window.reset()
    #expect(row(window, 500).row == 450..<500)
}

@Test("RIG-REN-001: what is unfolded is not taken away by following the newest again")
func whatIsUnfoldedStays() {
    var window = ListWindow()
    window.hold(entries(200))
    // Unfolded, and still among the newest: nothing is lost by following.
    window.reachedEnd(entries(200), keeping: [entries(200)[160]])
    #expect(window.from == nil)
    // By now it would no longer be among them.
    window.hold(entries(200))
    window.reachedEnd(entries(240), keeping: [entries(200)[160]])
    #expect(row(window, 240).row == 150..<240)
    window.reachedEnd(entries(240))
    #expect(row(window, 240).row == 190..<240)
}
