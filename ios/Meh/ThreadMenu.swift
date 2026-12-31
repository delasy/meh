import SwiftUI

struct ThreadMenu: View {
    let thread: String
    @Environment(Gateway.self) private var gateway

    var body: some View {
        if let info = gateway.threads[thread] {
            ThreadChoices(thread: thread, pulls: info.pr.flatMap { $0.each.count > 1 ? $0 : nil }, its: Acts.About(info))
                .equatable()
        }
    }
}

private struct ThreadChoices: View, Equatable {
    let thread: String
    let pulls: PullRequests?
    let its: Acts.About
    @Environment(Acts.self) private var acts

    nonisolated static func == (one: Self, other: Self) -> Bool {
        one.thread == other.thread && one.pulls == other.pulls && one.its == other.its
    }

    var body: some View {
        if let pulls {
            Menu {
                PullRequestChoices(pr: pulls)
            } label: {
                Text(pulls.says)
                Drawings.shared.inMenu(pulls.icon)
            }
            .named("Pull requests")
            Divider()
        }
        let groups = acts.on(thread, its)
        ForEach(Array(groups.enumerated()), id: \.offset) { at, group in
            if at > 0 { Divider() }
            ForEach(group) { one in
                Button(action: one.act) {
                    Text(one.name)
                    Drawings.shared.inMenu(one.icon)
                }
                .named(one.name)
            }
        }
    }
}

struct ThreadActions: View {
    let thread: String
    @Environment(Gateway.self) private var gateway
    @Environment(Acts.self) private var acts

    var body: some View {
        if let info = gateway.threads[thread] {
            if let pulls = info.pr, pulls.each.count > 1 {
                ForEach(pulls.each, id: \.url) { one in
                    Button("\(one.title), \(one.says)") { gateway.open(one) }
                }
            }
            ForEach(acts.on(thread, Acts.About(info)).flatMap { $0 }) { one in
                Button(one.name, action: one.act)
            }
        }
    }
}

struct PullRequestChoices: View {
    let pr: PullRequests
    @Environment(Gateway.self) private var gateway

    var body: some View {
        ForEach(pr.each, id: \.url) { one in
            Button { gateway.open(one) } label: {
                Text(one.title)
                Text(one.about)
                Drawings.shared.inMenu(one.icon)
            }
            .named("\(one.title), \(one.says)")
        }
    }
}

extension PullRequest {
    var about: String { "#\(String(number)) · \(status)" }
}

struct PullRequestButton<Words: View>: View {
    let pr: PullRequests
    @ViewBuilder let label: () -> Words
    @Environment(Gateway.self) private var gateway

    var body: some View {
        if pr.each.count == 1, let one = pr.each.first {
            Button { gateway.open(one) } label: { label() }
                .buttonStyle(Press())
        } else {
            Menu { PullRequestChoices(pr: pr) } label: { label() }
                .menuIndicator(.hidden)
                .menuStyle(.button)
                .buttonStyle(.plain)
        }
    }
}

@MainActor
@Observable
final class Acts {
    struct Act: Identifiable {
        let name: String
        let icon: String
        let act: () -> Void
        var id: String { name }
    }

    struct About: Equatable, Sendable {
        let canStop: Bool
        let canSetGoal: Bool
        let canPromote: Bool
        let pinned: Bool
        let marks: Marks?
        let archived: Bool
        let expired: Bool
        let asksToArchive: Bool
        let isBelow: Bool
        let isSpace: Bool
        let hasBegun: Bool
        let project: String?
        let projectName: String?

        init(_ info: ThreadInfo) {
            (canStop, canSetGoal, canPromote, pinned, marks) = (
                info.stoppable, info.canSetGoal, info.canPromote ?? false, info.pinned, info.marks
            )
            (archived, expired, asksToArchive) = (info.archived, info.expired, info.asksToArchive != nil)
            isBelow = info.parentTitle != nil
            (isSpace, hasBegun) = (info.space != nil, info.space?.hasBegun ?? true)
            let hasProject = info.projectIcon != Icons.chat && !info.project.isEmpty
            project = hasProject ? info.project : nil
            projectName = hasProject ? info.projectName : nil
        }
    }

    struct Archiving {
        let thread: String
        let asks: Question
    }

    struct Renaming: Identifiable {
        let id: String
        let initialTitle: String
    }

    var archiving: Archiving?
    var renaming: Renaming?
    @ObservationIgnored private let gateway: Gateway

    init(gateway: Gateway) {
        self.gateway = gateway
    }

    func on(_ thread: String, _ its: About) -> [[Act]] {
        guard gateway.canOperate else { return [] }
        var often: [Act] = []
        if its.canStop { often.append(Act(name: "Stop", icon: "stop") { self.stop(thread) }) }
        if !its.isSpace { often.append(Act(name: its.pinned ? "Unpin" : "Pin", icon: "pin") { self.pin(thread, !its.pinned) }) }
        if let marks = its.marks { often.append(Act(name: marks.words, icon: marks.icon) { self.mark(thread, marks) }) }
        if !its.isSpace { often.append(Act(name: "Rename", icon: "pencil") { self.askToRename(thread) }) }
        if its.canSetGoal { often.append(Act(name: "Set a goal", icon: "target") { self.gateway.setGoal(in: thread) }) }
        if its.canPromote {
            often.append(Act(name: "Promote to Space…", icon: Icons.space) { self.gateway.openSpaceForm(promoting: thread) })
        }
        var groups: [[Act]] = []
        if its.expired {
            groups.append(often)
        } else {
            if its.isBelow { often.append(Act(name: "Make top-level", icon: "corner-left-up") { self.detach(thread) }) }
            groups.append(often)
        }
        if let project = its.project, let name = its.projectName, !name.isEmpty {
            groups.append([
                Act(name: "New thread in \(name)", icon: "square-pen") {
                    self.gateway.tell(["ask": "compose", "project": project])
                    self.gateway.startOver = project
                }
            ])
        }
        if !its.expired, its.hasBegun {
            if its.archived {
                groups.append([Act(name: "Restore", icon: "archive-restore") { self.restore(thread) }])
            } else {
                let archive = its.asksToArchive ? "Archive…" : "Archive"
                groups.append([Act(name: archive, icon: "archive") { self.askToArchive(thread) }])
            }
        }
        return groups.filter { !$0.isEmpty }
    }

    func stop(_ thread: String) {
        tell(thread, ["do": "stop"])
    }

    func pin(_ thread: String, _ pinned: Bool) {
        tell(thread, ["do": "pin", "pinned": pinned])
    }

    func dropTargets(of thread: String) -> [DropTarget] {
        let rows = gateway.sections.lazy.flatMap(\.rows)
        return rows.first { $0.thread == thread }?.dropTargets ?? []
    }

    func drop(_ thread: String, at position: DropPosition) {
        var command: [String: Any] = ["do": "drop", "group": position.group]
        if let before = position.before { command["before"] = before }
        tell(thread, command)
    }

    func move(_ thread: String, _ move: ThreadMove) {
        tell(thread, ["do": move.do])
    }

    func detach(_ thread: String) {
        tell(thread, ["do": "detach"])
    }

    func restore(_ thread: String) {
        tell(thread, ["do": "restore"])
    }

    func mark(_ thread: String, _ marks: Marks) {
        tell(thread, ["do": marks.do])
    }

    func markUnread(_ thread: String) {
        tell(thread, ["do": "unread"])
    }

    func askToRename(_ thread: String) {
        renaming = Renaming(id: thread, initialTitle: gateway.threads[thread]?.title ?? "")
    }

    func rename(_ thread: String, title: String) {
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != gateway.threads[thread]?.title else { return }
        tell(thread, ["do": "rename", "title": title])
    }

    func suggestTitle(_ thread: String, current: String?) async throws -> String {
        var what: [String: Any] = ["ask": "suggest_title", "thread": thread]
        if let current, !current.isEmpty { what["current"] = current }
        let reply = try await gateway.askObject(what)
        return reply["title"] as? String ?? ""
    }

    func askToArchive(_ thread: String) {
        guard let asks = gateway.threads[thread]?.asksToArchive else { return archive(thread) }
        archiving = Archiving(thread: thread, asks: asks)
    }

    func archive(_ thread: String) {
        tell(thread, ["do": "archive"])
    }

    private func tell(_ thread: String, _ command: [String: Any]) {
        gateway.tell(["ask": "tell", "thread": thread, "command": command])
    }
}

extension Acts {
    func menu(on thread: String) -> UIMenu? {
        guard let info = gateway.threads[thread] else { return nil }
        let groups = on(thread, About(info)).map { group in
            UIMenu(options: .displayInline, children: group.map { one in
                action(one.name, icon: one.icon, act: one.act)
            })
        }
        guard let pulls = info.pr, pulls.each.count > 1 else { return UIMenu(children: groups) }
        let each = pulls.each.map { one in
            action(one.title, subtitle: one.about, icon: one.icon, identifier: "\(one.title), \(one.says)") {
                self.gateway.open(one)
            }
        }
        let menu = UIMenu(title: pulls.says, image: Drawings.shared.menuImage(pulls.icon), children: each)
        menu.accessibilityIdentifier = "Pull requests"
        return UIMenu(children: [menu] + groups)
    }

    private func action(
        _ title: String, subtitle: String? = nil, icon: String, identifier: String? = nil, act: @escaping () -> Void
    ) -> UIAction {
        let image = Drawings.shared.menuImage(icon)
        let action = UIAction(title: title, subtitle: subtitle, image: image) { _ in act() }
        action.accessibilityIdentifier = identifier ?? title
        return action
    }
}

struct Asking: ViewModifier {
    @Bindable var acts: Acts
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content
            .alert(acts.archiving?.asks.title ?? "", isPresented: isThere($acts.archiving), presenting: acts.archiving) { one in
                Button(one.asks.button, role: .destructive) { acts.archive(one.thread) }
                Button("Cancel", role: .cancel) {}
            } message: { one in
                Text(one.asks.text)
            }
            .sheet(item: $acts.renaming) { item in
                RenameThreadSheet(acts: acts, thread: item.id, initialTitle: item.initialTitle)
                    .coversToasts()
                    .environment(\.look, look)
            }
    }

    private func isThere<T>(_ what: Binding<T?>) -> Binding<Bool> {
        Binding(get: { what.wrappedValue != nil }, set: { if !$0 { what.wrappedValue = nil } })
    }
}

private struct RenameThreadSheet: View {
    @Bindable var acts: Acts
    let thread: String
    @Environment(\.look) private var look
    @Environment(\.textScale) private var scale
    @FocusState private var focused: Bool
    @State private var title: String
    @State private var suggesting = false
    @State private var trouble: String?
    @State private var generation = 0
    @State private var suggestTask: Task<Void, Never>?

    init(acts: Acts, thread: String, initialTitle: String) {
        self.acts = acts
        self.thread = thread
        _title = State(initialValue: initialTitle)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Rename this thread")
                .font(.barTitle)
                .foregroundStyle(look.text)
            TextField("Title", text: $title)
                .named("Title")
                .font(.control)
                .foregroundStyle(look.text)
                .padding(12)
                .background(look.raise2, in: RoundedRectangle(cornerRadius: Rounded.control))
                .focused($focused)
                .submitLabel(.done)
                .onSubmit { save() }
            if let trouble {
                Text(trouble)
                    .font(.note)
                    .foregroundStyle(look.failed)
                    .fixedSize(horizontal: false, vertical: true)
            }
            BesideOrBelow(spacing: 12) {
                Button { suggest() } label: {
                    HStack(spacing: 6) {
                        if suggesting { ProgressView().controlSize(.small) }
                        Text(suggesting ? "Suggesting" : "Suggest").lineLimit(1)
                    }
                    .font(.control)
                    .foregroundStyle(look.text)
                    .padding(.horizontal, 12)
                    .frame(minHeight: Size.row)
                    .background(look.raise2, in: RoundedRectangle(cornerRadius: Rounded.control))
                    .opacity(suggesting ? 0.5 : 1)
                }
                .buttonStyle(.plain)
                .disabled(suggesting)
                .named("Suggest")
            } second: {
                HStack(spacing: 12) {
                    Button { acts.renaming = nil } label: {
                        Text("Cancel")
                            .lineLimit(1)
                            .font(.control)
                            .foregroundStyle(look.quiet)
                            .padding(.horizontal, 12)
                            .frame(minHeight: Size.row)
                    }
                    .buttonStyle(.plain)
                    .named("Cancel")
                    Button { save() } label: {
                        Text("Rename")
                            .lineLimit(1)
                            .font(.control)
                            .foregroundStyle(look.ink)
                            .padding(.horizontal, 14)
                            .frame(minHeight: Size.row)
                            .background(look.text, in: RoundedRectangle(cornerRadius: Rounded.control))
                    }
                    .buttonStyle(.plain)
                    .named("Rename")
                }
            }
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(look.pop)
        .presentationDetents([.height(scale.holds(260)), .medium])
        .presentationDragIndicator(.visible)
        .onAppear { focused = true }
        .onDisappear { suggestTask?.cancel() }
    }

    private func save() {
        suggestTask?.cancel()
        acts.rename(thread, title: title)
        acts.renaming = nil
    }

    private func suggest() {
        guard !suggesting else { return }
        let before = title
        let current = before.trimmingCharacters(in: .whitespacesAndNewlines)
        generation += 1
        let expected = generation
        suggesting = true
        trouble = nil
        suggestTask?.cancel()
        suggestTask = Task {
            defer { if !Task.isCancelled, generation == expected { suggesting = false } }
            do {
                let suggested = try await acts.suggestTitle(thread, current: current.isEmpty ? nil : current)
                if !Task.isCancelled, acts.renaming?.id == thread, generation == expected,
                   !suggested.isEmpty, title == before {
                    title = suggested
                }
            } catch is CancellationError {
            } catch {
                if !Task.isCancelled, acts.renaming?.id == thread, generation == expected {
                    trouble = error.localizedDescription
                }
            }
        }
    }
}
