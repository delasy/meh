import GameController
import SwiftUI

extension EnvironmentValues {
    @Entry var look: Look = .mehDark
    @Entry var theme: Theme = .system
    @Entry var isOutOfSight = false
}

enum Motion {
    static let still = Shot.asked != nil
    static let quick = curve(0.12)
    static let usual = curve(0.2)
    static let ringEpoch = Date.timeIntervalSinceReferenceDate
    static let ringDiameter: CGFloat = 7.4
    static let ringStroke: CGFloat = 1.3
    static let ringRestOpacity = 0.55
    static let ringRestScale: CGFloat = 0.9
    static let ringPeakScale: CGFloat = 1.12
    static let ringTurnMs = 2100.0
    static let ringStepMs = 850.0
    static let ringMinRoundMs = 4600.0
    static let ringPeakAt = 0.42

    static func ringTurn(elapsedMs: Double, index: Int, count: Int) -> (scale: CGFloat, opacity: Double) {
        guard count > 0 else { return (ringRestScale, ringRestOpacity) }
        let round = max(Double(count) * ringStepMs, ringMinRoundMs)
        let offset = (Double(index) * ringStepMs).truncatingRemainder(dividingBy: round)
        let phase = (elapsedMs + round - offset).truncatingRemainder(dividingBy: round)
        guard phase < ringTurnMs else { return (ringRestScale, ringRestOpacity) }
        let frac = phase / ringTurnMs
        let raw = frac < ringPeakAt ? frac / ringPeakAt : 1 - (frac - ringPeakAt) / (1 - ringPeakAt)
        let eased = 0.5 - 0.5 * cos(.pi * min(max(raw, 0), 1))
        let scale = ringRestScale + (ringPeakScale - ringRestScale) * CGFloat(eased)
        let opacity = ringRestOpacity + (1 - ringRestOpacity) * eased
        return (scale, opacity)
    }

    private static func curve(_ seconds: Double) -> Animation? {
        still ? nil : .timingCurve(0.2, 0.8, 0.2, 1, duration: seconds)
    }
}

@MainActor
enum Keyboard {
    static var isHardware: Bool { GCKeyboard.coalesced != nil }

    static func dismiss() {
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            for window in scene.windows {
                window.endEditing(true)
            }
        }
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }
}

@MainActor
@Observable
final class KeyboardWatch {
    private(set) var isShown = false
    private(set) var isOnASheet = false
    @ObservationIgnored nonisolated(unsafe) private var observers: [NSObjectProtocol] = []

    init() {
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIResponder.keyboardWillShowNotification, object: nil, queue: .main) { [weak self] note in
                let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect ?? .zero
                MainActor.assumeIsolated { self?.willShow(frame) }
            },
            center.addObserver(forName: UIResponder.keyboardWillChangeFrameNotification, object: nil, queue: .main) { [weak self] note in
                let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect ?? .zero
                MainActor.assumeIsolated { self?.willChange(frame) }
            },
            center.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.isShown = false }
            },
            center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.isShown = false }
            },
        ]
    }

    deinit {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    private func willShow(_ frame: CGRect) {
        if frame == .zero || intersectsScreen(frame) { shows() }
    }

    private func willChange(_ frame: CGRect) {
        if intersectsScreen(frame) { shows() }
    }

    private func shows() {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        let sheets = windows.compactMap { $0.rootViewController?.presentedViewController }
        isOnASheet = sheets.contains(where: \.isTypedIn)
        isShown = true
    }

    private func intersectsScreen(_ frame: CGRect) -> Bool {
        let screenHeight = UIApplication.shared.connectedScenes
            .compactMap { ($0 as? UIWindowScene)?.screen.bounds.height }
            .max() ?? 0
        return frame.height > 1 && frame.minY < screenHeight - 1
    }
}

extension UIViewController {
    fileprivate var isTypedIn: Bool {
        viewIfLoaded?.holdsFirstResponder == true || presentedViewController?.isTypedIn == true
    }
}

extension UIView {
    fileprivate var holdsFirstResponder: Bool {
        isFirstResponder || subviews.contains(where: \.holdsFirstResponder)
    }
}

extension View {
    func named(_ name: String) -> some View {
        accessibilityIdentifier(name)
    }

    func follows<Value: Equatable>(_ value: Value, _ animation: Animation? = Motion.usual) -> some View {
        modifier(Follows(value: value, animation: animation))
    }

    func nativeStackRoot(depth: Int) -> some View {
        modifier(NativeStackRoot(depth: depth))
    }

    func nativePushDestination() -> some View {
        modifier(NativeStackRoot(depth: 0))
    }
}

private struct Follows<Value: Equatable>: ViewModifier {
    let value: Value
    let animation: Animation?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.animation(reduceMotion ? nil : animation, value: value)
    }
}

private struct NativeStackRoot: ViewModifier {
    let depth: Int
    @Environment(\.look) private var look
    @Environment(\.hasKeyboard) private var hasKeyboard

    func body(content: Content) -> some View {
        content
            .toolbar(.hidden, for: .navigationBar)
            .ignoresSafeArea(hasKeyboard ? [] : .keyboard, edges: .bottom)
            .background(InteractivePop(ground: look.ink, depth: depth))
    }
}

private struct InteractivePop: UIViewControllerRepresentable {
    let ground: Color
    let depth: Int

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> Controller {
        let controller = Controller()
        controller.coordinator = context.coordinator
        controller.ground = UIColor(ground)
        return controller
    }

    func updateUIViewController(_ uiViewController: Controller, context: Context) {
        uiViewController.ground = UIColor(ground)
        uiViewController.enable()
        DispatchQueue.main.async { [weak uiViewController] in
            uiViewController?.enable()
        }
    }

    final class Controller: UIViewController {
        weak var coordinator: Coordinator?
        var ground: UIColor?

        override func didMove(toParent parent: UIViewController?) {
            super.didMove(toParent: parent)
            enable()
        }

        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            enable()
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            enable()
        }

        func enable() {
            guard let nav = navigationController else { return }
            if let ground { nav.view.backgroundColor = ground }
            coordinator?.navigationController = nav
            nav.interactivePopGestureRecognizer?.isEnabled = true
            nav.interactivePopGestureRecognizer?.delegate = coordinator
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        weak var navigationController: UINavigationController?

        func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            guard let nav = navigationController else { return false }
            return nav.viewControllers.count > 1 && nav.transitionCoordinator == nil
        }
    }
}

struct Press: ButtonStyle {
    static let pressedOpacity = 0.7

    var whenOff = 1.0
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? Self.pressedOpacity : isEnabled ? 1 : whenOff)
            .animation(Motion.quick, value: configuration.isPressed)
    }
}

@MainActor @Observable
final class Drawings {
    static let shared = Drawings()
    private static let pixelsToAPoint: CGFloat = 4
    private static let menuSize: CGFloat = 18
    private var brought: [String: UIImage] = [:]

    func hear(_ said: [String: Any]) {
        let drawings = said["drawings"] as? [String: String] ?? [:]
        brought = drawings.compactMapValues { drawing in
            Data(base64Encoded: drawing)
                .flatMap { UIImage(data: $0, scale: Self.pixelsToAPoint) }?
                .withRenderingMode(.alwaysTemplate)
        }
    }

    func inMenu(_ name: String) -> Image {
        menuImage(name).map { Image(uiImage: $0) } ?? image(name)
    }

    func menuImage(_ name: String) -> UIImage? {
        guard let its = brought[name] ?? UIImage(named: name) ?? UIImage(named: Icons.unknown) else { return nil }
        let size = CGSize(width: Self.menuSize, height: Self.menuSize)
        let drawn = UIGraphicsImageRenderer(size: size).image { _ in its.draw(in: CGRect(origin: .zero, size: size)) }
        return drawn.withRenderingMode(.alwaysTemplate)
    }

    func image(_ name: String) -> Image {
        if let drawing = brought[name] { return Image(uiImage: drawing) }
        let isUnknown = !name.isEmpty && UIImage(named: name) == nil
        return Image(isUnknown ? Icons.unknown : name)
    }
}

@MainActor @Observable
final class ProjectIcons {
    static let shared = ProjectIcons()
    private var brought: [String: UIImage] = [:]

    func hear(_ said: [String: Any]) {
        if said["replace"] as? Bool == true {
            brought = [:]
        }
        if let removed = said["removed"] as? [String] {
            for sum in removed {
                brought.removeValue(forKey: sum)
            }
        }
        if let added = said["added"] as? [String: String] {
            for (sum, encoded) in added {
                if let data = Data(base64Encoded: encoded), let image = UIImage(data: data) {
                    brought[sum] = image
                }
            }
        }
    }

    func clear() {
        brought = [:]
    }

    func image(_ sum: String) -> UIImage? {
        brought[sum]
    }
}

struct ProjectIconView: View {
    let icon: ProjectIconInfo?
    var size: CGFloat = Size.projectTile
    var onInverted: Bool = false
    @Environment(\.look) private var look

    private var isSpace: Bool { icon?.kind == "space" }

    private var shape: RoundedRectangle {
        RoundedRectangle(cornerRadius: min(max(size * 0.25, 3), 8))
    }

    var body: some View {
        Group {
            if let icon, isSpace || icon.kind == "monogram", let label = icon.label {
                if let sum = icon.imageSum, let uiImage = ProjectIcons.shared.image(sum) {
                    let isDarkSurface = onInverted ? !look.isDark : look.isDark
                    let fades = isDarkSurface ? (icon.fadesOnDark ?? false) : (icon.fadesOnLight ?? false)
                    if fades {
                        shape
                            .fill(onInverted ? look.ink : look.text)
                            .overlay {
                                Image(uiImage: uiImage)
                                    .resizable()
                                    .interpolation(.high)
                                    .scaledToFit()
                                    .frame(width: size * 0.72, height: size * 0.72)
                            }
                    } else {
                        Image(uiImage: uiImage)
                            .resizable()
                            .interpolation(.high)
                            .scaledToFill()
                            .frame(width: size, height: size)
                            .clipShape(shape)
                    }
                } else {
                    let tint = look.projectTint(icon.tint ?? 0)
                    let fontSize = max(size * (label.count == 1 ? 0.54 : 0.46), label.count == 1 ? 7.5 : 6.5)
                    shape
                        .fill(tint.bg)
                        .overlay {
                            if let glyph = icon.glyph {
                                Icon(name: glyph, size: size * 0.58).foregroundStyle(tint.fg)
                            } else {
                                Text(label)
                                    .font(.sans(fontSize, .semibold))
                                    .foregroundStyle(tint.fg)
                                    .lineLimit(1)
                            }
                        }
                }
            } else {
                shape
                    .fill(look.raise2)
                    .overlay {
                        Icon(name: Icons.chat, size: size * 0.58)
                            .foregroundStyle(look.quiet)
                    }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct Icon: View {
    let name: String
    var size: CGFloat = Size.icon

    var body: some View {
        Drawings.shared.image(name)
            .renderingMode(.template)
            .resizable()
            .scaledToFit()
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

struct IconButton: View {
    static let around = (Size.row - Size.iconAlone) / 2
    private static let ground: CGFloat = 30

    let icon: String
    let name: String
    var says: String?
    var isOn = false
    var hasNews = false
    var unreadTone: String?
    var cutout: Color?
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let dotCutout = isOn ? look.pick : (cutout ?? look.rail)
        Button(action: action) {
            Icon(name: icon, size: Size.iconAlone)
                .foregroundStyle(isOn ? look.text : look.quiet)
                .overlay(alignment: .topTrailing) {
                    if let unreadTone, !unreadTone.isEmpty {
                        Circle()
                            .fill(look.pageUnread(unreadTone))
                            .frame(width: 6, height: 6)
                            .background { Circle().fill(dotCutout).frame(width: 9, height: 9) }
                            .offset(x: 2, y: -2)
                            .allowsHitTesting(false)
                    }
                }
                .frame(width: Size.row, height: Size.row)
                .background {
                    if isOn {
                        RoundedRectangle(cornerRadius: Rounded.control).fill(look.pick)
                            .frame(width: Self.ground, height: Self.ground)
                    }
                }
                .overlay(alignment: .topTrailing) {
                    if hasNews { StateMark(state: .unread).padding(4) }
                }
                .contentShape(Rectangle())
        }
        .buttonStyle(Press())
        .accessibilityLabel(says ?? name)
        .accessibilityAddTraits(isOn ? .isSelected : [])
        .named(name)
    }
}

struct StateMark: View {
    let state: RowState
    var working = false
    var turnIndex = 0
    var turnCount = 1
    var boxSize: CGFloat = Size.icon
    @Environment(\.look) private var look
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isOutOfSight) private var isOutOfSight

    private var moves: Bool {
        state == .working && working && !isOutOfSight && !reduceMotion && !Motion.still
    }

    var body: some View {
        Group {
            if moves {
                TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { context in
                    let elapsed = max((context.date.timeIntervalSinceReferenceDate - Motion.ringEpoch) * 1000, 0)
                    let turn = Motion.ringTurn(elapsedMs: elapsed, index: turnIndex, count: turnCount)
                    workingRing
                        .scaleEffect(turn.scale)
                        .opacity(turn.opacity)
                }
            } else {
                mark
            }
        }
        .frame(width: boxSize, height: boxSize)
        .geometryGroup()
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var mark: some View {
        switch state {
        case .needsYou: dot(look.needsYou)
        case .failed: dot(look.failed)
        case .unread: dot(look.news)
        case .working:
            workingRing
                .scaleEffect(Motion.ringRestScale)
                .opacity(Motion.ringRestOpacity)
        case .later:
            Circle()
                .stroke(look.ring, style: StrokeStyle(lineWidth: Motion.ringStroke, dash: [1.9, 1.98]))
                .frame(width: Motion.ringDiameter, height: Motion.ringDiameter)
                .opacity(0.7)
        case .quiet: Color.clear
        }
    }

    private var workingRing: some View {
        Circle()
            .stroke(look.ring, lineWidth: Motion.ringStroke)
            .frame(width: Motion.ringDiameter, height: Motion.ringDiameter)
    }

    private func dot(_ colour: Color) -> some View {
        Circle().fill(colour).frame(width: 8, height: 8)
    }
}

struct CornerSpinner: View {
    let working: Bool
    var size: CGFloat = 9.5
    @Environment(\.look) private var look
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isOutOfSight) private var isOutOfSight

    private var moves: Bool {
        working && !isOutOfSight && !reduceMotion && !Motion.still
    }

    var body: some View {
        Group {
            if moves {
                TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { context in
                    let elapsed = max((context.date.timeIntervalSinceReferenceDate - Motion.ringEpoch) * 1000, 0)
                    let degrees = (elapsed.truncatingRemainder(dividingBy: 1050) / 1050) * 360
                    arc(degrees: degrees)
                }
            } else {
                Circle()
                    .stroke(look.text.opacity(0.65), lineWidth: 1.75)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private func arc(degrees: Double) -> some View {
        ZStack {
            Circle()
                .stroke(look.text.opacity(0.24), lineWidth: 1.75)
            Circle()
                .trim(from: 0, to: 0.29)
                .stroke(look.text, style: StrokeStyle(lineWidth: 1.75, lineCap: .round))
                .rotationEffect(.degrees(degrees - 90))
        }
    }
}

struct FailedLine: View {
    let words: String
    @Environment(\.look) private var look

    var body: some View { IconLine(icon: "x", color: look.failed, words: words) }
}

struct WarningLine: View {
    let words: String
    @Environment(\.look) private var look

    var body: some View { IconLine(icon: Icons.warning, color: look.needsYou, words: words) }
}

private struct IconLine: View {
    let icon: String
    let color: Color
    let words: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(name: icon)
                .foregroundStyle(color)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
            Text(words)
                .font(.control)
                .foregroundStyle(look.text)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

struct RoundStyle: ButtonStyle {
    var isMain = false
    var isWithin = false
    @Environment(\.talkSize) private var talkSize
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.look) private var look

    func makeBody(configuration: Configuration) -> some View {
        let drawn = isWithin ? talkSize.within : talkSize.height
        let touched = isWithin ? Size.row : talkSize.height
        configuration.label
            .foregroundStyle(!isEnabled ? look.faint : isMain ? look.ink : look.text)
            .frame(width: drawn, height: drawn)
            .background(!isMain ? look.raise : isEnabled ? look.text : look.raise3, in: Circle())
            .frame(width: touched, height: touched)
            .contentShape(Circle())
            .opacity(configuration.isPressed ? 0.7 : 1)
            .animation(Motion.quick, value: configuration.isPressed)
    }
}

struct RoundButton: View {
    let icon: String
    let name: String
    var isMain = false
    let action: () -> Void

    var body: some View {
        Button(action: action) { Icon(name: icon, size: Size.iconAlone) }
            .buttonStyle(RoundStyle(isMain: isMain))
            .accessibilityLabel(name)
            .named(name)
    }
}

struct SendButton: View {
    var isWithin = false
    let isOff: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) { Icon(name: "arrow-up", size: Size.iconAlone) }
            .buttonStyle(RoundStyle(isMain: true, isWithin: isWithin))
            .disabled(isOff)
            .accessibilityLabel("Send")
            .named("Send")
    }
}

struct StopButton: View {
    var isWithin = false
    let isOff: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            RoundedRectangle(cornerRadius: 2).frame(width: 14, height: 14)
        }
        .buttonStyle(RoundStyle(isMain: isWithin, isWithin: isWithin))
        .disabled(isOff)
        .accessibilityLabel("Stop")
        .named("Stop")
    }
}

struct RowGroup<Rows: View>: View {
    let title: String
    @ViewBuilder var rows: Rows
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.heading)
                .foregroundStyle(look.text)
                .accessibilityAddTraits(.isHeader)
            VStack(spacing: 2) { rows }
                .clipShape(RoundedRectangle(cornerRadius: Rounded.popup))
        }
    }
}

struct Ring: View {
    let percent: Int
    let size: CGFloat
    let colour: Color
    var track = Color.clear

    var body: some View {
        ZStack {
            Circle().stroke(track, lineWidth: 2)
            Circle()
                .trim(from: 0, to: Double(percent) / 100)
                .stroke(colour, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
        .frame(width: size, height: size)
        .follows(percent)
        .accessibilityHidden(true)
    }
}

struct Panel<Content: View>: View {
    var isChosen = false
    var isSlim = false
    @ViewBuilder var content: Content
    @Environment(\.look) private var look

    var body: some View {
        content
            .padding(.horizontal, 16)
            .padding(.vertical, isSlim ? 0 : 10)
            .frame(maxWidth: .infinity, minHeight: isSlim ? Size.row : 60, alignment: .leading)
            .background(isChosen ? look.raise2 : look.panel)
    }
}

struct IconSegments<Value: Hashable>: View {
    let choices: [(value: Value, icon: String, name: String)]
    @Binding var chosen: Value
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: 2) {
            ForEach(choices, id: \.value) { one in
                let isOn = chosen == one.value
                Button {
                    chosen = one.value
                } label: {
                    Icon(name: one.icon, size: Size.iconAlone)
                        .foregroundStyle(isOn ? look.text : look.quiet)
                        .frame(width: Size.row, height: 40)
                        .background(
                            !isOn ? .clear : look.isDark ? look.raise3 : look.ink,
                            in: RoundedRectangle(cornerRadius: Rounded.control))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(one.name)
                .accessibilityAddTraits(isOn ? .isSelected : [])
                .named(one.name)
            }
        }
        .padding(2)
        .background(look.isDark ? look.deep : look.raise2, in: RoundedRectangle(cornerRadius: Rounded.card))
    }
}

struct WordSegments: View {
    let choices: [String]
    @Binding var chosen: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: 2) {
            ForEach(choices, id: \.self) { words in
                let isOn = chosen == words
                Button {
                    chosen = words
                } label: {
                    Text(words)
                        .font(.sans(Size.control, isOn ? .semibold : .regular))
                        .foregroundStyle(isOn ? look.text : look.quiet)
                        .frame(maxWidth: .infinity)
                        .holdsText(40)
                        .background(
                            !isOn ? .clear : look.isDark ? look.raise3 : look.ink,
                            in: RoundedRectangle(cornerRadius: Rounded.control))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isOn ? .isSelected : [])
                .named(words)
            }
        }
        .padding(2)
        .background(look.isDark ? look.deep : look.raise2, in: RoundedRectangle(cornerRadius: Rounded.card))
    }
}

struct Switch: View {
    let isOn: Bool
    @Environment(\.look) private var look

    var body: some View {
        Circle()
            .fill(isOn ? look.ink : look.quiet)
            .frame(width: 20, height: 20)
            .padding(3)
            .frame(width: 44, alignment: isOn ? .trailing : .leading)
            .background(isOn ? look.text : look.raise3, in: Capsule())
            .animation(Motion.usual, value: isOn)
            .accessibilityHidden(true)
    }
}

struct Within: View {
    let title: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: 4) {
            Icon(name: "corner-left-up", size: 12)
                .foregroundStyle(look.faint)
            Text(title).lineLimit(1)
        }
    }
}

struct PullRequestIcon: View {
    let pr: PullRequests
    @Environment(\.look) private var look

    var body: some View {
        Icon(name: pr.icon, size: 12).foregroundStyle(look.colour(of: pr.tone))
    }
}
