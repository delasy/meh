use super::{
    Copies, State, answers,
    archiving::{Wanted, is_settled},
    changing::{Changed, changes_nothing, isnt_unread_anymore},
    store, waiting_starts,
};
use crate::{
    GatewayError, Result, Step, View,
    base::{
        Tx,
        stored_values::{ValueKind, load_all, set},
    },
    shared::{access::is_in, thread_order},
};
use meh_link::api::{
    Index, Listed, ListedAutomation, News, OrderedSection, PanelItem, There, WorkerInfo,
};
use meh_proto::{
    event::PullRequest,
    id::{DeviceId, ThreadId},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub copies: Copies,
    pub read: BTreeMap<ThreadId, u64>,
    pub wanted: BTreeMap<ThreadId, Wanted>,
    pub changed: BTreeMap<ThreadId, Vec<Changed>>,
    pub as_said: BTreeMap<ThreadId, Listed>,
    pub automations: BTreeMap<ThreadId, ListedAutomation>,
}

pub struct Said {
    pub thread: ThreadId,
    pub listed: Listed,
    knows_its_read: bool,
    pub is_as_wanted: bool,
}

fn said(index: &Index, listing: &Listing, thread: ThreadId, listed: Listed) -> Said {
    let info = index.workers.get(&listed.worker);
    let known = index.threads.get(&thread);
    let (seq, whats_new, read_at_ms) = (
        listed.summary.seq,
        known.and_then(|its| its.whats_new.clone()),
        known.and_then(|its| its.read_at_ms),
    );
    let automation = listed
        .automation
        .or_else(|| known.and_then(|its| its.automation))
        .or_else(|| listing.automations.get(&thread).copied());
    let listed = match known {
        Some(known) if known.worker == listed.worker => Listed {
            there: known.there.clone(),
            whats_new,
            read_at_ms,
            automation,
            ..listed
        },
        Some(_) => Listed {
            whats_new,
            read_at_ms,
            automation,
            ..listed
        }
        .is_taken_over(seq),
        None => Listed {
            automation,
            ..listed
        },
    };
    let mut listed = listed.on(thread, info);
    if let Some(known) = known.filter(|_| !listed.summary.has_expired()) {
        listed.changes(|summary| summary.stays_expired(&known.summary));
    }
    has_news_of_its_pull_requests(index, &mut listed);
    let unread = listed.summary.unread;
    let read = listing.read.get(&thread);
    let is_owed = read.is_some_and(|read| unread.is_some_and(|unread| unread <= *read));
    if is_owed {
        isnt_unread(&mut listed);
    }
    for changed in listing.changed.get(&thread).into_iter().flatten() {
        if !changed.is_too_late(&index.state, &listed.summary) {
            changed.shows(&mut listed);
        }
    }
    answers::shows(index, thread, &mut listed);
    listed.asks_permission(index.open_permission(thread));
    let wanted = listing.wanted.get(&thread);
    let settles = wanted.is_some_and(|wanted| wanted.is_settled_by(&listed.summary));
    if let Some(wanted) = wanted.filter(|wanted| wanted.is_due(&listed.summary)) {
        wanted.shows(&mut listed);
    }
    Said {
        thread,
        knows_its_read: read.is_some() && !is_owed,
        is_as_wanted: settles,
        listed,
    }
}

fn has_news_of_its_pull_requests(index: &Index, listed: &mut Listed) -> bool {
    let now = |said: &PullRequest| {
        let card = said.id().and_then(|id| index.prs.get(&id));
        card.map_or_else(|| said.clone(), |card| card.is_now(said))
    };
    if listed.summary.pull_requests().all(|pr| now(pr) == *pr) {
        return false;
    }
    let worker = index.workers.get(&listed.worker);
    let follows_several = worker.is_some_and(|its| its.threads.follows_several_prs);
    listed.changes(|summary| match follows_several {
        true => summary.has_pull_requests(summary.pull_requests().map(now).collect()),
        false => summary.has_news_of_its_pull_requests(now),
    });
    true
}

pub fn with_news_of_their_pull_request(view: &View) -> Vec<Said> {
    let index = view.index();
    let news = index.threads.iter().filter_map(|(thread, listed)| {
        let mut listed = listed.clone();
        has_news_of_its_pull_requests(index, &mut listed).then_some(Said {
            thread: *thread,
            listed,
            knows_its_read: false,
            is_as_wanted: false,
        })
    });
    news.collect()
}

fn isnt_unread(listed: &mut Listed) {
    listed.changes(|summary| (summary.unread, summary.unread_because) = (None, None));
}

pub fn whats_new(view: &View, thread: ThreadId, listed: Listed) -> Option<Said> {
    let (index, listing) = (view.index(), &view.mine::<State>().listing);
    let said = said(index, listing, thread, listed);
    let is_same = index.threads.get(&thread) == Some(&said.listed);
    (!is_same || said.knows_its_read || said.is_as_wanted).then_some(said)
}

pub(super) fn put(step: &mut Step, thread: ThreadId, listed: Listed) -> Result<()> {
    store::put(step.tx(), thread, &listed)?;
    let section = OrderedSection::of(&listed);
    let listed = Box::new(listed);
    step.show(News::Thread { thread, listed });
    thread_order::update_section(step, thread, section)
}

pub fn is_listed(step: &mut Step, said: &Said) -> Result<()> {
    if said.knows_its_read {
        owes_no_read(step, said.thread)?;
    }
    if said.is_as_wanted {
        is_settled(step, said.thread)?;
    }
    put(step, said.thread, said.listed.clone())?;
    waiting_starts::is_listed(step, said.thread)
}

pub fn when_device_is(
    index: &Index,
    worker: DeviceId,
    info: &WorkerInfo,
) -> Vec<(ThreadId, Listed)> {
    let its = index.threads.iter().filter(|(_, it)| it.worker == worker);
    let now = its.map(|(thread, was)| (thread, was, was.clone().on(*thread, Some(info))));
    now.filter(|(_, was, now)| now != *was)
        .map(|(thread, _, now)| (*thread, now))
        .collect()
}

pub fn device_is(step: &mut Step, worker: DeviceId, info: &WorkerInfo) -> Result<()> {
    for (thread, listed) in when_device_is(step.index(), worker, info) {
        put(step, thread, listed)?;
    }
    Ok(())
}

pub fn folders_on(
    view: &View,
    worker: DeviceId,
    mut has: BTreeMap<ThreadId, There>,
) -> Vec<(ThreadId, There)> {
    let copies = view.mine::<State>().listing.copies.on(worker);
    let its = threads_of(view.index(), worker).into_iter().chain(copies);
    its.map(|thread| (thread, has.remove(&thread).unwrap_or_default()))
        .collect()
}

pub fn folders_are(step: &mut Step, worker: DeviceId, its: Vec<(ThreadId, There)>) -> Result<bool> {
    let mut is_pushed = false;
    for (thread, there) in its {
        let index = step.index();
        let listed = index.threads.get(&thread);
        let Some(was) = listed.filter(|its| its.worker == worker) else {
            step.change(move |state: &mut State| {
                state.listing.copies.folder_is(thread, worker, there);
            });
            continue;
        };
        let now = was.clone().with(there, was.status.is_away);
        let now = now.on(thread, index.workers.get(&worker));
        if now != *was {
            let of = |its: &Listed| {
                let there = &its.there;
                let also = there.also_pushed.clone();
                (there.branch.clone(), there.pushed.clone(), also)
            };
            is_pushed |= of(was) != of(&now);
            put(step, thread, now)?;
        }
    }
    Ok(is_pushed)
}

pub fn join(index: &mut Index) {
    let Index {
        threads, workers, ..
    } = index;
    for (thread, listed) in threads {
        listed.has_nothing_new_yet();
        listed.permission = None;
        *listed = listed.clone().on(*thread, workers.get(&listed.worker));
    }
    index.rebuild_thread_order();
}

pub fn is_read(step: &mut Step, thread: ThreadId, upto: u64) -> Result<()> {
    let listed = step.index().threads.get(&thread);
    let mut listed = listed.ok_or(GatewayError::NoThread)?.clone();
    isnt_unread(&mut listed);
    listed.read_at_ms = Some(step.now_ms());
    set(step.tx(), ValueKind::ReadUpto, &thread, Some(&upto))?;
    step.change(move |state: &mut State| {
        state.listing.read.insert(thread, upto);
    });
    isnt_unread_anymore(step, thread)?;
    put(step, thread, listed)
}

pub fn is_seen(step: &mut Step, thread: ThreadId, what: &PanelItem) -> Result<()> {
    let was = step.index().threads.get(&thread);
    let was = was.ok_or(GatewayError::NoThread)?;
    let mut listed = was.clone();
    listed.sees(what);
    if listed == *was {
        return Ok(());
    }
    put(step, thread, listed)
}

pub fn owes_no_read(step: &mut Step, thread: ThreadId) -> Result<()> {
    set(step.tx(), ValueKind::ReadUpto, &thread, None::<&u64>)?;
    step.change(move |state: &mut State| {
        state.listing.read.remove(&thread);
    });
    Ok(())
}

pub(super) fn owed_by<T: Clone>(
    index: &Index,
    on: DeviceId,
    owed: &BTreeMap<ThreadId, T>,
) -> Vec<(ThreadId, T)> {
    let is_there = |thread: &ThreadId| {
        index
            .threads
            .get(thread)
            .is_some_and(|its| its.worker == on)
    };
    let its = owed.iter().filter(|(thread, _)| is_there(thread));
    its.map(|(thread, what)| (*thread, what.clone())).collect()
}

pub fn owed_reads(view: &View, on: DeviceId) -> Vec<(ThreadId, u64)> {
    owed_by(view.index(), on, &view.mine::<State>().listing.read)
}

pub fn forget(step: &mut Step, thread: ThreadId) -> Result<()> {
    store::forget(step.tx(), thread)?;
    owes_no_read(step, thread)?;
    is_settled(step, thread)?;
    changes_nothing(step, thread)?;
    answers::forget_answers(step, thread)?;
    if step.index().starting.contains_key(&thread) {
        waiting_starts::put(step, thread, None)?;
        let messages = vec![];
        step.show(News::HeldMessages { thread, messages });
    }
    step.change(move |state: &mut State| {
        state.listing.automations.remove(&thread);
    });
    step.show(News::ThreadGone { thread });
    thread_order::forget_thread(step, thread)
}

pub fn set_automation(
    step: &mut Step,
    thread: ThreadId,
    automation: ListedAutomation,
) -> Result<()> {
    step.change(move |state: &mut State| {
        state.listing.automations.insert(thread, automation);
    });
    if let Some(mut listed) = step.index().threads.get(&thread).cloned() {
        listed.automation = Some(automation);
        put(step, thread, listed)?;
    }
    Ok(())
}

pub fn forget_automation(step: &mut Step, thread: ThreadId) {
    step.change(move |state: &mut State| {
        state.listing.automations.remove(&thread);
    });
}

pub fn promote_automation(step: &mut Step, thread: ThreadId) -> Result<Option<ListedAutomation>> {
    let current = step
        .index()
        .threads
        .get(&thread)
        .and_then(|its| its.automation)
        .or_else(|| {
            step.mine::<State>()
                .listing
                .automations
                .get(&thread)
                .copied()
        });
    let Some(mut automation) = current else {
        return Ok(None);
    };
    if !automation.promoted {
        automation.promoted = true;
        set_automation(step, thread, automation)?;
    }
    Ok(Some(automation))
}

pub struct Left {
    pub thread: ThreadId,
    pub before: Listed,
    pub now: Option<Listed>,
}

pub fn left(step: &mut Step, thread: ThreadId, by: DeviceId) -> Result<Option<Left>> {
    let Some(before) = step.index().threads.get(&thread).cloned() else {
        return Ok(None);
    };
    let mut copies = step.mine::<State>().listing.copies.of(thread);
    let copy = copies.find(|its| its.worker != by && is_in(step.settings(), its.worker));
    let now = match copy.cloned() {
        Some(copy) => Some(takes_over(step, thread, copy)?),
        None => {
            forget(step, thread)?;
            None
        }
    };
    Ok(Some(Left {
        thread,
        before,
        now,
    }))
}

pub fn forget_device(step: &mut Step, device: DeviceId) -> Result<Vec<Left>> {
    let mut all = vec![];
    for thread in threads_of(step.index(), device) {
        all.extend(left(step, thread, device)?);
    }
    store::forget_deletions(step.tx(), device)?;
    has_no_copies(step, device);
    Ok(all)
}

fn takes_over(step: &mut Step, thread: ThreadId, copy: Listed) -> Result<Listed> {
    let on = copy.worker;
    let said = said(step.index(), &step.mine::<State>().listing, thread, copy);
    let listed = said.listed.clone();
    is_listed(step, &said)?;
    step.change(move |state: &mut State| {
        let copy = state.listing.copies.isnt_there(thread, on);
        answers::is_now_said_by(&mut state.listing, thread, on, copy);
        state.took_over.insert(on);
    });
    Ok(listed)
}

pub fn who_took_over(view: &mut View) -> BTreeSet<DeviceId> {
    std::mem::take(&mut view.mine_mut::<State>().took_over)
}

fn has_no_copies(step: &mut Step, device: DeviceId) {
    step.change(move |state: &mut State| state.listing.copies.went(device));
}

pub fn threads_of(index: &Index, device: DeviceId) -> Vec<ThreadId> {
    let threads = index.threads.iter();
    let its = threads.filter(|(_, listed)| listed.worker == device);
    its.map(|(thread, _)| *thread).collect()
}

pub fn replace_device(step: &mut Step, old: DeviceId, new: DeviceId) -> Result<()> {
    let index = step.index();
    let info = index.workers.get(&new);
    for thread in threads_of(index, old) {
        let was = index.threads[&thread].clone();
        let mut copies = step.mine::<State>().listing.copies.of(thread);
        let copy = copies.find(|copy| copy.worker == new);
        let (mut there, mut seq) = (was.there.clone(), was.summary.seq);
        there.screens.clear();
        if let Some(copy) = copy {
            (there, seq) = (copy.there.clone(), copy.summary.seq);
        }
        let listed = Listed {
            worker: new,
            there,
            ..was
        }
        .is_taken_over(seq);
        put(step, thread, listed.on(thread, info))?;
        step.change(move |state: &mut State| {
            let copy = state.listing.copies.isnt_there(thread, new);
            answers::is_now_said_by(&mut state.listing, thread, new, copy);
        });
    }
    store::hand_over_deletions(step.tx(), old, new)?;
    has_no_copies(step, old);
    step.change(move |state: &mut State| {
        state.took_over.insert(new);
    });
    Ok(())
}

pub fn load(tx: &Tx) -> Result<Listing> {
    let mut automations = BTreeMap::new();
    if let Ok(mut stmt) = tx.prepare(
        "SELECT r.thread_id, r.automation_id, r.id, a.owner_kind, a.owner_id, r.promoted_at_ms
         FROM automation_runs r
         JOIN automations a ON a.id = r.automation_id
         WHERE r.thread_id IS NOT NULL",
    ) && let Ok(mut rows) = stmt.query([])
    {
        while let Ok(Some(row)) = rows.next() {
            let tid = row.get::<_, String>(0).ok().and_then(|s| s.parse().ok());
            let aid = row.get::<_, String>(1).ok().and_then(|s| s.parse().ok());
            let rid = row.get::<_, String>(2).ok().and_then(|s| s.parse().ok());
            let okind = row.get::<_, String>(3).ok();
            let oid = row.get::<_, String>(4).ok();
            let promoted = row.get::<_, Option<i64>>(5).ok().flatten().is_some();
            if let (Some(tid), Some(aid), Some(rid), Some(okind), Some(oid)) =
                (tid, aid, rid, okind, oid)
                && let Some(owner) = ListedAutomation::parse_owner(&okind, &oid)
            {
                automations.insert(
                    tid,
                    ListedAutomation {
                        id: aid,
                        run: rid,
                        owner,
                        promoted,
                    },
                );
            }
        }
    }
    Ok(Listing {
        read: load_all(tx, ValueKind::ReadUpto)?,
        wanted: load_all(tx, ValueKind::Wanted)?,
        changed: load_all(tx, ValueKind::Changed)?,
        automations,
        ..Listing::default()
    })
}
