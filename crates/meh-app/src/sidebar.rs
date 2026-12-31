mod pages;
#[cfg(all(test, target_os = "linux"))]
mod reorder_tests;
mod row_drag;
pub(crate) mod sky;

use crate::{
    app_state::Status,
    icon_tiles, keys,
    overlays::{Kind, Line, Overlay, then},
    pane_resize::ResizeEdge,
    rows::needs_you,
    shell::{At, Shell},
    theme::look,
    ui::{self, Lit as _, Ring as _},
    ui_inspector::Named as _,
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    compose, extensions, formatting, questions,
    sidebar::{self, Direction, Group, Marks, Page, Row, Section},
    skills, spaces,
};
use meh_link::api::threads::{
    ArchiveThread, DeleteThread, DeleteThreadKeepingArtifacts, DetachThread, PinThread,
    RenameThread, RestoreThread,
};
use meh_proto::{id::ThreadId, thread::State};
pub use row_drag::ActiveRowDrag;
use row_drag::{DraggedRow, RowDrag, row_id, section_id};
use std::rc::Rc;

const BETWEEN: Pixels = px(1.);
const ABOVE_FIRST: Pixels = px(4.);
const LINE: Pixels = px(30.);
const DISCLOSURE: Pixels = px(24.);
const ROW: Pixels = px(30.);
const NEEDS_YOU_ROW: Pixels = px(46.);
const ICON_TILE: Pixels = px(20.);
const AROUND_WORDS: Pixels = px(7.);
const TITLE: Pixels = px(20.);
const MORE: Pixels = px(22.);
const NEW_MENU: &str = "new-menu";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarArtifactHighlight {
    None,
    Split,
    Main,
}

fn compute_space_artifact_highlight(
    art_id: meh_proto::id::ArtifactId,
    shows_trouble: bool,
    standalone_artifact: Option<meh_proto::id::ArtifactId>,
    parent_selected: bool,
    main_key: Option<&meh_client::tabs::Key>,
    split_visible: bool,
    split_key: Option<&meh_client::tabs::Key>,
) -> SidebarArtifactHighlight {
    if shows_trouble {
        return SidebarArtifactHighlight::None;
    }
    if standalone_artifact == Some(art_id) {
        return SidebarArtifactHighlight::Main;
    }
    if !parent_selected {
        return SidebarArtifactHighlight::None;
    }
    if matches!(main_key, Some(meh_client::tabs::Key::Artifact(id)) if *id == art_id) {
        return SidebarArtifactHighlight::Main;
    }
    if split_visible
        && matches!(split_key, Some(meh_client::tabs::Key::Artifact(id)) if *id == art_id)
    {
        return SidebarArtifactHighlight::Split;
    }
    SidebarArtifactHighlight::None
}

fn stays_full_screen_on_space_artifact(
    index: &meh_link::api::Index,
    shows_trouble: bool,
    current_thread: Option<ThreadId>,
    space_thread: ThreadId,
    main_key: Option<&meh_client::tabs::Key>,
) -> bool {
    if shows_trouble {
        return false;
    }
    let Some(current) = current_thread else {
        return false;
    };
    if meh_client::tabs::root_of(index, current) != space_thread {
        return false;
    }
    let Some((space_id, _)) = spaces::of_thread(index, space_thread) else {
        return false;
    };
    matches!(
        main_key,
        Some(meh_client::tabs::Key::Artifact(open_id))
            if sidebar::space_of_artifact(index, *open_id) == Some(space_id)
    )
}

impl Shell {
    pub fn has_something_waiting(&self, page: Page, cx: &App) -> bool {
        let index = &self.hub.read(cx).index;
        match page {
            Page::Devices => self.a_device_needs_you(cx),
            Page::Extensions => extensions::one_needs_setup(index),
            Page::Skills => {
                let mut sources = skills::sources(index).into_iter();
                sources.any(|source| source.is.review.is_some())
            }
            _ => false,
        }
    }

    fn render_pages(&self, frame: Div, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let pages =
            Page::ALL.into_iter().map(|page| {
                let on = self.at.page() == Some(page) && !self.shows_trouble;
                let waits = self.has_something_waiting(page, cx);
                div()
                    .id(page.name())
                    .role(Role::Link)
                    .named(page.name())
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(11.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if on { look.text } else { look.quiet })
                    .lit(on.then_some(look.pick), look.hover)
                    .ring(look.focus)
                    .child(div().flex_1().child(page.name()))
                    .children(waits.then(|| needs_you(cx)))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.go(At::Settings(page), window, cx)
                    }))
            });
        let pages: Vec<_> = pages.collect();
        let frame = frame
            .child(
                div().px(px(8.)).pb(px(10.)).child(
                    line(
                        "threads-again",
                        "arrow-left",
                        "Back to threads",
                        "",
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| shell.leave_settings(window, cx))),
                ),
            )
            .child(
                div()
                    .id("pages")
                    .role(Role::Navigation)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(8.))
                    .pb(px(12.))
                    .child(div().flex().flex_col().gap(BETWEEN).children(pages)),
            );
        self.finish_sidebar(frame, window, cx)
    }

    fn finish_sidebar(&self, frame: Div, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let needs_you = sidebar::need_you(&self.hub.read(cx).index, None).is_some();
        let show_horizon = f32::from(window.viewport_size().height) >= 560.;
        frame
            .when(show_horizon, |its| {
                its.child(sky::render_horizon(needs_you, cx))
            })
            .children(self.render_trouble_line(cx))
            .child(self.render_sidebar_footer(cx))
            .child(self.render_edge(ResizeEdge::Sidebar, cx))
            .into_any_element()
    }

    pub fn listed(&mut self, cx: &App) -> Vec<Section> {
        let hub = self.hub.read(cx);
        self.showing.open = self.at.thread();
        self.showing.unsent = hub.not_sent();
        sidebar::sections(&hub.index, &self.showing, meh_client::now_ms())
    }

    pub fn render_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let frame = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.widths(window).sidebar()))
            .h_full()
            .text_size(ui::CONTROL);
        if self.at.page().is_some() {
            return self.render_pages(frame, window, cx);
        }
        let sections = self.listed(cx);
        let hub = self.hub.read(cx);
        let can_operate = hub.may(meh_link::api::Scope::Operate);
        let can_admin = hub.may(meh_link::api::Scope::Admin);
        let can_create_a_space = spaces::can_create(&hub.index);
        let automations_on = meh_client::automations::is_enabled(&hub.index);
        let (auto_badge_count, auto_has_attention) =
            meh_client::automations::inbox_badge(&hub.index);
        let on_automations = self.at == At::Automations && !self.shows_trouble;
        let empty = hub.index.state.projects.is_empty() && hub.status == Status::Online;
        let new = matches!(self.at, At::New(_)) && !self.shows_trouble;
        let mut list = div()
            .id("threads")
            .role(Role::Navigation)
            .px(px(8.))
            .pb(px(12.));
        let pages = self.render_pages_of_extensions(window, cx);
        let has_pages = pages.is_some();
        list = list.children(pages);
        let drag = self.active_row_drag(&sections, cx);
        let is_first_pin = drag.as_ref().is_some_and(|drag| drag.can_make_first_pin());
        if is_first_pin || self.is_dragging_pinnable_artifact(cx) {
            let drop = div().child(self.render_drop_to_pin(cx));
            list = list.child(self.places.label("drop", drop, cx));
        }
        if empty && can_admin {
            list = list.child(
                line("add-project", "folder-plus", "Add a project", "", false, cx)
                    .on_click(cx.listener(|shell, _, window, cx| shell.add_project(window, cx))),
            );
        }
        let mut prev_pinned = false;
        for (index, section) in sections.into_iter().enumerate() {
            let first = index == 0 && !has_pages && !empty;
            let is_pinned = section.group == Group::Pinned;
            let section =
                self.render_section(section, first, prev_pinned, drag.as_ref(), window, cx);
            list = list.child(section);
            prev_pinned = is_pinned;
        }
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.spots.record("threads".into()))
            .child(ui::vertical_scroll("threads-area", &self.sidebar_scroll, list).flex_1())
            .children(drag.map(|drag| drag.render_line(cx)))
            .on_drop(cx.listener(|shell, dragged: &DraggedRow, window, cx| {
                shell.drop_row(dragged.thread, window, cx)
            }));
        let top_actions = can_operate
            .then(|| self.render_new_action(new, can_create_a_space || automations_on, cx));
        let frame = frame
            .child(
                div()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(BETWEEN)
                    .children(top_actions)
                    .when(automations_on, |its| {
                        its.child(self.render_automations_rail(
                            on_automations,
                            auto_badge_count,
                            auto_has_attention,
                            cx,
                        ))
                    }),
            )
            .child(list);
        self.finish_sidebar(frame, window, cx)
    }

    fn render_new_action(
        &self,
        new: bool,
        has_more: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        if !has_more {
            return line("new", "square-pen", "New thread", "", new, cx)
                .on_click(cx.listener(|shell, _, window, cx| shell.new_thread(window, cx)))
                .into_any_element();
        }
        let look = look(cx);
        let menu_open = matches!(
            &self.over,
            Some(Overlay::List(list)) if matches!(list.kind, Kind::Menu { of: Some(NEW_MENU), .. })
        );
        let main = div()
            .id("new")
            .role(Role::Button)
            .named("New thread")
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(9.))
            .h_full()
            .pl(AROUND_WORDS)
            .pr(px(5.))
            .min_w_0()
            .rounded_l(px(6.))
            .cursor_pointer()
            .text_color(if new { look.text } else { look.quiet })
            .hover(|style| style.text_color(look.text))
            .ring(look.focus)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size(ICON_TILE)
                    .child(ui::icon("square-pen").size(px(16.)).text_color(if new {
                        look.text
                    } else {
                        look.quiet
                    })),
            )
            .child(div().min_w_0().truncate().child("New thread"))
            .on_click(cx.listener(|shell, _, window, cx| shell.new_thread(window, cx)));
        let caret = div()
            .id(NEW_MENU)
            .role(Role::Button)
            .named("New…")
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .w(px(22.))
            .h(px(26.))
            .mr(px(2.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(if menu_open { look.text } else { look.faint })
            .when(menu_open, |el| el.bg(look.pick))
            .when(!menu_open, |el| {
                el.hover(move |style| style.bg(look.hover).text_color(look.text))
            })
            .ring(look.focus)
            .tooltip(ui::tip("New…", &self.holes))
            .child(
                ui::icon("chevron-down")
                    .size(px(14.))
                    .text_color(if menu_open {
                        look.text
                    } else if new {
                        look.quiet
                    } else {
                        look.faint
                    }),
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.toggle_new_menu(window, cx)));
        let split = div()
            .id("new-split")
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .h(LINE)
            .rounded(px(6.))
            .lit(new.then_some(look.pick), look.hover)
            .when(menu_open && !new, |el| el.bg(look.hover))
            .child(self.spots.record(NEW_MENU.into()))
            .child(main)
            .child(caret);
        div().flex().items_center().child(split).into_any_element()
    }

    fn toggle_new_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            &self.over,
            Some(Overlay::List(list)) if matches!(list.kind, Kind::Menu { of: Some(NEW_MENU), .. })
        ) {
            self.dismiss(window, cx);
            return;
        }
        let index = &self.hub.read(cx).index;
        let can_create_a_space = spaces::can_create(index);
        let automations_on = meh_client::automations::is_enabled(index);
        let mut lines = vec![Line {
            icon: Some("square-pen"),
            right: crate::keys::that(&crate::NewThread),
            ..Line::new("New thread", |shell, window, cx| {
                shell.new_thread(window, cx)
            })
        }];
        if can_create_a_space {
            lines.push(Line {
                icon: Some(meh_client::icons::SPACE),
                ..Line::new("New space", |shell, window, cx| shell.new_space(window, cx))
            });
        }
        if automations_on {
            lines.push(Line {
                icon: Some(meh_client::icons::AUTOMATIONS),
                ..Line::new("New automation", |shell, window, cx| {
                    shell.open_create_automation(None, window, cx)
                })
            });
        }
        let at = self.spots.menu_from_the_left(NEW_MENU);
        self.show_menu_of(NEW_MENU, at, lines, window, cx);
    }

    fn render_automations_rail(
        &self,
        on: bool,
        unreviewed: usize,
        attention: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = look(cx);
        let count_badge = (unreviewed > 0).then(|| {
            div()
                .flex_none()
                .px(px(6.))
                .py(px(1.))
                .rounded_full()
                .bg(look.raise_2)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if attention { look.failed } else { look.news })
                .child(unreviewed.to_string())
        });
        let lead: AnyElement = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .size(ICON_TILE)
            .child(if attention {
                div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(look.failed)
                    .into_any_element()
            } else {
                ui::icon(meh_client::icons::AUTOMATIONS)
                    .size(px(16.))
                    .text_color(if on { look.text } else { look.quiet })
                    .into_any_element()
            })
            .into_any_element();
        div()
            .id("automations-rail")
            .role(Role::Link)
            .named("Automations")
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(9.))
            .h(LINE)
            .px(AROUND_WORDS)
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(if on { look.text } else { look.quiet })
            .when(unreviewed > 0 || attention, |row| {
                row.font_weight(FontWeight::SEMIBOLD).text_color(look.text)
            })
            .lit(on.then_some(look.pick), look.hover)
            .ring(look.focus)
            .child(lead)
            .child(div().flex_1().min_w_0().truncate().child("Automations"))
            .children(count_badge)
            .on_click(cx.listener(|shell, _, window, cx| shell.go(At::Automations, window, cx)))
    }

    fn render_sidebar_footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx);
        let on_settings = self.at.page().is_some() && !self.shows_trouble;
        let devices = self.listed_devices(cx).len();
        let devices_open = matches!(
            &self.over,
            Some(Overlay::List(list)) if matches!(list.kind, Kind::Devices)
        );
        let left =
            if devices > 0 {
                let label = formatting::count(devices as u64, "device");
                line("devices", "activity", label, "", devices_open, cx)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(self.spots.record("devices".into()))
                    .on_click(cx.listener(|shell, _, window, cx| {
                        if matches!(
                            &shell.over,
                            Some(Overlay::List(list)) if matches!(list.kind, Kind::Devices)
                        ) {
                            shell.dismiss(window, cx);
                        } else {
                            shell.open_picker(Kind::Devices, window, cx);
                        }
                    }))
                    .into_any_element()
            } else {
                line(
                    "settings",
                    meh_client::icons::SETTINGS,
                    "Settings",
                    "",
                    on_settings,
                    cx,
                )
                .flex_1()
                .min_w_0()
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.go(At::Settings(Page::General), window, cx)
                }))
                .into_any_element()
            };
        let settings_icon = (devices > 0).then(|| {
            let icon = ui::icon(meh_client::icons::SETTINGS).text_color(if on_settings {
                look.text
            } else {
                look.quiet
            });
            ui::icon_button_with(icon, "settings", "Settings", &self.holes, cx)
                .when(on_settings, |button| button.bg(look.pick))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.go(At::Settings(Page::General), window, cx)
                }))
        });
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(8.))
            .pr(px(10.))
            .child(left)
            .children(settings_icon)
            .child(self.render_activity_button(cx))
            .child(self.render_bell(cx))
    }

    fn render_activity_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx);
        let on = self.at == At::Activity && !self.shows_trouble;
        let icon = ui::icon(meh_client::icons::ACTIVITY).text_color(if on {
            look.text
        } else {
            look.quiet
        });
        ui::icon_button_with(icon, "activity", "Activity", &self.holes, cx)
            .when(on, |button| button.bg(look.pick))
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.show_activity(meh_client::activity::Asked::default(), window, cx);
            }))
    }

    fn render_trouble_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.connection_status(cx)?;
        let right = status.unsent.or(status.since).unwrap_or_default();
        let look = look(cx);
        let icon_color = if status.is_warning {
            look.needs_you
        } else {
            look.failed
        };
        let words = SharedString::from(status.words);
        let line = div()
            .id("trouble")
            .role(Role::Button)
            .named(words.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(9.))
            .h(LINE)
            .px(AROUND_WORDS)
            .rounded(px(6.))
            .cursor_pointer()
            .lit(self.shows_trouble.then_some(look.pick), look.hover)
            .ring(look.focus)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size(ICON_TILE)
                    .child(ui::icon(status.icon).text_color(icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(look.text)
                    .child(words),
            )
            .when(!right.is_empty(), |it| {
                it.child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(look.faint)
                        .font_features(ui::even_digits())
                        .child(right),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| shell.show_trouble(window, cx)));
        Some(div().px(px(8.)).pt(px(6.)).child(line).into_any_element())
    }

    fn render_drop_to_pin(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = look(cx);
        let pin_lit = self.is_sidebar_pin_lit(cx);
        div()
            .relative()
            .mt(px(8.))
            .mx(px(-4.))
            .h(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .bg(if pin_lit { look.pick } else { look.hover })
            .text_color(look.quiet)
            .child("Drop here to pin")
            .child(self.record_sidebar_pin_bounds())
            .drag_over::<DraggedRow>(move |style, _, _, _| style.bg(look.pick))
            .on_drop(cx.listener(|shell, dragged: &DraggedRow, window, cx| {
                shell.drop_row_on(Group::Pinned, dragged.thread, None, window, cx)
            }))
    }

    fn render_section(
        &self,
        section: Section,
        is_first: bool,
        after_pinned: bool,
        drag: Option<&Rc<RowDrag>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let group = section.group;
        let is_pinned = group == Group::Pinned;
        let header = (!section.name.is_empty()).then(|| {
            let row = self.render_section_toggle(&section, cx);
            self.places.label(format!("name-{}", group.id()), row, cx)
        });
        let ground = drag.map(|drag| drag.render_ground(group, cx));
        let dragged = drag.map(|drag| drag.thread);
        let rows = section.rows.into_iter().map(|row| {
            let is_dragged = dragged == Some(row.thread);
            self.render_row(row, is_dragged, window, cx)
        });
        let top_gap = if is_first {
            ABOVE_FIRST
        } else if is_pinned || after_pinned {
            px(12.)
        } else {
            px(14.)
        };
        let id = section_id(group);
        div()
            .id(id.clone())
            .relative()
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .mt(top_gap)
            .children(ground)
            .child(self.spots.record_borderless(id.into()))
            .children(header)
            .children(rows)
    }

    fn render_section_toggle(&self, section: &Section, cx: &mut Context<Self>) -> Div {
        let look = look(cx);
        let group = section.group;
        let is_folded = section.is_folded;
        let does = if is_folded { "Expand" } else { "Collapse" };
        let chevron = if is_folded {
            "chevron-right"
        } else {
            "chevron-down"
        };
        let row_id = SharedString::from(format!("fold-{}", group.id()));
        let group_name = SharedString::from(format!("section-head-{}", group.id()));
        let hidden_urgent = section
            .hides
            .filter(|hidden| is_folded && hidden.state.is_for_you());
        let hidden_mark = hidden_urgent.map(|hidden| ui::mark(hidden.state, false, &look, cx));
        let accessible_name = match hidden_urgent {
            Some(hidden) if !hidden.says.is_empty() => {
                format!("{does} {}, {}", section.name, hidden.says)
            }
            _ => format!("{does} {}", section.name),
        };
        let show_chevron_at_rest = is_folded || group == Group::Other;
        let chevron_el = ui::icon(chevron).size(px(11.)).text_color(look.faint);
        let chevron_wrap = div()
            .flex_none()
            .when(!show_chevron_at_rest, |el| {
                el.invisible()
                    .group_hover(group_name.clone(), |el| el.visible())
            })
            .child(chevron_el);
        div().child(
            div()
                .id(row_id)
                .group(group_name)
                .role(Role::Button)
                .named(accessible_name)
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(DISCLOSURE)
                .px(AROUND_WORDS)
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(look.faint)
                .hover(|style| style.bg(look.hover).text_color(look.quiet))
                .ring(look.focus)
                .child(div().min_w_0().truncate().child(section.name.clone()))
                .child(chevron_wrap)
                .children(hidden_mark)
                .on_click(cx.listener(move |shell, _, _, cx| shell.toggle_section(group, cx))),
        )
    }

    fn toggle_section(&mut self, group: Group, cx: &mut Context<Self>) {
        if group == Group::Other {
            self.showing.other_expanded = !self.showing.other_expanded;
            let open = self.showing.other_expanded;
            self.keep(cx, |kept| kept.other_threads_open = open);
            return;
        }
        if !self.showing.folded_groups.remove(&group) {
            self.showing.folded_groups.insert(group);
        }
        let folded: std::collections::BTreeSet<String> = self
            .showing
            .folded_groups
            .iter()
            .map(|group| group.id().to_owned())
            .collect();
        self.keep(cx, |kept| kept.folded_groups = folded);
    }

    fn render_tile(
        &self,
        row: &Row,
        group: SharedString,
        grounds: (Rgba, Rgba),
        is_live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (base_ground, hover_ground) = grounds;
        let look = look(cx);
        let hub = self.hub.read(cx);
        let tile = match &row.space {
            Some(space) => icon_tiles::space_tile(&space.icon, ICON_TILE, hub, cx),
            None => icon_tiles::project_tile_sized(&row.project_icon, ICON_TILE, hub, cx),
        };
        ui::tile_with_corner_mark(
            tile,
            ICON_TILE,
            ui::CornerBadge {
                state: row.state,
                is_live,
                id: SharedString::from(format!("mark-{}", row.thread)),
                news: Some(&self.news),
                ground: base_ground,
                hover: Some((group, hover_ground)),
            },
            &look,
            cx,
        )
        .id(SharedString::from(format!("project-icon-{}", row.thread)))
        .when(row.space.is_none(), |it| {
            it.tooltip(ui::tip(row.project_name.clone(), &self.holes))
        })
        .into_any_element()
    }

    fn render_row(
        &self,
        row: Row,
        is_dragged: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let thread = row.thread;
        let key = thread.to_string();
        let selected_thread = self
            .at
            .thread()
            .and_then(|id| sidebar::top_of(&self.hub.read(cx).index, &self.showing, id));
        let selected = selected_thread == Some(thread) && !self.shows_trouble;
        let group = SharedString::from(format!("row-{key}"));
        let title = SharedString::from(row.title.clone());
        let within = match &row.space {
            Some(_) => ", space".to_owned(),
            None => format!(", in {}", row.project_name),
        };
        let can_drag = self.hub.read(cx).can_drag(&row);
        let state = match row.says {
            "" => String::new(),
            says => format!(", {says}"),
        };
        let is_for_you = row.state.is_for_you();
        let id = row_id(thread);
        let own = id.clone();
        let is_live = !self.is_disconnected(cx);
        let has_menu = self.has_menu_of(thread);
        let active_artifact_space = match self.at {
            At::Artifact(id) => sidebar::space_of_artifact(&self.hub.read(cx).index, id),
            _ => None,
        };
        let space_is_active = row
            .space
            .as_ref()
            .is_some_and(|space| selected || active_artifact_space == Some(space.id));
        let on_visible_space_artifact = selected
            && row.space.as_ref().is_some_and(|space| {
                space.total_artifacts > 0
                    && self.showing.is_space_expanded(space.id, space_is_active)
                    && matches!(
                        self.side.tabs.main_current().map(|tab| &tab.key),
                        Some(meh_client::tabs::Key::Artifact(id))
                            if space.artifacts.iter().any(|art| art.id == *id)
                    )
            });
        let row_lit = selected && !on_visible_space_artifact;
        let base_ground = if row_lit {
            look.pick
        } else if has_menu {
            look.hover
        } else {
            look.rail
        };
        let hover_ground = if row_lit { look.pick } else { look.hover };
        let tile = self.render_tile(
            &row,
            group.clone(),
            (base_ground, hover_ground),
            is_live,
            cx,
        );
        let (pr, detail) = (row.pr.as_ref(), row.detail.clone());
        let space_toggle = row.space.as_ref().and_then(|space| {
            if space.total_artifacts == 0 {
                return None;
            }
            let space_id = space.id;
            let expanded = self.showing.is_space_expanded(space_id, space_is_active);
            let icon = if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            };
            let label = if expanded {
                format!("Collapse {} artifacts", row.title)
            } else {
                format!("Expand {} artifacts", row.title)
            };
            Some(
                ui::icon_button(
                    SharedString::from(format!("space-fold-{space_id}")),
                    icon,
                    label,
                    &self.holes,
                    cx,
                )
                .size(px(18.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell
                        .showing
                        .toggle_space_expanded(space_id, space_is_active);
                    cx.notify();
                })),
            )
        });
        let trailing = (pr.is_some() || !detail.is_empty()).then(|| {
            div()
                .flex_none()
                .text_size(px(12.))
                .font_weight(FontWeight::NORMAL)
                .text_color(look.faint)
                .font_features(ui::even_digits())
                .flex()
                .items_center()
                .gap(px(5.))
                .children(pr.map(|pr| ui::pr(pr.icon, pr.tone, &look).size(px(12.))))
                .when(!detail.is_empty(), |it| it.child(detail))
        });
        let more_id = SharedString::from(format!("menu-{key}"));
        let more = ui::icon_button(more_id, "ellipsis", "More", &self.holes, cx)
            .size(MORE)
            .on_click(cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                let at = shell.spots.menu(own.clone());
                shell.show_thread_menu(thread, at, window, cx);
                shell.menu_is_of(thread);
            }));
        let at_rest = |it: Div| {
            if has_menu {
                it.invisible()
            } else {
                it.group_hover(group.clone(), |style| style.invisible())
            }
        };
        let pointed_at = |it: Div| {
            if has_menu {
                it
            } else {
                it.invisible()
                    .group_hover(group.clone(), |style| style.visible())
            }
        };
        let asks_line = (row.state == State::NeedsYou)
            .then(|| row.asks.clone())
            .flatten()
            .map(|asks| {
                div()
                    .h(px(16.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(look.quiet)
                    .truncate()
                    .child(asks)
            });
        let is_two_line = asks_line.is_some();
        let line = div()
            .id(id.clone())
            .role(Role::Link)
            .named(format!("{}{within}{state}", row.title))
            .tab_index(0)
            .group(group.clone())
            .relative()
            .flex()
            .when(is_two_line, |it| it.items_start().pt(px(5.)))
            .when(!is_two_line, |it| it.items_center())
            .gap(px(9.))
            .h(if is_two_line { NEEDS_YOU_ROW } else { ROW })
            .px(AROUND_WORDS)
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(ui::CONTROL)
            .text_color(if row_lit || is_for_you {
                look.text
            } else {
                look.thread
            })
            .when(is_for_you, |line| line.font_weight(FontWeight::SEMIBOLD))
            .lit(row_lit.then_some(look.pick), look.hover)
            .when(has_menu && !row_lit, |line| line.bg(look.hover))
            .ring(look.focus)
            .child(self.spots.record(id.clone().into()))
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(TITLE)
                            .child(at_rest(
                                div().flex_1().min_w_0().truncate().child(title.clone()),
                            ))
                            .children(trailing.map(at_rest))
                            .child(pointed_at(
                                div()
                                    .flex()
                                    .items_center()
                                    .min_w_0()
                                    .absolute()
                                    .left_0()
                                    .right(MORE)
                                    .h(TITLE)
                                    .child(div().min_w_0().truncate().child(title.clone())),
                            ))
                            .child(pointed_at(
                                div()
                                    .absolute()
                                    .right(px(-3.))
                                    .top((TITLE - MORE) / 2.)
                                    .child(more),
                            )),
                    )
                    .children(asks_line),
            )
            .children(space_toggle)
            .on_key_down(cx.listener(move |shell, event: &KeyDownEvent, window, cx| {
                let pressed = &event.keystroke;
                if pressed.key == "menu" || (pressed.key == "f10" && pressed.modifiers.shift) {
                    cx.stop_propagation();
                    let at = shell.spots.menu(id.clone());
                    shell.show_thread_menu(thread, at, window, cx);
                    shell.menu_is_of(thread);
                } else if let Some(direction) = keys::move_direction(pressed) {
                    cx.stop_propagation();
                    shell.move_row(thread, direction, cx);
                }
            }))
            .on_click(cx.listener(move |shell, _, window, cx| {
                if selected {
                    shell.go_to_conversation(thread, window, cx);
                } else {
                    shell.go(At::Thread(thread), window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    shell.show_thread_menu(thread, event.position, window, cx);
                    shell.menu_is_of(thread);
                }),
            )
            .when(is_dragged, |line| line.opacity(ui::DRAGGED_OPACITY))
            .when(can_drag, |line| {
                line.on_drag(DraggedRow { thread, title }, Self::row_drag_constructor(cx))
            });
        let space_sublist = row.space.as_ref().and_then(|space| {
            if space.total_artifacts == 0
                || !self.showing.is_space_expanded(space.id, space_is_active)
            {
                return None;
            }
            Some(self.render_space_artifacts_sublist(thread, space, selected, window, cx))
        });
        let wrapped = div().flex().flex_col().child(line).children(space_sublist);
        self.places
            .row(thread.to_string(), wrapped, look.rail, cx)
            .into_any_element()
    }

    fn space_artifact_highlight(
        &self,
        art_id: meh_proto::id::ArtifactId,
        parent_selected: bool,
        window: &Window,
    ) -> SidebarArtifactHighlight {
        let standalone = match self.at {
            At::Artifact(id) => Some(id),
            _ => None,
        };
        let split_visible =
            self.is_right_pane_visible(window) || self.is_narrow_showing_panel(window);
        compute_space_artifact_highlight(
            art_id,
            self.shows_trouble,
            standalone,
            parent_selected,
            self.side.tabs.main_current().map(|tab| &tab.key),
            split_visible,
            self.side.tabs.split_active().map(|tab| &tab.key),
        )
    }

    fn render_space_artifacts_sublist(
        &self,
        thread: ThreadId,
        space: &sidebar::SpaceRow,
        parent_selected: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = look(cx);
        let extra = space.total_artifacts.saturating_sub(space.artifacts.len());
        let split_hover = crate::theme::mix(look.hover, look.pick, 0.45);
        div()
            .ml(px(17.))
            .pl(px(10.))
            .my(px(2.))
            .border_l_1()
            .border_color(look.line)
            .flex()
            .flex_col()
            .gap(px(1.))
            .children(space.artifacts.iter().map(|art| {
                let art_id = art.id;
                let art_name = art.name.clone();
                let icon_name = ui::known_icon(&art.icon);
                let highlight = self.space_artifact_highlight(art_id, parent_selected, window);
                let is_lit = highlight != SidebarArtifactHighlight::None;
                let group = SharedString::from(format!("space-art-{thread}-{art_id}"));
                let spot_id = SharedString::from(format!("space-art-row-{art_id}"));
                let menu_spot = spot_id.clone();
                let key_spot = spot_id.clone();
                let more_id = SharedString::from(format!("space-art-more-{art_id}"));
                let more = ui::icon_button(more_id, "ellipsis", "More", &self.holes, cx)
                    .size(px(20.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        cx.stop_propagation();
                        let at = shell.spots.menu(menu_spot.clone());
                        shell.show_artifact_menu(
                            art_id,
                            crate::panel::artifact_menu::ArtifactMenuPlace::SidebarSpace { thread },
                            at,
                            window,
                            cx,
                        );
                    }));
                let drag = self.make_artifact_drag(art_id, window, cx);
                div()
                    .id(spot_id.clone())
                    .role(Role::Link)
                    .named(art_name.clone())
                    .tab_index(0)
                    .group(group.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .h(px(26.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(if is_lit { look.text } else { look.quiet })
                    .map(|row| match highlight {
                        SidebarArtifactHighlight::Main => row.bg(look.pick),
                        SidebarArtifactHighlight::Split => {
                            row.bg(look.hover).hover(move |style| style.bg(split_hover))
                        }
                        SidebarArtifactHighlight::None => {
                            row.hover(move |style| style.bg(look.hover))
                        }
                    })
                    .ring(look.focus)
                    .on_key_down(cx.listener(move |shell, event: &KeyDownEvent, window, cx| {
                        let pressed = &event.keystroke;
                        if pressed.key == "menu"
                            || (pressed.key == "f10" && pressed.modifiers.shift)
                        {
                            cx.stop_propagation();
                            let at = shell.spots.menu(key_spot.clone());
                            shell.show_artifact_menu(
                                art_id,
                                crate::panel::artifact_menu::ArtifactMenuPlace::SidebarSpace {
                                    thread,
                                },
                                at,
                                window,
                                cx,
                            );
                        }
                    }))
                    .child(self.spots.record(spot_id.into()))
                    .child(
                        ui::icon(icon_name)
                            .size(px(13.))
                            .flex_none()
                            .text_color(if is_lit { look.text } else { look.quiet }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .group_hover(group.clone(), |s| s.mr(px(20.)))
                                    .child(art_name),
                            )
                            .when(art.has_errors, |el| {
                                el.child(
                                    ui::dot(look.failed)
                                        .size(px(5.5))
                                        .flex_none()
                                        .group_hover(group.clone(), |s| s.invisible()),
                                )
                            })
                            .child(
                                div()
                                    .absolute()
                                    .right(px(-2.))
                                    .invisible()
                                    .group_hover(group, |s| s.visible())
                                    .child(more),
                            ),
                    )
                    .on_click(cx.listener(move |shell, event: &ClickEvent, window, cx| {
                        let in_tab = event.modifiers().secondary(cx) || event.modifiers().control;
                        shell.open_sidebar_artifact(thread, art_id, in_tab, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            shell.show_artifact_menu(
                                art_id,
                                crate::panel::artifact_menu::ArtifactMenuPlace::SidebarSpace {
                                    thread,
                                },
                                event.position,
                                window,
                                cx,
                            );
                        }),
                    )
                    .when_some(drag, |el, drag| {
                        el.on_drag(drag, self.tab_drag_constructor(cx))
                    })
            }))
            .when(extra > 0, |col| {
                let label = format!("{extra} more…");
                col.child(
                    div()
                        .id(SharedString::from(format!(
                            "space-art-more-link-{}",
                            space.id
                        )))
                        .role(Role::Button)
                        .named(label.clone())
                        .tab_index(0)
                        .flex()
                        .items_center()
                        .h(px(24.))
                        .px(px(6.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(look.faint)
                        .hover(move |s| s.bg(look.hover).text_color(look.text))
                        .ring(look.focus)
                        .on_click(cx.listener(move |shell, _, window, cx| {
                            shell.go_to_conversation(thread, window, cx);
                            shell.open_overview(window, cx);
                        }))
                        .child(label),
                )
            })
    }

    pub(crate) fn open_sidebar_artifact(
        &mut self,
        thread: ThreadId,
        artifact: meh_proto::id::ArtifactId,
        in_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(summary) = self.hub.read(cx).index.artifacts.get(&artifact).cloned() else {
            return;
        };
        let stay_full_screen = self.is_viewing_space_artifact_full_screen(thread, cx);
        let tab = meh_client::tabs::Tab::artifact(&summary);
        if in_tab || stay_full_screen {
            self.go_and_open(thread, tab, true, window, cx);
        } else {
            self.go_and_open_in_split(thread, tab, window, cx);
        }
    }

    fn is_viewing_space_artifact_full_screen(&self, space_thread: ThreadId, cx: &App) -> bool {
        if !self.is_on_main_tab() {
            return false;
        }
        stays_full_screen_on_space_artifact(
            &self.hub.read(cx).index,
            self.shows_trouble,
            self.at.thread(),
            space_thread,
            self.side.tabs.main_current().map(|tab| &tab.key),
        )
    }

    pub fn pin(&mut self, thread: ThreadId, pinned: bool, cx: &mut Context<Self>) {
        self.tell(PinThread { thread, pinned }, cx);
    }

    pub(crate) fn move_lines(&self, thread: ThreadId, cx: &App) -> Vec<Line> {
        let hub = self.hub.read(cx);
        let lines = [
            ("Move up", "arrow-up", Direction::Up),
            ("Move down", "arrow-down", Direction::Down),
        ];
        let lines = lines.map(|(name, icon, direction)| {
            let line = Line {
                icon: Some(icon),
                ..Line::new(name, move |shell, _, cx| {
                    shell.move_row(thread, direction, cx)
                })
            };
            let line = line.by_key(keys::menu_key_to_move(direction));
            match hub.move_by_one(&self.showing, thread, direction) {
                Some(_) => line,
                None => line.disabled(),
            }
        });
        let can_move = lines.iter().any(|line| !line.off);
        lines.into_iter().filter(|_| can_move).collect()
    }

    pub fn show_thread_menu(
        &mut self,
        thread: ThreadId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_thread_menu_inner(thread, false, at, window, cx);
    }

    pub fn show_subthread_tab_menu(
        &mut self,
        thread: ThreadId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_thread_menu_inner(thread, true, at, window, cx);
    }

    fn show_thread_menu_inner(
        &mut self,
        thread: ThreadId,
        close_tab: bool,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        if let Some((space, _)) = spaces::of_thread(&hub.index, thread) {
            return self.show_space_menu(space, at, window, cx);
        }
        let Some(listed) = hub.index.threads.get(&thread) else {
            return;
        };
        let (title, pinned, archived, has_expired) = (
            listed.summary.title.clone(),
            listed.summary.pinned,
            listed.summary.archived.is_some(),
            listed.summary.has_expired(),
        );
        let can_set_a_goal = compose::can_set_a_goal(&hub.index, listed);
        let can_promote = crate::spaces::can_promote_to_space(&hub.index, thread);
        let can_detach = meh_client::parent(&hub.index, thread).is_some() && !has_expired;
        let online = hub.index.device(listed.worker).is_online();
        let worker = hub.device_name(listed.worker);
        let rename = title.clone();
        let marks = Marks::of(listed).map(|marks| {
            let icon = match marks {
                Marks::Read => "check",
                Marks::Unread => "circle-dot",
            };
            Line {
                icon: Some(icon),
                ..Line::new(marks.words(), move |shell: &mut Self, _, cx| match marks {
                    Marks::Read => shell.read(thread, cx),
                    Marks::Unread => shell.leave_unread(thread, cx),
                })
                .by_key('u')
            }
        });
        let asks_archive = !archived && sidebar::archiving_stops(&hub.index, thread).is_some();
        let below = meh_link::api::family(&hub.index.threads, thread).len() as u64;
        let is_chat = listed.target.is_chat();
        let commits = questions::commits_after_deleting(&hub.index, thread);
        let (owned_artifacts, unkeepable_artifacts) =
            meh_client::artifact_store::thread_owned_artifacts(&hub.index, thread);

        let mut sections: Vec<Vec<Line>> = Vec::new();

        let mut pr_lines = self.pull_request_lines(thread, cx);
        if !pr_lines.is_empty() {
            let group = if pr_lines.len() >= 2 {
                let pr_icon = pr_lines
                    .first()
                    .and_then(|line| line.pr.map(|(icon, _)| icon))
                    .unwrap_or("git-pull-request");
                vec![Line::submenu("Pull requests", Some(pr_icon), pr_lines)]
            } else {
                if let Some(first) = pr_lines.first_mut()
                    && !first.inside.is_empty()
                    && first.icon.is_none()
                {
                    let pr_icon = first
                        .inside
                        .first()
                        .and_then(|line| line.pr.map(|(icon, _)| icon))
                        .unwrap_or("git-pull-request");
                    first.icon = Some(pr_icon);
                }
                pr_lines
            };
            sections.push(group);
        }

        let mut primary = vec![Line {
            icon: Some(if pinned { "pin-off" } else { "pin" }),
            ..Line::new(if pinned { "Unpin" } else { "Pin" }, move |shell, _, cx| {
                shell.pin(thread, !pinned, cx)
            })
            .by_key('p')
        }];
        primary.extend(self.move_lines(thread, cx));
        if let Some(marks) = marks {
            primary.push(marks);
        }
        primary.push(Line {
            icon: Some("pencil"),
            ..Line::new("Rename", move |shell, window, cx| {
                shell.ask_for(
                    "Rename this thread",
                    &rename,
                    "Rename",
                    move |shell, title, _, cx| {
                        shell.tell(
                            RenameThread {
                                thread,
                                title,
                                was: None,
                            },
                            cx,
                        );
                    },
                    window,
                    cx,
                );
                shell.can_suggest_title(thread);
            })
            .by_key('r')
        });
        if can_set_a_goal {
            primary.push(Line {
                icon: Some("target"),
                ..Line::new("Set a goal", move |shell: &mut Self, window, cx| {
                    shell.set_goal(thread, window, cx)
                })
                .by_key('g')
            });
        }
        sections.push(primary);

        let mut navigation = vec![
            Line {
                icon: Some("link"),
                ..Line::new("Copy link", move |shell, _, cx| {
                    shell.copy_link_to(thread, cx);
                })
                .by_key('c')
            },
            Line {
                icon: Some("external-link"),
                ..Line::new("Open in new window", move |_, _, cx| {
                    Self::open_beside(At::Thread(thread), cx)
                })
                .by_key('o')
            },
        ];
        if close_tab {
            navigation.push(Line {
                icon: Some("x"),
                ..Line::new("Close tab", move |shell, window, cx| {
                    shell.close_row_tab(&meh_client::tabs::RowTab::Thread(thread), window, cx);
                })
            });
        }
        sections.push(navigation);

        let mut organize = Vec::new();
        if can_promote {
            organize.push(Line {
                icon: Some(meh_client::icons::SPACE),
                ..Line::new("Promote to Space…", move |shell, window, cx| {
                    shell.promote_to_space(thread, window, cx)
                })
                .by_key('s')
            });
        }
        if can_detach {
            organize.push(Line {
                icon: Some("corner-left-up"),
                ..Line::new("Make top-level", move |shell: &mut Self, _, cx| {
                    shell.tell(DetachThread { thread, was: None }, cx)
                })
                .by_key('m')
            });
        }
        if organize.len() >= 2 {
            sections.push(vec![Line::submenu(
                "Organize",
                Some(meh_client::icons::SPACE),
                organize,
            )]);
        } else if !organize.is_empty() {
            sections.push(organize);
        }

        let mut lifecycle = Vec::new();
        if !has_expired {
            let away = if archived {
                Line {
                    icon: Some("undo-2"),
                    ..Line::new("Restore", move |shell, _, cx| {
                        shell.tell(RestoreThread { thread }, cx)
                    })
                }
            } else {
                let name = if asks_archive {
                    "Archive…"
                } else {
                    "Archive"
                };
                Line {
                    icon: Some("archive"),
                    ..Line::new(name, move |shell, window, cx| {
                        shell.archive_or_ask(thread, window, cx);
                    })
                }
            };
            lifecycle.push(away.by_key('a'));
        }
        let what = match below {
            0 => "Its conversation".to_owned(),
            1 => "It and its subthread".to_owned(),
            _ => format!("It and its {}", formatting::count(below, "subthread")),
        };
        let when = if online {
            String::new()
        } else {
            format!(", once {worker} is back online")
        };
        lifecycle.push(Line {
            icon: Some("trash"),
            danger: true,
            key: Some('d'),
            ..Line::new("Delete…", move |shell, window, cx| {
                let mut body = if is_chat {
                    format!("{what} and its files are gone for good{when}.")
                } else {
                    format!("{what} and anything not committed are gone for good{when}. {commits}")
                };
                if unkeepable_artifacts > 0 {
                    body.push_str(&format!(
                        " Its {} sandboxed or grouped thread {} will also be deleted.",
                        unkeepable_artifacts,
                        if unkeepable_artifacts == 1 {
                            "artifact"
                        } else {
                            "artifacts"
                        }
                    ));
                }
                let delete_artifacts =
                    (owned_artifacts > 0 && unkeepable_artifacts == 0).then(|| {
                        crate::overlays::DialogOption::on(format!(
                            "Also delete {} thread {}",
                            owned_artifacts,
                            if owned_artifacts == 1 {
                                "artifact"
                            } else {
                                "artifacts"
                            }
                        ))
                    });
                let opt = delete_artifacts.clone();
                shell.confirm_removal(
                    format!("Delete “{title}”?"),
                    body,
                    vec![],
                    "Delete thread",
                    then(move |shell, window, cx| {
                        let keep = opt.as_ref().is_some_and(|o| !o.is_on());
                        if keep {
                            shell.put_away(DeleteThreadKeepingArtifacts { thread }, window, cx);
                        } else {
                            shell.put_away(DeleteThread { thread }, window, cx);
                        }
                    }),
                    window,
                    cx,
                );
                if let Some(opt) = delete_artifacts {
                    shell.offer_option(opt);
                }
            })
        });
        sections.push(lifecycle);

        let mut every = Vec::new();
        for group in sections {
            if !group.is_empty() {
                if !every.is_empty() {
                    every.push(Line::default());
                }
                every.extend(group);
            }
        }
        self.show_menu(at, every, window, cx);
    }

    pub fn copy_link_to(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        #[expect(
            clippy::disallowed_methods,
            reason = "the menu is gone, so a toast says it"
        )]
        cx.write_to_clipboard(ClipboardItem::new_string(meh_client::link_to(thread)));
        self.done_unseen("Copied the link", cx);
    }

    pub fn archive_or_ask(
        &mut self,
        thread: ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let archives = ArchiveThread { thread };
        let Some(asks) = questions::before_archiving(&self.hub.read(cx).index, thread) else {
            return self.put_away(archives, window, cx);
        };
        let archive = then(move |shell, window, cx| shell.put_away(archives, window, cx));
        self.confirm(asks.title, asks.text, asks.button, archive, window, cx);
    }
}

fn line(
    id: impl Into<ElementId>,
    icon: &'static str,
    title: impl Into<SharedString>,
    right: &str,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    line_with_unread(id, (icon, None), title, right, on, None, cx)
}

fn line_with_unread(
    id: impl Into<ElementId>,
    (icon, unread): (&'static str, Option<meh_proto::ui::PageUnread>),
    title: impl Into<SharedString>,
    right: &str,
    on: bool,
    group: Option<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let (look, title) = (look(cx), title.into());
    let ground = if on { look.pick } else { look.rail };
    let hover = (!on)
        .then(|| group.clone().map(|group| (group, look.hover)))
        .flatten();
    div()
        .id(id)
        .when_some(group, |line, group| line.group(group))
        .role(Role::Button)
        .named(title.clone())
        .tab_index(0)
        .flex()
        .items_center()
        .gap(px(9.))
        .h(LINE)
        .px(AROUND_WORDS)
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(if on { look.text } else { look.quiet })
        .lit(on.then_some(look.pick), look.hover)
        .ring(look.focus)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .size(ICON_TILE)
                .child(ui::icon_with_dot(
                    icon,
                    px(16.),
                    look.quiet,
                    unread,
                    (ground, hover),
                    &look,
                )),
        )
        .child(div().min_w_0().truncate().child(title))
        .when(!right.is_empty(), |line| {
            line.child(
                div()
                    .ml_auto()
                    .text_color(look.faint)
                    .text_size(px(12.))
                    .child(right.to_owned()),
            )
        })
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use meh_client::tabs::{Key, SpacePanel};
    use meh_link::api::{Index, Listed, spaces::SpaceSummary};
    use meh_proto::{
        artifact::{ArtifactKind, ArtifactScope, ArtifactSummary},
        id::{ArtifactId, DeviceId, ProfileId, SpaceId},
        thread::{Summary, ThreadTarget},
    };
    use std::prelude::v1::test;

    fn make_summary(title: &str, parent: Option<ThreadId>) -> Summary {
        let mut summary = meh_testing::thread_summary(title, ProfileId::made_at(1), 1);
        summary.parent = parent;
        summary
    }

    fn make_space_index() -> (Index, SpaceId, ThreadId, ThreadId, SpaceId, ThreadId) {
        let mut index = Index::default();
        let worker = DeviceId::made_at(1);
        let launch_id = SpaceId::made_at(10);
        let launch_thread = ThreadId::made_at(11);
        let launch_sub = ThreadId::made_at(12);
        let home_id = SpaceId::made_at(20);
        let home_thread = ThreadId::made_at(21);
        let insert_space = |index: &mut Index, id: SpaceId, thread_id: ThreadId, name: &str| {
            index.spaces.insert(
                id,
                SpaceSummary {
                    thread_id,
                    owner_device_id: worker,
                    name: name.to_owned(),
                    group: None,
                    icon: None,
                    linked_projects: Default::default(),
                    inputs_rev: 0,
                    has_begun: true,
                    unavailable: false,
                    deleting: false,
                    memory_hash: None,
                    files_rev: 0,
                },
            );
            index.threads.insert(
                thread_id,
                Listed::new(worker, ThreadTarget::Space(id), make_summary(name, None)),
            );
        };
        insert_space(&mut index, launch_id, launch_thread, "Launch");
        insert_space(&mut index, home_id, home_thread, "Home");
        index.threads.insert(
            launch_sub,
            Listed::new(
                worker,
                ThreadTarget::Space(launch_id),
                make_summary("Sub", Some(launch_thread)),
            ),
        );
        (
            index,
            launch_id,
            launch_thread,
            launch_sub,
            home_id,
            home_thread,
        )
    }

    fn insert_art(index: &mut Index, ts: u64, scope: ArtifactScope) -> ArtifactId {
        let id = ArtifactId::made_at(ts);
        index.artifacts.insert(
            id,
            ArtifactSummary {
                id,
                kind: ArtifactKind::Widget,
                scope,
                name: format!("Art {ts}"),
                icon: None,
                latest_version: 1,
                state_schema_version: 1,
                state_rev: 1,
                has_errors: false,
                is_sandboxed: false,
                created_at_ms: 1,
                updated_at_ms: 1,
                archived_at_ms: None,
            },
        );
        id
    }

    #[test]
    fn space_artifact_highlight_distinguishes_main_split_and_hidden() {
        let art_a = ArtifactId::made_at(1);
        let art_b = ArtifactId::made_at(2);
        let key_a = Key::Artifact(art_a);
        let key_b = Key::Artifact(art_b);

        assert_eq!(
            compute_space_artifact_highlight(art_a, false, None, true, None, true, Some(&key_a)),
            SidebarArtifactHighlight::Split,
            "active split artifact gets subtle Split highlight while Space row stays lit"
        );
        assert_eq!(
            compute_space_artifact_highlight(art_b, false, None, true, None, true, Some(&key_a)),
            SidebarArtifactHighlight::None
        );
        assert_eq!(
            compute_space_artifact_highlight(art_a, false, None, true, None, false, Some(&key_a)),
            SidebarArtifactHighlight::None,
            "hidden split pane does not highlight the artifact row"
        );
        assert_eq!(
            compute_space_artifact_highlight(
                art_a,
                false,
                None,
                true,
                Some(&key_a),
                false,
                Some(&key_b),
            ),
            SidebarArtifactHighlight::Main,
            "full-screen main tab gets primary Main highlight"
        );
        assert_eq!(
            compute_space_artifact_highlight(art_a, false, Some(art_a), false, None, false, None),
            SidebarArtifactHighlight::Main,
            "standalone pinned At::Artifact gets Main highlight"
        );
        assert_eq!(
            compute_space_artifact_highlight(art_a, true, None, true, Some(&key_a), true, None),
            SidebarArtifactHighlight::None,
            "trouble screen suppresses all sidebar artifact highlights"
        );
        assert_eq!(
            compute_space_artifact_highlight(art_a, false, None, false, None, true, Some(&key_a)),
            SidebarArtifactHighlight::None,
            "unselected parent Space never highlights split artifacts"
        );
    }

    #[test]
    fn sibling_click_stays_full_screen_only_for_same_space_artifact_main_tab() {
        let (mut index, launch_id, launch_thread, launch_sub, home_id, home_thread) =
            make_space_index();
        let launch_art = insert_art(&mut index, 100, ArtifactScope::Space(launch_id));
        let home_art = insert_art(&mut index, 200, ArtifactScope::Space(home_id));
        let global_art = insert_art(&mut index, 300, ArtifactScope::Global);

        let key_launch = Key::Artifact(launch_art);
        let key_home = Key::Artifact(home_art);
        let key_global = Key::Artifact(global_art);
        let key_brief = Key::Space(SpacePanel::Brief);

        assert!(
            stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_thread),
                launch_thread,
                Some(&key_launch),
            ),
            "viewing a Launch artifact full-screen keeps sibling clicks in Launch full-screen"
        );
        assert!(
            stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_sub),
                launch_thread,
                Some(&key_launch),
            ),
            "viewing a Launch artifact full-screen on a Launch subthread stays full-screen"
        );
        assert!(
            !stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_thread),
                home_thread,
                Some(&key_launch),
            ),
            "clicking an artifact in another Space opens in split rather than staying full-screen"
        );
        assert!(
            !stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_thread),
                launch_thread,
                Some(&key_brief),
            ),
            "viewing a non-artifact main tab (Brief) does not force artifact clicks into main"
        );
        assert!(
            !stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_thread),
                launch_thread,
                Some(&key_global),
            ),
            "viewing a global artifact in main does not count as a Space sibling artifact"
        );
        assert!(
            !stays_full_screen_on_space_artifact(
                &index,
                false,
                Some(launch_thread),
                launch_thread,
                None,
            ),
            "viewing Space conversation opens sidebar artifacts in split"
        );
        assert!(
            !stays_full_screen_on_space_artifact(
                &index,
                true,
                Some(launch_thread),
                launch_thread,
                Some(&key_launch),
            ),
            "trouble screen does not stay full-screen"
        );
        assert!(
            !stays_full_screen_on_space_artifact(&index, false, None, home_thread, Some(&key_home),),
            "non-thread view (e.g. standalone At::Artifact) opens Space artifacts in split"
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::{
        linux::mock_shell::{draws, runs_in_a_window},
        tab_drag::DropTarget,
    };
    use meh_client_mock::Scenario;
    use meh_proto::{
        artifact::{ArtifactKind, ArtifactScope, ArtifactSummary},
        id::ArtifactId,
    };
    use std::prelude::v1::test;

    #[test]
    fn settings_keeps_the_sidebar_footer() {
        runs_in_a_window(
            "sidebar::tests::settings_keeps_the_sidebar_footer",
            Default::default(),
            async move |shell, window, cx| {
                draws(2, window, cx).await;
                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.spots.forget(&["devices", "bell"]);
                            shell.go(At::Settings(Page::General), window, cx);
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let (has_devices, has_bell) = window
                    .update(cx, |_, _, cx| {
                        let shell = shell.read(cx);
                        (
                            shell.spots.width_of("devices") > px(0.),
                            shell.spots.width_of("bell") > px(0.),
                        )
                    })
                    .unwrap();
                assert!(has_devices, "Devices trigger stays in the Settings sidebar");
                assert!(has_bell, "Inbox bell stays in the Settings sidebar");
            },
        );
    }

    #[test]
    fn dragging_sidebar_artifact_to_pinned_slot_pins_it() {
        runs_in_a_window(
            "sidebar::tests::dragging_sidebar_artifact_to_pinned_slot_pins_it",
            Scenario::Spaces,
            async move |shell, window, cx| {
                draws(2, window, cx).await;
                window
                    .update(cx, |_, window, _| window.resize(size(px(1100.), px(600.))))
                    .unwrap();
                draws(2, window, cx).await;
                let artifact_id = ArtifactId::made_at(42);
                let (space_id, space_thread, other_thread) = window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            let (space_id, space_thread, other_thread) = {
                                let hub = shell.hub.read(cx);
                                let (&space_id, space) = hub
                                    .index
                                    .spaces
                                    .iter()
                                    .find(|(_, s)| s.name == "Home")
                                    .expect("Home space");
                                let other = hub
                                    .index
                                    .threads
                                    .keys()
                                    .copied()
                                    .find(|t| *t != space.thread_id)
                                    .expect("another thread");
                                (space_id, space.thread_id, other)
                            };
                            shell.hub.update(cx, |hub, cx| {
                                hub.board.index.beneath(|index| {
                                    index.artifacts.insert(
                                        artifact_id,
                                        ArtifactSummary {
                                            id: artifact_id,
                                            kind: ArtifactKind::Widget,
                                            scope: ArtifactScope::Space(space_id),
                                            name: "Budget".to_owned(),
                                            icon: Some("layout-grid".to_owned()),
                                            latest_version: 1,
                                            state_schema_version: 1,
                                            state_rev: 1,
                                            has_errors: false,
                                            is_sandboxed: false,
                                            created_at_ms: 1,
                                            updated_at_ms: 1,
                                            archived_at_ms: None,
                                        },
                                    );
                                });
                                cx.notify();
                            });
                            shell.go(At::Thread(space_thread), window, cx);
                            (space_id, space_thread, other_thread)
                        })
                    })
                    .unwrap();
                draws(3, window, cx).await;

                let dispatch = |input: PlatformInput, cx: &mut AsyncApp| {
                    window
                        .update(cx, |_, window, cx| window.dispatch_event(input, cx))
                        .unwrap();
                };
                let space_spot = SharedString::from(format!("space-art-row-{artifact_id}"));
                let pinned_spot = SharedString::from(format!("artifact-{artifact_id}"));

                let start = window
                    .update(cx, |_, _, cx| {
                        let b = shell.read(cx).spots.bounds_of(space_spot.clone());
                        assert!(b.size.width > px(0.), "sidebar artifact row is laid out");
                        b.center()
                    })
                    .unwrap();
                dispatch(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: start,
                        modifiers: Modifiers::none(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(start.x, start.y - px(12.)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(3, window, cx).await;

                let pin_bounds = window
                    .update(cx, |_, _, cx| {
                        let s = shell.read(cx);
                        assert!(
                            s.active_tab_drag(cx).is_some(),
                            "sidebar artifact drag is active"
                        );
                        s.sidebar_pin_bounds
                            .get()
                            .expect("Drop here to pin bounds are recorded")
                    })
                    .unwrap();
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: pin_bounds.center(),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(2, window, cx).await;
                assert_eq!(
                    window
                        .update(cx, |_, _, cx| shell.read(cx).tab_drag_target(cx))
                        .unwrap(),
                    Some(DropTarget::SidebarPin)
                );
                dispatch(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: pin_bounds.center(),
                        modifiers: Modifiers::none(),
                        click_count: 1,
                    }),
                    cx,
                );
                draws(3, window, cx).await;

                let pinned = window
                    .update(cx, |_, _, cx| {
                        shell
                            .read(cx)
                            .hub
                            .read(cx)
                            .index
                            .state
                            .artifacts_pinned
                            .get(&artifact_id)
                            .copied()
                    })
                    .unwrap();
                assert_eq!(pinned, Some(true), "artifact is pinned after drop");

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.showing.expanded_spaces.insert(space_id);
                            shell.go(At::Thread(other_thread), window, cx);
                        });
                    })
                    .unwrap();
                draws(3, window, cx).await;
                assert_ne!(space_thread, other_thread);

                let pinned_start = window
                    .update(cx, |_, _, cx| {
                        let b = shell.read(cx).spots.bounds_of(pinned_spot.clone());
                        assert!(b.size.width > px(0.), "pinned artifact row is laid out");
                        b.center()
                    })
                    .unwrap();
                dispatch(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: pinned_start,
                        modifiers: Modifiers::none(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(pinned_start.x + px(14.), pinned_start.y),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(3, window, cx).await;

                let (dragging_pin_slot, viewport) = window
                    .update(cx, |_, window, cx| {
                        (
                            shell.read(cx).is_dragging_pinnable_artifact(cx),
                            window.viewport_size(),
                        )
                    })
                    .unwrap();
                assert!(
                    !dragging_pin_slot,
                    "already-pinned artifact does not show Drop here to pin"
                );
                let side_point = point(viewport.width - px(40.), viewport.height / 2.);
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: side_point,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(2, window, cx).await;
                assert_eq!(
                    window
                        .update(cx, |_, _, cx| shell.read(cx).tab_drag_target(cx))
                        .unwrap(),
                    Some(DropTarget::Side)
                );
                dispatch(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: side_point,
                        modifiers: Modifiers::none(),
                        click_count: 1,
                    }),
                    cx,
                );
                draws(3, window, cx).await;
                let opened_in_split = window
                    .update(cx, |_, _, cx| {
                        shell
                            .read(cx)
                            .side
                            .tabs
                            .split_active_key()
                            .is_some_and(|key| {
                                matches!(key, meh_client::tabs::Key::Artifact(id) if *id == artifact_id)
                            })
                    })
                    .unwrap();
                assert!(
                    opened_in_split,
                    "dragging pinned sidebar artifact into side slot opens it in split"
                );

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.pin_artifact(artifact_id, false, window, cx);
                            shell.close_split_tab(
                                &meh_client::tabs::Key::Artifact(artifact_id),
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(3, window, cx).await;

                let space_start = window
                    .update(cx, |_, _, cx| {
                        shell.read(cx).spots.bounds_of(space_spot.clone()).center()
                    })
                    .unwrap();
                dispatch(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: space_start,
                        modifiers: Modifiers::none(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(space_start.x, space_start.y - px(12.)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(3, window, cx).await;

                let (pin_bounds, top_row) = window
                    .update(cx, |_, _, cx| {
                        let s = shell.read(cx);
                        (
                            s.sidebar_pin_bounds
                                .get()
                                .expect("Drop here to pin bounds are recorded"),
                            s.tab_drag_row.get().expect("top row bounds are recorded"),
                        )
                    })
                    .unwrap();
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: top_row.center(),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(2, window, cx).await;
                assert!(
                    matches!(
                        window
                            .update(cx, |_, _, cx| shell.read(cx).tab_drag_target(cx))
                            .unwrap(),
                        Some(DropTarget::Row(_))
                    ),
                    "sidebar artifact can also target the active thread's top tab row"
                );
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: side_point,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(2, window, cx).await;
                assert_eq!(
                    window
                        .update(cx, |_, _, cx| shell.read(cx).tab_drag_target(cx))
                        .unwrap(),
                    Some(DropTarget::Side),
                    "sidebar artifact can also target the active thread's side slot"
                );
                dispatch(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: pin_bounds.center(),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::none(),
                    }),
                    cx,
                );
                draws(2, window, cx).await;
                assert_eq!(
                    window
                        .update(cx, |_, _, cx| shell.read(cx).tab_drag_target(cx))
                        .unwrap(),
                    Some(DropTarget::SidebarPin)
                );
                dispatch(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: pin_bounds.center(),
                        modifiers: Modifiers::none(),
                        click_count: 1,
                    }),
                    cx,
                );
                draws(3, window, cx).await;
                let pinned_again = window
                    .update(cx, |_, _, cx| {
                        shell
                            .read(cx)
                            .hub
                            .read(cx)
                            .index
                            .state
                            .artifacts_pinned
                            .get(&artifact_id)
                            .copied()
                    })
                    .unwrap();
                assert_eq!(
                    pinned_again,
                    Some(true),
                    "artifact is pinned even when dragging from another screen"
                );
            },
        );
    }

    #[test]
    fn left_sidebar_space_artifact_option_b_plus_routing_and_toggle() {
        use crate::linux::mock_shell::until;
        use meh_client::{
            tabs::{Key, RowTab, Tab},
            webview_inbound::Opens,
        };
        use meh_link::api::family;

        runs_in_a_window(
            "sidebar::tests::left_sidebar_space_artifact_option_b_plus_routing_and_toggle",
            Scenario::Spaces,
            async move |shell, window, cx| {
                async fn click_with(
                    pos: Point<Pixels>,
                    modifiers: Modifiers,
                    window: AnyWindowHandle,
                    cx: &mut AsyncApp,
                ) {
                    assert!(
                        pos.x > px(0.) && pos.y > px(0.),
                        "expected recorded element bounds, got {pos:?}"
                    );
                    let down = PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: pos,
                        modifiers,
                        click_count: 1,
                        ..MouseDownEvent::default()
                    });
                    let up = PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: pos,
                        modifiers,
                        click_count: 1,
                    });
                    window
                        .update(cx, |_, window, cx| {
                            window.dispatch_event(down, cx);
                            window.dispatch_event(up, cx);
                        })
                        .unwrap();
                    draws(2, window, cx).await;
                }

                async fn click_at(pos: Point<Pixels>, window: AnyWindowHandle, cx: &mut AsyncApp) {
                    click_with(pos, Modifiers::none(), window, cx).await;
                }

                window
                    .update(cx, |_, window, _| window.resize(size(px(1200.), px(720.))))
                    .unwrap();
                draws(2, window, cx).await;

                let (launch_space, launch_thread, launch_sub, home_space, home_thread) =
                    until(cx, "Launch and Home spaces", |cx| {
                        let index = &shell.read(cx).hub.read(cx).index;
                        let (&launch_space, launch) =
                            index.spaces.iter().find(|(_, s)| s.name == "Launch")?;
                        let (&home_space, home) =
                            index.spaces.iter().find(|(_, s)| s.name == "Home")?;
                        let sub = family(&index.threads, launch.thread_id)
                            .into_iter()
                            .next()?;
                        Some((
                            launch_space,
                            launch.thread_id,
                            sub,
                            home_space,
                            home.thread_id,
                        ))
                    })
                    .await;

                let make_art = |ts: u64, space: meh_proto::id::SpaceId, name: &str| {
                    let id = ArtifactId::made_at(ts);
                    (
                        id,
                        ArtifactSummary {
                            id,
                            kind: ArtifactKind::Widget,
                            scope: ArtifactScope::Space(space),
                            name: name.to_owned(),
                            icon: Some("layout-grid".to_owned()),
                            latest_version: 1,
                            state_schema_version: 1,
                            state_rev: 1,
                            has_errors: false,
                            is_sandboxed: false,
                            created_at_ms: 1_700_000_000_000 + ts,
                            updated_at_ms: 1_700_000_000_000 + ts,
                            archived_at_ms: None,
                        },
                    )
                };
                let (art_a, summary_a) = make_art(9001, launch_space, "Launch Board");
                let (art_b, summary_b) = make_art(9002, launch_space, "Release Notes");
                let (home_art, summary_home) = make_art(9003, home_space, "Home Tracker");

                let art_a_spot = SharedString::from(format!("space-art-row-{art_a}"));
                let art_b_spot = SharedString::from(format!("space-art-row-{art_b}"));
                let home_art_spot = SharedString::from(format!("space-art-row-{home_art}"));
                let launch_spot = SharedString::from(format!("thread-{launch_thread}"));

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.hub.update(cx, |hub, cx| {
                                hub.board.index.beneath(|index| {
                                    index.artifacts.insert(art_a, summary_a.clone());
                                    index.artifacts.insert(art_b, summary_b.clone());
                                    index.artifacts.insert(home_art, summary_home.clone());
                                });
                                cx.notify();
                            });
                            shell.showing.expanded_spaces.insert(launch_space);
                            shell.showing.expanded_spaces.insert(home_space);
                            shell.go_to_conversation(launch_thread, window, cx);
                        });
                    })
                    .unwrap();
                draws(3, window, cx).await;

                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                let state = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.at,
                            s.is_on_main_tab(),
                            s.is_right_pane_visible(window),
                            s.side.tabs.split_active_key().cloned(),
                            s.space_artifact_highlight(art_a, true, window),
                            s.space_artifact_highlight(art_b, true, window),
                        )
                    })
                    .unwrap();
                assert_eq!(state.0, At::Thread(launch_thread));
                assert!(!state.1, "plain click opens in split, not main tab");
                assert!(state.2, "right split panel is visible beside chat");
                assert_eq!(state.3, Some(Key::Artifact(art_a)));
                assert_eq!(state.4, SidebarArtifactHighlight::Split);
                assert_eq!(state.5, SidebarArtifactHighlight::None);

                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                let (right_visible, split_active) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.is_right_pane_visible(window),
                            s.side.tabs.split_active_key().cloned(),
                        )
                    })
                    .unwrap();
                assert!(
                    right_visible,
                    "clicking active split artifact must not close right pane"
                );
                assert_eq!(split_active, Some(Key::Artifact(art_a)));

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_at(art_b_pos, window, cx).await;
                assert_eq!(
                    cx.update(|cx| shell.read(cx).side.tabs.split_active_key().cloned()),
                    Some(Key::Artifact(art_b))
                );
                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                assert_eq!(
                    cx.update(|cx| shell.read(cx).side.tabs.split_active_key().cloned()),
                    Some(Key::Artifact(art_a)),
                    "clicking background split artifact activates it"
                );

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| shell.close_right_pane(window, cx));
                    })
                    .unwrap();
                draws(2, window, cx).await;
                assert!(
                    !window
                        .update(cx, |_, window, cx| shell
                            .read(cx)
                            .is_right_pane_visible(window))
                        .unwrap()
                );
                assert_eq!(
                    window
                        .update(cx, |_, window, cx| {
                            shell.read(cx).space_artifact_highlight(art_a, true, window)
                        })
                        .unwrap(),
                    SidebarArtifactHighlight::None,
                    "hidden right pane does not show split highlight"
                );
                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                assert!(
                    window
                        .update(cx, |_, window, cx| shell
                            .read(cx)
                            .is_right_pane_visible(window))
                        .unwrap()
                );
                assert_eq!(
                    cx.update(|cx| shell.read(cx).side.tabs.split_active_key().cloned()),
                    Some(Key::Artifact(art_a))
                );

                let promote_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of("split-promote").center());
                click_at(promote_pos, window, cx).await;
                let (on_main, main_at, right_visible, hl_a) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.is_on_main_tab(),
                            s.side.tabs.main_at.clone(),
                            s.is_right_pane_visible(window),
                            s.space_artifact_highlight(art_a, true, window),
                        )
                    })
                    .unwrap();
                assert!(
                    on_main,
                    "split-promote maximizes artifact to full-screen main tab"
                );
                assert_eq!(main_at, Some(Key::Artifact(art_a)));
                assert!(!right_visible);
                assert_eq!(hl_a, SidebarArtifactHighlight::Main);

                let dock_pos = cx.update(|cx| shell.read(cx).spots.bounds_of("dock-tab").center());
                click_at(dock_pos, window, cx).await;
                let (on_main, split_active, right_visible, hl_a) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.is_on_main_tab(),
                            s.side.tabs.split_active_key().cloned(),
                            s.is_right_pane_visible(window),
                            s.space_artifact_highlight(art_a, true, window),
                        )
                    })
                    .unwrap();
                assert!(
                    !on_main,
                    "dock-tab restores main tab back to right split panel"
                );
                assert_eq!(split_active, Some(Key::Artifact(art_a)));
                assert!(right_visible);
                assert_eq!(hl_a, SidebarArtifactHighlight::Split);

                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_with(art_a_pos, Modifiers::control(), window, cx).await;
                let (on_main, main_at, has_split_a, narrow_open) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (
                        s.is_on_main_tab(),
                        s.side.tabs.main_at.clone(),
                        s.side.tabs.has_split_key(&Key::Artifact(art_a)),
                        s.side.narrow_pane_open,
                    )
                });
                assert!(
                    on_main,
                    "Cmd/Ctrl+Click opens artifact in full-screen main tab"
                );
                assert_eq!(main_at, Some(Key::Artifact(art_a)));
                assert!(!has_split_a);
                assert!(!narrow_open);

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_at(art_b_pos, window, cx).await;
                let (on_main, main_at, right_visible, hl_b) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.is_on_main_tab(),
                            s.side.tabs.main_at.clone(),
                            s.is_right_pane_visible(window),
                            s.space_artifact_highlight(art_b, true, window),
                        )
                    })
                    .unwrap();
                assert!(
                    on_main,
                    "clicking a sibling Space artifact while viewing one full-screen stays full-screen"
                );
                assert_eq!(main_at, Some(Key::Artifact(art_b)));
                assert!(!right_visible);
                assert_eq!(hl_b, SidebarArtifactHighlight::Main);

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_at(art_b_pos, window, cx).await;
                assert!(cx.update(|cx| shell.read(cx).is_on_main_tab()));
                assert_eq!(
                    cx.update(|cx| shell.read(cx).side.tabs.main_at.clone()),
                    Some(Key::Artifact(art_b))
                );

                let launch_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(launch_spot.clone()).center());
                click_at(launch_pos, window, cx).await;
                let (at, on_main, still_in_top_bar) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (
                        s.at,
                        s.is_on_main_tab(),
                        s.side.tabs.has_main(&Key::Artifact(art_b)),
                    )
                });
                assert_eq!(at, At::Thread(launch_thread));
                assert!(
                    !on_main,
                    "clicking parent Space row returns to Space conversation"
                );
                assert!(still_in_top_bar, "artifact remains open in top tab bar");

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_with(art_b_pos, Modifiers::control(), window, cx).await;
                assert!(cx.update(|cx| shell.read(cx).is_on_main_tab()));
                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.select_row_tab(RowTab::Thread(launch_thread), window, cx);
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                assert!(!cx.update(|cx| shell.read(cx).is_on_main_tab()));

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_at(art_b_pos, window, cx).await;
                let (on_main, split_active) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (s.is_on_main_tab(), s.side.tabs.split_active_key().cloned())
                });
                assert!(!on_main);
                assert_eq!(split_active, Some(Key::Artifact(art_b)));

                let art_b_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_b_spot.clone()).center());
                click_with(art_b_pos, Modifiers::control(), window, cx).await;
                assert!(cx.update(|cx| shell.read(cx).is_on_main_tab()));
                let home_art_pos = cx.update(|cx| {
                    shell
                        .read(cx)
                        .spots
                        .bounds_of(home_art_spot.clone())
                        .center()
                });
                click_at(home_art_pos, window, cx).await;
                let (at, on_main, split_active, right_visible) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.at,
                            s.is_on_main_tab(),
                            s.side.tabs.split_active_key().cloned(),
                            s.is_right_pane_visible(window),
                        )
                    })
                    .unwrap();
                assert_eq!(at, At::Thread(home_thread));
                assert!(
                    !on_main,
                    "cross-Space click opens in right split even when previous Space was maximized"
                );
                assert_eq!(split_active, Some(Key::Artifact(home_art)));
                assert!(right_visible);

                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                let (at, on_main, split_active, right_visible) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (
                            s.at,
                            s.is_on_main_tab(),
                            s.side.tabs.split_active_key().cloned(),
                            s.is_right_pane_visible(window),
                        )
                    })
                    .unwrap();
                assert_eq!(at, At::Thread(launch_thread));
                assert!(!on_main);
                assert_eq!(split_active, Some(Key::Artifact(art_a)));
                assert!(right_visible);

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.close_split_tab(&Key::Artifact(art_a), window, cx);
                            shell.close_split_tab(&Key::Artifact(art_b), window, cx);
                            shell.open_from_page(
                                Opens::Artifact,
                                &art_a.to_string(),
                                false,
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let (on_main, split_active, right_open) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (
                        s.is_on_main_tab(),
                        s.side.tabs.split_active_key().cloned(),
                        s.is_right_pane_open(),
                    )
                });
                assert!(!on_main, "timeline click opens in split, not main tab");
                assert_eq!(split_active, Some(Key::Artifact(art_a)));
                assert!(right_open);

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.close_split_tab(&Key::Artifact(art_a), window, cx);
                            shell.open_tab_in(
                                launch_thread,
                                Tab::artifact(&summary_a),
                                false,
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let (on_main, split_active, right_open) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (
                        s.is_on_main_tab(),
                        s.side.tabs.split_active_key().cloned(),
                        s.is_right_pane_open(),
                    )
                });
                assert!(!on_main, "Overview click opens in split, not main tab");
                assert_eq!(split_active, Some(Key::Artifact(art_a)));
                assert!(right_open);

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.close_split_tab(&Key::Artifact(art_a), window, cx);
                            shell.go_and_open(
                                launch_sub,
                                Tab::artifact(&summary_a),
                                false,
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                assert_eq!(cx.update(|cx| shell.read(cx).at), At::Thread(launch_sub));
                assert!(!cx.update(|cx| shell.read(cx).is_on_main_tab()));

                window
                    .update(cx, |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.leave_unread(launch_thread, cx);
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_at(art_a_pos, window, cx).await;
                let (at, on_main, split_active, root_still_unread) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (
                        s.at,
                        s.is_on_main_tab(),
                        s.side.tabs.split_active_key().cloned(),
                        s.hub.read(cx).index.threads[&launch_thread]
                            .summary
                            .unread
                            .is_some(),
                    )
                });
                assert_eq!(at, At::Thread(launch_sub));
                assert!(!on_main);
                assert_eq!(split_active, Some(Key::Artifact(art_a)));
                assert!(
                    root_still_unread,
                    "refocusing a subthread split artifact must not bounce through or mark the Space root read"
                );

                let art_a_pos =
                    cx.update(|cx| shell.read(cx).spots.bounds_of(art_a_spot.clone()).center());
                click_with(art_a_pos, Modifiers::control(), window, cx).await;
                let (on_main, main_at, sub_has_split) = cx.update(|cx| {
                    let s = shell.read(cx);
                    let hub = s.hub.read(cx);
                    let sub_split = s
                        .tabs_of_thread(launch_sub, hub)
                        .is_some_and(|t| t.has_split_key(&Key::Artifact(art_a)));
                    (s.is_on_main_tab(), s.side.tabs.main_at.clone(), sub_split)
                });
                assert!(
                    on_main,
                    "Cmd/Ctrl+Click opens full-screen even when open in subthread split"
                );
                assert_eq!(main_at, Some(Key::Artifact(art_a)));
                assert!(
                    !sub_has_split,
                    "sibling split tab is promoted to main without leaving a split copy"
                );

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.go_and_open_in_split(
                                launch_thread,
                                Tab::artifact(&summary_a),
                                window,
                                cx,
                            );
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let (on_main, split_active) = cx.update(|cx| {
                    let s = shell.read(cx);
                    (s.is_on_main_tab(), s.side.tabs.split_active_key().cloned())
                });
                assert!(
                    !on_main,
                    "Open in split moves a sibling-owned main tab back to split"
                );
                assert_eq!(split_active, Some(Key::Artifact(art_a)));

                window
                    .update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.hub.update(cx, |hub, cx| {
                                hub.board.index.beneath(|index| {
                                    index.state.artifacts_pinned.insert(art_a, true);
                                });
                                cx.notify();
                            });
                            shell.open_artifact_from_place(art_a, window, cx);
                        });
                    })
                    .unwrap();
                draws(2, window, cx).await;
                let (at, right_visible) = window
                    .update(cx, |_, window, cx| {
                        let s = shell.read(cx);
                        (s.at, s.is_right_pane_visible(window))
                    })
                    .unwrap();
                assert_eq!(at, At::Artifact(art_a));
                assert!(!right_visible);
            },
        );
    }
}
