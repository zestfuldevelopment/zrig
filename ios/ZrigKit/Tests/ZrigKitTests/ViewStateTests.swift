import Testing
import ZrigKit

@Test("RIG-REN-001: nothing is actionable unless the view is live")
func actionsNeedLiveConnection() {
    let decide = SessionAction.decide(requestID: "r1", revision: 1)
    var state = SessionViewState(connection: .live, actions: [decide, .interrupt])
    #expect(state.allows(decide))
    #expect(!state.allows(.decide(requestID: "r1", revision: 2)))
    #expect(!state.allows(.submit))
    for status: ConnectionStatus in [.disconnected, .connecting, .catchingUp, .revoked, .failed("x")] {
        state.connection = status
        #expect(!state.allows(decide))
        #expect(!state.allows(.interrupt))
    }
}
