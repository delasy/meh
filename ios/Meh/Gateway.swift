import Foundation
import MehPhone
import Network
import Observation
import Synchronization
import UIKit

struct ReplyTo: Equatable, Sendable {
    let icon: String?
    let title: String
    let detail: String?
    let snippet: String
    let isOpenOnly: Bool
    let hasSnapshot: Bool
    let snapshotPath: String?
    let canJump: Bool

    static func from(_ value: Any?) -> ReplyTo? {
        guard let map = value as? [String: Any],
            let title = map["title"] as? String,
            !title.isEmpty
        else { return nil }
        return ReplyTo(
            icon: (map["icon"] as? String).flatMap { $0.isEmpty ? nil : $0 },
            title: title,
            detail: (map["detail"] as? String).flatMap { $0.isEmpty ? nil : $0 },
            snippet: map["snippet"] as? String ?? "",
            isOpenOnly: map["is_open_only"] as? Bool ?? false,
            hasSnapshot: map["has_snapshot"] as? Bool ?? false,
            snapshotPath: (map["snapshot_path"] as? String).flatMap { $0.isEmpty ? nil : $0 },
            canJump: map["can_jump"] as? Bool ?? true
        )
    }

    var accessibleLabel: String {
        var parts: [String] = []
        if icon != nil { parts.append(title) }
        if let detail { parts.append(detail) }
        if !snippet.isEmpty { parts.append(snippet) }
        let body = parts.joined(separator: ", ")
        return body.isEmpty ? title : "Replying to \(body)"
    }
}

enum RowState: String, Codable, Sendable {
    case needsYou = "needs_you"
    case failed
    case unread
    case working
    case later
    case quiet
}

struct ProjectIconInfo: Codable, Hashable, Sendable {
    let kind: String
    let label: String?
    let tint: Int?
    let glyph: String?
    let imageSum: String?
    let fadesOnDark: Bool?
    let fadesOnLight: Bool?
}

struct SidebarArtifact: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let icon: String
    let hasErrors: Bool
    let pinned: Bool?
    let canPin: Bool?

    var isPinned: Bool { pinned ?? false }
    var isPinnable: Bool { canPin ?? false }
}

struct SidebarRow: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let thread: String
    let title: String
    let state: RowState
    let forYou: Bool
    let working: Bool
    let aloud: String
    let project: String?
    let projectId: String?
    let projectIcon: ProjectIconInfo?
    let asks: String?
    let detail: String
    let pr: PullRequests?
    let moves: [ThreadMove]
    let dropTargets: [DropTarget]
    let spaceId: String?
    let artifacts: [SidebarArtifact]?
    let totalArtifacts: Int?
    let artifactsExpanded: Bool?
}

struct ThreadMove: Codable, Hashable, Sendable {
    let `do`: String
    let name: String
}

struct DropTarget: Codable, Hashable, Sendable {
    let group: String
    let hasPlaces: Bool
    let unchanged: [String?]
}

struct SidebarPage: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let extensionId: String
    let page: String?
    let name: String
    let by: String?
    let icon: String
    let place: Where
    let pinned: Bool?
    let unread: String?

    var isPinned: Bool { pinned ?? false }

    private enum CodingKeys: String, CodingKey {
        case id, extensionId = "extension", page, name, by, icon, place, pinned, unread
    }
}

struct SidebarPageGroup: Codable, Identifiable, Equatable, Sendable {
    let name: String
    let pages: [SidebarPage]
    var id: String { name }
}

struct SidebarSection: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let group: String
    let folded: Bool?
    let hides: HiddenRows?
    let rows: [SidebarRow]
}

struct HiddenRows: Codable, Equatable, Sendable {
    let state: RowState
    let says: String
}

struct PullRequest: Codable, Hashable, Sendable {
    let number: Int
    let title: String
    let url: String
    let icon: String
    let tone: Tone
    let status: String
    let says: String
}

struct PullRequests: Codable, Hashable, Sendable {
    let icon: String
    let tone: Tone
    let words: String
    let says: String
    let each: [PullRequest]
}

extension Gateway {
    func open(_ pr: PullRequest) {
        tell(["ask": "open_link", "url": pr.url])
    }
}

struct SpaceInfo: Codable, Equatable, Sendable {
    let `where`: String
    let deviceName: String?
    let deviceIcon: String?
    let deviceState: String?
    let online: Bool?
    let unavailable: String?
    let hasBegun: Bool
    let picksItsModel: Bool
    let notice: String?
    let view: String?
}

struct ThreadInfo: Codable, Equatable, Sendable {
    let title: String
    let project: String
    let projectName: String
    let projectIcon: String
    let projectTile: ProjectIconInfo?
    let space: SpaceInfo?
    let worker: String
    let workerName: String
    let workerIcon: String
    let workerState: String
    let isThere: Bool
    let online: Bool
    let prompt: String
    let profile: String
    let profileName: String?
    let profileIcon: String?
    let profileSays: String?
    let usageSays: String?
    let model: String
    let modelName: String
    let pinned: Bool
    let archived: Bool
    let expired: Bool
    let stoppable: Bool
    let canSetGoal: Bool
    let canPromote: Bool?
    let marks: Marks?
    let asksToArchive: Question?
    let pr: PullRequests?
    let inAnotherProject: Bool
    let parent: String?
    let parentTitle: String?
    let top: String?
    let lastActiveMs: UInt64

    var livesAway: String? {
        isThere ? nil : "\(workerName) is \(workerState.lowercased()), and this conversation lives there"
    }
}

struct Marks: Codable, Equatable, Sendable {
    let `do`: String
    let icon: String
    let words: String
}

struct Question: Codable, Equatable, Sendable {
    let title: String
    let text: String
    let button: String
}

struct ProjectInfo: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
}

struct SpeechWord: Codable, Identifiable, Equatable, Sendable {
    let word: String
    let heardAs: [String]

    var id: String { word }
}

struct ClientSwitch: Codable, Hashable, Sendable {
    let scope: String
    let title: String
    let detail: String
    let on: Bool
}

struct DeviceAction: Codable, Hashable, Sendable {
    let label: String
    let action: String
    let device: String
    let question: String?
    let danger: Bool?
}

struct DeviceInfo: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let icon: String
    let kind: String?
    let gateway: Bool
    let you: Bool
    let state: String
    let says: String
    let isShort: Bool
    let mark: RowState?
    let needs: [DeviceNeed]
    let switches: [ClientSwitch]?
    let canChangeScopes: Bool?
    let canRename: Bool?
    let canManage: Bool?
    let online: Bool
    let suspended: Bool?
    let worker: Bool
    let agents: [String]
    let agentNames: String
    let tags: [String]
    let system: String
    let graphics: String?
    let release: String
}

struct DeviceNeed: Codable, Hashable, Sendable {
    let words: String
    let state: RowState
    let signIn: String?
    let button: String?
    let actions: [DeviceAction]?
}

struct ProfileDevice: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let icon: String
    let signedIn: Bool
    let canSignIn: Bool
    let detail: String
}

struct AgentUpdateBehind: Codable, Identifiable, Equatable, Sendable {
    let device: String
    let name: String
    let version: String
    let words: String
    let wentWrong: Bool

    var id: String { device }
}

struct AgentUpdateInfo: Codable, Equatable, Sendable {
    let name: String
    let title: String
    let checked: String
    let act: String?
    let behind: [AgentUpdateBehind]
}

struct ProfileInfo: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let agent: String
    let harness: String
    let icon: String
    let account: String
    let group: String?
    let needs: String?
    let says: String
    let isLow: Bool
    let needsYou: Bool
    let lacksAModel: Bool?
    let key: String?
    let provider: String?
    let same: [String]
    let signInButton: String?
    let signInOn: String?
    let isShared: Bool
    let canSignInAgain: Bool
    let signInMethod: String?
    let devices: [ProfileDevice]
    let devicesSay: String
    let removeSummary: String
    let limits: ProfileLimits?
    let agentUpdate: AgentUpdateInfo?
    let hasUpdate: Bool
    let aloud: String
}

struct AgentChoice: Codable, Identifiable, Equatable, Sendable {
    let harness: String
    let name: String
    let icon: String
    let siteName: String?
    var id: String { harness }
}

struct SignInPrompt: Equatable, Sendable {
    let profile: String
    let device: String?
    let habitat: String?
}

struct Todo: Codable, Identifiable, Equatable, Sendable {
    let key: String
    let words: String
    let icon: String
    let isWarning: Bool
    let signIn: String?
    let inBrowser: Bool
    let canWait: Bool
    let actions: [DeviceAction]?
    let openDevices: Bool?
    let proof: [Proof]?
    var id: String { key }
}

enum SignInSheet: Identifiable, Equatable, Sendable {
    case profile(SignInPrompt)
    case page(URL)

    var id: String {
        switch self {
        case .profile(let prompt): prompt.profile
        case .page: "page"
        }
    }
}

struct AgentSignInState: Codable, Equatable, Sendable {
    let stage: String
    let url: String?
    let code: String?
    let refused: String?
    let profile: String?
    let why: String?
}

struct LastOpen: Codable, Equatable, Sendable {
    let thread: String?
    let covered: Bool
}

struct WentOn: Equatable, Sendable {
    let thread: String?
    let project: String?
    let from: String?
}

struct PinnedArtifact: Codable, Equatable, Identifiable, Sendable {
    let id: String
    let name: String
    let icon: String
    let thread: String?
}

struct GlobalArtifact: Codable, Equatable, Identifiable, Sendable {
    let id: String
    let name: String
    let icon: String
    let version: Int?
    let pinned: Bool?
}

private struct ViewHeard: Codable {
    let synced: Bool
    let greeting: String
    let allQuiet: String
    let workers: Int
    let pages: [SidebarPage]?
    let pinnedArtifacts: [PinnedArtifact]?
    let globalArtifacts: [GlobalArtifact]?
    let pageGroups: [SidebarPageGroup]?
    let unpinnedPagesUnread: String?
    let sections: [SidebarSection]
    let canReorderThreads: Bool
    let waiting: [String]
    let last: LastOpen?
    let threads: [String: ThreadInfo]
    let projects: [ProjectInfo]
    let devices: [DeviceInfo]
    let devicesSay: String
    let devicesAreOld: Bool
    let manages: Bool
    let canOperate: Bool?
    let canCreateSpace: Bool?
    let words: [SpeechWord]
    let profiles: [ProfileInfo]
    let connectors: [ConnectorInfo]?
    let skillSources: [SkillSourceInfo]?
    let extensions: [ExtensionInfo]?
    let settings: SettingsSummary?
    let todos: [Todo]
    let signIns: [String]
    let groups: [String]
    let agentChoices: [AgentChoice]
    let waysToPay: WaysToPay
    let news: RowState?
    let updates: [UpdateLine]
    let updating: UpdateMark?
    let unread: [NotificationLine]
    let automationFindings: [AutomationFindingLine]?
    let pushRelay: Bool
    let newNeedsProject: Bool?
    let history: NotificationHistory?
}

struct Alert: Sendable {
    let threads: [String]
    let why: String
    let text: String
    let title: String?
    let question: String?
    let choices: [String]
}

extension Data {
    static func handed(_ path: Any?) -> Data? {
        (path as? String).flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0), options: .mappedIfSafe) }
    }
}

enum PageAsk: Sendable {
    case open(URL)
    case copy(String)
    case copyPicture(Data, mime: String)

    init?(_ said: [String: Any]) {
        switch said["heard"] as? String {
        case "open_link":
            guard let url = (said["url"] as? String).flatMap(URL.init(string:)) else { return nil }
            self = .open(url)
        case "copy":
            if let text = said["text"] as? String {
                self = .copy(text)
            } else if let bytes = Data.handed(said["picture"]), let mime = said["mime"] as? String {
                self = .copyPicture(bytes, mime: mime)
            } else {
                return nil
            }
        default: return nil
        }
    }
}

struct Trouble: Error, LocalizedError, Sendable {
    let text: String
    var errorDescription: String? { text }
}

enum Standing: Equatable, Sendable {
    case starting
    case unpaired
    case connecting
    case online
    case offline(String)
    case suspended(String)
    case removed(String)
    case tooOld(String)
}

private final class Listener: @unchecked Sendable {
    weak var gateway: Gateway?
    let films = Mutex<[UInt64: Film]>([:])
}

private let hear: MehHear = { context, said in
    guard let context, let said else { return }
    let text = String(cString: said)
    let listener = Unmanaged<Listener>.fromOpaque(context).takeUnretainedValue()
    DispatchQueue.main.async {
        MainActor.assumeIsolated { listener.gateway?.heard(text) }
    }
}

private let see: MehSee = { context, seen in
    guard let context, let seen = seen?.pointee, let frame = Frame(seen) else { return }
    let listener = Unmanaged<Listener>.fromOpaque(context).takeUnretainedValue()
    listener.films.withLock { $0[seen.watching] }?.take(frame)
}

@MainActor
@Observable
final class Gateway {
    static let scenario = UserDefaults.standard.string(forKey: "MehMock").flatMap { $0.isEmpty ? nil : $0 }

    enum ShutOut: String, Equatable {
        case blocked
        case removed
    }

    var standing: Standing = .starting
    var shutOut: ShutOut?
    var gatewayEpoch = 0
    var pairingFromBlocked = false
    var gatewayName: String?
    var gatewayKey: String?
    var gatewayAddress: String?
    var pushRelay = true
    var lastHeardAt: Date?
    private(set) var syncNote: SyncNote?
    var outboxWaiting = 0
    var isNetworkSatisfied = true
    var networkLabel = "Online"
    var you: String?
    private(set) var greeting = ""
    private(set) var allQuiet = ""
    private(set) var workers = 0
    var pinnedPages: [SidebarPage] = []
    var pinnedArtifacts: [PinnedArtifact] = []
    var globalArtifacts: [GlobalArtifact] = []
    var pageGroups: [SidebarPageGroup] = []
    var unpinnedPagesUnread: String?
    var sections: [SidebarSection] = []
    var canReorderThreads = false
    var waiting: [String] = []
    var last: LastOpen?
    var threads: [String: ThreadInfo] = [:]
    var projects: [ProjectInfo] = []
    var devices: [DeviceInfo] = []
    var devicesSay = ""
    var devicesAreOld = false
    var manages = false
    var canOperate = true
    var canCreateSpace = false
    var spaceForm: SpaceFormState?
    var permissionSheet: PermissionSheetState?
    var words: [SpeechWord] = []
    var profiles: [ProfileInfo] = []
    var connectors: [ConnectorInfo] = []
    var skillSources: [SkillSourceInfo] = []
    var extensions: [ExtensionInfo] = []
    var settingsSummary: SettingsSummary = .empty
    var groups: [String] = []
    var agentChoices: [AgentChoice] = []
    var waysToPay: WaysToPay?
    private(set) var todos: [Todo] = []
    private(set) var signIns: [String] = []
    var signInSheet: SignInSheet?
    var chatGptCallback: String?
    var agentSignIn: AgentSignInState?
    var panelOpen: OpenPanel?
    private var openScreens: OpenScreens?
    private(set) var start: StartChoices?
    private(set) var models: [String: ChoiceList] = [:]
    private(set) var news: RowState?
    private(set) var updates: [UpdateLine] = []
    private(set) var updating: UpdateMark?
    private(set) var unread: [NotificationLine] = []
    private(set) var automationFindings: [AutomationFindingLine] = []
    private(set) var history: NotificationHistory?
    var hasView = false
    var isSynced = false
    private(set) var newNeedsProject = false
    var pageWaiting: [String: String] = [:]
    var toasts: [Toast] = []
    var coveringSheets = 0
    var isToastsVisible = false
    @ObservationIgnored var announcedToasts: Set<UInt64> = []
    @ObservationIgnored private var reportedToastsVisible: Bool?
    var answered: Set<String> = []
    var drafts: [String: String] = [:]
    var draftCursorAtStart: [String: Int] = [:]
    private(set) var attached: [String: [Attached]] = [:]
    private(set) var pendingAttachments: [String: [PendingAttachment]] = [:]
    private(set) var replyTo: [String: ReplyTo] = [:]
    var artifactOrigin: [String: ArtifactOrigin] = [:]
    @ObservationIgnored private var pendingCancels: [UUID: () -> Void] = [:]
    var dragged = 0
    var touched = 0
    var invited: String?
    struct GoToArtifact: Equatable {
        let id: String
        let name: String
    }

    var open: String?
    var goTo: String?
    var goToArtifact: GoToArtifact?
    var typesIn: String?
    var replyPickedFromPanel: String?
    var wentOn: WentOn?
    var found: HeardFound?
    var startOver: String?
    var left: String?
    var usage: Usage?
    var showsUsage: String?
    var deviceLoad: DeviceLoad?
    var keyPage: KeyPage?
    private(set) var skillsHeard = 0
    private(set) var savings: [Saving] = []
    let speech: Speech
    let lock = Lock()
    let awake = Awake()
    let looks = Looks()
    let html = HtmlPageController()
    let artifact = ArtifactPageController()

    @ObservationIgnored weak var livePicture: LivePicture?
    @ObservationIgnored let pages = NSMapTable<NSString, PageHost>.strongToWeakObjects()
    @ObservationIgnored var pageAsked: ((PageAsk) -> Void)?
    @ObservationIgnored var alerted: ((Alert) -> Void)?
    @ObservationIgnored var signInAlerted: ((_ to: String, _ title: String) -> Void)?
    @ObservationIgnored var deviceAlerted: ((_ device: String, _ title: String, _ text: String) -> Void)?

    @ObservationIgnored private let exports = Exports()
    @ObservationIgnored private var phone: OpaquePointer?
    @ObservationIgnored private let listener = Listener()
    @ObservationIgnored private var replies: [UInt64: CheckedContinuation<Data, any Error>] = [:]
    @ObservationIgnored private var asked: UInt64 = 0
    @ObservationIgnored private var watched: UInt64 = 0
    @ObservationIgnored private var unsaved: [String: String] = [:]
    @ObservationIgnored private var saving: Task<Void, Never>?
    @ObservationIgnored private var draftsSet = 0
    @ObservationIgnored private var draftGenerations: [String: Int] = [:]
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var lastPathKey: String?

    static let newThread = "new"
    static let nowhere: NWEndpoint.Port = 9

    init(home: URL) {
        let speech = Speech()
        self.speech = speech
        listener.gateway = self
        let context = Unmanaged.passRetained(listener).toOpaque()
        try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        Self.keepOutOfBackups(home)
        phone = meh_phone_start(home.path, hear, see, context)
        lock.start(gateway: self)
        looks.start(gateway: self)
        html.start(gateway: self)
        artifact.start(gateway: self)
        sayZone()
        if let scenario = Self.scenario {
            let instant = UserDefaults.standard.bool(forKey: "MehMockInstant")
            tell(["ask": "mock", "scenario": scenario, "instant": instant])
        }
        speech.start(phone: phone, gateway: self)
        watchNetwork()
        raiseFenceInFront()
        if phone == nil {
            standing = .offline("This \(Platform.device) couldn't start its connection.")
        }
    }

    private func watchNetwork() {
        network.pathUpdateHandler = { [weak self] path in
            let isSatisfied = path.status == .satisfied
            let label = Self.describe(path)
            let interfaces = path.availableInterfaces.map(\.name).joined(separator: ",")
            let key = "\(isSatisfied)|\(label)|\(interfaces)"
            MainActor.assumeIsolated {
                guard let self else { return }
                let changed = self.lastPathKey != nil && self.lastPathKey != key
                self.lastPathKey = key
                self.isNetworkSatisfied = isSatisfied
                self.networkLabel = label
                if isSatisfied, changed, self.canLookAgain {
                    self.lookAgain()
                }
            }
        }
        network.start(queue: .main)
    }

    private nonisolated static func describe(_ path: NWPath) -> String {
        guard path.status == .satisfied else { return "Offline" }
        if path.usesInterfaceType(.wifi) { return "Wi-Fi" }
        if path.usesInterfaceType(.cellular) { return "Cellular" }
        if path.usesInterfaceType(.wiredEthernet) { return "Ethernet" }
        return "Online"
    }

    var canLookAgain: Bool {
        switch standing {
        case .connecting, .online, .offline, .suspended: true
        case .starting, .unpaired, .removed, .tooOld: false
        }
    }

    func lookAgain() {
        tell(["ask": "look_again"])
    }

    func refresh() async {
        let answer = Task { _ = try? await ask(["ask": "refresh"]) }
        await answer.value
    }

    var hasPages: Bool { !pageGroups.isEmpty || !globalArtifacts.isEmpty }
    var allPagesCount: Int {
        pageGroups.reduce(0) { $0 + $1.pages.count } + globalArtifacts.count
    }
    var pagesLabel: String {
        switch unpinnedPagesUnread {
        case "bad", "warn": "Pages, needs you"
        case .some: "Pages, new"
        case nil: "Pages"
        }
    }

    func page(for on: Where) -> SidebarPage? {
        guard let ext = on.page else { return nil }
        return pageGroups.lazy.flatMap(\.pages).first { $0.extensionId == ext && $0.page == on.named }
    }

    func pinPage(extension id: String, page: String?, pinned: Bool) {
        var ask: [String: Any] = ["ask": "pin_page", "extension": id, "pinned": pinned]
        if let page { ask["page"] = page }
        tell(ask)
    }

    func setConversationView(_ view: String) {
        tell(["ask": "set_conversation_view", "view": view])
    }

    func compose(project: String) {
        UserDefaults.standard.set(project, forKey: NewThreadScreen.lastProject)
        if start?.project != project { start = nil }
        tell(["ask": "compose", "project": project])
    }

    func flushOutbox(for timeout: Duration) async -> Bool {
        guard outboxWaiting > 0 else { return true }
        lookAgain()
        let deadline = ContinuousClock.now + timeout
        while outboxWaiting > 0, ContinuousClock.now < deadline, !Task.isCancelled {
            switch standing {
            case .unpaired, .removed, .tooOld: return false
            default: break
            }
            try? await Task.sleep(for: .milliseconds(250))
        }
        return outboxWaiting == 0
    }

    func sayZone() {
        let format = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .autoupdatingCurrent) ?? ""
        tell([
            "ask": "zone",
            "name": TimeZone.autoupdatingCurrent.identifier,
            "is_24_hour": !format.contains("a"),
        ])
    }

    private static func keepOutOfBackups(_ folder: URL) {
        var folder = folder
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    static var home: URL {
        if let asked = UserDefaults.standard.string(forKey: "MehHome") {
            return URL(fileURLWithPath: asked)
        }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent(Bundle.main.bundleIdentifier ?? "tools.meh.phone", isDirectory: true)
    }

    func heard(link url: URL) {
        guard url.scheme == "meh" else { return }
        if isBlocked {
            if url.host() == "pair" {
                invited = url.absoluteString
                pairingFromBlocked = true
            }
            return
        }
        if url.host() == "demo" {
            let name = url.path().trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            enterDemo(scenario: name.isEmpty ? "typical" : name)
            return
        }
        if url.host() == "thread" {
            tell(["ask": "open_link", "url": url.absoluteString])
            return
        }
        guard url.host() == "pair" else { return }
        switch standing {
        case .unpaired, .removed: invited = url.absoluteString
        default:
            toast(
                .cant,
                "This \(Platform.device) is paired with \(gatewayName ?? "a gateway") already.",
                more: "To pair it with another, unpair it in Settings first."
            )
        }
    }

    func enterDemo(scenario: String = "typical", instant: Bool = false) {
        guard !isBlocked else { return }
        switch standing {
        case .starting, .unpaired, .removed:
            keepDrafts()
            tell(["ask": "mock", "scenario": scenario, "instant": instant])
        default:
            toast(
                .cant,
                "This \(Platform.device) is paired with \(gatewayName ?? "a gateway") already.",
                more: "Unpair it in Settings first."
            )
        }
    }

    func toast(_ kind: Toast.Kind, _ what: String, more: String? = nil) {
        var ask: [String: Any] = ["ask": "toast", "kind": kind.rawValue, "what": what]
        if let more { ask["more"] = more }
        tell(ask)
    }

    func closeToast(_ id: UInt64) {
        toasts.removeAll { $0.id == id }
        tell(["ask": "close_toast", "toast": id])
    }

    func setToastsVisible(_ on: Bool) {
        isToastsVisible = on
        guard reportedToastsVisible != on else { return }
        reportedToastsVisible = on
        tell(["ask": "toasts_visible", "on": on, "frozen": Shot.asked != nil])
    }

    var cutOff: String? {
        switch standing {
        case .offline: "Can't reach \(gatewayName ?? "your gateway")"
        case .suspended: "This \(Platform.device) is blocked"
        case .tooOld: "meh is too old"
        case .starting, .unpaired, .connecting, .online, .removed: nil
        }
    }

    var isBlocked: Bool {
        shutOut == .blocked
    }

    var isRemoved: Bool {
        shutOut == .removed
    }

    var isShutOut: Bool {
        shutOut != nil
    }

    var hasConnectionBox: Bool {
        cutOff != nil && !isShutOut
    }

    func chose(_ thread: String? = nil) {
        var what: [String: Any] = ["ask": "chose"]
        what["thread"] = thread
        tell(what)
    }

    @discardableResult
    func ask(_ what: [String: Any], within limit: Duration? = nil) async throws -> Data {
        asked += 1
        let id = asked
        var what = what
        what["id"] = id
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { answer in
                if Task.isCancelled {
                    answer.resume(throwing: CancellationError())
                    return
                }
                replies[id] = answer
                tell(what)
                if let limit {
                    Task { [weak self] in
                        try? await Task.sleep(for: limit)
                        self?.replies.removeValue(forKey: id)?.resume(throwing: CancellationError())
                    }
                }
            }
        } onCancel: {
            Task { @MainActor [weak self] in
                self?.replies.removeValue(forKey: id)?.resume(throwing: CancellationError())
            }
        }
    }

    func askObject(_ what: [String: Any]) async throws -> [String: Any] {
        let data = try await ask(what)
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    }

    func type(_ text: String, in key: String) {
        touched += 1
        drafts[key] = text
        unsaved[key] = text
        guard saving == nil else { return }
        saving = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled else { return }
            self?.keepDrafts()
        }
    }

    func setGoal(in thread: String) {
        var goal = (drafts[thread] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if goal.split(maxSplits: 1, whereSeparator: \.isWhitespace).first == "/goal" {
            goal = goal.dropFirst("/goal".count).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        type("/goal \(goal)", in: thread)
        (goTo, typesIn) = (thread, thread)
    }

    func say(_ words: String, in key: String) {
        type(Words.below(words, drafts[key] ?? ""), in: key)
    }

    func send(_ what: [String: Any], from key: String) async throws -> Data {
        guard !isArriving(key) else { throw StillAttaching() }
        keepDrafts()
        var what = what
        what["text"] = drafts[key, default: ""]
        what["files"] = attached[key, default: []].map(\.id)
        return try await ask(what)
    }

    struct DraftVersion {
        let set: Int
        let generation: Int
    }

    @discardableResult
    func attach(_ file: Brought, to key: String, of version: DraftVersion) async throws -> String? {
        guard version.set == draftsSet, version.generation == draftGenerations[key, default: 0] else {
            try? FileManager.default.removeItem(at: file.at)
            return nil
        }
        do {
            let reply = try await askObject(["ask": "attach", "key": key, "name": file.name, "path": file.at.path, "set": version.set])
            return reply["id"] as? String
        } catch {
            try? FileManager.default.removeItem(at: file.at)
            throw error
        }
    }

    func detach(_ file: Attached, from key: String) {
        detach(fileId: file.id, from: key)
    }

    func detach(fileId: String, from key: String) {
        attached[key]?.removeAll { $0.id == fileId }
        tell(["ask": "detach", "key": key, "file": fileId])
    }

    func beginPending(_ items: [PendingAttachment], in key: String) -> DraftVersion {
        pendingAttachments[key, default: []].append(contentsOf: items)
        return DraftVersion(set: draftsSet, generation: draftGenerations[key, default: 0])
    }

    func isPending(_ id: UUID, in key: String) -> Bool {
        pendingAttachments[key]?.contains { $0.id == id } == true
    }

    func setPendingCancel(_ id: UUID, in key: String, _ cancel: @escaping () -> Void) {
        guard isPending(id, in: key) else {
            cancel()
            return
        }
        pendingCancels[id] = cancel
    }

    func updatePendingProgress(_ id: UUID, in key: String, progress: Int?) {
        guard let index = pendingAttachments[key]?.firstIndex(where: { $0.id == id }) else { return }
        if pendingAttachments[key]?[index].progress != progress {
            pendingAttachments[key]?[index].progress = progress
        }
    }

    func finishPending(_ id: UUID, in key: String) {
        pendingCancels.removeValue(forKey: id)
        pendingAttachments[key]?.removeAll { $0.id == id }
        if pendingAttachments[key]?.isEmpty == true {
            pendingAttachments.removeValue(forKey: key)
        }
    }

    func cancelPending(_ id: UUID, in key: String) {
        pendingAttachments[key]?.removeAll { $0.id == id }
        if pendingAttachments[key]?.isEmpty == true {
            pendingAttachments.removeValue(forKey: key)
        }
        pendingCancels.removeValue(forKey: id)?()
    }

    private func cancelAllPending(in key: String? = nil) {
        if let key {
            let removed = pendingAttachments.removeValue(forKey: key) ?? []
            for item in removed {
                pendingCancels.removeValue(forKey: item.id)?()
            }
            return
        }
        let cancels = Array(pendingCancels.values)
        pendingCancels = [:]
        pendingAttachments = [:]
        for cancel in cancels { cancel() }
    }

    func isArriving(_ key: String) -> Bool { !(pendingAttachments[key] ?? []).isEmpty }

    func isEmpty(_ key: String) -> Bool {
        attached[key, default: []].isEmpty
            && drafts[key, default: ""].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    func canSend(_ key: String) -> Bool {
        speech.talks(in: key) ? speech.talk?.sends == nil : !isEmpty(key) && !isArriving(key)
    }

    func clearReply(in key: String) {
        replyTo.removeValue(forKey: key)
        tell(["ask": "clear_reply", "key": key])
    }

    func clearArtifactOrigin(in key: String) {
        artifactOrigin.removeValue(forKey: key)
        tell(["ask": "clear_artifact_origin", "key": key])
    }

    func jumpToReply(thread: String) {
        tell(["ask": "jump_to_reply", "thread": thread])
    }

    func keepDrafts() {
        saving?.cancel()
        saving = nil
        for (key, text) in unsaved {
            tell(["ask": "draft", "key": key, "text": text, "set": draftsSet])
        }
        unsaved = [:]
    }

    func passOn(pageSaid raw: String, of thing: String) {
        guard let phone else { return }
        if !unsaved.isEmpty { keepDrafts() }
        let of = thing.isEmpty ? "null" : "\"\(thing)\""
        let attaching = isArriving(Self.newThread) ? "true" : "false"
        let attachingThread = (thing == ArtifactPageController.name)
            && artifact.state?.thread.map { isArriving($0) } == true
        let attachingThreadStr = attachingThread ? "true" : "false"
        let asked = "{\"ask\":\"page_said\",\"of\":\(of),\"attaching_new\":\(attaching),\"attaching_thread\":\(attachingThreadStr),\"said\":\(raw)}"
        meh_phone_ask(phone, asked)
    }

    func openPrompt(text: String, source: String?) {
        if !unsaved.isEmpty { keepDrafts() }
        tell([
            "ask": "open_prompt",
            "text": text,
            "source": source ?? NSNull(),
            "attaching_new": isArriving(Self.newThread),
        ])
    }

    func glass(_ does: [String: Any]) -> GlassDrawn? {
        guard let phone, let data = try? JSONSerialization.data(withJSONObject: does),
            let asked = String(data: data, encoding: .utf8)
        else { return nil }
        var drawn = Data()
        withUnsafeMutablePointer(to: &drawn) { pointer in
            meh_phone_glass(
                phone, asked,
                { context, said in
                    guard let context, let said else { return }
                    context.assumingMemoryBound(to: Data.self).pointee = Data(bytes: said, count: strlen(said))
                }, pointer)
        }
        return Self.read(GlassDrawn.self, from: drawn)
    }

    var fence: NWEndpoint.Port {
        phone.flatMap { NWEndpoint.Port(rawValue: meh_phone_fence($0)) } ?? Self.nowhere
    }

    private func raiseFence() {
        guard let phone else { return }
        _ = meh_phone_raise_fence(phone)
        for case let page as PageHost in pages.objectEnumerator()?.allObjects ?? [] { page.staysBehindTheFence() }
    }

    private func raiseFenceInFront() {
        NotificationCenter.default.addObserver(
            forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.raiseFence() } }
    }

    func tell(_ what: [String: Any]) {
        guard let phone,
            let data = try? JSONSerialization.data(withJSONObject: what),
            let text = String(data: data, encoding: .utf8)
        else { return }
        meh_phone_ask(phone, text)
    }

    func heard(_ text: String) {
        guard let data = text.data(using: .utf8),
            let said = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
            let kind = said["heard"] as? String
        else { return }
        switch kind {
        case "standing": hearStanding(said)
        case "sync_note": syncNote = SyncNote(said)
        case "lock": lock.hear(said)
        case "view": hearView(data)
        case "usage": usage = Self.read(Usage.self, from: data)
        case "device_load": deviceLoad = Self.read(DeviceLoad.self, from: data)
        case "key": keyPage = Self.read(KeyPage.self, from: data)
        case "models": models = Self.read(ThreadModels.self, from: data)?.each ?? [:]
        case "start": start = Self.read(StartChoices.self, from: data)
        case "space_form": spaceForm = Self.read(SpaceFormHeard.self, from: data)?.form
        case "permission_sheet": permissionSheet = Self.read(PermissionSheetHeard.self, from: data)?.sheet
        case "page":
            if let js = said["js"] as? String { pages.object(forKey: (said["of"] as? String ?? "") as NSString)?.run(js) }
        case "reload_page":
            pages.object(forKey: (said["of"] as? String ?? "") as NSString)?.load()
        case "waiting":
            if let thread = said["thread"] as? String, let waiting = said["waiting"] as? String {
                pageWaiting[thread] = waiting
            }
        case "reply": hearReply(said)
        case "open_link", "copy":
            if let ask = PageAsk(said) { pageAsked?(ask) }
        case "savings": savings = Self.read(SavingsHeard.self, from: data)?.savings ?? []
        case "save":
            if let path = said["path"] as? String { exports.save(URL(fileURLWithPath: path)) }
        case "go": goTo = said["thread"] as? String
        case "go_artifact":
            if let id = said["artifact"] as? String, !id.isEmpty {
                goToArtifact = GoToArtifact(id: id, name: said["name"] as? String ?? "Artifact")
            }
        case "went_on":
            wentOn = WentOn(
                thread: said["thread"] as? String, project: said["project"] as? String, from: said["from"] as? String
            )
        case "found":
            let groups = said["groups"] as? [[String: Any]] ?? []
            found = HeardFound(typed: said["typed"] as? String ?? "", groups: Sidebar.read(groups))
        case "start_over": startOver = said["project"] as? String
        case "left": left = said["project"] as? String ?? ""
        case "sign_in":
            if let profile = said["profile"] as? String {
                let (device, habitat) = (said["device"] as? String, said["habitat"] as? String)
                signInSheet = .profile(SignInPrompt(profile: profile, device: device, habitat: habitat))
            }
        case "sign_in_page":
            if let url = (said["url"] as? String).flatMap(URL.init(string:)) {
                if Platform.isMac { pageAsked?(.open(url)) } else { signInSheet = .page(url) }
            } else if case .page = signInSheet {
                signInSheet = nil
            }
        case "sign_in_alert":
            if let to = said["to"] as? String, let title = said["title"] as? String { signInAlerted?(to, title) }
        case "device_alert":
            if let device = said["device"] as? String, let title = said["title"] as? String {
                deviceAlerted?(device, title, said["text"] as? String ?? "")
            }
        case "chatgpt_callback":
            if let back = said["back"] as? String {
                chatGptCallback = back
            }
        case "agent_sign_in": agentSignIn = Self.read(AgentSignInState.self, from: data)
        case "screens": openScreens = Self.read(OpenScreens.self, from: data)
        case "glass": livePicture?.does("goes")
        case "open_panel": panelOpen = Self.read(OpenPanel.self, from: data)
        case "something_new": looks.hear(new: said)
        case "overview": looks.hear(overview: data)
        case "subthreads": looks.hear(subthreads: data)
        case "things": looks.hear(things: data)
        case "thing": looks.hear(thing: data)
        case "look": looks.hear(look: data)
        case "looks_are_old": looks.hear(old: said)
        case "clicking": looks.hear(clicking: said)
        case "copy_text":
            if let text = said["text"] as? String {
                UIPasteboard.general.string = text
            }
        case "open_html_step": html.handle(openStep: said)
        case "open_thread_from_html": html.handle(openThread: said)
        case "open_prompt_from_html": html.handle(openPrompt: said)
        case "confirm_html_action": html.handle(confirm: said)
        case "artifact": artifact.handle(data: data)
        case "artifact_source": artifact.handle(source: data)
        case "confirm_artifact_action": artifact.handle(confirm: said)
        case "recreate_artifact_web": artifact.recreateWeb()
        case "snapshot_artifact":
            if let evalId = said["eval_id"] as? String {
                artifact.snapshot(evalId: evalId)
            }
        case "artifact_origin":
            guard let key = said["key"] as? String else { return }
            if let raw = said["artifact_origin"] as? [String: Any],
               let id = raw["artifact"] as? String,
               let name = raw["name"] as? String {
                artifactOrigin[key] = ArtifactOrigin(artifact: id, name: name)
                if said["from_panel"] as? Bool == true {
                    typesIn = key
                    replyPickedFromPanel = key
                }
            } else {
                artifactOrigin.removeValue(forKey: key)
            }
        case "alert":
            guard let threads = said["threads"] as? [String], !threads.isEmpty else { return }
            alerted?(
                Alert(
                    threads: threads,
                    why: said["why"] as? String ?? "",
                    text: said["text"] as? String ?? "",
                    title: said["title"] as? String,
                    question: said["question"] as? String,
                    choices: said["choices"] as? [String] ?? []
                ))
        case "drafts":
            saving?.cancel()
            (saving, unsaved) = (nil, [:])
            cancelAllPending()
            draftsSet = (said["set"] as? NSNumber)?.intValue ?? 0
            draftGenerations = [:]
            draftCursorAtStart = [:]
            drafts = said["drafts"] as? [String: String] ?? [:]
            attached = (said["attached"] as? [String: Any] ?? [:]).mapValues(Attached.all)
            replyTo = (said["reply_to"] as? [String: Any] ?? [:]).compactMapValues(ReplyTo.from)
            artifactOrigin = (said["artifact_origin"] as? [String: Any] ?? [:]).compactMapValues { raw in
                guard let map = raw as? [String: Any],
                      let id = map["artifact"] as? String,
                      let name = map["name"] as? String else { return nil }
                return ArtifactOrigin(artifact: id, name: name)
            }
        case "replace_draft":
            guard let key = said["key"] as? String else { return }
            cancelAllPending(in: key)
            drafts[key] = said["text"] as? String ?? ""
            unsaved.removeValue(forKey: key)
            draftGenerations[key, default: 0] += 1
            if said["focus"] as? Bool == true {
                draftCursorAtStart.removeValue(forKey: key)
                typesIn = key
            } else {
                draftCursorAtStart[key, default: 0] += 1
            }
            if unsaved.isEmpty {
                saving?.cancel()
                saving = nil
            }
        case "put_back":
            changeDraft(said) { words, typed in Words.above(words, typed) }
        case "take":
            changeDraft(said) { words, typed in Words.without(words, typed) }
        case "attached":
            guard let key = said["key"] as? String else { return }
            attached[key] = Attached.all(said["attached"])
        case "reply_to":
            guard let key = said["key"] as? String else { return }
            if let next = ReplyTo.from(said["reply_to"]) {
                replyTo[key] = next
                typesIn = key
                if said["from_panel"] as? Bool == true {
                    replyPickedFromPanel = key
                }
            } else {
                replyTo.removeValue(forKey: key)
            }
        case "toasts":
            toasts = Self.read(ToastsHeard.self, from: data)?.toasts ?? []
        case "skills": skillsHeard += 1
        case "drawings": Drawings.shared.hear(said)
        case "project_icons": ProjectIcons.shared.hear(said)
        case "speech_model": speech.hear(model: said)
        case "speech": speech.hear(said)
        case "answered":
            if let thread = said["thread"] as? String { answered.insert(thread) }
        case "left_gateway":
            leavesItsGateway()
            ProjectIcons.shared.clear()
            UserDefaults.standard.removeObject(forKey: NewThreadScreen.lastProject)
            UserDefaults.standard.removeObject(forKey: FoldedSections.key)
            UserDefaults.standard.removeObject(forKey: "other_threads_open")
            PushRegistration.shared.clearGatewayCache()
            Notifications.shared.clearAll()
            gatewayEpoch += 1
        default: break
        }
    }

    private func changeDraft(_ said: [String: Any], _ change: (String, String) -> String) {
        guard let key = said["key"] as? String, let words = said["words"] as? String else { return }
        let typed = drafts[key] ?? ""
        let text = change(words, typed)
        guard text != typed else { return }
        drafts[key] = text
        unsaved[key] = text
        keepDrafts()
    }

    private func hearStanding(_ said: [String: Any]) {
        gatewayName = said["gateway"] as? String
        gatewayKey = said["gateway_key"] as? String
        gatewayAddress = said["address"] as? String
        outboxWaiting = (said["outbox_waiting"] as? NSNumber)?.intValue ?? 0
        if let ms = (said["last_heard_ms"] as? NSNumber)?.doubleValue {
            lastHeardAt = Date(timeIntervalSince1970: ms / 1000)
        }
        let nextShutOut = (said["shut_out"] as? String).flatMap(ShutOut.init(rawValue:))
        if nextShutOut != shutOut {
            shutOut = nextShutOut
            if nextShutOut != .blocked {
                pairingFromBlocked = false
            }
            if nextShutOut != nil {
                Notifications.shared.clearAll()
                toasts = []
            }
        }
        you = said["you"] as? String
        let why = said["why"] as? String ?? ""
        switch said["standing"] as? String {
        case "unpaired":
            standing = .unpaired
            pushRelay = true
            toasts = []
        case "connecting": standing = .connecting
        case "online": standing = .online
        case "offline": standing = .offline(why)
        case "suspended": standing = .suspended(why)
        case "removed": standing = .removed(why)
        case "too_old": standing = .tooOld(why)
        default: break
        }
    }

    private func leavesItsGateway() {
        lastHeardAt = nil
        syncNote = nil
        hasView = false
        isSynced = false
        pinnedPages = []
        pinnedArtifacts = []
        globalArtifacts = []
        pageGroups = []
        unpinnedPagesUnread = nil
        newNeedsProject = false
        draftCursorAtStart = [:]
        cancelAllPending()
        replyTo = [:]
        sections = []
        canReorderThreads = false
        threads = [:]
        canOperate = true
        canCreateSpace = false
        spaceForm = nil
        permissionSheet = nil
        start = nil
        models = [:]
        news = nil
        (updates, updating) = ([], nil)
        unread = []
        automationFindings = []
        history = nil
        (usage, showsUsage) = (nil, nil)
        deviceLoad = nil
        keyPage = nil
        connectors = []
        skillSources = []
        extensions = []
        settingsSummary = .empty
        (todos, signIns) = ([], [])
        signInSheet = nil
        panelOpen = nil
        toasts = []
        savings = []
        announcedToasts = []
        exports.clear()
        looks.leavesItsGateway()
        html.disconnect()
        artifact.disconnect()
        artifactOrigin.removeAll()
    }

    private static let decoder: JSONDecoder = {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }()

    static func read<T: Decodable>(_ kind: T.Type, from data: Data) -> T? {
        try? decoder.decode(kind, from: data)
    }

    private func hearView(_ data: Data) {
        guard let view = Self.read(ViewHeard.self, from: data) else { return }
        greeting = view.greeting
        allQuiet = view.allQuiet
        workers = view.workers
        pinnedPages = view.pages ?? []
        pinnedArtifacts = view.pinnedArtifacts ?? []
        globalArtifacts = view.globalArtifacts ?? []
        pageGroups = view.pageGroups ?? []
        unpinnedPagesUnread = view.unpinnedPagesUnread
        sections = view.sections
        canReorderThreads = view.canReorderThreads
        waiting = view.waiting
        last = view.last
        threads = view.threads
        projects = view.projects
        devices = view.devices
        devicesSay = view.devicesSay
        devicesAreOld = view.devicesAreOld
        manages = view.manages
        canOperate = view.canOperate ?? true
        canCreateSpace = view.canCreateSpace ?? false
        words = view.words
        profiles = view.profiles
        connectors = view.connectors ?? []
        skillSources = view.skillSources ?? []
        extensions = view.extensions ?? []
        settingsSummary = view.settings ?? .empty
        todos = view.todos
        signIns = view.signIns
        groups = view.groups
        agentChoices = view.agentChoices
        waysToPay = view.waysToPay
        news = view.news
        updates = view.updates
        updating = view.updating
        unread = view.unread
        automationFindings = view.automationFindings ?? []
        pushRelay = view.pushRelay
        newNeedsProject = view.newNeedsProject ?? false
        history = view.history
        isSynced = view.synced
        hasView = true
    }

    private func hearReply(_ said: [String: Any]) {
        guard let id = (said["id"] as? NSNumber)?.uint64Value, let answer = replies.removeValue(forKey: id) else {
            return
        }
        if let error = said["error"] as? String {
            answer.resume(throwing: Trouble(text: error))
            return
        }
        let ok = said["ok"] ?? NSNull()
        let data = (try? JSONSerialization.data(withJSONObject: ok, options: .fragmentsAllowed)) ?? Data("null".utf8)
        answer.resume(returning: data)
    }

    func screens(of thread: String) -> [OnScreen]? {
        openScreens.flatMap { $0.thread == thread ? $0.open : nil }
    }

    func watch(_ screen: ScreenRef, in thread: String, takesVideo: Bool) -> Stills {
        watched += 1
        let watching = watched
        return Stills(bufferingPolicy: .bufferingNewest(1)) { shows in
            listener.films.withLock { $0[watching] = Film(shows) }
            shows.onTermination = { [weak self] _ in
                Task { @MainActor in self?.unwatch(watching) }
            }
            tell(["ask": "watch", "watching": watching, "thread": thread, "screen": screen.said, "takes_video": takesVideo])
        }
    }

    private func unwatch(_ watching: UInt64) {
        listener.films.withLock { $0[watching] = nil }
        tell(["ask": "unwatch", "watching": watching])
    }

    func read(_ ids: [String]) {
        tell(["ask": "read_notifications", "ids": ids])
    }

    func dismissAutomationFindings(_ runs: [String]) {
        tell(["ask": "dismiss_automation_findings", "runs": runs])
    }

    var newsName: String {
        switch news {
        case .needsYou: "Inbox, needs you"
        case nil: updating == nil ? "Inbox" : "Inbox, updating"
        default: "Inbox, new"
        }
    }

    func signIn(_ to: String) {
        tell(["ask": "sign_in", "to": to])
    }

    func openSpaceForm(promoting thread: String? = nil) {
        var ask: [String: Any] = ["ask": "open_space_form"]
        if let thread { ask["promote"] = thread }
        tell(ask)
    }

    func updateSpaceForm(
        name: String? = nil,
        device: String? = nil,
        group: String?? = nil,
        toggleProject: String? = nil,
        brief: String? = nil
    ) {
        var ask: [String: Any] = ["ask": "update_space_form"]
        if let name { ask["name"] = name }
        if let device { ask["device"] = device }
        if let group { ask["group"] = group ?? NSNull() }
        if let toggleProject { ask["toggle_project"] = toggleProject }
        if let brief { ask["brief"] = brief }
        tell(ask)
    }

    func closeSpaceForm() {
        tell(["ask": "close_space_form"])
    }

    func createSpace() {
        tell(["ask": "create_space"])
    }

    func closePermissionSheet() {
        tell(["ask": "close_permission_sheet"])
    }

    func togglePermissionSkill(_ id: String) {
        tell(["ask": "toggle_permission_skill", "id": id])
    }

    func approvePermissionSheet() {
        tell(["ask": "approve_permission_sheet"])
    }

    func declinePermissionSheet() {
        tell(["ask": "decline_permission_sheet"])
    }

    func retryPermissionSheet() {
        tell(["ask": "retry_permission_sheet"])
    }

    func submitConnectorKey(header: String, secret: String) {
        tell(["ask": "submit_connector_key", "header": header, "secret": secret])
    }

    func startConnectSignIn() {
        tell(["ask": "start_connect_sign_in"])
    }

    func signInService(_ owner: String) {
        tell(["ask": "sign_in_service", "owner": owner])
    }

    func setNotifyFinished(_ on: Bool) {
        tell(["ask": "notify_finished", "on": on])
    }

    func setSkill(source: String, skillId: String, on: Bool, sum: String?) async throws {
        var payload: [String: Any] = ["ask": "set_skill", "source": source, "skill_id": skillId, "on": on]
        if let sum { payload["sum"] = sum }
        _ = try await ask(payload)
    }

    func putOff(_ key: String) {
        tell(["ask": "put_off", "key": key])
    }

    func turnScope(device: String, scope: String, on: Bool) {
        tell(["ask": "turn_scope", "device": device, "scope": scope, "on": on])
    }

    func renameDevice(_ device: String, name: String) {
        tell(["ask": "rename_device", "device": device, "name": name])
    }

    func suspendDevice(_ device: String) {
        tell(["ask": "suspend_device", "device": device])
    }

    func resumeDevice(_ device: String) {
        tell(["ask": "resume_device", "device": device])
    }

    func removeDevice(_ device: String) {
        tell(["ask": "remove_device", "device": device])
    }

    func deviceAction(_ action: DeviceAction) {
        switch action.action {
        case "settle":
            if let question = action.question {
                tell(["ask": "settle_question", "device": action.device, "question": question])
            }
        case "suspend":
            tell(["ask": "suspend_device", "device": action.device])
        case "resume":
            tell(["ask": "resume_device", "device": action.device])
        case "remove":
            tell(["ask": "remove_device", "device": action.device])
        default:
            break
        }
    }

    func stopSignIn() {
        signInSheet = nil
        tell(["ask": "stop_sign_in"])
    }

    var needsYou: [String] {
        waiting.filter { threads[$0] != nil }
    }

    func nextAfter(_ thread: String) -> String? {
        needsYou.first { $0 != thread }
    }
}

private enum Words {
    static func above(_ words: String, _ typed: String) -> String {
        if typed.isBlank { return words }
        return words.isBlank ? typed : "\(words)\n\n\(typed)"
    }

    static func below(_ words: String, _ typed: String) -> String {
        typed.isBlank ? words : "\(typed)\n\n\(words)"
    }

    static func without(_ words: String, _ typed: String) -> String {
        let words = trimmed(words)
        let start = typed.drop(while: \.isWhitespace)
        guard start.hasPrefix(words) else { return typed }
        let rest = start.dropFirst(words.count)
        if let next = rest.first, next.isLetter || next.isNumber { return typed }
        return String(rest.drop(while: \.isWhitespace))
    }

    private static func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
