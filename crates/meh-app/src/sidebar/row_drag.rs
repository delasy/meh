use super::BETWEEN;
use crate::{
    shell::Shell,
    theme::look,
    ui::{self, Spots},
};
use gpui_kit::*;
use meh_client::sidebar::{self, DropTarget, Group, Section};
use meh_proto::id::ThreadId;
use std::rc::Rc;

const LINE: Pixels = px(2.);
const PAST_EDGE: Pixels = px(12.);

#[derive(Clone)]
pub struct DraggedRow {
    pub(super) thread: ThreadId,
    pub(super) title: SharedString,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx);
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(look.raise_3)
            .text_color(look.text)
            .font_family(crate::theme::SANS)
            .text_size(ui::CONTROL)
            .child(self.title.clone())
    }
}

pub struct ActiveRowDrag {
    thread: ThreadId,
    ghost: WeakEntity<DraggedRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropPosition {
    Row {
        within: Group,
        before: Option<ThreadId>,
    },
    Section(Group),
}

struct SectionBounds {
    group: Group,
    bounds: Bounds<Pixels>,
    rows: Vec<(ThreadId, Bounds<Pixels>)>,
}

struct ShownSection {
    group: Group,
    rows: Vec<ThreadId>,
}

pub(super) struct RowDrag {
    pub thread: ThreadId,
    sections: Vec<ShownSection>,
    targets: Vec<DropTarget>,
    spots: Spots,
}

impl RowDrag {
    pub fn can_make_first_pin(&self) -> bool {
        let has_pinned = self.sections.iter().any(|its| its.group == Group::Pinned);
        !has_pinned && self.targets.iter().any(|its| its.group == Group::Pinned)
    }

    fn measure(&self) -> Vec<SectionBounds> {
        let sections = self.sections.iter().map(|section| {
            let row = |&thread| (thread, self.spots.of(row_id(thread)));
            SectionBounds {
                group: section.group,
                bounds: self.spots.of(section_id(section.group)),
                rows: section.rows.iter().map(row).collect(),
            }
        });
        sections.collect()
    }

    fn position(&self, pointer: Point<Pixels>) -> Option<DropPosition> {
        let is_over_the_list = self.spots.has("threads", pointer);
        let sections = is_over_the_list.then(|| self.measure())?;
        drop_position(pointer.y, &sections, &self.targets)
    }

    fn line(&self, pointer: Point<Pixels>) -> Option<Bounds<Pixels>> {
        let DropPosition::Row { within, before } = self.position(pointer)? else {
            return None;
        };
        let bounds_of = |thread| self.spots.of(row_id(thread));
        let (beside, middle) = match before {
            Some(below) => {
                let row = bounds_of(below);
                (row, row.top() - BETWEEN / 2.)
            }
            None => {
                let section = self.sections.iter().find(|its| its.group == within)?;
                let end = self.spots.of(section_id(within)).bottom();
                (bounds_of(*section.rows.last()?), end + BETWEEN / 2.)
            }
        };
        let top = point(beside.left(), middle - LINE / 2.);
        Some(Bounds::new(top, size(beside.size.width, LINE)))
    }

    pub fn render_line(self: &Rc<Self>, cx: &App) -> impl IntoElement + use<> {
        let (drag, color) = (self.clone(), look(cx).text);
        let paints = move |bounds, (), window: &mut Window, _: &mut App| {
            let Some(line) = drag.line(window.mouse_position()) else {
                return;
            };
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(fill(line, color).corner_radii(LINE / 2.));
            });
        };
        canvas(|_, _, _| (), paints).absolute().inset_0()
    }

    pub fn render_ground(self: &Rc<Self>, group: Group, cx: &App) -> impl IntoElement + use<> {
        let (drag, color) = (self.clone(), look(cx).pick);
        let paints = move |bounds, (), window: &mut Window, _: &mut App| {
            if drag.position(window.mouse_position()) == Some(DropPosition::Section(group)) {
                window.paint_quad(fill(bounds, color).corner_radii(px(8.)));
            }
        };
        canvas(|_, _, _| (), paints).absolute().inset_0()
    }
}

pub(super) fn row_id(thread: ThreadId) -> SharedString {
    format!("thread-{thread}").into()
}

pub(super) fn section_id(group: Group) -> SharedString {
    format!("rows-{}", group.id()).into()
}

fn drop_position(
    y: Pixels,
    sections: &[SectionBounds],
    targets: &[DropTarget],
) -> Option<DropPosition> {
    let at = sections.iter().rposition(|its| its.bounds.top() <= y)?;
    let over = &sections[at];
    if at + 1 == sections.len() && y > over.bounds.bottom() {
        return None;
    }
    let target = targets.iter().find(|its| its.group == over.group)?;
    if !target.action.has_places() {
        return Some(DropPosition::Section(over.group));
    }
    let below = over.rows.iter().find(|(_, row)| y < row.center().y);
    let before = below.map(|(thread, _)| *thread);
    let within = over.group;
    target
        .changes_at(before)
        .then_some(DropPosition::Row { within, before })
}

impl Shell {
    pub(super) fn row_drag_constructor(
        cx: &Context<Self>,
    ) -> impl Fn(&DraggedRow, Point<Pixels>, &mut Window, &mut App) -> Entity<DraggedRow> + 'static
    {
        let shell = cx.weak_entity();
        move |dragged, _, _, cx| {
            let ghost = cx.new(|_| dragged.clone());
            let active = ActiveRowDrag {
                thread: dragged.thread,
                ghost: ghost.downgrade(),
            };
            let _ = shell.update(cx, |shell, cx| {
                shell.row_drag = Some(active);
                cx.notify();
            });
            ghost
        }
    }

    fn dragged_row(&self, cx: &App) -> Option<ThreadId> {
        let active = self.row_drag.as_ref()?;
        let is_active = cx.has_active_drag() && active.ghost.upgrade().is_some();
        is_active.then_some(active.thread)
    }

    pub(super) fn active_row_drag(&self, sections: &[Section], cx: &App) -> Option<Rc<RowDrag>> {
        let thread = self.dragged_row(cx)?;
        Some(Rc::new(self.row_drag_over(thread, sections, cx)))
    }

    fn row_drag_over(&self, thread: ThreadId, sections: &[Section], cx: &App) -> RowDrag {
        let targets = self.hub.read(cx).drop_targets(sections, thread);
        let sections = sections.iter().map(|section| ShownSection {
            group: section.group,
            rows: section.rows.iter().map(|row| row.thread).collect(),
        });
        RowDrag {
            thread,
            sections: sections.collect(),
            targets,
            spots: self.spots.clone(),
        }
    }

    pub(crate) fn cancel_row_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_active = self.dragged_row(cx).is_some();
        self.row_drag = None;
        if is_active {
            cx.stop_active_drag(window);
            cx.notify();
        }
        is_active
    }

    pub(super) fn drop_row(&mut self, thread: ThreadId, window: &Window, cx: &mut Context<Self>) {
        let sections = self.listed(cx);
        let drag = self.row_drag_over(thread, &sections, cx);
        let (group, before) = match drag.position(window.mouse_position()) {
            Some(DropPosition::Row { within, before }) => (within, before),
            Some(DropPosition::Section(group)) => (group, None),
            None => return,
        };
        self.drop_row_on(group, thread, before, window, cx);
    }

    pub(super) fn drop_row_on(
        &mut self,
        group: Group,
        thread: ThreadId,
        before: Option<ThreadId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let pointer = window.mouse_position();
        self.places.dropped(thread.to_string(), pointer);
        let (hub, showing) = (self.hub.clone(), &self.showing);
        hub.update(cx, |hub, cx| {
            hub.drop_row(showing, thread, group, before, cx)
        });
    }

    pub(super) fn move_row(
        &mut self,
        thread: ThreadId,
        direction: sidebar::Direction,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        let Some(moved) = hub.move_by_one(&self.showing, thread, direction) else {
            return;
        };
        self.scroll_to_neighbor(thread, direction, cx);
        self.places.moved(thread.to_string());
        let hub = self.hub.clone();
        hub.update(cx, |hub, cx| hub.reorder_thread(thread, moved.before, cx));
    }

    fn scroll_to_neighbor(&mut self, thread: ThreadId, direction: sidebar::Direction, cx: &App) {
        let sections = self.listed(cx);
        let Some(neighbor) = sidebar::next(&sections, Some(thread), direction) else {
            return;
        };
        let (row, list) = (self.spots.of(row_id(neighbor)), self.spots.of("threads"));
        let above = (list.top() - row.top() + PAST_EDGE).max(px(0.));
        let below = (row.bottom() - list.bottom() + PAST_EDGE).max(px(0.));
        let mut offset = self.sidebar_scroll.offset();
        offset.y += above - below;
        self.sidebar_scroll.set_offset(offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meh_client::sidebar::DropAction;
    use std::prelude::v1::test;

    const HEADING: f32 = 24.;
    const ROW: f32 = 30.;
    const GAP: f32 = 12.;

    struct List {
        sections: Vec<SectionBounds>,
    }

    impl List {
        fn new(sections: &[(Group, &[ThreadId])]) -> Self {
            let mut y = 0.;
            let sections = sections.iter().map(|(group, threads)| {
                let top = y;
                y += HEADING;
                let rows = threads.iter().map(|&thread| {
                    let row = Bounds::new(point(px(8.), px(y)), size(px(200.), px(ROW)));
                    y += ROW;
                    (thread, row)
                });
                let rows = rows.collect();
                let bounds = Bounds::new(point(px(8.), px(top)), size(px(200.), px(y - top)));
                y += GAP;
                SectionBounds {
                    group: *group,
                    bounds,
                    rows,
                }
            });
            Self {
                sections: sections.collect(),
            }
        }

        fn over(&self, thread: ThreadId, part: f32) -> Pixels {
            let mut rows = self.sections.iter().flat_map(|its| &its.rows);
            let (_, row) = rows.find(|(id, _)| *id == thread).unwrap();
            row.top() + row.size.height * part
        }

        fn drops(&self, target: &DropTarget, y: Pixels) -> Option<DropPosition> {
            drop_position(y, &self.sections, std::slice::from_ref(target))
        }
    }

    fn threads<const N: usize>() -> [ThreadId; N] {
        std::array::from_fn(|_| ThreadId::made_at(1))
    }

    const TOP: f32 = 0.1;
    const BOTTOM: f32 = 0.9;

    #[test]
    fn a_row_goes_to_the_nearest_place_in_its_section() {
        let [first, middle, last, recent] = threads();
        let rows = [first, middle, last];
        let list = List::new(&[(Group::Pinned, &rows), (Group::Recent, &[recent])]);
        let target = DropTarget {
            group: Group::Pinned,
            action: DropAction::Move,
            unchanged: vec![Some(last), None],
        };
        let before = |before| {
            let within = Group::Pinned;
            Some(DropPosition::Row { within, before })
        };
        let drops = |over, part| list.drops(&target, list.over(over, part));
        assert_eq!(list.drops(&target, px(1.)), before(Some(first)));
        assert_eq!(drops(first, TOP), before(Some(first)));
        assert_eq!(drops(first, BOTTOM), before(Some(middle)));
        assert_eq!(drops(middle, BOTTOM), None, "it's there");
        assert_eq!(drops(last, BOTTOM), None, "it's there");
        assert_eq!(drops(recent, TOP), None, "it isn't taken there");
        let below = list.over(last, 1.) + px(GAP / 2.);
        assert_eq!(list.drops(&target, below), None, "it's there");
        let target = DropTarget {
            unchanged: vec![Some(first), Some(middle)],
            ..target
        };
        assert_eq!(list.drops(&target, below), before(None));
    }

    #[test]
    fn a_section_without_places_is_one_target() {
        let [pinned, recent, older] = threads();
        let list = List::new(&[
            (Group::Pinned, &[pinned]),
            (Group::Recent, &[recent]),
            (Group::Other, &[older]),
        ]);
        let target = DropTarget {
            group: Group::Other,
            action: DropAction::Unpin,
            unchanged: vec![],
        };
        let whole = Some(DropPosition::Section(Group::Other));
        let end = list.over(older, 1.);
        for y in [list.over(older, TOP), list.over(older, BOTTOM), end] {
            assert_eq!(list.drops(&target, y), whole);
        }
        for y in [list.over(recent, TOP), px(-1.), end + px(80.)] {
            assert_eq!(list.drops(&target, y), None);
        }
    }
}
