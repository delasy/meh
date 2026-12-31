use super::*;
use crate::{
    Core, Keep, While,
    workflows::threads::{pin_thread, reorder_thread},
};
use meh_link::api::{
    OrderedSection, ThreadOrder,
    members::{RemoveDevice, ReplaceDevice},
    thread_order::ReorderThread,
    threads::PinThread,
};
use std::slice;

fn thread(number: u64) -> ThreadId {
    format!("{number:026}").parse().unwrap()
}

fn threads<const N: usize>(numbers: [u64; N]) -> [ThreadId; N] {
    numbers.map(thread)
}

impl Home {
    fn with_pinned() -> Self {
        let mut home = Self::new();
        home.start.id = thread(1);
        home.has(&home.near, &home.three_pinned());
        home
    }

    fn three_pinned(&self) -> Vec<(ThreadId, Summary)> {
        let each = (1..=4).map(|number| {
            let mut its = self.its();
            its.pinned = number < 4;
            (thread(number), its)
        });
        each.collect()
    }

    fn moves(&self, moved: u64, before: Option<u64>) -> Result<()> {
        self.moves_as(moved, before, false)
    }

    fn moves_and_pins(&self, moved: u64, before: Option<u64>) -> Result<()> {
        self.moves_as(moved, before, true)
    }

    fn moves_as(&self, moved: u64, before: Option<u64>, pin: bool) -> Result<()> {
        let asked = ReorderThread {
            thread: thread(moved),
            before: before.map(thread),
            pin,
        };
        at_once(reorder_thread(self.gateway.clone(), self.someone(), asked))
    }

    fn sets_pinned(&self, thread: ThreadId, pinned: bool) -> Result<()> {
        let asked = PinThread { thread, pinned };
        at_once(pin_thread(self.gateway.clone(), self.someone(), asked))
    }

    fn starts_with_order(&mut self, pinned: &[ThreadId]) {
        let database = Connection::open(self.bench.database()).unwrap();
        let pinned = serde_json::to_string(pinned).unwrap();
        let sql = "REPLACE INTO kept (kind, id, held) VALUES ('thread_order', 'pinned', ?1)";
        assert_eq!(database.execute(sql, [pinned]).unwrap(), 1);
        self.gateway = self.bench.opened_again();
    }

    fn order(&self) -> ThreadOrder {
        self.gateway.index().thread_order.unwrap()
    }

    fn pinned(&self) -> Vec<ThreadId> {
        self.gateway.index().threads_in(OrderedSection::Pinned)
    }

    fn has_it_after_a_restart(&self) -> bool {
        let kept = self.bench.opened_again().index().thread_order;
        kept.as_ref() == Some(&self.order())
    }

    fn owed_to(&self, on: DeviceId) -> usize {
        let owed = |core: &mut Core| threads::changes_on(&core.view(), on).len();
        self.gateway.with(owed)
    }
}

#[tokio::test]
async fn moves_from_two_apps_both_count_and_are_there_after_a_restart() {
    let home = Home::with_pinned();
    assert_eq!(home.order(), ThreadOrder::default());
    assert_eq!(home.pinned(), threads([3, 2, 1]), "as before anyone moved");
    home.is_off();
    assert!(home.bench.refused_at_each_write(|| home.moves(1, Some(3))) > 0);
    let phone = Laptop::joins(&home.gateway).id;
    let caller = home.gateway.lets_in(phone, &[Scope::Operate]).unwrap();
    let asked = ReorderThread {
        thread: thread(3),
        before: None,
        pin: false,
    };
    at_once(reorder_thread(home.gateway.clone(), caller, asked)).unwrap();
    assert_eq!(home.order().pinned, threads([1, 2, 3]));
    assert_eq!(home.pinned(), threads([1, 2, 3]));
    assert!(home.has_it_after_a_restart());
    assert_eq!(
        home.owed_to(home.near.id),
        0,
        "its device has no part in it"
    );

    let audited = home.bench.audited();
    let last = format!("reordered thread {} \"", thread(3));
    assert!(audited.last().unwrap().starts_with(&last), "{audited:?}");
    home.moves(3, None).unwrap();
    assert_eq!(home.bench.audited(), audited, "it was there already");
}

#[tokio::test]
async fn a_thread_moved_among_pinned_ones_is_pinned_there_also_while_its_device_is_off() {
    for is_off in [false, true] {
        let mut home = Home::with_pinned();
        home.works();
        if is_off {
            home.is_off();
        }
        let four = thread(4);
        let is_there = |home: &Home| {
            let is_pinned = home.gateway.index().threads[&four].summary.pinned;
            is_pinned
                && home.order().pinned == threads([3, 4, 2, 1])
                && home.pinned() == threads([3, 4, 2, 1])
        };
        let refused = home
            .bench
            .refused_at_each_write(|| home.moves_and_pins(4, Some(2)));
        assert!(refused > 2, "it's kept with its pin, or neither is");
        assert!(is_there(&home), "{is_off}: {:?}", home.order());
        if is_off {
            home.restarts();
            home.works();
            assert!(is_there(&home));
            home.comes_back_with(&home.three_pinned());
            assert!(is_there(&home), "its device doesn't know yet");
        }
        let pins = is_told(ThreadCommand::Pin { pinned: true });
        let order = home.near.is_asked(pins).await;
        let mut its = home.its();
        its.pinned = true;
        its.seq += 1;
        home.says(&home.near, four, its);
        home.near.answers(&home.gateway, order, &Value::Null);
        let owed = async || home.owed_to(home.near.id);
        meh_testing::until(owed, |owed| *owed == 0).await;
        assert!(is_there(&home));
        assert!(home.has_it_after_a_restart());
        let audited = home.bench.audited();
        assert!(
            audited
                .iter()
                .any(|it| it.starts_with(&format!("pinned thread {four}"))),
            "{audited:?}"
        );
    }
}

#[tokio::test]
async fn unpinning_a_moved_thread_before_its_device_is_back_takes_its_place_too() {
    let mut home = Home::with_pinned();
    home.works();
    home.is_off();
    home.moves_and_pins(4, Some(2)).unwrap();
    home.sets_pinned(thread(4), false).unwrap();
    assert_eq!(home.order().pinned, threads([3, 2, 1]));
    assert_eq!(home.pinned(), threads([3, 2, 1]));
    home.comes_back_with(&home.three_pinned());
    let pins = |pinned| is_told(ThreadCommand::Pin { pinned });
    let order = home.near.is_asked(pins(false)).await;
    assert!(home.near.wasnt_asked(pins(true)));
    home.near.answers(&home.gateway, order, &Value::Null);
    let owed = async || home.owed_to(home.near.id);
    meh_testing::until(owed, |owed| *owed == 0).await;
    assert_eq!(home.pinned(), threads([3, 2, 1]));
}

#[tokio::test]
async fn a_move_to_a_place_that_is_gone_is_refused_and_pins_nothing() {
    let home = Home::with_pinned();
    let before = home.bench.everything();
    for (moved, anchor) in [(4, 9), (4, 4), (1, 4)] {
        let refused = home.moves_and_pins(moved, Some(anchor));
        assert_eq!(kind(refused), RpcErrorKind::Other);
    }
    let refused = home.moves(9, None);
    assert!(matches!(refused, Err(GatewayError::NoThread)));
    assert_eq!(home.bench.everything(), before);
}

#[tokio::test]
async fn a_move_that_arrives_after_an_unpin_is_refused_and_doesnt_pin_again() {
    let home = Home::with_pinned();
    home.is_off();
    home.moves(1, Some(3)).unwrap();
    home.sets_pinned(thread(1), false).unwrap();
    let before = home.bench.everything();
    for anchor in [None, Some(1), Some(3)] {
        assert_eq!(kind(home.moves(1, anchor)), RpcErrorKind::Other);
    }
    assert_eq!(home.bench.everything(), before);
    assert_eq!(home.pinned(), threads([3, 2]));
    home.moves_and_pins(1, Some(2)).unwrap();
    assert_eq!(home.pinned(), threads([3, 1, 2]));
}

#[tokio::test]
async fn a_thread_goes_straight_to_its_place_in_every_app_and_straight_out_of_it() {
    let home = Home::with_pinned();
    home.is_off();
    home.moves(1, Some(3)).unwrap();
    let (mut index, mut news) = home.gateway.news();
    let mut shown_since = || {
        let mut shown = vec![index.threads_in(OrderedSection::Pinned)];
        while let Ok((_, news)) = news.try_recv() {
            index.apply(news);
            shown.push(index.threads_in(OrderedSection::Pinned));
        }
        shown.dedup();
        shown
    };
    let all = threads([1, 3, 2]).to_vec();
    assert_eq!(shown_since(), slice::from_ref(&all));
    home.sets_pinned(thread(2), false).unwrap();
    let without = threads([1, 3]).to_vec();
    assert_eq!(shown_since(), [all, without.clone()]);
    home.moves_and_pins(4, Some(3)).unwrap();
    let moved = threads([1, 4, 3]).to_vec();
    assert_eq!(shown_since(), [without, moved.clone()]);
    home.sets_pinned(thread(2), true).unwrap();
    let pinned = threads([2, 1, 4, 3]).to_vec();
    assert_eq!(shown_since(), [moved, pinned.clone()]);
    soon(home.deletes()).await.unwrap();
    assert_eq!(shown_since(), [pinned, threads([2, 4, 3]).to_vec()]);
}

#[tokio::test]
async fn an_order_an_older_mehd_left_behind_is_rebuilt_from_whats_pinned() {
    let mut home = Home::with_pinned();
    home.is_off();
    home.starts_with_order(&threads([1, 4, 9, 2]));
    assert_eq!(home.order().pinned, threads([3, 1, 2]));
    assert_eq!(home.pinned(), threads([3, 1, 2]));
    home.sets_pinned(thread(4), true).unwrap();
    assert_eq!(home.order().pinned, threads([4, 3, 1, 2]), "it's a new pin");
    assert!(home.has_it_after_a_restart());

    for number in 1..=4 {
        home.sets_pinned(thread(number), false).unwrap();
    }
    home.starts_with_order(&threads([2]));
    assert_eq!(home.order(), ThreadOrder::default());
    home.sets_pinned(thread(2), true).unwrap();
    home.sets_pinned(thread(1), true).unwrap();
    assert_eq!(home.pinned(), threads([2, 1]));
    assert!(home.has_it_after_a_restart(), "nobody chose one");
}

#[tokio::test]
async fn the_order_has_only_whats_pinned_and_a_new_pin_goes_first() {
    let home = Home::with_pinned();
    home.moves(1, Some(3)).unwrap();
    home.is_off();
    let [one, two, three, four] = threads([1, 2, 3, 4]);
    home.sets_pinned(three, false).unwrap();
    assert_eq!(home.order().pinned, [one, two]);
    home.sets_pinned(four, true).unwrap();
    home.sets_pinned(three, true).unwrap();
    assert_eq!(home.order().pinned, [three, four, one, two]);
    assert_eq!(home.pinned(), home.order().pinned);

    soon(home.archives()).await.unwrap();
    let is_archived = |home: &Home| home.listed().summary.archived.is_some();
    assert!(is_archived(&home));
    assert_eq!(home.order().pinned, [three, four, one, two]);
    soon(home.restores(one)).await.unwrap();
    assert!(!is_archived(&home));
    assert_eq!(home.pinned(), [three, four, one, two]);

    soon(home.deletes()).await.unwrap();
    assert_eq!(home.order().pinned, [three, four, two]);
    assert!(home.has_it_after_a_restart());
    for thread in [three, four, two] {
        home.sets_pinned(thread, false).unwrap();
    }
    assert_eq!(home.order(), ThreadOrder::default());
    home.sets_pinned(two, true).unwrap();
    home.sets_pinned(three, true).unwrap();
    assert_eq!(home.order(), ThreadOrder::default(), "nobody chose one");
    assert_eq!(home.pinned(), [three, two]);
}

#[tokio::test]
async fn threads_keep_their_place_on_a_new_device_and_lose_it_with_a_removed_one() {
    let home = Home::with_pinned();
    home.moves(1, Some(3)).unwrap();
    let (old, device) = (home.near.id, home.far.id);
    let replaced = home.gateway.with(|core| {
        core.save(While::ItsTheGateway, Keep::ForSure, |step| {
            step.replace(&ReplaceDevice { device, old })
        })
    });
    replaced.unwrap();
    assert_eq!(home.listed().worker, device);
    assert_eq!(home.pinned(), threads([1, 3, 2]));
    assert_eq!(home.order().pinned, threads([1, 3, 2]));
    home.gateway.set(RemoveDevice { device }).unwrap();
    assert!(home.gateway.index().threads.is_empty());
    assert_eq!(home.order(), ThreadOrder::default());
    assert!(home.has_it_after_a_restart());
}
