use crate::{
    overlays::{Line as MenuLine, Sits},
    shell::Shell,
    tab_drag::{DragFrom, DragScope, DropTarget},
    theme::{button_ground, look},
    ui,
    ui_inspector::Named as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    overview::icon_or_puzzle,
    spaces,
    tabs::{Key, PANE_TAB_MAX, PANE_TAB_MIN, SplitOpen, Tab, is_same_key, layout_pane_tabs},
    views::CHANGE,
};
use meh_proto::ui::TERMINAL_PANEL as TERMINAL;

pub(crate) const SPLIT_BAR_HEIGHT: f32 = 44.;
pub(crate) const TAB_HEIGHT: f32 = 28.;
const TAB_GAP: f32 = 4.;
const TAB_CLOSE: f32 = 18.;
const CHAR_WIDTH: f32 = 7.0;
const OVERFLOW_BUTTON_WIDTH: f32 = 28.;
const OVERVIEW_LABEL_WIDTH: f32 = 92.;
const OVERVIEW_ICON_WIDTH: f32 = 28.;
const OVERVIEW_LABEL_MIN_PANE: f32 = 380.;
const CONTROLS_WITH_PROMOTE: f32 = 62.;
const CONTROLS_ONLY_ADD: f32 = 32.;
const SLOT_WIDTH: f32 = 96.;

struct SplitTabItem<'a> {
    idx: usize,
    tab: &'a Tab,
    title: &'a str,
    active: bool,
    is_preview: bool,
    has_news: bool,
    dimmed: bool,
    shrunk_width: Option<f32>,
}

fn estimate_pane_tab_width(title: &str) -> f32 {
    (16. + 14. + 6. + title.chars().count() as f32 * CHAR_WIDTH + TAB_CLOSE + 4.)
        .clamp(PANE_TAB_MIN, PANE_TAB_MAX)
}

impl Shell {
    pub(super) fn render_split_bar(
        &self,
        available_width: f32,
        why_old: Option<String>,
        card_action: Option<(AnyElement, f32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = &self.side.tabs.split;
        let active_key = self.side.tabs.split_active_key();
        let active_idx =
            active_key.and_then(|at| tabs.iter().position(|tab| is_same_key(&tab.key, at)));
        let overview_active = active_idx.is_none();
        let show_overview_label = tabs.len() == 1 && available_width >= OVERVIEW_LABEL_MIN_PANE;

        let active_drag = self.active_tab_drag(cx);
        let current_thread = self.active_thread_for_drop();
        let split_slot = active_drag.and_then(|active| match active.target {
            Some(DropTarget::SplitBar(slot)) => Some(slot),
            Some(DropTarget::Side) => active.drag.tab().and_then(|tab| {
                (current_thread.is_some()
                    && active.drag.target_owner(current_thread) == current_thread
                    && !tabs.iter().any(|t| is_same_key(&t.key, &tab.key)))
                .then_some(tabs.len())
            }),
            _ => None,
        });
        let dragged_idx = active_drag.and_then(|active| {
            (active.drag.from == DragFrom::SplitTab
                && current_thread.is_some()
                && active.drag.target_owner(current_thread) == current_thread)
                .then(|| active.drag.tab())
                .flatten()
                .and_then(|tab| tabs.iter().position(|t| is_same_key(&t.key, &tab.key)))
        });

        let remaining: Vec<usize> = (0..tabs.len())
            .filter(|&idx| !(split_slot.is_some() && dragged_idx == Some(idx)))
            .collect();
        let titles: Vec<String> = tabs.iter().map(|tab| self.tab_title(tab)).collect();
        let ideal_widths: Vec<f32> = remaining
            .iter()
            .map(|&idx| estimate_pane_tab_width(&titles[idx]))
            .collect();
        let active_in_remaining =
            active_idx.and_then(|idx| remaining.iter().position(|&item| item == idx));

        let overview_w = if show_overview_label {
            OVERVIEW_LABEL_WIDTH
        } else {
            OVERVIEW_ICON_WIDTH
        };
        let (card_action_el, card_action_w) = match card_action {
            Some((el, w)) => (Some(el), w),
            None => (None, 0.),
        };
        let extra_action = card_action_w + if why_old.is_some() { 26. } else { 0. };
        let controls = if active_key.is_some() {
            CONTROLS_WITH_PROMOTE
        } else {
            CONTROLS_ONLY_ADD
        };
        let free = (available_width - 16. - overview_w - TAB_GAP - controls - extra_action).max(0.);
        let min_for_tabs = if remaining.len() > 1 {
            PANE_TAB_MIN + TAB_GAP + OVERFLOW_BUTTON_WIDTH
        } else if remaining.len() == 1 {
            PANE_TAB_MIN
        } else {
            0.
        };
        let slot_w = if split_slot.is_some() {
            (free - min_for_tabs - TAB_GAP).clamp(16., SLOT_WIDTH)
        } else {
            0.
        };
        let slot_reserve = if split_slot.is_some() {
            slot_w + TAB_GAP
        } else {
            0.
        };
        let strip_budget = (free - slot_reserve).max(PANE_TAB_MIN);
        let placed = layout_pane_tabs(
            strip_budget,
            &ideal_widths,
            active_in_remaining,
            TAB_GAP,
            OVERFLOW_BUTTON_WIDTH,
        );

        let news = self.side_news(cx);
        let mut strip_children: Vec<AnyElement> = Vec::new();
        strip_children.push(self.render_overview_tab(
            overview_active,
            show_overview_label,
            !overview_active && self.has_unopened_news(cx),
            cx,
        ));

        let render_tab = |idx: usize, shell: &Self, window: &Window, cx: &mut Context<Self>| {
            let tab = &tabs[idx];
            let title = &titles[idx];
            let is_active = active_idx == Some(idx);
            let is_preview = shell.side.tabs.is_preview(&tab.key);
            let has_news = !is_active && news.iter().any(|item| is_same_key(&item.key, &tab.key));
            let dimmed = split_slot.is_none() && dragged_idx == Some(idx);
            shell.render_split_tab(
                SplitTabItem {
                    idx,
                    tab,
                    title,
                    active: is_active,
                    is_preview,
                    has_news,
                    dimmed,
                    shrunk_width: placed.shrunk_width,
                },
                window,
                cx,
            )
        };

        if let Some(slot) = split_slot {
            let mut slot_emitted = false;
            for (vis_pos, &rem_idx) in placed.visible.iter().enumerate() {
                if !slot_emitted && slot == vis_pos {
                    strip_children.push(render_split_slot(slot_w, cx));
                    slot_emitted = true;
                }
                strip_children.push(render_tab(remaining[rem_idx], self, window, cx));
            }
            if !slot_emitted {
                strip_children.push(render_split_slot(slot_w, cx));
            }
        } else {
            for &rem_idx in &placed.visible {
                strip_children.push(render_tab(remaining[rem_idx], self, window, cx));
            }
        }

        if !placed.overflow.is_empty() {
            let overflow: Vec<usize> = placed
                .overflow
                .into_iter()
                .map(|rem_idx| remaining[rem_idx])
                .collect();
            strip_children.push(self.render_split_overflow(&overflow, tabs, &titles, cx));
        }

        let add_button = ui::icon_button("split-add", "plus", "Open panel", &self.holes, cx)
            .size(px(26.))
            .occlude()
            .relative()
            .child(self.spots.record("split-add".into()))
            .on_click(cx.listener(|shell, _, window, cx| {
                let at = shell.spots.menu_from_the_left("split-add");
                let lines = shell.split_launcher_lines(cx);
                shell.show_menu_of("split-add", at, lines, window, cx);
            }));

        let promote_button = active_key.cloned().map(|promote_key| {
            ui::icon_button(
                "split-promote",
                "maximize-2",
                "Expand to full tab",
                &self.holes,
                cx,
            )
            .size(px(26.))
            .occlude()
            .relative()
            .child(self.spots.record("split-promote".into()))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.move_split_to_tab(&promote_key, window, cx);
            }))
        });

        let bar_bounds = self.split_drag_row.clone();
        div()
            .id("split-tab-bar")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(px(SPLIT_BAR_HEIGHT))
            .px(px(8.))
            .gap(px(TAB_GAP))
            .child(
                canvas(
                    move |bounds, _, _| bar_bounds.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(TAB_GAP))
                    .overflow_hidden()
                    .children(strip_children),
            )
            .children(why_old.map(|why| ui::why_old(why, &self.holes, cx)))
            .children(card_action_el)
            .child(add_button)
            .children(promote_button)
            .into_any_element()
    }

    fn render_overview_tab(
        &self,
        active: bool,
        show_label: bool,
        has_news: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let hover_bg = button_ground(&look);
        div()
            .id("split-overview-tab")
            .role(Role::Button)
            .named("Overview")
            .occlude()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(TAB_HEIGHT))
            .when(show_label, |el| el.px(px(8.)))
            .when(!show_label, |el| el.w(px(OVERVIEW_ICON_WIDTH)))
            .rounded(px(6.))
            .text_size(px(13.))
            .cursor_pointer()
            .when(active, |el| {
                el.bg(look.raise_2)
                    .text_color(look.text)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |el| {
                el.text_color(look.quiet)
                    .hover(move |style| style.bg(hover_bg).text_color(look.text))
            })
            .tooltip(ui::tip("Overview", &self.holes))
            .child(ui::icon("layout-grid").size(px(13.)).text_color(if active {
                look.text
            } else {
                look.quiet
            }))
            .when(show_label, |el| el.child("Overview"))
            .when(has_news, |el| {
                el.child(
                    ui::dot(look.news)
                        .size(px(6.))
                        .absolute()
                        .top(px(3.))
                        .right(px(3.)),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.select_overview(window, cx);
            }))
            .into_any_element()
    }

    fn render_split_tab(
        &self,
        item: SplitTabItem<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let SplitTabItem {
            idx,
            tab,
            title,
            active,
            is_preview,
            has_news,
            dimmed,
            shrunk_width,
        } = item;
        let look = look(cx);
        let hover_bg = button_ground(&look);
        let group = SharedString::from(format!("split-tab-group-{idx}"));
        let icon = match self.pull_request_in(&tab.key, cx) {
            Some((icon, tone)) => ui::pr(icon, tone, &look).size(px(13.)).into_any_element(),
            None => ui::icon(&tab.icon)
                .size(px(13.))
                .text_color(if active { look.text } else { look.quiet })
                .into_any_element(),
        };
        let close_key = tab.key.clone();
        let close = div()
            .id(("split-close-tab", idx))
            .role(Role::Button)
            .named(format!("Close {title}"))
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TAB_CLOSE))
            .rounded(px(4.))
            .text_color(look.quiet)
            .cursor_pointer()
            .when(!active, |btn| {
                btn.opacity(0.)
                    .group_hover(group.clone(), |style| style.opacity(1.))
            })
            .hover(move |style| style.bg(hover_bg).text_color(look.text))
            .tooltip(ui::tip("Close tab", &self.holes))
            .child(ui::icon("x").size(px(11.)).text_color(look.quiet))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_split_tab(&close_key, window, cx);
            }));

        let select_key = tab.key.clone();
        let mid_key = tab.key.clone();
        let drag = self.make_dragged_tab(
            tab.clone(),
            DragFrom::SplitTab,
            None,
            Some(title.to_owned()),
            window,
            cx,
        );
        let rects = self.tab_drag_rects.clone();
        let thread = self.side.thread;
        let label = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .when(is_preview, |el| el.italic())
            .child(title.to_owned());

        div()
            .id(("split-tab", idx))
            .group(group)
            .role(Role::Button)
            .named(title.to_owned())
            .occlude()
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(TAB_HEIGHT))
            .pl(px(8.))
            .pr(px(4.))
            .min_w(px(PANE_TAB_MIN))
            .max_w(px(PANE_TAB_MAX))
            .when_some(shrunk_width, |el, w| el.w(px(w)).flex_none())
            .when(shrunk_width.is_none(), |el| el.flex_shrink(1.))
            .rounded(px(6.))
            .text_size(px(13.))
            .cursor_pointer()
            .when(active, |el| {
                el.bg(look.raise_2)
                    .text_color(look.text)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |el| {
                el.text_color(look.quiet)
                    .hover(move |style| style.bg(hover_bg).text_color(look.text))
            })
            .when(dimmed, |el| el.opacity(ui::DRAGGED_OPACITY))
            .tooltip(ui::tip(title.to_owned(), &self.holes))
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(thread) = thread {
                            rects
                                .borrow_mut()
                                .push((DragScope::Split(thread), idx, bounds));
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(div().flex_none().flex().items_center().child(icon))
            .child(label)
            .when(has_news, |el| {
                el.child(ui::dot(look.news).size(px(6.)).flex_none())
            })
            .child(close)
            .on_click(cx.listener(move |shell, event: &ClickEvent, window, cx| {
                if event.click_count() >= 2 {
                    shell.pin_preview_tab(&select_key, cx);
                    return;
                }
                shell.select_split_tab(&select_key, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    shell.close_split_tab(&mid_key, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let right_key = tab.key.clone();
                    move |shell, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let Some(thread) = shell.side.thread else {
                            return;
                        };
                        match &right_key {
                            Key::Artifact(artifact_id) => {
                                shell.show_artifact_menu(
                                    *artifact_id,
                                    crate::panel::artifact_menu::ArtifactMenuPlace::SplitTab {
                                        thread,
                                        on_tab: true,
                                    },
                                    event.position,
                                    window,
                                    cx,
                                );
                            }
                            other => {
                                shell.show_item_tab_menu(
                                    thread,
                                    other.clone(),
                                    true,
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

    fn render_split_overflow(
        &self,
        overflow: &[usize],
        tabs: &[Tab],
        titles: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = overflow.len();
        let entries: Vec<(Key, String, String)> = overflow
            .iter()
            .filter_map(|&idx| {
                let tab = tabs.get(idx)?;
                let title = titles.get(idx)?.clone();
                Some((tab.key.clone(), title, tab.icon.clone()))
            })
            .collect();
        ui::icon_button(
            "split-more-tabs",
            "ellipsis",
            format!("{count} more tabs"),
            &self.holes,
            cx,
        )
        .size(px(26.))
        .occlude()
        .relative()
        .child(self.spots.record("split-more-tabs".into()))
        .on_click(cx.listener(move |shell, _, window, cx| {
            let at = shell.spots.menu_from_the_left("split-more-tabs");
            let lines = entries
                .iter()
                .map(|(key, title, icon)| {
                    let key = key.clone();
                    let pr = shell.pull_request_in(&key, cx);
                    MenuLine {
                        icon: pr.is_none().then(|| ui::known_icon(icon)),
                        pr,
                        sits: Sits::First,
                        ..MenuLine::new(title.clone(), move |shell, window, cx| {
                            shell.select_split_tab(&key, window, cx);
                        })
                    }
                })
                .collect();
            shell.show_menu_of("split-more-tabs", at, lines, window, cx);
        }))
        .into_any_element()
    }

    fn split_launcher_lines(&self, cx: &App) -> Vec<MenuLine> {
        let mut lines = vec![];
        let mut seen_keys: Vec<Key> = vec![];
        let mut push_tab = |tab: Tab, title: String, is_new: bool| {
            if seen_keys.iter().any(|k| is_same_key(k, &tab.key)) {
                return;
            }
            seen_keys.push(tab.key.clone());
            let icon = Some(ui::known_icon(&tab.icon));
            let label = if is_new {
                format!("{title} · new")
            } else {
                title
            };
            let tab_open = tab.clone();
            lines.push(MenuLine {
                icon,
                sits: Sits::First,
                ..MenuLine::new(label, move |shell, window, cx| {
                    shell.open_split_tab(tab_open.clone(), SplitOpen::Pinned, window, cx);
                })
            });
        };

        for item in self.side_news(cx) {
            let title = self.tab_title(&item);
            push_tab(item, title, true);
        }

        if let Some((_, space)) = self.space_shown(cx) {
            for panel in spaces::panels(&space) {
                let tab = Tab::space(panel);
                let title = tab.name.clone();
                push_tab(tab, title, false);
            }
        }

        if let Some(changes_id) = self.that_opens(CHANGE, cx)
            && let Some(plugin) = self.side.plugin(&changes_id)
        {
            let tab = self.plugin_tab(plugin);
            push_tab(tab, plugin.name.clone(), false);
        }

        for plugin in &self.side.there.tabs {
            if plugin.below {
                continue;
            }
            let tab = self.plugin_tab(plugin);
            push_tab(tab, plugin.name.clone(), false);
        }

        let terminal_key = Key::Tool(TERMINAL.to_owned());
        let tab = Tab::new(terminal_key, "Terminal", icon_or_puzzle("terminal"));
        push_tab(tab, "Terminal".to_owned(), false);

        lines
    }
}

fn render_split_slot(width: f32, cx: &App) -> AnyElement {
    let look = look(cx);
    div()
        .id("split-drop-slot")
        .flex_shrink(1.)
        .min_w(px(12.))
        .w(px(width))
        .h(px(TAB_HEIGHT))
        .rounded(px(6.))
        .bg(look.raise_2)
        .into_any_element()
}
