use super::{At, GAP, Shell};
use crate::{
    Jump,
    app_state::Status,
    icon_tiles, keys,
    overlays::{Line as MenuLine, Sits},
    tab_drag::{DragFrom, DragKind, DragScope, DraggedTab, DropTarget},
    theme::{button_ground, look},
    titlebar,
    ui::{self, Ring as _, Weight},
    ui_inspector::Named as _,
    zoom,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    sidebar, space_icon, spaces,
    tabs::{
        Key, NarrowTab, RowTab, Tab, is_same_key, is_same_row_tab, layout_tabs, narrow_row_entries,
        root_of,
    },
};
use meh_proto::{id::ThreadId, thread::State};

const SIDEBAR_PAD: f32 = 14.;
const SIDEBAR_TRAILING: f32 = 10.;
const SEARCH_GAP: f32 = 2.;
const HIDDEN_GAP: f32 = 12.;
const HIDDEN_COMPACT_GAP: f32 = 10.;
const MIN_RIGHT_FOR_SEARCH: f32 = 160.;
const ICON_BUTTON: f32 = 28.;
const CONTROL_BOTTOM: f32 = 8.;
const ACTIVE_TAB_HEIGHT: f32 = 38.;
const INACTIVE_TAB_HEIGHT: f32 = 32.;
const INACTIVE_TAB_BOTTOM: f32 = 6.;
const ACTIVE_TAB_RADIUS: f32 = 10.;
const INACTIVE_TAB_RADIUS: f32 = 8.;
const FOOT_RADIUS: f32 = 10.;
const FOOT_OVERLAP: f32 = 1.;
const FOOT_BEZIER: f32 = 0.552_284_8;
const THREAD_TAB_MAX: f32 = 260.;
const PAGE_TAB_MAX: f32 = 180.;
const TAB_MORE: f32 = 22.;
const TAB_CLOSE: f32 = 20.;
const TAB_GAP: f32 = 4.;
const SPACE_ICON: Pixels = px(18.);
const MORE_BUTTON_WIDTH: f32 = 76.;
const DRAG_RESERVE: f32 = 48.;
const CHAR_WIDTH: f32 = 7.4;
const SLOT_WIDTH: f32 = 112.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    left_pad: f32,
    left_width: Option<f32>,
    left_right_pad: f32,
    show_pages: bool,
    show_search: bool,
    search_beside_toggle: bool,
    right_pad: f32,
    compact_trouble: bool,
}

#[derive(Clone, Copy)]
struct LayoutInput {
    is_macos: bool,
    is_fullscreen: bool,
    has_window_buttons: bool,
    zoom: f32,
    window_width: f32,
    sidebar_width: f32,
    sidebar_hidden: bool,
    is_narrow: bool,
}

impl Layout {
    fn compute(input: LayoutInput) -> Self {
        let has_lights = input.is_macos && !input.is_fullscreen;
        let left_pad = zoom::room_for_lights_width(has_lights, SIDEBAR_PAD, input.zoom);
        let right_pad = titlebar::room_width(input.has_window_buttons, GAP);
        let left_width = (!input.sidebar_hidden).then(|| {
            let max_left =
                (input.window_width - right_pad - ICON_BUTTON - 4.).max(left_pad + ICON_BUTTON);
            input.sidebar_width.min(max_left)
        });
        let show_search = match left_width {
            Some(width) => {
                width >= left_pad + ICON_BUTTON + SEARCH_GAP + ICON_BUTTON + SIDEBAR_TRAILING
            }
            None => {
                let left_with_search =
                    left_pad + ICON_BUTTON + SEARCH_GAP + ICON_BUTTON + HIDDEN_GAP;
                input.window_width - left_with_search - right_pad >= MIN_RIGHT_FOR_SEARCH
            }
        };
        let left_right_pad = if !input.sidebar_hidden {
            SIDEBAR_TRAILING
        } else if show_search {
            HIDDEN_GAP
        } else {
            HIDDEN_COMPACT_GAP
        };
        let show_pages = left_width.is_some_and(|width| {
            show_search
                && width
                    >= left_pad
                        + ICON_BUTTON
                        + SEARCH_GAP
                        + ICON_BUTTON
                        + SEARCH_GAP
                        + ICON_BUTTON
                        + SIDEBAR_TRAILING
        });
        Self {
            left_pad,
            left_width,
            left_right_pad,
            show_pages,
            show_search,
            search_beside_toggle: input.sidebar_hidden && show_search,
            right_pad,
            compact_trouble: input.is_narrow,
        }
    }

    fn left_used(self) -> f32 {
        self.left_width.unwrap_or_else(|| {
            let search = if self.search_beside_toggle {
                SEARCH_GAP + ICON_BUTTON
            } else {
                0.
            };
            self.left_pad + ICON_BUTTON + search + self.left_right_pad
        })
    }

    #[cfg(test)]
    fn sidebar_toggle_x(self) -> f32 {
        self.left_pad
    }

    #[cfg(test)]
    fn search_x(self) -> Option<f32> {
        if !self.show_search {
            return None;
        }
        Some(match self.left_width {
            Some(width) => width - self.left_right_pad - ICON_BUTTON,
            None => self.left_pad + ICON_BUTTON + SEARCH_GAP,
        })
    }

    #[cfg(test)]
    fn pages_x(self) -> Option<f32> {
        if !self.show_pages {
            return None;
        }
        self.search_x().map(|x| x - SEARCH_GAP - ICON_BUTTON)
    }

    #[cfg(test)]
    fn tab_x(self) -> f32 {
        self.left_used()
    }

    #[cfg(test)]
    fn side_toggle_right_x(self, window_width: f32) -> f32 {
        window_width - self.right_pad
    }
}

fn estimate_thread_tab_width(title: &str, leading: f32) -> f32 {
    (18. + leading + title.chars().count() as f32 * CHAR_WIDTH + 28.).clamp(80., THREAD_TAB_MAX)
}

fn estimate_item_tab_width(title: &str) -> f32 {
    (18. + 14. + 6. + title.chars().count() as f32 * CHAR_WIDTH + 24.).clamp(72., PAGE_TAB_MAX)
}

fn estimate_subthread_tab_width(title: &str, has_mark: bool, active: bool) -> f32 {
    let leading = if has_mark { 17. } else { 0. };
    let trailing = if active {
        7. + TAB_MORE + 2. + TAB_CLOSE - 3.
    } else {
        7. + TAB_CLOSE - 3.
    };
    (18. + leading + title.chars().count() as f32 * CHAR_WIDTH + trailing)
        .clamp(72., THREAD_TAB_MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabLeadingState {
    OnIcon(Option<State>),
    Inline(Option<State>),
}

fn tab_leading_state(has_icon: bool, active: bool, state: State) -> TabLeadingState {
    let mark = (state != State::Quiet).then_some(state);
    if has_icon {
        TabLeadingState::OnIcon(mark)
    } else {
        TabLeadingState::Inline((!active).then_some(mark).flatten())
    }
}

fn tab_leading_width(state: TabLeadingState) -> f32 {
    match state {
        TabLeadingState::OnIcon(_) => f32::from(SPACE_ICON) + 8.,
        TabLeadingState::Inline(Some(_)) => 17.,
        TabLeadingState::Inline(None) => 0.,
    }
}

struct TabShell {
    active: bool,
    left_foot: bool,
    right_foot: bool,
    max_width: f32,
    group: Option<SharedString>,
    leading: Option<AnyElement>,
    title: String,
    tooltip: Option<String>,
    italic: bool,
    trailing: Option<AnyElement>,
}

#[derive(Clone, Copy)]
enum FootSide {
    Left,
    Right,
}

fn render_tab_foot(side: FootSide, color: Rgba) -> AnyElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let r = px(FOOT_RADIUS);
        let o = px(FOOT_OVERLAP);
        let k = px(FOOT_RADIUS * FOOT_BEZIER);
        let mut path = PathBuilder::fill();
        match side {
            FootSide::Left => {
                let (x, y) = (bounds.origin.x, bounds.origin.y);
                path.move_to(point(x + r, y));
                path.line_to(point(x + r + o, y));
                path.line_to(point(x + r + o, y + r));
                path.line_to(point(x, y + r));
                path.cubic_bezier_to(point(x + r, y), point(x + k, y + r), point(x + r, y + k));
            }
            FootSide::Right => {
                let x = bounds.origin.x + o;
                let y = bounds.origin.y;
                path.move_to(point(x - o, y));
                path.line_to(point(x, y));
                path.cubic_bezier_to(
                    point(x + r, y + r),
                    point(x, y + k),
                    point(x + r - k, y + r),
                );
                path.line_to(point(x - o, y + r));
                path.line_to(point(x - o, y));
            }
        }
        if let Ok(built) = path.build() {
            window.paint_path(built, color);
        }
    };
    let foot = canvas(|_, _, _| {}, paint)
        .absolute()
        .bottom_0()
        .w(px(FOOT_RADIUS + FOOT_OVERLAP))
        .h(px(FOOT_RADIUS));
    match side {
        FootSide::Left => foot.left(px(-FOOT_RADIUS)).into_any_element(),
        FootSide::Right => foot.right(px(-FOOT_RADIUS)).into_any_element(),
    }
}

enum RestKind {
    Subthread {
        thread: ThreadId,
        sub_idx: usize,
        title: String,
        mark: Option<State>,
    },
    Item {
        owner: ThreadId,
        owner_sub_idx: Option<usize>,
        owner_title: String,
        item_idx: usize,
        tab: Tab,
        title: String,
    },
}

struct RestEntry {
    row_tab: RowTab,
    kind: RestKind,
}

fn entry_matches_drag(entry: &RestEntry, drag: &DraggedTab) -> bool {
    match (&drag.kind, &entry.kind) {
        (DragKind::Subthread { subthread, .. }, RestKind::Subthread { thread, .. }) => {
            thread == subthread
        }
        (DragKind::Subthread { subthread, .. }, RestKind::Item { owner, .. }) => owner == subthread,
        (
            DragKind::Tab { owner, tab, .. },
            RestKind::Item {
                owner: o, tab: t, ..
            },
        ) if drag.from == DragFrom::TopTab => o == owner && is_same_key(&t.key, &tab.key),
        _ => false,
    }
}

struct ItemTab<'a> {
    elem_idx: usize,
    root: ThreadId,
    owner: ThreadId,
    owner_sub_idx: Option<usize>,
    owner_title: String,
    show_owner_in_tip: bool,
    item_idx: usize,
    tab: &'a Tab,
    title: String,
    active: bool,
    dimmed: bool,
}

struct SubthreadTab {
    elem_idx: usize,
    root: ThreadId,
    sub_idx: usize,
    thread: ThreadId,
    title: String,
    mark: Option<State>,
    active: bool,
    dimmed: bool,
    group_gap: bool,
}

fn render_tab_slot(cx: &App) -> AnyElement {
    let look = look(cx);
    div()
        .id("tab-drop-slot")
        .flex_none()
        .w(px(SLOT_WIDTH))
        .h(px(INACTIVE_TAB_HEIGHT))
        .mb(px(INACTIVE_TAB_BOTTOM))
        .rounded(px(INACTIVE_TAB_RADIUS))
        .bg(look.raise_2)
        .into_any_element()
}

fn tab_shell(
    id: impl Into<ElementId>,
    spec: TabShell,
    holes: &ui::Holes,
    cx: &App,
) -> Stateful<Div> {
    let TabShell {
        active,
        left_foot,
        right_foot,
        max_width,
        group,
        leading,
        title,
        tooltip,
        italic,
        trailing,
    } = spec;
    let look = look(cx);
    let hover_bg = button_ground(&look);
    let tip = tooltip.unwrap_or_else(|| title.clone());
    div()
        .id(id.into())
        .when_some(group, |tab, group| tab.group(group))
        .relative()
        .flex()
        .flex_shrink(1.)
        .min_w_0()
        .max_w(px(max_width))
        .px(px(9.))
        .gap(px(7.))
        .items_center()
        .when(active, |tab| {
            tab.h(px(ACTIVE_TAB_HEIGHT))
                .pb(px(4.))
                .rounded_t(px(ACTIVE_TAB_RADIUS))
                .bg(look.ink)
                .text_color(look.text)
                .when(left_foot, |tab| {
                    tab.child(render_tab_foot(FootSide::Left, look.ink))
                })
                .when(right_foot, |tab| {
                    tab.child(render_tab_foot(FootSide::Right, look.ink))
                })
        })
        .when(!active, |tab| {
            tab.h(px(INACTIVE_TAB_HEIGHT))
                .mb(px(INACTIVE_TAB_BOTTOM))
                .rounded(px(INACTIVE_TAB_RADIUS))
                .text_color(look.quiet)
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
        })
        .text_size(px(13.))
        .tooltip(ui::tip(tip, holes))
        .children(leading.map(|leading| div().flex().flex_none().items_center().child(leading)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(italic, |el| el.italic())
                .child(title),
        )
        .children(trailing.map(|trailing| div().flex_none().mr(px(-3.)).child(trailing)))
}

impl Shell {
    fn non_thread_tab(&self, cx: &App) -> Option<(&'static str, String)> {
        if let Some(page) = self.page_tab(cx) {
            return Some(page);
        }
        match self.at {
            At::New(_) => Some(("square-pen", "New thread".to_owned())),
            At::Notifications => Some((meh_client::icons::NOTIFICATIONS, "Inbox".to_owned())),
            At::Automations => Some((meh_client::icons::AUTOMATIONS, "Automations".to_owned())),
            At::Activity => Some((meh_client::icons::ACTIVITY, "Activity".to_owned())),
            At::Artifact(id) => {
                let summary = self.hub.read(cx).index.artifacts.get(&id);
                let icon = summary
                    .and_then(|s| s.icon.as_deref())
                    .map(ui::known_icon)
                    .unwrap_or("layout-grid");
                let name = summary
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "Artifact".to_owned());
                Some((icon, name))
            }
            at if at.page().is_some() => Some((meh_client::icons::SETTINGS, "Settings".to_owned())),
            _ => None,
        }
    }

    pub(super) fn has_joined_tab_at_pane_edge(&self, window: &Window, cx: &App) -> bool {
        if self.is_sidebar_hidden(window) {
            return false;
        }
        let hub = self.hub.read(cx);
        let refused = matches!(
            hub.status,
            Status::Refused(_) | Status::Suspended | Status::TooOld
        );
        if refused || self.shows_trouble {
            return false;
        }
        if matches!(self.at, At::Thread(_)) && self.is_narrow_workspace(window) {
            return !self.is_side_alone(window);
        }
        if let Some((root, _)) = self.row_tabs(cx) {
            return self
                .current_row_tab()
                .is_some_and(|cur| is_same_row_tab(&cur, &RowTab::Thread(root)));
        }
        self.non_thread_tab(cx).is_some()
    }

    pub(super) fn render_top_row(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let widths = self.widths(window);
        let hidden = self.is_sidebar_hidden(window);
        let window_width = f32::from(window.viewport_size().width);
        let layout = Layout::compute(LayoutInput {
            is_macos: cfg!(target_os = "macos"),
            is_fullscreen: window.is_fullscreen(),
            has_window_buttons: titlebar::is_ours(window),
            zoom: zoom::zoom(cx),
            window_width,
            sidebar_width: widths.sidebar(),
            sidebar_hidden: hidden,
            is_narrow: widths.is_narrow(),
        });
        let hub = self.hub.read(cx);
        let refused = matches!(
            hub.status,
            Status::Refused(_) | Status::Suspended | Status::TooOld
        );
        let show_content = !refused && !self.shows_trouble;
        let thread = match self.at {
            At::Thread(thread) if show_content => Some(thread),
            _ => None,
        };
        let non_thread = show_content.then(|| self.non_thread_tab(cx)).flatten();
        let index = &hub.index;
        let unread = || {
            let unread = sidebar::unread(index);
            let others = unread.iter().filter(|it| Some(**it) != thread).count();
            (others > 0).then(|| (State::Unread, format!("{others} unread")))
        };
        let waits_info = sidebar::need_you(index, thread)
            .map(|words| (State::NeedsYou, words))
            .or_else(unread)
            .filter(|_| hidden);
        let waits_width = waits_info
            .as_ref()
            .map_or(0., |(_, words)| 28. + words.len() as f32 * 7. + TAB_GAP);
        let waits = waits_info.map(|(state, words)| {
            ui::button("waiting", words, Weight::Quiet, cx)
                .mb(px(CONTROL_BOTTOM))
                .occlude()
                .flex_row_reverse()
                .text_color(look.quiet)
                .child(ui::mark(state, false, &look, cx))
                .on_click(cx.listener(|shell, _, window, cx| shell.next_waiting(window, cx)))
        });
        let trouble_status = hidden.then(|| self.connection_status(cx)).flatten();
        let trouble_width = trouble_status.as_ref().map_or(0., |status| {
            let text_w = if layout.compact_trouble {
                status.unsent.as_ref().map_or(0., |u| u.len() as f32 * 7.)
            } else {
                status.words.len() as f32 * 7.5
                    + status
                        .unsent
                        .as_ref()
                        .or(status.since.as_ref())
                        .map_or(0., |r| 10. + r.len() as f32 * 7.)
            };
            34. + text_w + TAB_GAP
        });
        let trouble = hidden
            .then(|| self.render_top_trouble(layout.compact_trouble, cx))
            .flatten()
            .map(|el| div().flex_none().mb(px(CONTROL_BOTTOM)).child(el));
        let narrow_ws = self.is_narrow_workspace(window);
        let artifact_top_actions = match self.at {
            At::Artifact(id) if show_content => self
                .render_standalone_artifact_top_actions(id, cx)
                .map(|el| div().min_w_0().mb(px(CONTROL_BOTTOM)).child(el)),
            _ => None,
        };
        let side_toggle = self
            .render_side_toggle(window, cx)
            .map(|el| div().flex_none().mb(px(CONTROL_BOTTOM)).child(el));
        let side_toggle_width = if side_toggle.is_some() {
            if self.is_on_main_tab() {
                ICON_BUTTON * 2. + TAB_GAP * 2.
            } else {
                ICON_BUTTON + TAB_GAP
            }
        } else {
            0.
        };
        let right_reserved = layout.right_pad + waits_width + trouble_width + side_toggle_width;
        let tabs_available = (window_width - layout.left_used() - right_reserved).max(0.);
        let row_tabs = show_content.then(|| self.row_tabs(cx)).flatten();
        let has_extra_tabs = row_tabs
            .as_ref()
            .is_some_and(|(_, entries)| entries.len() > 1)
            || (narrow_ws && thread.is_some());
        let tabs: Vec<AnyElement> = if let Some(current_thread) = thread.filter(|_| narrow_ws) {
            self.render_narrow_top_tabs(current_thread, tabs_available, hidden, cx)
        } else if let Some((root, entries)) = row_tabs {
            self.render_thread_tabs(root, &entries, tabs_available, hidden, window, cx)
        } else if let Some((icon, name)) = non_thread.as_ref() {
            let leading = ui::icon(icon)
                .size(px(14.))
                .text_color(look.quiet)
                .into_any_element();
            let max_width = if matches!(self.at, At::Artifact(_)) {
                THREAD_TAB_MAX
            } else {
                PAGE_TAB_MAX
            };
            let drag = match self.at {
                At::Artifact(id) if self.can_pin_artifact(id, cx) => {
                    self.make_artifact_drag(id, window, cx)
                }
                _ => None,
            };
            let standalone_artifact = match self.at {
                At::Artifact(id) => Some(id),
                _ => None,
            };
            vec![
                tab_shell(
                    "open-tab",
                    TabShell {
                        active: true,
                        left_foot: hidden,
                        right_foot: true,
                        max_width,
                        group: None,
                        leading: Some(leading),
                        title: name.clone(),
                        tooltip: None,
                        italic: false,
                        trailing: None,
                    },
                    &self.holes,
                    cx,
                )
                .when_some(standalone_artifact, |el, artifact_id| {
                    el.occlude().on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            shell.show_artifact_menu(
                                artifact_id,
                                crate::panel::artifact_menu::ArtifactMenuPlace::Standalone,
                                event.position,
                                window,
                                cx,
                            );
                        }),
                    )
                })
                .when_some(drag, |el, drag| {
                    el.occlude().on_drag(drag, self.tab_drag_constructor(cx))
                })
                .into_any_element(),
            ]
        } else {
            vec![]
        };
        let back_to_threads = self.at.page().filter(|_| hidden).map(|_| {
            ui::button("threads-again", "Back to threads", Weight::Quiet, cx)
                .mb(px(CONTROL_BOTTOM))
                .when(!tabs.is_empty(), |button| button.mr(px(8.)))
                .occlude()
                .text_color(look.quiet)
                .on_click(cx.listener(|shell, _, window, cx| shell.leave_settings(window, cx)))
        });
        let jump = format!("Jump to anything, {}", keys::that(&Jump));
        let make_search = |cx: &mut Context<Self>| {
            ui::icon_button("jump", "search", jump.clone(), &self.holes, cx)
                .occlude()
                .on_click(cx.listener(|shell, _, window, cx| shell.show_jump(window, cx)))
        };
        let pages = (layout.show_pages && self.setup.is_none() && !refused)
            .then(|| self.render_pages_button(cx))
            .flatten();
        let left = div()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .when_some(layout.left_width, |row, width| row.w(px(width)))
            .pl(px(layout.left_pad))
            .pr(px(layout.left_right_pad))
            .child(self.render_sidebar_toggle(window, cx))
            .when(layout.search_beside_toggle, |row| {
                row.child(div().pl(px(SEARCH_GAP)).child(make_search(cx)))
            })
            .when(layout.show_search && !layout.search_beside_toggle, |row| {
                row.child(div().flex_1())
                    .when_some(pages, |row, pages| {
                        row.child(div().pr(px(SEARCH_GAP)).child(pages))
                    })
                    .child(make_search(cx))
            });
        let min_drag = if has_extra_tabs { px(24.) } else { px(8.) };
        let row_bounds = self.tab_drag_row.clone();
        let right = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_end()
            .gap(px(TAB_GAP))
            .pr(px(layout.right_pad))
            .child(
                canvas(
                    move |bounds, _, _| row_bounds.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(back_to_threads)
            .children(tabs)
            .child(div().flex_1().min_w(min_drag))
            .children(waits)
            .children(trouble)
            .children(artifact_top_actions)
            .children(side_toggle);
        div()
            .id("top-row")
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(titlebar::HEADER))
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn render_root_tab_leading(
        &self,
        root: ThreadId,
        thread: ThreadId,
        active: bool,
        state: State,
        group: SharedString,
        cx: &App,
    ) -> (Option<AnyElement>, f32) {
        let look = look(cx);
        let connected = !self.is_disconnected(cx);
        let hub = self.hub.read(cx);
        let space_icon = spaces::of_thread(&hub.index, root)
            .and_then(|(id, _)| space_icon::of(&hub.index.spaces, id));
        let leading_state = tab_leading_state(space_icon.is_some(), active, state);
        let width = tab_leading_width(leading_state);
        let element = match (space_icon, leading_state) {
            (Some(icon), TabLeadingState::OnIcon(badge_state)) => {
                let tile = icon_tiles::space_tile(&icon, SPACE_ICON, hub, cx);
                let ground = if active { look.ink } else { look.rail };
                let hover = (!active).then(|| (group, button_ground(&look)));
                Some(
                    ui::tile_with_corner_mark(
                        tile,
                        SPACE_ICON,
                        ui::CornerBadge {
                            state: badge_state.unwrap_or(State::Quiet),
                            is_live: connected,
                            id: SharedString::from(format!("tab-mark-{thread}")),
                            news: Some(&self.news),
                            ground,
                            hover,
                        },
                        &look,
                        cx,
                    )
                    .mr(px(1.))
                    .into_any_element(),
                )
            }
            (None, TabLeadingState::Inline(Some(state))) => {
                Some(ui::mark(state, connected, &look, cx).into_any_element())
            }
            _ => None,
        };
        (element, width)
    }

    fn render_narrow_top_tabs(
        &self,
        current: ThreadId,
        available: f32,
        sidebar_hidden: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = look(cx);
        let hover_bg = button_ground(&look);
        let (root, current_title, current_state, narrow, other_threads_info) = {
            let hub = self.hub.read(cx);
            let index = &hub.index;
            let root = root_of(index, current);
            let current_listed = index.threads.get(&current);
            let current_title = current_listed
                .map(|listed| listed.summary.title.clone())
                .unwrap_or_default();
            let current_state = current_listed
                .map(|listed| self.showing.state(current, listed))
                .unwrap_or(State::Quiet);
            let empty = meh_client::tabs::Tabs::default();
            let root_tabs = self.tabs_of_thread(root, hub).unwrap_or(&empty);
            let narrow = narrow_row_entries(root, current, root_tabs, &self.side.tabs, |id| {
                index.threads.contains_key(&id) && root_of(index, id) == root
            });
            let other_threads_info: Vec<(ThreadId, String, Option<State>)> = narrow
                .other_threads
                .iter()
                .filter_map(|&id| {
                    let listed = index.threads.get(&id)?;
                    let state = self.showing.state(id, listed);
                    let mark = (state != State::Quiet).then_some(state);
                    Some((id, listed.summary.title.clone(), mark))
                })
                .collect();
            (
                root,
                current_title,
                current_state,
                narrow,
                other_threads_info,
            )
        };
        let chat_active = !self.is_on_main_tab() && !self.side.narrow_pane_open;
        let overview_active = !self.is_on_main_tab() && self.is_narrow_overview();
        let tab_group = SharedString::from("open-tab");
        let (leading, leading_width) = self.render_root_tab_leading(
            root,
            current,
            chat_active,
            current_state,
            tab_group.clone(),
            cx,
        );
        let more = chat_active.then(|| {
            ui::more("open-thread", &self.spots, &self.holes, cx)
                .size(px(TAB_MORE))
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let at = shell.spots.menu_from_the_left("open-thread");
                    shell.show_thread_menu(current, at, window, cx);
                }))
                .into_any_element()
        });
        let mut thread_tab = tab_shell(
            "open-tab",
            TabShell {
                active: chat_active,
                left_foot: chat_active && sidebar_hidden,
                right_foot: chat_active,
                max_width: 170.,
                group: Some(tab_group),
                leading,
                title: current_title.clone(),
                tooltip: None,
                italic: false,
                trailing: more,
            },
            &self.holes,
            cx,
        )
        .occlude()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                shell.show_thread_menu(current, event.position, window, cx);
            }),
        );
        if !chat_active {
            thread_tab = thread_tab
                .role(Role::Button)
                .named(current_title.clone())
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.show_narrow_chat(window, cx);
                }));
        }

        let overview_has_news = !overview_active && self.has_unopened_news(cx);
        let overview_tab = div()
            .id("narrow-overview-tab")
            .role(Role::Button)
            .named("Overview")
            .occlude()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.))
            .when(overview_active, |tab| {
                tab.h(px(ACTIVE_TAB_HEIGHT))
                    .pb(px(4.))
                    .rounded_t(px(ACTIVE_TAB_RADIUS))
                    .bg(look.ink)
                    .text_color(look.text)
                    .child(render_tab_foot(FootSide::Left, look.ink))
                    .child(render_tab_foot(FootSide::Right, look.ink))
            })
            .when(!overview_active, |tab| {
                tab.h(px(INACTIVE_TAB_HEIGHT))
                    .mb(px(INACTIVE_TAB_BOTTOM))
                    .rounded(px(INACTIVE_TAB_RADIUS))
                    .text_color(look.quiet)
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(look.text))
            })
            .tooltip(ui::tip("Overview", &self.holes))
            .child(
                ui::icon("layout-grid")
                    .size(px(14.))
                    .text_color(if overview_active {
                        look.text
                    } else {
                        look.quiet
                    }),
            )
            .when(overview_has_news, |tab| {
                tab.child(
                    ui::dot(look.news)
                        .size(px(6.))
                        .absolute()
                        .top(px(5.))
                        .right(px(5.)),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.select_overview(window, cx);
            }))
            .into_any_element();

        let items: Vec<(bool, Tab, String)> = narrow
            .tabs
            .iter()
            .skip(2)
            .filter_map(|entry| match entry {
                NarrowTab::SplitItem(key) => {
                    let tab = self
                        .side
                        .tabs
                        .split
                        .iter()
                        .find(|t| is_same_key(&t.key, key))?
                        .clone();
                    let title = self.tab_title(&tab);
                    Some((true, tab, title))
                }
                NarrowTab::MainItem(key) => {
                    let tab = self
                        .side
                        .tabs
                        .main
                        .iter()
                        .find(|t| is_same_key(&t.key, key))?
                        .clone();
                    let title = self.tab_title(&tab);
                    Some((false, tab, title))
                }
                NarrowTab::Thread(_) | NarrowTab::Overview => None,
            })
            .collect();

        let active_item_idx = items.iter().position(|(is_split, tab, _)| {
            if *is_split {
                !self.is_on_main_tab()
                    && self
                        .narrow_split_key()
                        .is_some_and(|k| is_same_key(k, &tab.key))
            } else {
                self.side
                    .tabs
                    .main_at
                    .as_ref()
                    .is_some_and(|k| is_same_key(k, &tab.key))
            }
        });

        let item_widths: Vec<f32> = items
            .iter()
            .map(|(_, _, title)| estimate_item_tab_width(title).min(130.))
            .collect();
        let reserved_for_others = if other_threads_info.is_empty() {
            0.
        } else {
            MORE_BUTTON_WIDTH + TAB_GAP
        };
        let fixed_leading =
            estimate_thread_tab_width(&current_title, leading_width).min(170.) + TAB_GAP + 34.;
        let placed = layout_tabs(
            (available - reserved_for_others).max(0.),
            fixed_leading,
            &item_widths,
            active_item_idx,
            TAB_GAP,
            if other_threads_info.is_empty() {
                MORE_BUTTON_WIDTH
            } else {
                0.
            },
            16.,
        );

        let mut elements = vec![thread_tab.into_any_element(), overview_tab];
        for &idx in &placed.visible {
            let (is_split, tab, title) = &items[idx];
            let active = active_item_idx == Some(idx);
            let is_preview = *is_split && self.side.tabs.is_preview(&tab.key);
            let icon = match self.pull_request_in(&tab.key, cx) {
                Some((icon, tone)) => ui::pr(icon, tone, &look).size(px(14.)).into_any_element(),
                None => ui::icon(&tab.icon)
                    .size(px(14.))
                    .text_color(if active { look.text } else { look.quiet })
                    .into_any_element(),
            };
            let close_key = tab.key.clone();
            let close_is_split = *is_split;
            let close = div()
                .id(("narrow-close-tab", idx))
                .role(Role::Button)
                .named(format!("Close {title}"))
                .occlude()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(TAB_CLOSE))
                .rounded(px(5.))
                .text_color(look.quiet)
                .cursor_pointer()
                .hover(move |style| style.bg(button_ground(&look)).text_color(look.text))
                .tooltip(ui::tip("Close tab", &self.holes))
                .child(ui::icon("x").size(px(12.)).text_color(look.quiet))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    if close_is_split {
                        shell.close_split_tab(&close_key, window, cx);
                    } else {
                        shell.close_main_tab(&close_key, window, cx);
                    }
                }))
                .into_any_element();
            let select_key = tab.key.clone();
            let select_is_split = *is_split;
            let mid_key = tab.key.clone();
            let mid_is_split = *is_split;
            let right_key = tab.key.clone();
            let right_is_split = *is_split;
            elements.push(
                tab_shell(
                    ("narrow-item-tab", idx),
                    TabShell {
                        active,
                        left_foot: active,
                        right_foot: active,
                        max_width: 130.,
                        group: None,
                        leading: Some(icon),
                        title: title.clone(),
                        tooltip: None,
                        italic: is_preview,
                        trailing: Some(close),
                    },
                    &self.holes,
                    cx,
                )
                .role(Role::Button)
                .named(title.clone())
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    if select_is_split {
                        shell.select_split_tab(&select_key, window, cx);
                    } else {
                        shell.select_main_tab(Some(select_key.clone()), window, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |shell, _, window, cx| {
                        cx.stop_propagation();
                        if mid_is_split {
                            shell.close_split_tab(&mid_key, window, cx);
                        } else {
                            shell.close_main_tab(&mid_key, window, cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        match &right_key {
                            Key::Artifact(artifact_id) => {
                                let place = if right_is_split {
                                    crate::panel::artifact_menu::ArtifactMenuPlace::SplitTab {
                                        thread: current,
                                        on_tab: true,
                                    }
                                } else {
                                    crate::panel::artifact_menu::ArtifactMenuPlace::MainTab {
                                        thread: current,
                                        on_tab: true,
                                    }
                                };
                                shell.show_artifact_menu(
                                    *artifact_id,
                                    place,
                                    event.position,
                                    window,
                                    cx,
                                );
                            }
                            other => {
                                shell.show_item_tab_menu(
                                    current,
                                    other.clone(),
                                    right_is_split,
                                    event.position,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }),
                )
                .into_any_element(),
            );
        }

        let hidden_count = other_threads_info.len() + placed.overflow.len();
        if hidden_count > 0 {
            let urgent_mark = other_threads_info
                .iter()
                .filter_map(|(_, _, mark)| *mark)
                .find(|m| *m == State::NeedsYou)
                .or_else(|| {
                    other_threads_info
                        .iter()
                        .filter_map(|(_, _, mark)| *mark)
                        .find(|m| *m == State::Unread)
                });
            let overflow_items: Vec<(bool, Key, String, String)> = placed
                .overflow
                .iter()
                .filter_map(|&idx| {
                    let (is_split, tab, title) = items.get(idx)?;
                    Some((*is_split, tab.key.clone(), title.clone(), tab.icon.clone()))
                })
                .collect();
            let label = format!("{hidden_count} more");
            let connected = !self.is_disconnected(cx);
            elements.push(
                div()
                    .id("more-tabs")
                    .role(Role::Button)
                    .named(label.clone())
                    .tab_index(0)
                    .occlude()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(INACTIVE_TAB_HEIGHT))
                    .mb(px(INACTIVE_TAB_BOTTOM))
                    .px(px(9.))
                    .rounded(px(INACTIVE_TAB_RADIUS))
                    .text_size(px(13.))
                    .text_color(look.quiet)
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(look.text))
                    .ring(look.focus)
                    .child(self.spots.record("more-tabs".into()))
                    .children(urgent_mark.map(|state| ui::mark(state, connected, &look, cx)))
                    .child(label)
                    .child(
                        ui::icon("chevron-down")
                            .size(px(13.))
                            .text_color(look.quiet),
                    )
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        let at = shell.spots.menu_from_the_left("more-tabs");
                        let mut lines: Vec<MenuLine> = other_threads_info
                            .iter()
                            .map(|(thread, title, mark)| {
                                let thread = *thread;
                                MenuLine {
                                    mark: *mark,
                                    sits: Sits::First,
                                    ..MenuLine::new(title.clone(), move |shell, window, cx| {
                                        shell.select_row_tab(RowTab::Thread(thread), window, cx);
                                    })
                                }
                            })
                            .collect();
                        for (is_split, key, title, icon) in &overflow_items {
                            let key = key.clone();
                            let is_split = *is_split;
                            let pr = shell.pull_request_in(&key, cx);
                            lines.push(MenuLine {
                                icon: pr.is_none().then(|| ui::known_icon(icon)),
                                pr,
                                sits: Sits::First,
                                ..MenuLine::new(title.clone(), move |shell, window, cx| {
                                    if is_split {
                                        shell.select_split_tab(&key, window, cx);
                                    } else {
                                        shell.select_main_tab(Some(key.clone()), window, cx);
                                    }
                                })
                            });
                        }
                        shell.show_menu_of("more-tabs", at, lines, window, cx);
                    }))
                    .into_any_element(),
            );
        }

        elements
    }

    fn render_thread_tabs(
        &self,
        root: ThreadId,
        entries: &[RowTab],
        available: f32,
        sidebar_hidden: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let current = self.current_row_tab();
        let (root_title, root_state, has_subthreads, rest) = {
            let hub = self.hub.read(cx);
            let index = &hub.index;
            let root_listed = index.threads.get(&root);
            let root_title = root_listed
                .map(|listed| listed.summary.title.clone())
                .unwrap_or_default();
            let root_state = root_listed
                .map(|listed| self.showing.state(root, listed))
                .unwrap_or(State::Quiet);
            let empty = meh_client::tabs::Tabs::default();
            let root_tabs = self.tabs_of_thread(root, hub).unwrap_or(&empty);
            let has_subthreads = entries
                .iter()
                .skip(1)
                .any(|e| matches!(e, RowTab::Thread(_)));
            let rest: Vec<RestEntry> = entries
                .iter()
                .skip(1)
                .filter_map(|row_tab| match row_tab {
                    RowTab::Thread(sub) => {
                        let listed = index.threads.get(sub)?;
                        let sub_idx = root_tabs
                            .subthreads
                            .iter()
                            .position(|it| it.thread == *sub)?;
                        let state = self.showing.state(*sub, listed);
                        let mark = (state != State::Quiet).then_some(state);
                        Some(RestEntry {
                            row_tab: row_tab.clone(),
                            kind: RestKind::Subthread {
                                thread: *sub,
                                sub_idx,
                                title: listed.summary.title.clone(),
                                mark,
                            },
                        })
                    }
                    RowTab::Item { owner, key } => {
                        let tabs = self.tabs_of_thread(*owner, hub)?;
                        let item_idx = tabs.main.iter().position(|t| is_same_key(&t.key, key))?;
                        let tab = tabs.main[item_idx].clone();
                        let owner_sub_idx = if *owner != root {
                            Some(
                                root_tabs
                                    .subthreads
                                    .iter()
                                    .position(|it| it.thread == *owner)?,
                            )
                        } else {
                            None
                        };
                        let owner_title = index
                            .threads
                            .get(owner)
                            .map(|listed| listed.summary.title.clone())
                            .unwrap_or_default();
                        let title = if self.side.thread == Some(*owner) {
                            self.tab_title(&tab)
                        } else {
                            tab.name.clone()
                        };
                        Some(RestEntry {
                            row_tab: row_tab.clone(),
                            kind: RestKind::Item {
                                owner: *owner,
                                owner_sub_idx,
                                owner_title,
                                item_idx,
                                tab,
                                title,
                            },
                        })
                    }
                })
                .collect();
            (root_title, root_state, has_subthreads, rest)
        };

        let root_active = current
            .as_ref()
            .is_some_and(|cur| is_same_row_tab(cur, &RowTab::Thread(root)));
        let tab_group = SharedString::from("open-tab");
        let (leading, leading_width) = self.render_root_tab_leading(
            root,
            root,
            root_active,
            root_state,
            tab_group.clone(),
            cx,
        );
        let more = root_active.then(|| {
            ui::more("open-thread", &self.spots, &self.holes, cx)
                .size(px(TAB_MORE))
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let at = shell.spots.menu_from_the_left("open-thread");
                    shell.show_thread_menu(root, at, window, cx);
                }))
                .into_any_element()
        });
        let mut thread_tab = tab_shell(
            "open-tab",
            TabShell {
                active: root_active,
                left_foot: root_active && sidebar_hidden,
                right_foot: root_active,
                max_width: THREAD_TAB_MAX,
                group: Some(tab_group),
                leading,
                title: root_title.clone(),
                tooltip: None,
                italic: false,
                trailing: more,
            },
            &self.holes,
            cx,
        )
        .occlude()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                shell.show_thread_menu(root, event.position, window, cx);
            }),
        );
        if !root_active {
            thread_tab = thread_tab
                .role(Role::Button)
                .named(root_title.clone())
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.select_row_tab(RowTab::Thread(root), window, cx);
                }));
        }

        let active_drag = self.active_tab_drag(cx);
        let row_slot = active_drag.and_then(|active| match active.target {
            Some(DropTarget::Row(slot)) => Some(slot),
            _ => None,
        });
        if rest.is_empty() {
            let mut elements = vec![thread_tab.into_any_element()];
            if row_slot.is_some() {
                elements.push(render_tab_slot(cx));
            }
            return elements;
        }
        let drag_scope =
            active_drag.and_then(|active| active.drag.row_scope(self.active_thread_for_drop()));
        let drag_from_top = active_drag.is_some_and(|active| active.drag.from == DragFrom::TopTab);
        let remaining: Vec<usize> = (0..rest.len())
            .filter(|&idx| {
                !(row_slot.is_some()
                    && active_drag
                        .is_some_and(|active| entry_matches_drag(&rest[idx], &active.drag)))
            })
            .collect();
        let active_idx = current.as_ref().and_then(|cur| {
            rest.iter()
                .position(|entry| is_same_row_tab(&entry.row_tab, cur))
        });
        let tab_widths: Vec<f32> = remaining
            .iter()
            .map(|&idx| match &rest[idx].kind {
                RestKind::Item { title, .. } => estimate_item_tab_width(title),
                RestKind::Subthread { title, mark, .. } => {
                    estimate_subthread_tab_width(title, mark.is_some(), active_idx == Some(idx))
                        + 6.
                }
            })
            .collect();
        let active_in_remaining =
            active_idx.and_then(|idx| remaining.iter().position(|&item| item == idx));
        let layout_available = if row_slot.is_some() {
            (available - SLOT_WIDTH - TAB_GAP).max(0.)
        } else {
            available
        };
        let placed = layout_tabs(
            layout_available,
            estimate_thread_tab_width(&root_title, leading_width),
            &tab_widths,
            active_in_remaining,
            TAB_GAP,
            MORE_BUTTON_WIDTH,
            DRAG_RESERVE,
        );
        let mut elements = Vec::with_capacity(
            1 + placed.visible.len()
                + usize::from(row_slot.is_some())
                + usize::from(!placed.overflow.is_empty()),
        );
        elements.push(thread_tab.into_any_element());

        let render_entry =
            |idx: usize, group_gap: bool, shell: &Self, window: &Window, cx: &mut Context<Self>| {
                let entry = &rest[idx];
                let dimmed = row_slot.is_none()
                    && drag_from_top
                    && active_drag.is_some_and(|active| entry_matches_drag(entry, &active.drag));
                let active = active_idx == Some(idx);
                match &entry.kind {
                    RestKind::Subthread {
                        thread,
                        sub_idx,
                        title,
                        mark,
                    } => shell.render_subthread_tab(
                        SubthreadTab {
                            elem_idx: idx,
                            root,
                            sub_idx: *sub_idx,
                            thread: *thread,
                            title: title.clone(),
                            mark: *mark,
                            active,
                            dimmed,
                            group_gap,
                        },
                        window,
                        cx,
                    ),
                    RestKind::Item {
                        owner,
                        owner_sub_idx,
                        owner_title,
                        item_idx,
                        tab,
                        title,
                    } => shell.render_item_tab(
                        ItemTab {
                            elem_idx: idx,
                            root,
                            owner: *owner,
                            owner_sub_idx: *owner_sub_idx,
                            owner_title: owner_title.clone(),
                            show_owner_in_tip: has_subthreads,
                            item_idx: *item_idx,
                            tab,
                            title: title.clone(),
                            active,
                            dimmed,
                        },
                        window,
                        cx,
                    ),
                }
            };

        match (row_slot, drag_scope) {
            (Some(slot), Some(DragScope::Subthreads(_))) => {
                let mut seen_subs = 0usize;
                let mut last_sub: Option<usize> = None;
                let mut slot_emitted = false;
                for &rem_idx in &placed.visible {
                    let idx = remaining[rem_idx];
                    match &rest[idx].kind {
                        RestKind::Subthread { sub_idx, .. } => {
                            if last_sub != Some(*sub_idx) {
                                if !slot_emitted && slot == seen_subs {
                                    elements.push(render_tab_slot(cx));
                                    slot_emitted = true;
                                }
                                seen_subs += 1;
                                last_sub = Some(*sub_idx);
                            }
                            elements.push(render_entry(idx, true, self, window, cx));
                        }
                        RestKind::Item { .. } => {
                            elements.push(render_entry(idx, false, self, window, cx));
                        }
                    }
                }
                if !slot_emitted {
                    elements.push(render_tab_slot(cx));
                }
            }
            (Some(slot), Some(DragScope::MainTabs(target_owner))) => {
                let mut seen_items = 0usize;
                let mut in_owner = target_owner == root;
                let mut slot_emitted = false;
                for &rem_idx in &placed.visible {
                    let idx = remaining[rem_idx];
                    match &rest[idx].kind {
                        RestKind::Subthread { thread, .. } => {
                            if in_owner && !slot_emitted {
                                elements.push(render_tab_slot(cx));
                                slot_emitted = true;
                                in_owner = false;
                            }
                            elements.push(render_entry(idx, true, self, window, cx));
                            if *thread == target_owner {
                                in_owner = true;
                            }
                        }
                        RestKind::Item { owner, .. } if *owner == target_owner => {
                            in_owner = true;
                            if !slot_emitted && slot == seen_items {
                                elements.push(render_tab_slot(cx));
                                slot_emitted = true;
                            }
                            seen_items += 1;
                            elements.push(render_entry(idx, false, self, window, cx));
                        }
                        RestKind::Item { .. } => {
                            if in_owner && !slot_emitted {
                                elements.push(render_tab_slot(cx));
                                slot_emitted = true;
                                in_owner = false;
                            }
                            elements.push(render_entry(idx, false, self, window, cx));
                        }
                    }
                }
                if !slot_emitted {
                    elements.push(render_tab_slot(cx));
                }
            }
            _ => {
                for &rem_idx in &placed.visible {
                    let idx = remaining[rem_idx];
                    let is_sub = matches!(rest[idx].kind, RestKind::Subthread { .. });
                    elements.push(render_entry(idx, is_sub, self, window, cx));
                }
            }
        }

        if !placed.overflow.is_empty() {
            let overflow: Vec<usize> = placed
                .overflow
                .into_iter()
                .map(|rem_idx| remaining[rem_idx])
                .collect();
            elements.push(self.render_more_tabs(&overflow, &rest, cx));
        }
        elements
    }

    fn render_subthread_tab(
        &self,
        sub: SubthreadTab,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let SubthreadTab {
            elem_idx,
            root,
            sub_idx,
            thread,
            title,
            mark,
            active,
            dimmed,
            group_gap,
        } = sub;
        let look = look(cx);
        let connected = !self.is_disconnected(cx);
        let leading = mark.map(|state| ui::mark(state, connected, &look, cx).into_any_element());
        let close = div()
            .id(("close-tab", elem_idx))
            .role(Role::Button)
            .named(format!("Close {title}"))
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TAB_CLOSE))
            .rounded(px(5.))
            .text_color(look.quiet)
            .cursor_pointer()
            .hover(move |style| style.bg(button_ground(&look)).text_color(look.text))
            .tooltip(ui::tip("Close tab", &self.holes))
            .child(ui::icon("x").size(px(12.)).text_color(look.quiet))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_row_tab(&RowTab::Thread(thread), window, cx);
            }));
        let trailing = if active {
            let more = ui::more("open-thread", &self.spots, &self.holes, cx)
                .size(px(TAB_MORE))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    let at = shell.spots.menu_from_the_left("open-thread");
                    shell.show_subthread_tab_menu(thread, at, window, cx);
                }));
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .child(more)
                .child(close)
                .into_any_element()
        } else {
            close.into_any_element()
        };
        let rects = self.tab_drag_rects.clone();
        let drag = self.make_dragged_subthread(thread, title.clone(), mark, window, cx);
        tab_shell(
            ("thread-tab", elem_idx),
            TabShell {
                active,
                left_foot: active,
                right_foot: active,
                max_width: THREAD_TAB_MAX,
                group: None,
                leading,
                title: title.clone(),
                tooltip: None,
                italic: false,
                trailing: Some(trailing),
            },
            &self.holes,
            cx,
        )
        .role(Role::Button)
        .named(title)
        .occlude()
        .when(group_gap, |el| el.ml(px(6.)))
        .when(dimmed, |el| el.opacity(ui::DRAGGED_OPACITY))
        .child(
            canvas(
                move |bounds, _, _| {
                    rects
                        .borrow_mut()
                        .push((DragScope::Subthreads(root), sub_idx, bounds));
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.select_row_tab(RowTab::Thread(thread), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_row_tab(&RowTab::Thread(thread), window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                shell.show_subthread_tab_menu(thread, event.position, window, cx);
            }),
        )
        .when_some(drag, |el, drag| {
            el.on_drag(drag, self.tab_drag_constructor(cx))
        })
        .into_any_element()
    }

    fn render_item_tab(
        &self,
        item: ItemTab<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ItemTab {
            elem_idx,
            root,
            owner,
            owner_sub_idx,
            owner_title,
            show_owner_in_tip,
            item_idx,
            tab,
            title,
            active,
            dimmed,
        } = item;
        let look = look(cx);
        let icon = match self.pull_request_of(owner, &tab.key, cx) {
            Some((icon, tone)) => ui::pr(icon, tone, &look).size(px(14.)).into_any_element(),
            None => ui::icon(&tab.icon)
                .size(px(14.))
                .text_color(look.quiet)
                .into_any_element(),
        };
        let close_target = RowTab::Item {
            owner,
            key: tab.key.clone(),
        };
        let close = div()
            .id(("close-tab", elem_idx))
            .role(Role::Button)
            .named(format!("Close {title}"))
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TAB_CLOSE))
            .rounded(px(5.))
            .text_color(look.quiet)
            .cursor_pointer()
            .hover(move |style| style.bg(button_ground(&look)).text_color(look.text))
            .tooltip(ui::tip("Close tab", &self.holes))
            .child(ui::icon("x").size(px(12.)).text_color(look.quiet))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_row_tab(&close_target, window, cx);
            }))
            .into_any_element();
        let select_target = RowTab::Item {
            owner,
            key: tab.key.clone(),
        };
        let mid_target = select_target.clone();
        let rects = self.tab_drag_rects.clone();
        let drag = self.make_row_tab_drag(owner, tab.clone(), title.clone(), window, cx);
        let tooltip = (show_owner_in_tip && !owner_title.is_empty())
            .then(|| format!("{title} · {owner_title}"));
        tab_shell(
            ("thread-tab", elem_idx),
            TabShell {
                active,
                left_foot: active,
                right_foot: active,
                max_width: PAGE_TAB_MAX,
                group: None,
                leading: Some(icon),
                title: title.clone(),
                tooltip,
                italic: false,
                trailing: Some(close),
            },
            &self.holes,
            cx,
        )
        .role(Role::Button)
        .named(title)
        .occlude()
        .when(dimmed, |el| el.opacity(ui::DRAGGED_OPACITY))
        .child(
            canvas(
                move |bounds, _, _| {
                    let mut rects = rects.borrow_mut();
                    rects.push((DragScope::MainTabs(owner), item_idx, bounds));
                    if let Some(sub_idx) = owner_sub_idx {
                        rects.push((DragScope::Subthreads(root), sub_idx, bounds));
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.select_row_tab(select_target.clone(), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_row_tab(&mid_target, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener({
                let right_key = tab.key.clone();
                move |shell, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    match &right_key {
                        Key::Artifact(artifact_id) => {
                            shell.show_artifact_menu(
                                *artifact_id,
                                crate::panel::artifact_menu::ArtifactMenuPlace::MainTab {
                                    thread: owner,
                                    on_tab: true,
                                },
                                event.position,
                                window,
                                cx,
                            );
                        }
                        other => {
                            shell.show_item_tab_menu(
                                owner,
                                other.clone(),
                                false,
                                event.position,
                                window,
                                cx,
                            );
                        }
                    }
                }
            }),
        )
        .when_some(drag, |el, drag| {
            el.on_drag(drag, self.tab_drag_constructor(cx))
        })
        .into_any_element()
    }

    fn render_more_tabs(
        &self,
        overflow: &[usize],
        rest: &[RestEntry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let hover_bg = button_ground(&look);
        let count = overflow.len();
        let label = format!("{count} more");
        enum MoreEntry {
            Subthread {
                thread: ThreadId,
                title: String,
                mark: Option<State>,
            },
            Item {
                owner: ThreadId,
                key: Key,
                title: String,
                icon: String,
            },
        }
        let entries: Vec<MoreEntry> = overflow
            .iter()
            .filter_map(|&idx| match &rest.get(idx)?.kind {
                RestKind::Subthread {
                    thread,
                    title,
                    mark,
                    ..
                } => Some(MoreEntry::Subthread {
                    thread: *thread,
                    title: title.clone(),
                    mark: *mark,
                }),
                RestKind::Item {
                    owner, tab, title, ..
                } => Some(MoreEntry::Item {
                    owner: *owner,
                    key: tab.key.clone(),
                    title: title.clone(),
                    icon: tab.icon.clone(),
                }),
            })
            .collect();
        div()
            .id("more-tabs")
            .role(Role::Button)
            .named(label.clone())
            .tab_index(0)
            .occlude()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(INACTIVE_TAB_HEIGHT))
            .mb(px(INACTIVE_TAB_BOTTOM))
            .px(px(9.))
            .rounded(px(INACTIVE_TAB_RADIUS))
            .text_size(px(13.))
            .text_color(look.quiet)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg).text_color(look.text))
            .ring(look.focus)
            .child(self.spots.record("more-tabs".into()))
            .child(label)
            .child(
                ui::icon("chevron-down")
                    .size(px(13.))
                    .text_color(look.quiet),
            )
            .on_click(cx.listener(move |shell, _, window, cx| {
                let at = shell.spots.menu_from_the_left("more-tabs");
                let lines = entries
                    .iter()
                    .map(|entry| match entry {
                        MoreEntry::Subthread {
                            thread,
                            title,
                            mark,
                        } => {
                            let thread = *thread;
                            MenuLine {
                                mark: *mark,
                                sits: Sits::First,
                                ..MenuLine::new(title.clone(), move |shell, window, cx| {
                                    shell.select_row_tab(RowTab::Thread(thread), window, cx);
                                })
                            }
                        }
                        MoreEntry::Item {
                            owner,
                            key,
                            title,
                            icon,
                        } => {
                            let target = RowTab::Item {
                                owner: *owner,
                                key: key.clone(),
                            };
                            let pr = shell.pull_request_of(*owner, key, cx);
                            MenuLine {
                                icon: pr.is_none().then(|| ui::known_icon(icon)),
                                pr,
                                sits: Sits::First,
                                ..MenuLine::new(title.clone(), move |shell, window, cx| {
                                    shell.select_row_tab(target.clone(), window, cx);
                                })
                            }
                        }
                    })
                    .collect();
                shell.show_menu_of("more-tabs", at, lines, window, cx);
            }))
            .into_any_element()
    }

    fn render_top_trouble(&self, compact: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.connection_status(cx)?;
        let right = if compact {
            status.unsent
        } else {
            status.unsent.or(status.since)
        };
        let look = look(cx);
        let icon_color = if status.is_warning {
            look.needs_you
        } else {
            look.failed
        };
        let words = SharedString::from(status.words);
        let tip = words.clone();
        let line = div()
            .id("trouble")
            .role(Role::Button)
            .named(words.clone())
            .tab_index(0)
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(ICON_BUTTON))
            .px(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(button_ground(&look)))
            .ring(look.focus)
            .when(compact, |button| button.tooltip(ui::tip(tip, &self.holes)))
            .child(
                ui::icon(status.icon)
                    .size(px(15.))
                    .text_color(icon_color)
                    .flex_none(),
            )
            .when(!compact, |button| {
                button.child(div().text_size(px(13.)).text_color(look.text).child(words))
            })
            .when_some(right, |button, right| {
                button.child(
                    div()
                        .text_size(px(12.))
                        .text_color(look.quiet)
                        .font_features(ui::even_digits())
                        .child(right),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| shell.show_trouble(window, cx)));
        Some(line.into_any_element())
    }
}

pub(crate) struct ConnectionStatus {
    pub icon: &'static str,
    pub is_warning: bool,
    pub words: String,
    pub unsent: Option<String>,
    pub since: Option<String>,
}

impl Shell {
    pub(crate) fn connection_status(&self, cx: &App) -> Option<ConnectionStatus> {
        let hub = self.hub.read(cx);
        let trouble = hub.trouble_line()?;
        if self.at == At::Nothing && !matches!(hub.status, Status::TooOld) {
            return None;
        }
        let waiting = hub.board.waiting();
        let unsent = (waiting > 0).then(|| format!("{waiting} unsent"));
        let since = self.trouble_since(cx);
        Some(ConnectionStatus {
            icon: trouble.icon,
            is_warning: trouble.is_warning,
            words: trouble.words,
            unsent,
            since,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn sidebar_toggle_never_moves_when_toggled_on_any_platform() {
        for (is_macos, is_fullscreen, has_buttons, zoom) in [
            (true, false, false, 1.0),
            (true, false, false, 2.0),
            (true, true, false, 1.0),
            (false, false, true, 1.0),
            (false, false, false, 1.0),
        ] {
            let shown = Layout::compute(LayoutInput {
                is_macos,
                is_fullscreen,
                has_window_buttons: has_buttons,
                zoom,
                window_width: 1200.,
                sidebar_width: 280.,
                sidebar_hidden: false,
                is_narrow: false,
            });
            let hidden = Layout::compute(LayoutInput {
                is_macos,
                is_fullscreen,
                has_window_buttons: has_buttons,
                zoom,
                window_width: 1200.,
                sidebar_width: 280.,
                sidebar_hidden: true,
                is_narrow: false,
            });
            assert_eq!(shown.sidebar_toggle_x(), hidden.sidebar_toggle_x());
            assert_eq!(shown.tab_x(), 280.);
            assert_eq!(
                hidden.search_x(),
                Some(hidden.sidebar_toggle_x() + ICON_BUTTON + SEARCH_GAP)
            );
            assert!(hidden.tab_x() >= hidden.search_x().unwrap() + ICON_BUTTON + FOOT_RADIUS);
            assert!(shown.show_pages);
            assert!(!hidden.show_pages);
            assert_eq!(
                shown.pages_x(),
                Some(shown.search_x().unwrap() - SEARCH_GAP - ICON_BUTTON)
            );
            assert_eq!(hidden.pages_x(), None);
            assert!(shown.show_search);
            assert!(hidden.show_search);
            assert!(!shown.search_beside_toggle);
            assert!(hidden.search_beside_toggle);
        }
    }

    #[test]
    fn search_gives_way_in_cramped_windows_on_windows() {
        let cramped = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 2.0,
            window_width: 340.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: true,
        });
        assert!(!cramped.show_search);
        assert!(!cramped.search_beside_toggle);
        assert_eq!(cramped.search_x(), None);
        assert!(340. - cramped.left_used() - cramped.right_pad >= MIN_RIGHT_FOR_SEARCH);

        let narrow_regular = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 700.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: true,
        });
        assert!(narrow_regular.show_search);
        assert!(narrow_regular.search_beside_toggle);
    }

    #[test]
    fn windows_reserves_room_for_window_buttons_and_keeps_side_toggle_steady() {
        let windows = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: false,
            is_narrow: false,
        });
        let mac = Layout::compute(LayoutInput {
            is_macos: true,
            is_fullscreen: false,
            has_window_buttons: false,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: false,
            is_narrow: false,
        });
        assert!(windows.right_pad > mac.right_pad);
        assert_eq!(
            windows.side_toggle_right_x(1200.),
            1200. - windows.right_pad
        );
        assert_eq!(windows.right_pad, 115.);
        assert_eq!(mac.right_pad, GAP);
    }

    #[test]
    fn side_toggle_still_fits_at_max_zoom_with_sidebar_open_on_windows() {
        let cramped = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 2.0,
            window_width: 250.,
            sidebar_width: 240.,
            sidebar_hidden: false,
            is_narrow: true,
        });
        let left_width = cramped.left_width.unwrap();
        assert!(left_width + ICON_BUTTON + cramped.right_pad <= 250.);
        assert!(!cramped.show_pages);
    }

    #[test]
    fn narrow_window_compacts_connection_status() {
        let wide = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: false,
        });
        let narrow = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 600.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: true,
        });
        assert!(!wide.compact_trouble);
        assert!(narrow.compact_trouble);
    }

    #[test]
    fn tab_width_estimates_respect_max_caps() {
        assert_eq!(
            estimate_thread_tab_width(&"a".repeat(200), 0.),
            THREAD_TAB_MAX
        );
        assert_eq!(
            estimate_subthread_tab_width(&"a".repeat(200), true, true),
            THREAD_TAB_MAX
        );
        assert_eq!(
            estimate_subthread_tab_width(&"a".repeat(200), false, false),
            THREAD_TAB_MAX
        );
        assert_eq!(estimate_item_tab_width(&"b".repeat(200)), PAGE_TAB_MAX);
        assert!(estimate_thread_tab_width("Hi", 0.) >= 80.);
        assert!(estimate_subthread_tab_width("Hi", true, true) >= 72.);
        assert!(estimate_item_tab_width("Hi") >= 72.);
    }

    #[test]
    fn icon_tabs_badge_on_icon_and_keep_constant_width() {
        let idle_width = tab_leading_width(tab_leading_state(true, true, State::Quiet));
        assert_eq!(
            tab_leading_state(true, true, State::Quiet),
            TabLeadingState::OnIcon(None)
        );
        assert_eq!(
            tab_leading_state(true, false, State::Quiet),
            TabLeadingState::OnIcon(None)
        );
        for state in [
            State::Working,
            State::Later,
            State::NeedsYou,
            State::Failed,
            State::Unread,
        ] {
            for active in [true, false] {
                let leading = tab_leading_state(true, active, state);
                assert_eq!(leading, TabLeadingState::OnIcon(Some(state)));
                assert_eq!(
                    tab_leading_width(leading),
                    idle_width,
                    "icon tab width must not shift for {state:?} (active={active})"
                );
            }
        }
    }

    #[test]
    fn iconless_tabs_only_show_inline_mark_when_inactive_and_non_quiet() {
        assert_eq!(
            tab_leading_state(false, true, State::Quiet),
            TabLeadingState::Inline(None)
        );
        assert_eq!(
            tab_leading_state(false, false, State::Quiet),
            TabLeadingState::Inline(None)
        );
        assert_eq!(tab_leading_width(TabLeadingState::Inline(None)), 0.);
        for state in [
            State::Working,
            State::Later,
            State::NeedsYou,
            State::Failed,
            State::Unread,
        ] {
            assert_eq!(
                tab_leading_state(false, true, state),
                TabLeadingState::Inline(None)
            );
            assert_eq!(
                tab_leading_state(false, false, state),
                TabLeadingState::Inline(Some(state))
            );
            assert!(tab_leading_width(TabLeadingState::Inline(Some(state))) > 0.);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn space_tab_renders_corner_badge_across_states_and_widths() {
        use crate::linux::mock_shell::{draws, runs_in_a_window};
        use meh_client::tabs::{SpacePanel, Tab};
        use meh_client_mock::Scenario;

        runs_in_a_window(
            "shell::top_row::tests::space_tab_renders_corner_badge_across_states_and_widths",
            Scenario::Spaces,
            async move |shell, window, cx| {
                draws(2, window, cx).await;
                let space_thread = window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            let thread = shell
                                .hub
                                .read(cx)
                                .index
                                .spaces
                                .values()
                                .find(|space| !space.unavailable)
                                .expect("an available space")
                                .thread_id;
                            shell.go(At::Thread(thread), window, cx);
                            thread
                        })
                    })
                    .unwrap();
                draws(2, window, cx).await;

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.open_tab_in(
                                space_thread,
                                Tab::space(SpacePanel::Brief),
                                true,
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;

                window
                    .update(cx, |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.leave_unread(space_thread, cx);
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;

                for state in [
                    State::Quiet,
                    State::Working,
                    State::NeedsYou,
                    State::Unread,
                    State::Failed,
                    State::Later,
                ] {
                    for active in [true, false] {
                        let leading_width = window
                            .update(cx, |_, _, cx| {
                                let shell = shell.read(cx);
                                let (el, width) = shell.render_root_tab_leading(
                                    space_thread,
                                    space_thread,
                                    active,
                                    state,
                                    SharedString::from("open-tab"),
                                    cx,
                                );
                                assert!(el.is_some(), "space tab always renders its icon tile");
                                width
                            })
                            .unwrap();
                        assert_eq!(leading_width, f32::from(SPACE_ICON) + 8.);
                    }
                }

                window
                    .update(cx, |_, window, cx| {
                        window.resize(size(px(700.), px(640.)));
                        shell.update(cx, |shell, cx| {
                            shell.showing.unsent.insert(space_thread);
                            cx.notify();
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
            },
        );
    }
}
