/// What the views draw. PROVISIONAL: the fields follow the session protocol
/// draft (ZRIG-12) once it exists. It carries no decoding, so that nothing here
/// can be mistaken for the wire contract.
public struct SessionViewState: Equatable, Sendable {
    public var connection: ConnectionStatus
    public var items: [ConversationItem]
    public var requests: [PendingRequest]
    public var interrupt: InterruptStatus?
    /// What the projection says can be done. Views offer nothing else.
    public var actions: Set<SessionAction>

    public init(
        connection: ConnectionStatus = .disconnected,
        items: [ConversationItem] = [],
        requests: [PendingRequest] = [],
        interrupt: InterruptStatus? = nil,
        actions: Set<SessionAction> = []
    ) {
        self.connection = connection
        self.items = items
        self.requests = requests
        self.interrupt = interrupt
        self.actions = actions
    }

    /// Nothing is actionable unless the view is current.
    public func allows(_ action: SessionAction) -> Bool {
        connection == .live && actions.contains(action)
    }
}

public enum ConnectionStatus: Equatable, Sendable {
    case disconnected
    case connecting
    case catchingUp
    case live
    /// Terminal. The client stops retrying.
    case revoked
    case failed(String)
}

public enum InterruptStatus: Equatable, Sendable {
    case requested, acknowledged, unresolved
}

public enum SessionAction: Hashable, Sendable {
    case submit
    case interrupt
    case decide(requestID: String, revision: UInt64)
}

public enum ConversationItem: Equatable, Identifiable, Sendable {
    case message(id: String, role: MessageRole, text: String)
    case tool(ToolCall)
    case unsupported(id: String, type: String)

    public var id: String {
        switch self {
        case .message(let id, _, _), .unsupported(let id, _): id
        case .tool(let call): call.id
        }
    }
}

public enum MessageRole: Equatable, Sendable {
    case user, assistant
}

public struct ToolCall: Equatable, Sendable {
    public enum Status: Equatable, Sendable { case running, succeeded, failed, unresolved }

    public var id: String
    public var name: String
    public var status: Status
    public var input: String
    public var output: String

    public init(id: String, name: String, status: Status, input: String, output: String = "") {
        self.id = id
        self.name = name
        self.status = status
        self.input = input
        self.output = output
    }
}

/// A question or approval the host is waiting on. Only typed events create one;
/// message text never does (RIG-REN-002).
public struct PendingRequest: Equatable, Identifiable, Sendable {
    public enum Kind: Equatable, Sendable { case question, approval }

    public struct Option: Equatable, Identifiable, Sendable {
        public var id: String
        public var label: String

        public init(id: String, label: String) {
            self.id = id
            self.label = label
        }
    }

    public var id: String
    public var revision: UInt64
    public var kind: Kind
    public var prompt: String
    public var scope: String
    public var options: [Option]

    public init(id: String, revision: UInt64, kind: Kind, prompt: String, scope: String = "", options: [Option]) {
        self.id = id
        self.revision = revision
        self.kind = kind
        self.prompt = prompt
        self.scope = scope
        self.options = options
    }
}
