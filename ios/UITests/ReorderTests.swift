import XCTest

@MainActor
final class ReorderTests: PhoneTests {
    private static let untilTheMenuShows: TimeInterval = 3
    private static let untilTheListEnds: TimeInterval = 3
    private static let besideTheMenu = 0.96
    private static let farEnoughToLeaveTheMenu: CGFloat = 80
    private static let middle = CGVector(dx: 0.5, dy: 0.5)
    private static let pin = "Coalesce token refresh requests"
    private static let recent = "Add unit conversions to calc"
    private static let other = "Deploy preview site to staging"
    private static let all = ["Home", "Launch", "Pantry", pin, recent, other]

    private var drawnRows: XCUIElementQuery?
    private var isDragged = false

    func testADraggedThreadLandsWhereTheLineShows() {
        let phone = Phone(paired: true, look: "dark", mock: "spaces")
        phone.showSidebar()
        drag(Self.recent, to: Self.pin, below: false, on: phone)
        inOrder([Self.recent, Self.pin, Self.other], on: phone, "a recent thread, dropped above the pinned one")
        drag(Self.other, to: Self.pin, below: false, on: phone)
        inOrder([Self.recent, Self.other, Self.pin], on: phone, "a recent thread, dropped between two pinned ones")
        phone.shoot("dropped-on-pinned")
        drag(Self.recent, to: Self.pin, below: true, on: phone)
        inOrder([Self.other, Self.pin, Self.recent], on: phone, "a pinned thread, dropped last")
        drag("Home", to: "Research", below: true, on: phone)
        inOrder(["Launch", "Research", "Home"], on: phone, "a Space, dropped below two others")
        phone.shoot("dropped-among-spaces")
    }

    func testADropThatChangesNothingLeavesEveryRow() {
        let phone = Phone(paired: true, look: "dark", mock: "spaces")
        phone.showSidebar()
        let before = rows(Self.all, on: phone)
        drag("Home", to: Self.pin, below: false, on: phone)
        XCTAssertEqual(rows(Self.all, on: phone), before, "a Space, dropped on Pinned, stays where it was")
        drag(Self.recent, to: "Speed up invoice export queries", below: false, on: phone)
        XCTAssertEqual(rows(Self.all, on: phone), before, "a recent thread, dropped on Recent, stays where it was")
        phone.shoot("dropped-nowhere")
    }

    func testADragLetGoOutsideTheListIsCancelled() {
        let phone = Phone(paired: true, look: "dark", mock: "spaces")
        phone.showSidebar()
        let before = rows(Self.all, on: phone)
        for title in ["Home", Self.pin, Self.recent] {
            drag(title, to: phone.named("Jump to anything").coordinate(withNormalizedOffset: Self.middle), on: phone)
            XCTAssertEqual(rows(Self.all, on: phone), before, "\(title), let go on the bottom bar, stays where it was")
            XCTAssertEqual(drawnRows?.count, 1, "\(title) is still drawn as dragged after it's let go")
        }
    }

    func testTheListScrollsWhileTheFingerIsPastItsEdge() throws {
        let phone = Phone(paired: true, look: "dark", mock: "spaces", hasLargeText: true)
        phone.showSidebar()
        let (first, last) = ("Home", "Clean up CLI help text")
        let menuOpensBelow = "Speed up invoice export queries"
        phone.rests(phone.row(first), first)
        let fits = phone.row(last).isHittable
        try XCTSkipIf(fits && Phone.isPad, "the whole list fits on this iPad")
        XCTAssertFalse(fits, "the whole list fits, so it can't scroll")
        let (above, below) = (phone.named("Settings"), phone.named("Jump to anything"))
        drag(first, to: below.coordinate(withNormalizedOffset: Self.middle), restingFor: Self.untilTheListEnds, on: phone)
        XCTAssertTrue(phone.row(last).isHittable, "the finger rested on the bottom bar, and the list didn't scroll to its end")
        phone.shoot("scrolled-to-the-end")
        drag(menuOpensBelow, to: above.coordinate(withNormalizedOffset: Self.middle), restingFor: Self.untilTheListEnds, on: phone)
        XCTAssertTrue(phone.row(first).isHittable, "the finger rested above the list, and it didn't scroll to its start")
    }

    func testHoldingARowOpensItsMenuAndDraggingClosesIt() {
        let phone = Phone(paired: true, look: "dark", mock: "spaces")
        phone.showSidebar()
        choose("Pin", on: Self.recent, in: phone)
        choose("Unpin", on: Self.recent, in: phone)
        drag(Self.recent, to: Self.pin, below: false, on: phone)
        inOrder([Self.recent, Self.pin], on: phone, "a thread dragged out of its menu")
        XCTAssertFalse(phone.named("Unpin").exists || phone.named("Pin").exists, "the menu is still open after a drag")
    }

    func testThePinnedOrderIsThereAfterARestart() {
        let (newer, older) = ("Explain what calc does", "Add a subtract function")
        let phone = Phone(paired: true)
        phone.showSidebar()
        addTeardownBlock { @MainActor in
            phone.restart()
            phone.showSidebar()
            for title in [newer, older] { self.unpin(title, in: phone) }
        }
        for title in [newer, older] { choose("Pin", on: title, in: phone) }
        inOrder([newer, older], on: phone, "two pinned threads nobody has moved, the newer one first")
        drag(older, to: "Pinned", below: false, on: phone)
        inOrder([older, newer], on: phone, "the older one, dropped on the header above the newer")
        phone.restart()
        phone.showSidebar()
        phone.see(phone.row(newer), "the list after a restart")
        inOrder([older, newer], on: phone, "the pinned threads after a restart")
        phone.shoot("order-after-a-restart")
    }

    private func choose(_ item: String, on title: String, in phone: Phone) {
        hold(title, on: phone)
        phone.shown(phone.named(item), "\(item) in the menu of \(title)")
        phone.tap(item)
        phone.leaves(phone.named(item), "the menu, once it's told to \(item)")
    }

    private func unpin(_ title: String, in phone: Phone) {
        hold(title, on: phone)
        phone.shown(phone.named("Archive"), "the menu of \(title)")
        if phone.named("Unpin").exists {
            phone.tap("Unpin")
        } else {
            phone.app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()
        }
        phone.leaves(phone.named("Archive"), "the menu of \(title)")
    }

    private func hold(_ title: String, on phone: Phone) {
        phone.rests(phone.row(title), title).press(forDuration: Self.untilTheMenuShows)
    }

    private func drag(_ title: String, to other: String, below: Bool, on phone: Phone) {
        let target = phone.rests(phone.row(other), other)
        let end = target.coordinate(withNormalizedOffset: CGVector(dx: Self.besideTheMenu, dy: below ? 0.8 : 0.2))
        drag(title, to: end, on: phone)
    }

    private func drag(_ title: String, to end: XCUICoordinate, restingFor rest: TimeInterval = 1, on phone: Phone) {
        let row = phone.rests(phone.row(title), title)
        let from = row.coordinate(withNormalizedOffset: CGVector(dx: Self.besideTheMenu, dy: 0.5))
        XCTAssertGreaterThan(
            abs(end.screenPoint.y - from.screenPoint.y), Self.farEnoughToLeaveTheMenu,
            "iOS may keep the menu of \(title) open when the finger moves less than about 70 points")
        (drawnRows, isDragged) = (phone.app.buttons.matching(identifier: title), false)
        let looks = Timer.scheduledTimer(
            timeInterval: 0.2, target: self, selector: #selector(looksForTheDraggedRow), userInfo: nil, repeats: true)
        from.press(forDuration: Self.untilTheMenuShows, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: rest)
        looks.invalidate()
        XCTAssertTrue(isDragged, "no drag began: \(title) was never drawn a second time, under the finger")
        phone.allRests()
    }

    @objc private func looksForTheDraggedRow() {
        if let drawnRows, drawnRows.count > 1 { isDragged = true }
    }

    private func rows(_ titles: [String], on phone: Phone) -> [String] {
        let shown = titles.filter { phone.row($0).exists }
        return shown.sorted { phone.row($0).frame.minY < phone.row($1).frame.minY }
    }

    private func inOrder(_ titles: [String], on phone: Phone, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        Phone.comes("\(what): the list is \(rows(titles, on: phone))", file: file, line: line) {
            self.rows(titles, on: phone) == titles
        }
    }
}
