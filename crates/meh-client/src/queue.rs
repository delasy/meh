use crate::{
    client_state::Ended,
    link::{Asked, Link},
    pending_changes::{Change, Shown},
};
use meh_link::{api::ErrorCode, client::ClientError};
use meh_proto::id::ThreadId;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use storage::Kept;
use tokio::sync::oneshot;

mod storage;
#[cfg(test)]
mod tests;

pub fn file(home: &Path) -> PathBuf {
    home.join("queue.json")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Someone,
    Itself,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    Thread(ThreadId),
    Settings,
    Notifications,
    Panels,
    ThreadOrder,
}

impl Lane {
    fn thread(self) -> Option<ThreadId> {
        match self {
            Self::Thread(thread) => Some(thread),
            Self::Settings | Self::Notifications | Self::Panels | Self::ThreadOrder => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Waiting {
    pub change: Change,
    pub by: By,
    pub failed: String,
    pub at_ms: u64,
    #[serde(skip)]
    pub shown: Option<u64>,
    #[serde(skip)]
    pub hears: Option<oneshot::Sender<Ended>>,
    #[serde(skip)]
    number: u64,
    #[serde(skip)]
    is_going: bool,
    #[serde(skip)]
    is_resting: bool,
    #[serde(skip)]
    may_be_there: bool,
    #[serde(skip)]
    has_waited: bool,
}

impl Waiting {
    pub fn new(change: Change, by: By, failed: String, at_ms: u64) -> Self {
        Self {
            change,
            by,
            failed,
            at_ms,
            shown: None,
            hears: None,
            number: 0,
            is_going: false,
            is_resting: false,
            may_be_there: false,
            has_waited: false,
        }
    }

    fn may_go_again(&self, error: &ClientError) -> bool {
        if self.change.waits() {
            return true;
        }
        let may_be_there = self.may_be_there || matches!(error, ClientError::Lost);
        may_be_there && self.hears.is_none() && self.change.is_safe_twice()
    }

    fn is_unsettled_by(&self, error: &ClientError) -> bool {
        match error {
            ClientError::Lost => true,
            ClientError::Refused {
                code: ErrorCode::Offline | ErrorCode::TooSlow,
                ..
            } => self.change.lanes().contains(&Lane::Settings),
            error => isnt_decided(error),
        }
    }

    pub fn is_heard(&mut self, ended: Ended) {
        if let Some(hears) = self.hears.take() {
            let _ = hears.send(ended);
        }
    }
}

#[derive(Debug)]
pub enum Went {
    Done(Waiting),
    Refused(Waiting, ClientError),
    Waits,
}

pub struct Queue {
    all: Vec<Waiting>,
    last: u64,
    is_older: bool,
    kept: Kept,
}

impl Queue {
    pub fn memory() -> Self {
        Self::with(vec![], Kept::memory())
    }

    pub fn open(file: PathBuf) -> Self {
        let (all, kept) = Kept::open(file);
        Self::with(all, kept)
    }

    fn with(mut all: Vec<Waiting>, kept: Kept) -> Self {
        for (number, waiting) in (1..).zip(&mut all) {
            waiting.number = number;
            (waiting.may_be_there, waiting.has_waited) = (true, true);
        }
        Self {
            last: all.len() as u64,
            all,
            is_older: false,
            kept,
        }
    }

    pub fn add(&mut self, mut waiting: Waiting) {
        self.last += 1;
        waiting.number = self.last;
        let follows_another = self.all.iter().any(|its| {
            its.change.lanes() == waiting.change.lanes() && its.change.is_like(&waiting.change)
        });
        if follows_another {
            waiting.change = waiting.change.whatever_it_was();
        }
        self.all.push(waiting);
        self.keep();
    }

    pub fn is_for_an_older_gateway(&self) -> bool {
        self.is_older
    }

    pub fn takes(&self, by: By) -> bool {
        by == By::Someone || !self.is_older
    }

    pub fn shows_again(&mut self, index: &mut Shown) {
        for waiting in &mut self.all {
            if let Some(shown) = waiting.shown.take() {
                index.forget(shown);
            }
        }
        for waiting in &mut self.all {
            waiting.shown = index.add(waiting.change.clone(), waiting.at_ms);
        }
    }

    pub fn holds_up(&self, thread: ThreadId, at_ms: u64) -> bool {
        self.all.iter().any(|waiting| {
            waiting.change.lanes().contains(&Lane::Thread(thread))
                && waiting.at_ms < at_ms
                && waiting.change.decides_about_messages()
        })
    }

    pub fn next(
        &mut self,
        is_online: bool,
        has_the_list: bool,
        waits_for_messages: impl Fn(ThreadId, u64) -> bool,
    ) -> Vec<(u64, Change)> {
        let mut before = BTreeSet::new();
        let mut going = vec![];
        for waiting in &mut self.all {
            let (waits, lanes) = (waiting.change.waits(), waiting.change.lanes());
            waiting.has_waited |= !is_online;
            let is_its_turn = !waits || before.is_disjoint(&lanes);
            if waits {
                before.extend(&lanes);
            }
            if !is_its_turn || waiting.is_going || waiting.is_resting {
                continue;
            }
            if !is_online && (waits || waiting.may_be_there) {
                continue;
            }
            if !has_the_list && waiting.change.needs_extension_api().is_some() {
                continue;
            }
            let mut threads = lanes.iter().filter_map(|lane| lane.thread());
            if waiting.change.puts_away()
                && threads.any(|thread| waits_for_messages(thread, waiting.at_ms))
            {
                continue;
            }
            let change = waiting.change.clone();
            waiting.is_going = true;
            going.push((
                waiting.number,
                match waiting.has_waited {
                    true => change,
                    false => change.whatever_it_was(),
                },
            ));
        }
        going
    }

    pub fn went(&mut self, number: u64, answer: Result<(), ClientError>) -> Went {
        let mut all = self.all.iter();
        let Some(at) = all.position(|waiting| waiting.number == number) else {
            return Went::Waits;
        };
        let waiting = &mut self.all[at];
        waiting.is_going = false;
        let went = match answer {
            Ok(()) => Went::Done(self.all.remove(at)),
            Err(error) => {
                if waiting.change.lanes().contains(&Lane::Settings) {
                    self.is_older |= is_an_older_gateways(&error);
                }
                if waiting.is_unsettled_by(&error) && waiting.may_go_again(&error) {
                    (waiting.is_resting, waiting.has_waited) = (true, true);
                    waiting.may_be_there |= !matches!(error, ClientError::Unreachable { .. });
                    waiting.is_heard(Ended::Done);
                    return Went::Waits;
                }
                Went::Refused(self.all.remove(at), error)
            }
        };
        self.keep();
        went
    }

    pub fn goes_on(&mut self) {
        for waiting in &mut self.all {
            waiting.is_resting = false;
        }
    }

    pub fn is_back(&mut self) {
        self.goes_on();
        self.is_older = false;
    }

    pub fn is_waiting(&self) -> bool {
        self.all.iter().any(|waiting| !waiting.is_going)
    }

    pub fn threads(&self) -> impl Iterator<Item = ThreadId> {
        self.all
            .iter()
            .flat_map(|waiting| waiting.change.lanes())
            .filter_map(Lane::thread)
    }

    pub fn forget_all(&mut self) {
        self.all.clear();
        self.is_older = false;
        self.keep();
    }

    pub fn flush(&self) {
        self.kept.flush();
    }

    fn keep(&self) {
        let waits = self.all.iter().filter(|waiting| waiting.change.waits());
        self.kept.keep(&waits.collect::<Vec<_>>());
    }
}

#[expect(clippy::disallowed_methods, reason = "it's shown already")]
pub fn send(change: Change, link: &Link) -> Asked<()> {
    match change {
        Change::Thread(told) => told.send(link),
        Change::Settings(wanted) => wanted.send(link),
        Change::SeeNotifications(asked) => link.set(asked),
        Change::ReadNotifications(asked) => link.set(asked),
        Change::ClearNotifications(asked) => link.set(asked),
        Change::PutOff(asked) => link.set(asked),
        Change::NoteOpened(asked) => link.set(asked),
        Change::ReorderThread(asked) => link.set(asked),
        Change::DeclinePermission { asked, .. } => link.set(asked),
    }
}

pub fn isnt_decided(error: &ClientError) -> bool {
    match error {
        ClientError::Unreachable { .. } | ClientError::Moved(_) => true,
        ClientError::Refused { code, .. } => matches!(
            code,
            ErrorCode::Busy
                | ErrorCode::Moving
                | ErrorCode::Moved
                | ErrorCode::SignedOut
                | ErrorCode::NotPaired
                | ErrorCode::Suspended
                | ErrorCode::TooOld
        ),
        _ => false,
    }
}

pub fn is_an_older_gateways(error: &ClientError) -> bool {
    match error {
        ClientError::OlderGateway { .. } => true,
        ClientError::Refused { code, .. } => code.needs_a_newer_gateway(),
        _ => false,
    }
}
