use super::{Index, Listed, endpoint::endpoint};
use meh_proto::{compat_serde::those_known, id::ThreadId};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeMap};

const THREAD_IS_GONE: &str = "that thread is gone";
const THREAD_ISNT_PINNED: &str = "that thread isn't pinned anymore";
const ANCHOR_IS_GONE: &str = "the thread below that place isn't there anymore";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorderThread {
    pub thread: ThreadId,
    #[serde(default)]
    pub before: Option<ThreadId>,
    #[serde(default)]
    pub pin: bool,
}

endpoint!(ReorderThread: POST "/v2/threads/{thread}/reorder" (thread), Operate => ());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderedSection {
    Pinned,
    Spaces,
}

impl OrderedSection {
    pub const ALL: [Self; 2] = [Self::Pinned, Self::Spaces];

    pub fn of(listed: &Listed) -> Option<Self> {
        match listed.target.space() {
            Some(_) => Some(Self::Spaces),
            None => listed.summary.pinned.then_some(Self::Pinned),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadOrder {
    #[serde(default, deserialize_with = "those_known")]
    pub pinned: Vec<ThreadId>,
    #[serde(default, deserialize_with = "those_known")]
    pub spaces: Vec<ThreadId>,
}

impl ThreadOrder {
    pub fn section(&self, section: OrderedSection) -> &[ThreadId] {
        match section {
            OrderedSection::Pinned => &self.pinned,
            OrderedSection::Spaces => &self.spaces,
        }
    }

    fn section_mut(&mut self, section: OrderedSection) -> &mut Vec<ThreadId> {
        match section {
            OrderedSection::Pinned => &mut self.pinned,
            OrderedSection::Spaces => &mut self.spaces,
        }
    }

    pub fn update_section(&mut self, thread: ThreadId, now_in: Option<OrderedSection>) {
        for section in OrderedSection::ALL {
            let threads = self.section_mut(section);
            if now_in != Some(section) {
                threads.retain(|id| *id != thread);
                continue;
            }
            if threads.is_empty() || threads.contains(&thread) {
                continue;
            }
            match section {
                OrderedSection::Pinned => threads.insert(0, thread),
                OrderedSection::Spaces => threads.push(thread),
            }
        }
    }
}

impl Index {
    pub fn section_of(&self, thread: ThreadId) -> Option<OrderedSection> {
        match self.threads.get(&thread) {
            Some(listed) => OrderedSection::of(listed),
            None => self
                .has_space_with(thread)
                .then_some(OrderedSection::Spaces),
        }
    }

    pub fn has_space_with(&self, thread: ThreadId) -> bool {
        self.spaces.values().any(|its| its.thread_id == thread)
    }

    pub fn threads_in(&self, section: OrderedSection) -> Vec<ThreadId> {
        let order = self.thread_order.iter();
        let placed = order.flat_map(|order| order.section(section)).copied();
        let placed: BTreeMap<_, usize> = placed.zip(0..).collect();
        let listed = self.threads.iter();
        let listed = listed
            .filter(|(_, listed)| OrderedSection::of(listed) == Some(section))
            .map(|(thread, listed)| (*thread, listed.target.space()));
        let spaces = self.spaces.iter();
        let not_begun = spaces
            .filter(|(_, its)| {
                section == OrderedSection::Spaces && !self.threads.contains_key(&its.thread_id)
            })
            .map(|(space, its)| (its.thread_id, Some(*space)));
        let mut threads: Vec<_> = listed.chain(not_begun).collect();
        threads.sort_by_key(|(thread, space)| {
            let place = placed.get(thread);
            let is_last = section == OrderedSection::Spaces && place.is_none();
            (is_last, place, *space, Reverse(*thread))
        });
        threads.into_iter().map(|(thread, _)| thread).collect()
    }

    pub fn rebuild_thread_order(&mut self) {
        for section in OrderedSection::ALL {
            let threads = self.threads_in(section);
            let order = self.thread_order.as_mut();
            let placed = order.map(|order| order.section_mut(section));
            if let Some(placed) = placed.filter(|placed| !placed.is_empty()) {
                *placed = threads;
            }
        }
    }
}

impl ReorderThread {
    pub fn is_pinned_by(&self, index: &Index) -> bool {
        let listed = index.threads.get(&self.thread);
        self.pin && listed.is_some_and(|listed| OrderedSection::of(listed).is_none())
    }

    pub fn order_after(&self, index: &Index) -> Result<ThreadOrder, &'static str> {
        let mut order = index.thread_order.clone().unwrap_or_default();
        let section = match index.section_of(self.thread) {
            Some(section) => section,
            None if !index.threads.contains_key(&self.thread) => return Err(THREAD_IS_GONE),
            None if self.pin => OrderedSection::Pinned,
            None => return Err(THREAD_ISNT_PINNED),
        };
        let before = index.threads_in(section);
        if self.before.is_some_and(|anchor| !before.contains(&anchor)) {
            return Err(ANCHOR_IS_GONE);
        }
        if self.before == Some(self.thread) {
            return Ok(order);
        }
        let mut after = before.clone();
        after.retain(|id| *id != self.thread);
        let at = after.iter().position(|id| Some(*id) == self.before);
        after.insert(at.unwrap_or(after.len()), self.thread);
        if after != before {
            *order.section_mut(section) = after;
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests;
