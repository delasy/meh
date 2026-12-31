import SwiftUI
import UIKit

struct DropPosition: Equatable {
    let group: String
    let before: String?
    let hasPlaces: Bool
}

struct ThreadRowPosition {
    let id: String
    let row: SidebarRow?
    let group: String
    let below: String?
    let isFirst: Bool
    let isLast: Bool

    var thread: String? { row?.thread }
}

private struct DraggedThread {
    let id: String
}

extension SidebarSection {
    var header: ThreadRowPosition {
        ThreadRowPosition(
            id: id, row: nil, group: group, below: rows.first?.thread, isFirst: true, isLast: rows.isEmpty)
    }

    func position(at: Int) -> ThreadRowPosition {
        let (row, below) = (rows[at], thread(after: at))
        let isLast = below == nil && !(row.artifactsExpanded ?? false)
        return ThreadRowPosition(
            id: row.id, row: row, group: group, below: below, isFirst: false, isLast: isLast)
    }

    func artifactsPosition(at: Int) -> ThreadRowPosition {
        let below = thread(after: at)
        return ThreadRowPosition(
            id: "artifacts:\(rows[at].id)", row: nil, group: group, below: below, isFirst: false,
            isLast: below == nil)
    }

    private func thread(after at: Int) -> String? {
        at + 1 < rows.count ? rows[at + 1].thread : nil
    }
}

@MainActor
@Observable
final class ThreadReorderState: NSObject, UIDropInteractionDelegate {
    private static let edge: CGFloat = 56
    private static let fastestScroll: CGFloat = 720
    private static let aboveFinger: CGFloat = 32

    private(set) var dragged: SidebarRow?
    private(set) var draggedBottom: CGFloat?
    private(set) var dropPosition: DropPosition?
    @ObservationIgnored fileprivate let rows = NSHashTable<ThreadRowTouchView>.weakObjects()
    @ObservationIgnored private weak var list: UIScrollView?
    @ObservationIgnored private var acts: Acts?
    @ObservationIgnored private var source: [AnyObject] = []
    @ObservationIgnored private var frames: CADisplayLink?
    @ObservationIgnored private var drag: (any UIDragSession)?
    @ObservationIgnored private var session: (any UIDropSession)?
    @ObservationIgnored private var ticked: DropPosition?

    fileprivate func begins(
        with row: SidebarRow, in drag: any UIDragSession, from source: ThreadRowTouches.Coordinator,
        on view: ThreadRowTouchView, acts: Acts
    ) {
        ends()
        takesDrops(on: view.scrollView)
        dragged = row
        (self.drag, self.source, self.acts) = (drag, [source, view], acts)
        let frames = CADisplayLink(target: self, selector: #selector(moves))
        frames.add(to: .main, forMode: .common)
        self.frames = frames
    }

    func ends() {
        frames?.invalidate()
        (frames, drag, source, session, acts) = (nil, nil, [], nil, nil)
        (dragged, draggedBottom, dropPosition, ticked) = (nil, nil, nil, nil)
    }

    private func takesDrops(on list: UIScrollView?) {
        guard let list, self.list !== list else { return }
        self.list = list
        list.addInteraction(UIDropInteraction(delegate: self))
    }

    @objc private func moves(_ frames: CADisplayLink) {
        guard let drag, let list else { return }
        let bottom = drag.location(in: list).y - list.bounds.minY - Self.aboveFinger
        if draggedBottom != bottom { draggedBottom = bottom }
        scrolls(list, under: drag, for: frames.targetTimestamp - frames.timestamp)
        aims()
    }

    private func scrolls(_ list: UIScrollView, under drag: any UIDragSession, for seconds: CFTimeInterval) {
        let (at, inset) = (drag.location(in: list).y, list.adjustedContentInset)
        let shown = list.bounds.inset(by: inset)
        let depth = min(at - shown.minY - Self.edge, 0) + max(at - shown.maxY + Self.edge, 0)
        guard depth != 0 else { return }
        let last = max(list.contentSize.height + inset.bottom - list.bounds.height, -inset.top)
        let speed = min(max(depth / Self.edge, -1), 1) * Self.fastestScroll
        let next = list.contentOffset.y + speed * seconds
        list.contentOffset.y = min(max(next, -inset.top), last)
    }

    private func aims() {
        guard let session, let list, let acts, let thread = session.draggedThread else { return }
        let isOver = list.bounds.contains(session.location(in: list))
        let row = isOver ? rows.allObjects.first { $0.isUnder(session) } : nil
        let next = row?.dropPosition(of: session, among: acts.dropTargets(of: thread))
        if dropPosition != next { dropPosition = next }
        guard let row, let next, next != ticked else { return }
        ticked = next
        UISelectionFeedbackGenerator(view: row).selectionChanged()
    }

    func dropInteraction(_ interaction: UIDropInteraction, canHandle session: any UIDropSession) -> Bool {
        session.draggedThread != nil
    }

    func dropInteraction(
        _ interaction: UIDropInteraction, sessionDidUpdate session: any UIDropSession
    ) -> UIDropProposal {
        self.session = session
        aims()
        return UIDropProposal(operation: .move)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: any UIDropSession) {
        (self.session, dropPosition) = (nil, nil)
    }

    func dropInteraction(_ interaction: UIDropInteraction, performDrop session: any UIDropSession) {
        defer { ends() }
        guard let thread = session.draggedThread, let position = dropPosition else { return }
        acts?.drop(thread, at: position)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: any UIDropSession) {
        ends()
    }
}

private extension UIDropSession {
    var draggedThread: String? {
        (localDragSession?.items.first?.localObject as? DraggedThread)?.id
    }
}

final class ThreadRowTouchView: UIView {
    var position: ThreadRowPosition?
    var isPressed: Binding<Bool> = .constant(false)

    var scrollView: UIScrollView? {
        sequence(first: self) { $0.superview }.lazy.compactMap { $0 as? UIScrollView }.first
    }

    func isUnder(_ session: any UIDropSession) -> Bool {
        guard window != nil else { return false }
        let y = session.location(in: self).y
        return y >= bounds.minY && y < bounds.maxY
    }

    func dropPosition(of session: any UIDropSession, among targets: [DropTarget]) -> DropPosition? {
        guard let position, let target = targets.first(where: { $0.group == position.group }) else { return nil }
        guard target.hasPlaces else { return DropPosition(group: target.group, before: nil, hasPlaces: false) }
        let isLower = position.thread == nil || session.location(in: self).y > bounds.midY
        let before = isLower ? position.below : position.thread
        guard !target.unchanged.contains(before) else { return nil }
        return DropPosition(group: target.group, before: before, hasPlaces: true)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesBegan(touches, with: event)
        isPressed.wrappedValue = true
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesEnded(touches, with: event)
        isPressed.wrappedValue = false
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesCancelled(touches, with: event)
        isPressed.wrappedValue = false
    }
}

struct ThreadRowTouches: UIViewRepresentable {
    let position: ThreadRowPosition
    let reorder: ThreadReorderState
    let acts: Acts
    @Binding var isPressed: Bool
    @Binding var isLifted: Bool
    let choose: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> ThreadRowTouchView {
        let its = context.coordinator
        let view = ThreadRowTouchView()
        reorder.rows.add(view)
        let drag = UIDragInteraction(delegate: its)
        drag.isEnabled = true
        view.addInteraction(UIContextMenuInteraction(delegate: its))
        view.addInteraction(drag)
        view.addGestureRecognizer(UITapGestureRecognizer(target: its, action: #selector(Coordinator.taps)))
        return view
    }

    func updateUIView(_ view: ThreadRowTouchView, context: Context) {
        context.coordinator.touches = self
        (view.position, view.isPressed) = (position, $isPressed)
    }

    @MainActor
    final class Coordinator: NSObject, UIContextMenuInteractionDelegate, UIDragInteractionDelegate {
        fileprivate var touches: ThreadRowTouches
        private var position: ThreadRowPosition { touches.position }
        private var reorder: ThreadReorderState { touches.reorder }

        init(_ touches: ThreadRowTouches) {
            self.touches = touches
        }

        @objc func taps() {
            touches.choose()
        }

        func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
        ) -> UIContextMenuConfiguration? {
            guard let thread = position.thread, let menu = touches.acts.menu(on: thread) else { return nil }
            return UIContextMenuConfiguration(identifier: position.id as NSString, previewProvider: nil) { _ in menu }
        }

        func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration,
            highlightPreviewForItemWithIdentifier identifier: any NSCopying
        ) -> UITargetedPreview? {
            preview(of: interaction.view)
        }

        func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willDisplayMenuFor configuration: UIContextMenuConfiguration,
            animator: (any UIContextMenuInteractionAnimating)?
        ) {
            touches.isLifted = true
        }

        func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willEndFor configuration: UIContextMenuConfiguration,
            animator: (any UIContextMenuInteractionAnimating)?
        ) {
            let lands = { self.touches.isLifted = false }
            if let animator { animator.addCompletion(lands) } else { lands() }
        }

        func dragInteraction(
            _ interaction: UIDragInteraction, itemsForBeginning session: any UIDragSession
        ) -> [UIDragItem] {
            guard let thread = position.thread else { return [] }
            let item = UIDragItem(itemProvider: NSItemProvider())
            item.localObject = DraggedThread(id: thread)
            item.previewProvider = { nil }
            return [item]
        }

        func dragInteraction(
            _ interaction: UIDragInteraction, previewForLifting item: UIDragItem, session: any UIDragSession
        ) -> UITargetedDragPreview? {
            preview(of: interaction.view)
        }

        func dragInteraction(
            _ interaction: UIDragInteraction, sessionIsRestrictedToDraggingApplication session: any UIDragSession
        ) -> Bool {
            true
        }

        func dragInteraction(_ interaction: UIDragInteraction, sessionWillBegin session: any UIDragSession) {
            guard let row = position.row, let view = interaction.view as? ThreadRowTouchView else { return }
            touches.isLifted = false
            reorder.begins(with: row, in: session, from: self, on: view, acts: touches.acts)
        }

        func dragInteraction(
            _ interaction: UIDragInteraction, session: any UIDragSession, didEndWith operation: UIDropOperation
        ) {
            reorder.ends()
        }

        private func preview(of view: UIView?) -> UITargetedDragPreview? {
            guard let view, let window = view.window else { return nil }
            let row = view.bounds.inset(by: UIEdgeInsets(top: Size.betweenThreads, left: 0, bottom: 0, right: 0))
            let shown = UIGraphicsImageRenderer(bounds: view.convert(row, to: window)).image { _ in
                window.drawHierarchy(in: window.bounds, afterScreenUpdates: false)
            }
            let card = UIImageView(image: shown)
            let parameters = UIDragPreviewParameters()
            parameters.visiblePath = UIBezierPath(roundedRect: card.bounds, cornerRadius: Rounded.control)
            let target = UIDragPreviewTarget(container: view, center: CGPoint(x: row.midX, y: row.midY))
            return UITargetedDragPreview(view: card, parameters: parameters, target: target)
        }
    }
}

private struct ThreadDropAreaView: UIViewRepresentable {
    let position: ThreadRowPosition
    let reorder: ThreadReorderState

    func makeUIView(context: Context) -> ThreadRowTouchView {
        let view = ThreadRowTouchView()
        view.isUserInteractionEnabled = false
        reorder.rows.add(view)
        return view
    }

    func updateUIView(_ view: ThreadRowTouchView, context: Context) {
        view.position = position
    }
}

struct ThreadDropArea: ViewModifier {
    let position: ThreadRowPosition
    let reorder: ThreadReorderState

    func body(content: Content) -> some View {
        content
            .background { ThreadDropAreaView(position: position, reorder: reorder) }
            .modifier(ThreadDropMarks(position: position, reorder: reorder))
    }
}

struct ThreadDropMarks: ViewModifier {
    private static let lineHeight: CGFloat = 2

    let position: ThreadRowPosition
    let reorder: ThreadReorderState
    @Environment(\.look) private var look

    private var drop: DropPosition? {
        reorder.dropPosition?.group == position.group ? reorder.dropPosition : nil
    }

    private var line: Alignment? {
        guard let drop, drop.hasPlaces else { return nil }
        guard let before = drop.before else { return position.isLast ? .bottom : nil }
        return before == position.thread ? .top : nil
    }

    private var pick: UnevenRoundedRectangle {
        let top = position.isFirst ? Rounded.control : 0
        let bottom = position.isLast ? Rounded.control : 0
        return UnevenRoundedRectangle(
            topLeadingRadius: top, bottomLeadingRadius: bottom, bottomTrailingRadius: bottom, topTrailingRadius: top)
    }

    func body(content: Content) -> some View {
        content
            .background {
                if drop?.hasPlaces == false { pick.fill(look.pick) }
            }
            .overlay(alignment: line ?? .top) {
                if line != nil {
                    Capsule().fill(look.text).frame(height: Self.lineHeight)
                }
            }
    }
}

struct ThreadRowInteractions: ViewModifier {
    let position: ThreadRowPosition
    let reorder: ThreadReorderState
    let choose: () -> Void
    @Environment(Acts.self) private var acts
    @State private var isPressed = false
    @State private var isLifted = false

    func body(content: Content) -> some View {
        content
            .opacity(isPressed ? Press.pressedOpacity : 1)
            .animation(Motion.quick, value: isPressed)
            .opacity(isLifted ? 0 : 1)
            .overlay {
                ThreadRowTouches(
                    position: position, reorder: reorder, acts: acts, isPressed: $isPressed, isLifted: $isLifted,
                    choose: choose
                )
                .accessibilityHidden(true)
            }
    }
}
