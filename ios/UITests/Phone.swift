import XCTest

let patience: TimeInterval = 30
private let foretold: TimeInterval = 5
private let betweenLooks: TimeInterval = 0.3

@MainActor
class PhoneTests: XCTestCase {
    var fold: CGFloat { 0 }

    override func setUp() async throws {
        continueAfterFailure = false
        XCUIApplication().terminate()
        try Phone.resetPairedHome()
        XCUIDevice.shared.orientation = .portrait
        XCUIDevice.shared.hinge?.angle = fold
    }
}

@MainActor
final class Phone {
    static let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    private static let isGone = NSPredicate(format: "exists == false")
    private static let isAway = NSPredicate(format: "exists == false OR isHittable == false")
    static let homes = URL(fileURLWithPath: ProcessInfo.processInfo.environment["MEH_HOMES"] ?? NSTemporaryDirectory())
    private static let pairedHome = homes.appendingPathComponent("paired")
    static var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    let app = XCUIApplication()
    let invitation: String
    private let shots: URL?
    private let drafts: URL
    private let began = Date.now
    private static var taken = 0

    init(paired: Bool, look: String? = nil, mock: String? = nil, home: String? = nil, owner: String? = nil, types: Bool = true, hasLargeText: Bool = false, says: String? = nil, sees first: String = "Jump to anything") {
        let said = ProcessInfo.processInfo.environment
        let invitations = said["MEH_INVITATIONS"].flatMap(URL.init(string:))
        invitation = invitations.flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""
        shots = said["MEH_SHOTS"].map { URL(fileURLWithPath: $0) }
        if invitation.isEmpty { XCTFail("mise ios uitest sets MEH_INVITATIONS, MEH_HOMES and MEH_SHOTS") }
        let isShared = home == nil && paired && mock == nil
        let home = isShared ? Self.pairedHome : Self.homes.appendingPathComponent(home ?? UUID().uuidString)
        drafts = home.appendingPathComponent("drafts")
        app.launchArguments = ["-MehHome", home.path]
        if types { app.launchArguments += ["-composes", "typing"] }
        if hasLargeText { app.launchArguments += ["-UIPreferredContentSizeCategoryName", UIContentSizeCategory.accessibilityLarge.rawValue] }
        if let says { app.launchArguments += ["-MehSays", says] }
        if let owner { app.launchArguments += ["-MehOwner", owner] }
        if let look { app.launchArguments += ["-theme", "meh_\(look)"] }
        if let mock {
            app.launchArguments += ["-MehMock", mock, "-MehMockInstant", "YES"]
        } else if paired {
            app.launchArguments += ["-MehPair", invitation]
        }
        if let traces = said["MEH_TRACES_TO_FILE"] {
            app.launchEnvironment["MEH_TRACES_TO_FILE"] = traces
        }
        app.launch()
        guard paired else { return }
        if XCUIDevice.shared.hinge != nil {
            Self.comes("never saw \(first), nor a thread it's behind") { self.named(first).exists || self.named("Threads").exists }
            if !named(first).exists { tap("Threads") }
        }
        see(named(first), first)
    }

    static func resetPairedHome() throws {
        let files = FileManager.default
        guard files.fileExists(atPath: pairedHome.path) else { return }
        for file in try files.contentsOfDirectory(at: pairedHome, includingPropertiesForKeys: nil) {
            let name = file.lastPathComponent
            let isPairing = name == "paired.json" || name.hasPrefix("key")
            if !isPairing { try files.removeItem(at: file) }
        }
    }

    var device: String { Self.isPad ? "iPad" : "phone" }

    var hasColumns: Bool { named("Hide the sidebar").exists || named("Hide the list").exists }

    func named(_ name: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: name).firstMatch
    }

    func row(_ title: String) -> XCUIElement {
        app.buttons[title].firstMatch
    }

    func page(saying words: String) -> XCUIElement {
        app.webViews.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    func drawing(saying words: String) -> XCUIElement {
        app.webViews["Shown"].staticTexts[words].firstMatch
    }

    func text(saying words: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    var keyboard: XCUIElement { app.keyboards.firstMatch }

    var bell: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'Inbox'")).firstMatch
    }

    @discardableResult
    func see(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        XCTAssertTrue(element.waitForExistence(timeout: patience), "never saw \(what)", file: file, line: line)
        return element
    }

    func tap(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
        see(named(name), name, file: file, line: line).tap()
    }

    @discardableResult
    func choice(_ name: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let all = app.buttons.matching(identifier: name)
        let by = Date(timeIntervalSinceNow: patience)
        while Date() < by {
            if let its = all.allElementsBoundByIndex.first(where: \.isHittable) { return its }
            Thread.sleep(forTimeInterval: betweenLooks)
        }
        let seen = all.allElementsBoundByIndex.map(\.debugDescription).joined(separator: "\n")
        shoot("no-\(name)")
        XCTFail("never saw \(name), in the menu:\n\(seen)", file: file, line: line)
        return all.firstMatch
    }

    func pick(_ name: String, in lists: String..., closing: Bool = true, file: StaticString = #filePath, line: UInt = #line) {
        for list in lists + [name] { choice(list, file: file, line: line).tap() }
        guard closing else { return }
        shown(named("Close"), "Close", file: file, line: line).tap()
        menuCloses("once \(name) is picked", file: file, line: line)
    }

    func menuCloses(_ when: String, file: StaticString = #filePath, line: UInt = #line) {
        leaves(named("Close the menu"), "the menu, \(when),", file: file, line: line)
    }

    func closeTheMenu(file: StaticString = #filePath, line: UInt = #line) {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()
        menuCloses("once you tap beside it", file: file, line: line)
    }

    func pressEscape() {
        guard XCUIDevice.shared.hinge == nil else { return choice("Back").tap() }
        app.typeKey(".", modifierFlags: .command)
    }

    func tabStaysInTheMenu(opened button: String, with row: String, after what: () -> Void = {}) {
        guard XCUIDevice.shared.hinge == nil else { return }
        let message = named("Message")
        message.tap()
        tap(button)
        choice(row)
        what()
        app.typeKey("\t", modifierFlags: [])
        app.typeKey("a", modifierFlags: [])
        pressEscape()
        menuCloses("with a key")
        app.typeKey("b", modifierFlags: [])
        Self.comes("the message box never had the keys back, with only what you typed there") {
            (message.value as? String)?.lowercased() == "b"
        }
        clear()
    }

    func startThread(in project: String, file: StaticString = #filePath, line: UInt = #line) {
        tap("New thread", file: file, line: line)
        tap("Project", file: file, line: line)
        pick(project, in: "Project", file: file, line: line)
        startsIn(project, file: file, line: line)
    }

    func startsIn(_ project: String, file: StaticString = #filePath, line: UInt = #line) {
        let its = NSPredicate(format: "identifier == 'Project' AND label BEGINSWITH %@", project)
        see(app.buttons.matching(its).firstMatch, "a new thread in \(project)", file: file, line: line)
    }

    static func comes(_ wanted: NSPredicate, of what: Any?, _ why: @autoclosure () -> String, file: StaticString = #filePath, line: UInt = #line) {
        let came = XCTNSPredicateExpectation(predicate: wanted, object: what)
        XCTAssertEqual(XCTWaiter.wait(for: [came], timeout: patience), .completed, why(), file: file, line: line)
    }

    static func comes(_ why: @autoclosure () -> String, file: StaticString = #filePath, line: UInt = #line, when isSo: @escaping @MainActor () -> Bool) {
        comes(NSPredicate { _, _ in MainActor.assumeIsolated(isSo) }, of: nil, why(), file: file, line: line)
    }

    func isInFront(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: patience), "the app never came to the front", file: file, line: line)
    }

    func gone(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        Self.comes(Self.isAway, of: element, "\(what) never went away", file: file, line: line)
    }

    func leaves(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        Self.comes(Self.isGone, of: element, "\(what) never left", file: file, line: line)
    }

    @discardableResult
    func shown(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        Self.comes(NSPredicate(format: "isHittable == true"), of: element, "\(what) never showed", file: file, line: line)
        return element
    }

    static func mayCome(_ element: XCUIElement) -> Bool { element.waitForExistence(timeout: foretold) }

    static func letItNotify() {
        let allow = system.buttons["Allow"]
        if mayCome(allow) { allow.tap() }
    }

    static func never(_ what: String, file: StaticString = #filePath, line: UInt = #line, when isSo: () -> Bool) {
        let by = Date(timeIntervalSinceNow: foretold)
        repeat {
            if isSo() { return XCTFail(what, file: file, line: line) }
            Thread.sleep(forTimeInterval: betweenLooks)
        } while Date() < by
    }

    static func stands<Look: Equatable>(_ what: String, file: StaticString = #filePath, line: UInt = #line, _ look: () throws -> Look) rethrows {
        let by = Date(timeIntervalSinceNow: patience)
        var (before, now) = (try look(), try look())
        repeat {
            Thread.sleep(forTimeInterval: betweenLooks)
            (before, now) = (now, try look())
            if before == now { return }
        } while Date() < by
        XCTFail("\(what) never stood still. Last: \(now)", file: file, line: line)
    }

    @discardableResult
    func rests(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        see(element, what, file: file, line: line)
        Self.stands(what, file: file, line: line) { element.frame }
        return element
    }

    func allRests(file: StaticString = #filePath, line: UInt = #line) {
        do {
            try Self.stands("the screen", file: file, line: line) { Self.buttons(in: try app.snapshot()) }
        } catch {
            XCTFail("the screen can't be read: \(error)", file: file, line: line)
        }
    }

    private static func buttons(in part: any XCUIElementSnapshot) -> [CGRect] {
        (part.elementType == .button ? [part.frame] : []) + part.children.flatMap(buttons)
    }

    func pictureChanges(_ element: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line, after act: () -> Void) {
        let before = element.screenshot().pngRepresentation
        act()
        Self.comes("\(what) looks the same", file: file, line: line) { element.screenshot().pngRepresentation != before }
        Self.stands(what, file: file, line: line) { element.screenshot().pngRepresentation }
    }

    func openThread(_ title: String) {
        see(row(title), title).tap()
        see(named("Message"), "the thread \(title)")
    }

    func showSidebar() {
        let search = named("Jump to anything")
        if hasColumns || (search.exists && search.isHittable) { return }
        see(sidebarButton, "the button to the sidebar").tap()
    }

    var sidebarButton: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier == 'Threads' OR identifier == 'Show the sidebar'")).firstMatch
    }

    func back() {
        tap(XCUIDevice.shared.hinge == nil ? "Back" : "Up")
    }

    func closePanel() {
        if XCUIDevice.shared.hinge == nil { return tap("Close panel") }
        see(named("Back"), "Back")
        let backs = app.buttons.matching(identifier: "Back")
        shown(backs.element(boundBy: backs.count - 1), "Back, down the side, after the page's own").tap()
    }

    func restart() {
        app.terminate()
        app.launch()
    }

    func start(_ words: String) {
        tap("New thread")
        send(words)
        see(page(saying: words), "the thread it started")
    }

    func send(_ words: String) {
        let message = see(named("Message"), "the composer")
        message.tap()
        message.typeText(words)
        tap("Send")
    }

    func says(_ words: String, _ why: String? = nil, file: StaticString = #filePath, line: UInt = #line) {
        let message = named("Message")
        Self.comes(NSPredicate(format: "value == %@", words), of: message, why ?? "the composer says \(message.value ?? "nothing")", file: file, line: line)
    }

    func clear() {
        let message = named("Message")
        let before = message.value as? String ?? ""
        let its = kept.filter { before.hasPrefix($0.text) }.max { $0.at < $1.at }?.file
        let others = Set(kept.map(\.file)).subtracting([its].compactMap { $0 })
        message.press(forDuration: 1.2)
        see(app.menuItems["Select All"], "Select All, in the menu").tap()
        message.typeText(XCUIKeyboardKey.delete.rawValue)
        Self.comes("the draft was never emptied") { !self.kept.contains { !others.contains($0.file) && before.hasPrefix($0.text) } }
    }

    private var kept: [(file: String, text: String, at: Date)] {
        let all = (try? FileManager.default.contentsOfDirectory(at: drafts, includingPropertiesForKeys: nil)) ?? []
        return all.compactMap { file in
            guard file.pathExtension == "json", let data = try? Data(contentsOf: file) else { return nil }
            guard let draft = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
            guard let text = draft["text"] as? String, let at = draft["changed_ms"] as? Double, !text.isEmpty else { return nil }
            return (file.lastPathComponent, text, Date(timeIntervalSince1970: at / 1000))
        }
    }

    func keeps(_ draft: String, file: StaticString = #filePath, line: UInt = #line) {
        Self.comes("“\(draft)” was never saved", file: file, line: line) { self.kept.contains { $0.text == draft && $0.at > self.began } }
    }

    func dragTheConversationDown() {
        let page = see(named("Conversation"), "the conversation")
        let from = page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        from.press(forDuration: 0.05, thenDragTo: page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7)))
    }

    @discardableResult
    func openPage(_ words: String = "browser") -> XCUIElement {
        start(words)
        let card = NSPredicate(format: "label BEGINSWITH 'Sign in, Live'")
        rests(shown(app.webViews.buttons.matching(card).firstMatch, "the card of the page"), "the card of the page").tap()
        see(named("Map"), "that its picture is there")
        return named("Screen")
    }

    var window: CGRect { app.windows.firstMatch.frame }

    func swipeFromLeftEdge() {
        let button = sidebarButton
        let edge = button.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 4 - button.frame.minX, dy: 120))
        edge.press(forDuration: 0.05, thenDragTo: edge.withOffset(CGVector(dx: window.width * 0.6, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0)
    }

    func swipeBack(from x: CGFloat = 4) {
        let edge = app.windows.firstMatch
            .coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: x, dy: window.height * 0.45))
        let far = edge.withOffset(CGVector(dx: window.width * 0.95 - x, dy: 0))
        edge.press(forDuration: 0.05, thenDragTo: far, withVelocity: .default, thenHoldForDuration: 0)
    }

    func swipeSidebarAway() {
        let width = named("Settings").frame.maxX
        let from = app.windows.firstMatch
            .coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: width * 0.85, dy: window.height * 0.45))
        from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: -width * 0.75, dy: 0)), withVelocity: .fast, thenHoldForDuration: 0)
    }

    func shoot(_ name: String, of other: XCUIScreenshotProviding? = nil) {
        Self.taken += 1
        let shot = (other ?? app).screenshot()
        let attachment = XCTAttachment(screenshot: shot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        XCTContext.runActivity(named: name) { $0.add(attachment) }
        guard let shots else { return }
        let file = shots.appendingPathComponent(String(format: "%02d-%@.png", Self.taken, name))
        try? shot.pngRepresentation.write(to: file)
    }
}
