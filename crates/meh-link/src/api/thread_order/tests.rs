use super::*;
use meh_proto::{
    id::{DeviceId, ProfileId, ProjectId, SpaceId},
    thread::ThreadTarget,
};
use serde_json::json;

fn thread(number: u64) -> ThreadId {
    format!("{number:026}").parse().unwrap()
}

fn threads(numbers: &[u64]) -> Vec<ThreadId> {
    numbers.iter().copied().map(thread).collect()
}

fn listed(target: impl Into<ThreadTarget>, pinned: bool) -> Listed {
    let mut summary = meh_testing::thread_summary("Fix it", ProfileId::made_at(1), 0);
    summary.pinned = pinned;
    Listed::new(DeviceId::made_at(1), target, summary)
}

fn index() -> Index {
    let project = ProjectId::made_at(1);
    let mut index = Index {
        thread_order: Some(ThreadOrder::default()),
        ..Index::default()
    };
    for number in 1..=3 {
        index.threads.insert(thread(number), listed(project, true));
    }
    index.threads.insert(thread(4), listed(project, false));
    for (number, space) in [(5, 8), (6, 7)] {
        let space = SpaceId::made_at(space);
        index.threads.insert(thread(number), listed(space, false));
    }
    index
}

fn asks(moved: u64, before: Option<u64>, pin: bool) -> ReorderThread {
    let (thread, before) = (thread(moved), before.map(thread));
    ReorderThread {
        thread,
        before,
        pin,
    }
}

fn order_after(index: &Index, moved: u64, before: Option<u64>) -> Result<ThreadOrder, &str> {
    asks(moved, before, false).order_after(index)
}

fn moves(index: &mut Index, moved: u64, before: Option<u64>) {
    index.thread_order = Some(order_after(index, moved, before).unwrap());
}

#[test]
fn threads_go_before_another_or_last_in_their_own_section() {
    let mut index = index();
    let pinned = |index: &Index| index.threads_in(OrderedSection::Pinned);
    let spaces = |index: &Index| index.threads_in(OrderedSection::Spaces);
    assert_eq!(pinned(&index), threads(&[3, 2, 1]), "newest first");
    assert_eq!(spaces(&index), threads(&[6, 5]), "the oldest space first");
    moves(&mut index, 1, Some(3));
    assert_eq!(pinned(&index), threads(&[1, 3, 2]));
    moves(&mut index, 1, Some(2));
    assert_eq!(pinned(&index), threads(&[3, 1, 2]));
    moves(&mut index, 3, None);
    assert_eq!(pinned(&index), threads(&[1, 2, 3]));
    assert_eq!(index.thread_order.as_ref().unwrap().spaces, []);
    moves(&mut index, 5, Some(6));
    assert_eq!(spaces(&index), threads(&[5, 6]));
    assert_eq!(pinned(&index), threads(&[1, 2, 3]));
}

#[test]
fn a_move_to_where_it_is_already_changes_nothing() {
    let mut index = index();
    let nothing = Ok(ThreadOrder::default());
    for (moved, before) in [(3, Some(2)), (3, Some(3)), (1, None), (6, Some(5))] {
        assert_eq!(order_after(&index, moved, before), nothing, "{moved}");
    }
    moves(&mut index, 1, Some(3));
    let once = index.thread_order.clone();
    moves(&mut index, 1, Some(3));
    assert_eq!(index.thread_order, once);
}

#[test]
fn a_place_that_isnt_there_anymore_is_refused() {
    let index = index();
    for (moved, before) in [(1, 4), (1, 5), (1, 9), (5, 1), (4, 4)] {
        let refused = asks(moved, Some(before), true).order_after(&index);
        assert_eq!(refused, Err(ANCHOR_IS_GONE), "{moved} before {before}");
    }
    for pin in [false, true] {
        let refused = asks(9, None, pin).order_after(&index);
        assert_eq!(refused, Err(THREAD_IS_GONE));
    }
}

#[test]
fn a_thread_that_isnt_pinned_gets_a_place_only_if_the_move_pins_it() {
    let index = index();
    let are_pinned = |pin| [4, 1, 5, 9].map(|it| asks(it, None, pin).is_pinned_by(&index));
    assert_eq!(are_pinned(true), [true, false, false, false]);
    assert_eq!(are_pinned(false), [false; 4]);
    let order = asks(4, Some(2), true).order_after(&index).unwrap();
    assert_eq!(order.pinned, threads(&[3, 4, 2, 1]));
    for before in [None, Some(2), Some(4)] {
        let refused = order_after(&index, 4, before);
        assert_eq!(refused, Err(THREAD_ISNT_PINNED));
    }
    for (moved, before) in [(1, 3), (5, 6)] {
        let pins = asks(moved, Some(before), true).order_after(&index);
        assert_eq!(pins, order_after(&index, moved, Some(before)));
    }
}

#[test]
fn what_left_a_section_has_no_place_in_it_and_what_is_new_gets_one() {
    let mut index = index();
    index.thread_order = Some(ThreadOrder {
        pinned: threads(&[9, 1, 4, 2]),
        spaces: threads(&[9, 5]),
    });
    assert_eq!(
        index.threads_in(OrderedSection::Pinned),
        threads(&[3, 1, 2])
    );
    assert_eq!(index.threads_in(OrderedSection::Spaces), threads(&[5, 6]));
    let order = order_after(&index, 2, Some(1)).unwrap();
    assert_eq!(order.pinned, threads(&[3, 2, 1]), "without what left");
    assert_eq!(order.spaces, threads(&[9, 5]), "that's another section");

    let mut order = ThreadOrder::default();
    order.update_section(thread(1), Some(OrderedSection::Pinned));
    order.update_section(thread(5), Some(OrderedSection::Spaces));
    assert_eq!(order, ThreadOrder::default(), "nobody chose an order");
    order = ThreadOrder {
        pinned: threads(&[1, 2]),
        spaces: threads(&[5]),
    };
    order.update_section(thread(3), Some(OrderedSection::Pinned));
    order.update_section(thread(6), Some(OrderedSection::Spaces));
    order.update_section(thread(2), Some(OrderedSection::Pinned));
    assert_eq!(order.pinned, threads(&[3, 1, 2]), "a new pin goes first");
    assert_eq!(order.spaces, threads(&[5, 6]), "a new space goes last");
    order.update_section(thread(3), Some(OrderedSection::Spaces));
    order.update_section(thread(1), None);
    assert_eq!(order.pinned, threads(&[2]));
    assert_eq!(order.spaces, threads(&[5, 6, 3]));
}

#[test]
fn a_space_that_hasnt_begun_has_a_place_like_any_other() {
    let mut index = index();
    let begun = index.threads.remove(&thread(5)).unwrap();
    for (number, space) in [(5, 8), (6, 7), (7, 9)] {
        let its = json!({"thread_id": thread(number), "owner_device_id": DeviceId::made_at(1),
            "name": "Garden"});
        let its = serde_json::from_value(its).unwrap();
        index.spaces.insert(SpaceId::made_at(space), its);
    }
    let spaces = |index: &Index| index.threads_in(OrderedSection::Spaces);
    assert_eq!(spaces(&index), threads(&[6, 5, 7]));
    assert_eq!(index.section_of(thread(5)), Some(OrderedSection::Spaces));
    assert_eq!(index.section_of(thread(9)), None);
    moves(&mut index, 7, Some(6));
    moves(&mut index, 6, Some(5));
    moves(&mut index, 5, Some(7));
    assert_eq!(spaces(&index), threads(&[5, 7, 6]));
    assert!(!asks(5, None, true).is_pinned_by(&index));
    let refused = order_after(&index, 1, Some(5));
    assert_eq!(refused, Err(ANCHOR_IS_GONE), "that's another section");
    index.threads.insert(thread(5), begun);
    index.rebuild_thread_order();
    assert_eq!(spaces(&index), threads(&[5, 7, 6]), "it began");
}

#[test]
fn a_rebuilt_order_has_what_is_in_each_section_and_stays_empty_if_nobody_chose_one() {
    let mut index = index();
    index.rebuild_thread_order();
    assert_eq!(index.thread_order, Some(ThreadOrder::default()));
    index.thread_order = Some(ThreadOrder {
        pinned: threads(&[1, 4, 9, 2]),
        spaces: vec![],
    });
    index.rebuild_thread_order();
    let order = index.thread_order.take().unwrap();
    assert_eq!(order.pinned, threads(&[3, 1, 2]));
    assert_eq!(order.spaces, []);
    index.rebuild_thread_order();
    assert_eq!(index.thread_order, None);
}

#[test]
fn a_request_without_a_place_is_for_the_last_one_and_pins_nothing() {
    let asked: ReorderThread = serde_json::from_value(json!({"thread": thread(1)})).unwrap();
    assert_eq!(asked, asks(1, None, false));
}
