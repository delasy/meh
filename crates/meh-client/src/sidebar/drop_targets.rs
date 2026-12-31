use super::{Group, Section};
use meh_link::api::OrderedSection;
use meh_proto::id::ThreadId;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DropAction {
    Move,
    PinAt,
    Pin,
    Unpin,
}

impl DropAction {
    pub fn has_places(self) -> bool {
        matches!(self, Self::Move | Self::PinAt)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropTarget {
    pub group: Group,
    pub action: DropAction,
    pub unchanged: Vec<Option<ThreadId>>,
}

impl DropTarget {
    pub fn changes_at(&self, before: Option<ThreadId>) -> bool {
        !self.unchanged.contains(&before)
    }
}

pub fn drop_targets(sections: &[Section], thread: ThreadId, can_reorder: bool) -> Vec<DropTarget> {
    let row_in = |section: &Section| section.rows.iter().position(|row| row.thread == thread);
    let Some(from) = sections.iter().find(|its| row_in(its).is_some()) else {
        return vec![];
    };
    let target = |group, action| DropTarget {
        group,
        action,
        unchanged: vec![],
    };
    let takes = |over: &Section| {
        let has_places = can_reorder && !over.is_folded;
        match (from.group.ordered(), over.group.ordered()) {
            (Some(its), Some(section)) if its == section && has_places => {
                let below = over.rows.get(row_in(over)? + 1).map(|row| row.thread);
                Some(DropTarget {
                    unchanged: vec![Some(thread), below],
                    ..target(over.group, DropAction::Move)
                })
            }
            (None, Some(OrderedSection::Pinned)) if has_places => {
                Some(target(over.group, DropAction::PinAt))
            }
            (None, Some(OrderedSection::Pinned)) => Some(target(over.group, DropAction::Pin)),
            (Some(OrderedSection::Pinned), None) => Some(target(over.group, DropAction::Unpin)),
            _ => None,
        }
    };
    let has_pinned = sections.iter().any(|its| its.group == Group::Pinned);
    let first_pin = from.group.ordered().is_none() && !has_pinned;
    let first_pin = first_pin.then(|| target(Group::Pinned, DropAction::Pin));
    sections.iter().filter_map(takes).chain(first_pin).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::{Showing, sections, tests::Bench};
    use DropAction::*;
    use Group::*;

    const NOW: u64 = 1_000 * 24 * 60 * 60 * 1000;

    struct List {
        bench: Bench,
        showing: Showing,
        can_reorder: bool,
    }

    impl List {
        fn new() -> Self {
            Self {
                bench: Bench::new(),
                showing: Showing {
                    other_expanded: true,
                    ..Showing::default()
                },
                can_reorder: true,
            }
        }

        fn pinned(&mut self, title: &str) -> ThreadId {
            self.bench.thread(title, |its| its.pinned = true)
        }

        fn older(&mut self) -> ThreadId {
            self.bench.thread("Older", |its| its.last_active_ms = 1)
        }

        fn targets(&self, thread: ThreadId) -> Vec<DropTarget> {
            let sections = sections(&self.bench.index, &self.showing, NOW);
            drop_targets(&sections, thread, self.can_reorder)
        }

        fn takes(&self, thread: ThreadId) -> Vec<(Group, DropAction)> {
            let all = self.targets(thread).into_iter();
            all.map(|target| (target.group, target.action)).collect()
        }
    }

    #[test]
    fn a_section_takes_the_rows_that_can_get_there() {
        let mut list = List::new();
        let older = list.older();
        let recent = list.bench.thread("Recent", |_| {});
        let pinned = list.pinned("Pinned");
        let (_, space) = list.bench.space("Launch");
        assert_eq!(list.takes(space), [(Spaces, Move)]);
        let unpins = [(Pinned, Move), (Recent, Unpin), (Other, Unpin)];
        assert_eq!(list.takes(pinned), unpins);
        assert_eq!(list.takes(recent), [(Pinned, PinAt)]);
        assert_eq!(list.takes(older), [(Pinned, PinAt)]);
        assert_eq!(list.takes(ThreadId::made_at(99)), [], "it's gone");
    }

    #[test]
    fn only_a_rows_own_place_changes_nothing() {
        let mut list = List::new();
        let recent = list.bench.thread("Recent", |_| {});
        let [last, middle, first] = ["Last", "Middle", "First"].map(|title| list.pinned(title));
        let places = [Some(first), Some(middle), Some(last), None];
        let changes = |thread| {
            let target = list.targets(thread).remove(0);
            assert_eq!(target.group, Pinned);
            places.map(|before| target.changes_at(before))
        };
        assert_eq!(changes(first), [false, false, true, true]);
        assert_eq!(changes(middle), [true, false, false, true]);
        assert_eq!(changes(last), [true, true, false, false]);
        assert_eq!(changes(recent), [true; 4]);
    }

    #[test]
    fn without_places_pinned_takes_a_thread_as_a_whole() {
        let mut list = List::new();
        let recent = list.bench.thread("Recent", |_| {});
        assert_eq!(list.takes(recent), [(Pinned, Pin)], "nothing is pinned");
        let [_, pinned] = ["One", "Two"].map(|title| list.pinned(title));
        let (_, space) = list.bench.space("Launch");
        list.showing.open = Some(pinned);
        list.showing.folded_groups = [Pinned, Spaces, Recent].into();
        let takes = |list: &List| [recent, pinned].map(|thread| list.takes(thread));
        assert_eq!(
            takes(&list),
            [vec![], vec![(Recent, Unpin)]],
            "they're folded"
        );
        list.showing.folded_groups = [Pinned].into();
        let whole = [vec![(Pinned, Pin)], vec![(Recent, Unpin)]];
        assert_eq!(takes(&list), whole);
        list.showing.folded_groups.clear();
        list.can_reorder = false;
        assert_eq!(takes(&list), whole, "an older gateway");
        assert_eq!(list.takes(space), []);
    }
}
