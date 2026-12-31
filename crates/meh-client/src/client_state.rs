mod cached_index;
mod dispatch;
mod fetched_threads;
mod view_watch;

use crate::{
    actions::{Acts, may_have_arrived},
    answers::{self, Answer, Answers, Writing},
    artifact_store::ArtifactStore,
    compose::{self, Start},
    devices,
    drafts::{self, Arrived, Back, Drafts, Of, Origin, Posted, Returned, Written, Wrote},
    image_cache::{ImageCache, Pictures},
    link::{Link, needs_a_newer_mehd},
    live_sessions::Writers,
    local::LocalStore,
    notifications::History,
    now_ms,
    outbox::{self, Errand, Gone, Outbox, Outcome, Row, To, is_starting},
    pending_changes::{Change, Shown},
    permissions,
    query::{self, LiveQuery, Queries, Query, Told},
    queue::{self, By, Queue, Waiting, Went, is_an_older_gateways},
    settings::Wanted,
    sidebar::{self, Direction, DropAction, DropTarget, Group, Section, Showing},
    tabs::Key,
    thread_commands::ToThread,
    webview_inbound::WebviewCall,
    webview_outbound::Answering,
};
use fetched_threads::Beside;
use meh_link::{
    api::{
        ErrorCode, News, OrderedSection, Scope, StartThread,
        exports::SetExport,
        notifications::{ClearNotifications, ReadNotifications, SeeNotifications},
        panel_unseen::MarkPanelSeen,
        permissions::DeclinePermission,
        read_with,
        thread_order::ReorderThread,
        threads::{AnswerQuestion, GetThread, PinThread, ReadThread, ThreadsFound},
        todos,
        todos::PutOff,
        views::{BeingTried, NoteOpened},
    },
    client::ClientError,
    copy::sentence,
    pairing::DeviceKind,
    placement::shown_to_live_in,
    shared::{PromptSource, State},
};
use meh_proto::{
    artifact::ArtifactMessageOrigin,
    content::words,
    id::{DeviceId, EditId, FileId, MessageId, PermissionId, SpaceId, ThreadId},
    thread::ThreadTarget,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    oneshot,
};
use tracing::Instrument as _;
use view_watch::Waits;

const NEWS_FOLLOWS_WITHIN: Duration = Duration::from_secs(5);
const ASKS_FOR_A_THREAD_AGAIN_AFTER: Duration = Duration::from_secs(5);
const INDEX_KEPT_EVERY: Duration = Duration::from_secs(20);
const LOOKS_AT_WHAT_WAITS_EVERY: Duration = Duration::from_secs(1);

pub use fetched_threads::Brought;

const UNSAVED: &str = "Couldn't save what you're writing";

pub struct Stores {
    pub drafts: Drafts,
    pub outbox: Outbox,
    pub answers: Answers,
    pub queue: Queue,
    pub local: LocalStore,
    pub artifacts: ArtifactStore,
}

impl Stores {
    pub fn open(home: &Path) -> io::Result<Self> {
        Self::open_after(home, |_| Ok(vec![]))
    }

    pub fn open_after(
        home: &Path,
        older: impl FnOnce(&mut Outbox) -> Result<Vec<(Of, String)>, String>,
    ) -> io::Result<Self> {
        let mut outbox = Outbox::open(outbox::folder(home));
        let mut answers = Answers::open(answers::file(home));
        let sent = outbox.origins().chain(answers.origins());
        let sent: Vec<_> = sent.cloned().collect();
        let older = || older(&mut outbox);
        let folder = drafts::folder(home);
        let drafts = Drafts::open(&folder, older, &sent, now_ms());
        let drafts = drafts.unwrap_or_else(|why| Drafts::only_here(&folder, why));
        for back in drafts.came_back() {
            match back {
                Back::Message(message) => outbox.remove(message, now_ms()),
                Back::Answer { .. } => answers.went_back(back),
            }
        }
        Ok(Self {
            drafts,
            outbox,
            answers,
            queue: Queue::open(queue::file(home)),
            local: LocalStore::open(&home.join("cache")),
            artifacts: ArtifactStore::on_disk(
                home.join("cache").join("artifacts"),
                home.join("artifacts"),
            ),
        })
    }

    pub fn memory() -> Self {
        Self {
            drafts: Drafts::memory(),
            outbox: Outbox::memory(),
            answers: Answers::memory(),
            queue: Queue::memory(),
            local: LocalStore::memory(),
            artifacts: ArtifactStore::memory(),
        }
    }
}

pub struct ClientState {
    pub index: Shown,
    pub link: Option<Link>,
    drafts: Drafts,
    outbox: Outbox,
    queue: Queue,
    queries: Queries,
    looks_again_ms: Option<u64>,
    keeps_index_soon: bool,
    local: LocalStore,
    artifacts: ArtifactStore,
    is_online: bool,
    has_the_list: bool,
    is_listening: bool,
    has_heard_from_it: bool,
    is_away: bool,
    heard_ms: u64,
    is_looking: bool,
    happens: UnboundedSender<Happened>,
    unread_again: Vec<u64>,
    answers: Answers,
    has_changed: bool,
    beside: Beside,
    drawings: ImageCache,
    stopping: BTreeSet<ThreadId>,
    acts: Acts,
    gateways: Arc<AtomicU64>,
    writers: Writers,
    waits: Waits,
    news_seq: u64,
    all_news_seq: u64,
    space_news_seq: BTreeMap<SpaceId, u64>,
}

pub struct Happened(What);

enum What {
    ChangeWent(u64, Result<(), ClientError>),
    NoNewsOf(u64),
    Went(MessageId, Outcome),
    OutboxSaved,
    AnswerWent(u64, Result<(), ClientError>),
    Looks,
    Known(Told),
    LooksAgain,
    Draws,
    KeepsIndex,
    Came(ThreadId, Result<ThreadsFound, ClientError>),
    AsksAgain(ThreadId),
    Drawing(String, Result<Vec<u8>, ClientError>),
    Notice(Box<Notice>),
    OpensPage(dispatch::Which, String),
    Acted(dispatch::Acted),
    Unheard(u64, Box<Problem>),
    Different(view_watch::Different),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Ended {
    Done,
    Taken,
    Refused,
}

impl Ended {
    fn of(error: &ClientError) -> Self {
        match error {
            ClientError::Refused {
                code: ErrorCode::Taken,
                ..
            } => Self::Taken,
            _ => Self::Refused,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Notice {
    Problem(Problem),
    NotSent(ThreadId, Problem),
    Answered(Answer),
    NotAnswered(Answer, Problem),
    SettingsAreBack,
    SpacesChanged,
    Drawings(Pictures),
    Opens(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub what: String,
    pub why: String,
    pub again: Option<Change>,
}

impl Problem {
    pub fn once(what: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            why: why.into(),
            again: None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct FilledIn {
    pub thread: ThreadId,
    pub target: ThreadTarget,
    pub start: Start,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    Stays,
    NeverStarted(ThreadTarget),
    GoesBack(MessageId),
}

impl Happened {
    pub fn changes_nothing_shown(&self) -> bool {
        matches!(self.0, What::Known(Told::Asks))
    }
}

impl ClientState {
    pub fn new(stores: Stores) -> (Self, UnboundedReceiver<Happened>) {
        let (happens, happened) = unbounded_channel();
        let Stores {
            drafts,
            mut outbox,
            answers,
            queue,
            local,
            artifacts,
        } = stores;
        let wakes_outbox = happens.clone();
        outbox.set_wake(Box::new(move || {
            let _ = wakes_outbox.send(Happened(What::OutboxSaved));
        }));
        outbox.set_local(local.clone());
        let tells = happens.clone();
        let queries = Queries::on(local.clone(), move |told| {
            let _ = tells.send(Happened(What::Known(told)));
        });
        let drawings = ImageCache::on(local.clone());
        let board = Self {
            index: Shown::default(),
            link: None,
            drafts,
            outbox,
            queue,
            queries,
            looks_again_ms: None,
            keeps_index_soon: false,
            local,
            artifacts,
            is_online: false,
            has_the_list: false,
            is_listening: false,
            has_heard_from_it: false,
            is_away: false,
            heard_ms: 0,
            is_looking: false,
            happens,
            unread_again: vec![],
            answers,
            has_changed: false,
            beside: Beside::default(),
            drawings,
            stopping: BTreeSet::new(),
            acts: Acts::default(),
            gateways: Arc::default(),
            writers: Writers::default(),
            waits: Waits::default(),
            news_seq: 0,
            all_news_seq: 0,
            space_news_seq: BTreeMap::new(),
        };
        (board, happened)
    }

    pub fn gateway_name(&self) -> String {
        let Some(paired) = self.link.as_ref().map(Link::paired) else {
            return "your gateway".into();
        };
        let device = self.index.state.devices.get(&paired.gateway);
        device.map_or_else(|| paired.gateway_name.clone(), |device| device.name.clone())
    }

    pub fn why(&self, error: &ClientError) -> String {
        match error {
            ClientError::Unreachable { .. } | ClientError::Lost => {
                format!("can't reach {}", self.gateway_name())
            }
            ClientError::Refused { code, .. } if code.needs_a_newer_gateway() => {
                needs_a_newer_mehd(&self.gateway_name())
            }
            error => error.to_string(),
        }
    }

    pub fn change(&mut self, wanted: impl Into<Wanted>) {
        self.wants_set(wanted.into(), By::Someone);
    }

    pub fn change_by_itself(&mut self, wanted: impl Into<Wanted>) {
        self.wants_set(wanted.into(), By::Itself);
    }

    pub fn has_an_older_gateway(&self) -> bool {
        self.queue.is_for_an_older_gateway()
    }

    fn wants_set(&mut self, wanted: Wanted, by: By) {
        if self.link.is_none() || !self.queue.takes(by) {
            return;
        }
        if matches!(wanted, Wanted::RemoveExport(_)) {
            self.stops(|_: &SetExport| true);
        }
        let wanted = self.as_someone_saw(wanted);
        self.waits(Change::Settings(wanted), by, None);
    }

    fn waits(&mut self, change: Change, by: By, hears: Option<oneshot::Sender<Ended>>) {
        self.has_changed = true;
        let failed = change.didnt_happen(&self.index);
        let mut waiting = Waiting::new(change.clone(), by, failed, now_ms());
        waiting.shown = self.index.add(change, waiting.at_ms);
        waiting.hears = hears;
        self.queue.add(waiting);
        self.send_what_waits();
    }

    fn as_someone_saw(&mut self, wanted: Wanted) -> Wanted {
        let shown = wanted.clone().seen_in(&self.index.state);
        let theirs = self.index.beneath(|it| wanted.seen_in(&it.state));
        match shown == theirs {
            true => shown,
            false => shown.seen_in(&State::default()),
        }
    }

    fn send_changes(&mut self, link: &Link) {
        let (outbox, answers) = (&self.outbox, &self.answers);
        let waits =
            |thread, before_ms| outbox.is_to_send(thread, before_ms) || answers.is_to_send(thread);
        for (number, change) in self.queue.next(self.is_online, self.has_the_list, waits) {
            if change
                .needs_extension_api()
                .is_some_and(|api| self.index.knows_extensions < api)
            {
                let gateway = self.gateway_name();
                let went = What::ChangeWent(number, Err(ClientError::OlderGateway { gateway }));
                let _ = self.happens.send(Happened(went));
                continue;
            }
            let (asked, happens) = (queue::send(change, link), self.happens.clone());
            let going = async move {
                let went = What::ChangeWent(number, asked.await);
                let _ = happens.send(Happened(went));
            };
            link.spawn(going.in_current_span());
        }
    }

    fn change_went(&mut self, number: u64, answer: Result<(), ClientError>) -> Vec<Notice> {
        let went = self.queue.went(number, answer);
        let said = match went {
            Went::Waits => vec![],
            Went::Done(mut waiting) => {
                waiting.is_heard(Ended::Done);
                if let (Some(shown), Some(link)) = (waiting.shown, &self.link) {
                    let happens = self.happens.clone();
                    link.spawn(async move {
                        tokio::time::sleep(NEWS_FOLLOWS_WITHIN).await;
                        let _ = happens.send(Happened(What::NoNewsOf(shown)));
                    });
                }
                vec![]
            }
            Went::Refused(waiting, error) => self.was_undone(waiting, &error),
        };
        self.send_what_waits();
        said
    }

    fn was_undone(&mut self, mut waiting: Waiting, error: &ClientError) -> Vec<Notice> {
        self.has_changed = true;
        let ended = Ended::of(error);
        waiting.is_heard(ended);
        let Waiting {
            change,
            by,
            failed,
            shown,
            ..
        } = waiting;
        if let Change::Thread(ToThread::StopThread(asked)) = &change {
            self.stopping.remove(&asked.thread);
        }
        if change.is_quiet() {
            self.unread_again.extend(shown);
            return vec![];
        }
        let was_there = shown.is_some_and(|it| self.index.forget(it));
        let is_a_setting = matches!(change, Change::Settings(_));
        let is_told = match &change {
            Change::Settings(_) => by == By::Someone || !is_an_older_gateways(error),
            Change::Thread(ToThread::BeginEdit(_)) => ended != Ended::Taken,
            Change::ReorderThread(_) => true,
            _ => was_there || shown.is_none(),
        };
        let can_work_again = match &change {
            Change::ReorderThread(asked) => self.can_move_again(asked, error),
            _ => true,
        };
        let problem = is_told.then(|| {
            Notice::Problem(Problem {
                what: failed,
                why: self.why(error),
                again: can_work_again.then(|| change.whatever_it_was()),
            })
        });
        let back = is_a_setting.then_some(Notice::SettingsAreBack);
        back.into_iter().chain(problem).collect()
    }

    pub fn tell(&mut self, told: impl Into<ToThread>) {
        self.tells(told.into(), None);
    }

    pub fn tell_and_hear(&mut self, told: ToThread) -> oneshot::Receiver<Ended> {
        let (hears, ended) = oneshot::channel();
        self.tells(told, Some(hears));
        ended
    }

    fn tells(&mut self, told: ToThread, hears: Option<oneshot::Sender<Ended>>) {
        let told = match told {
            ToThread::AnswerQuestion(asked) => {
                self.answer(asked, None);
                return;
            }
            ToThread::InterruptThread(mut asked) => {
                let on_their_way = self.outbox.on_their_way(asked.thread);
                asked.messages.extend(on_their_way);
                asked.into()
            }
            told => told,
        };
        if self.link.is_none() {
            return;
        }
        let thread = told.thread();
        if matches!(&told, ToThread::StopThread(_)) {
            self.stopping.insert(thread);
        }
        if self.outbox.put_away(&told, &self.index, now_ms()) {
            return self.send_what_waits();
        }
        let told = match self.index.threads.get(&thread) {
            Some(listed) => told.seen_in(&listed.summary),
            None => told,
        };
        self.waits(Change::Thread(told), By::Someone, hears);
    }

    pub fn answer(&mut self, asked: AnswerQuestion, typed: Option<Wrote>) -> bool {
        let (thread, question) = (asked.thread, asked.question);
        let gateway = self.link.as_ref().map(|link| link.paired().gateway);
        let Some(gateway) = gateway.filter(|_| !self.answers.is_going(question)) else {
            return false;
        };
        let writing = Writing {
            gateway,
            thread,
            question,
            text: asked.answer,
            origin: typed
                .as_ref()
                .and_then(|typed| self.drafts.typed(typed.of.as_ref()?, &typed.text)),
            typed: typed.map(|typed| typed.text),
        };
        let (origin, now) = (writing.origin.clone(), now_ms());
        self.answers.add(writing, now);
        self.drafts.takes(origin, self.answers.is_kept(), now);
        self.has_changed = true;
        self.send_what_waits();
        true
    }

    pub fn answers(&self) -> &Answers {
        &self.answers
    }

    #[expect(clippy::disallowed_methods, reason = "it's shown already")]
    fn settle_answers(&mut self, link: &Link, not_known: &BTreeSet<ThreadId>) {
        if !self.is_online {
            return;
        }
        let now = now_ms();
        let gateway = link.paired().gateway;
        if self.has_the_list {
            self.answers.tidy(&self.index, not_known, gateway, now);
        }
        for (number, asked) in self.answers.next(gateway, now) {
            let (asked, happens) = (link.set(asked), self.happens.clone());
            let going = async move {
                let went = What::AnswerWent(number, asked.await);
                let _ = happens.send(Happened(went));
            };
            link.spawn(going.in_current_span());
        }
    }

    fn why_not_answered(&self, error: &ClientError) -> String {
        let why = self.why(error);
        match may_have_arrived(error) {
            true => format!("{why}. It may have arrived"),
            false => why,
        }
    }

    fn about_an_answer(&mut self, notice: answers::Notice) -> Notice {
        self.has_changed = true;
        let (answer, why) = match notice {
            answers::Notice::Arrived(answer) => return Notice::Answered(answer),
            answers::Notice::Back(answer, why) => (answer, why),
            answers::Notice::CantGoBack(why) => {
                return Notice::Problem(Problem::once(UNSAVED, why));
            }
        };
        let asked = AnswerQuestion {
            thread: answer.thread,
            question: answer.question,
            answer: answer.text.clone(),
        };
        let change = Change::Thread(asked.into());
        let problem = Problem {
            what: change.didnt_happen(&self.index),
            why,
            again: answer.typed.is_none().then_some(change),
        };
        Notice::NotAnswered(answer, problem)
    }

    pub fn can_operate(&self) -> bool {
        self.this_app()
            .is_none_or(|own| devices::may(&self.index, own, DeviceKind::App, Scope::Operate))
    }

    fn notifications_change(&mut self, change: Change) {
        if self.link.is_some() && self.can_operate() {
            self.waits(change, By::Someone, None);
        }
    }

    pub fn see_notifications(&mut self) {
        self.notifications_change(Change::SeeNotifications(SeeNotifications {}));
    }

    pub fn read_notifications(&mut self, ids: Vec<String>, history: Option<&History>) {
        let listed = || {
            let flags = self.index.notifications.flags.iter();
            let its = flags.filter(|is| ids.contains(&is.id));
            its.map(|is| is.at_ms).max()
        };
        let upto_ms = history.and_then(|all| all.shown_ms(&ids)).or_else(listed);
        let change = ReadNotifications { ids, upto_ms };
        self.notifications_change(Change::ReadNotifications(change));
    }

    pub fn clear_notifications(&mut self, mut ids: Vec<String>) {
        let unread = self.index.notifications.unread.values();
        let threads: BTreeSet<_> = unread.map(|is| is.id.clone()).collect();
        ids.retain(|id| threads.contains(id));
        self.notifications_change(Change::ClearNotifications(ClearNotifications { ids }));
    }

    pub fn note_opened(&mut self, panel: &str) {
        let opened = self.index.panels_opened.as_ref();
        if opened.is_some_and(|opened| opened.first().is_none_or(|newest| newest != panel)) {
            let panel = panel.to_owned();
            self.notifications_change(Change::NoteOpened(NoteOpened { panel }));
        }
    }

    pub fn can_reorder_threads(&self) -> bool {
        self.can_operate() && self.index.thread_order.is_some()
    }

    pub fn can_drag(&self, row: &sidebar::Row) -> bool {
        self.can_operate() && (row.space.is_none() || self.can_reorder_threads())
    }

    pub fn drop_targets(&self, sections: &[Section], thread: ThreadId) -> Vec<DropTarget> {
        if !self.can_operate() {
            return vec![];
        }
        sidebar::drop_targets(sections, thread, self.can_reorder_threads())
    }

    pub fn move_by_one(
        &self,
        showing: &Showing,
        thread: ThreadId,
        direction: Direction,
    ) -> Option<ReorderThread> {
        if !self.can_operate() {
            return None;
        }
        sidebar::move_by_one(&self.index, showing, thread, direction)
    }

    pub fn reorder_thread(&mut self, thread: ThreadId, before: Option<ThreadId>) {
        let listed = self.index.threads.get(&thread);
        let pin = listed.is_some_and(|listed| OrderedSection::of(listed).is_none());
        self.send_reorder(ReorderThread {
            thread,
            before,
            pin,
        });
    }

    pub fn drop_row(
        &mut self,
        showing: &Showing,
        thread: ThreadId,
        group: Group,
        before: Option<ThreadId>,
    ) {
        let sections = sidebar::sections(&self.index, showing, now_ms());
        let targets = self.drop_targets(&sections, thread);
        let target = targets.into_iter().find(|target| target.group == group);
        let Some(target) = target.filter(|target| target.changes_at(before)) else {
            return;
        };
        match target.action {
            DropAction::Move | DropAction::PinAt => self.reorder_thread(thread, before),
            DropAction::Pin => {
                let pinned = sidebar::rows_in(&self.index, showing, OrderedSection::Pinned);
                match pinned.first() {
                    Some(&first) => self.reorder_thread(thread, Some(first)),
                    None => self.pin(thread, true),
                }
            }
            DropAction::Unpin => self.pin(thread, false),
        }
    }

    fn pin(&mut self, thread: ThreadId, pinned: bool) {
        self.tell(PinThread { thread, pinned });
    }

    fn can_move_again(&self, asked: &ReorderThread, error: &ClientError) -> bool {
        let is_certain = matches!(error, ClientError::Refused { code, .. } if code.is_certain());
        !is_certain && asked.order_after(&self.index).is_ok()
    }

    fn send_reorder(&mut self, asked: ReorderThread) {
        let is_new_pin = asked.is_pinned_by(&self.index);
        let Some(order) = &self.index.thread_order else {
            if is_new_pin {
                self.pin(asked.thread, true);
            }
            return;
        };
        let is_there_already = asked.order_after(&self.index).as_ref() == Ok(order);
        if self.link.is_some() && (is_new_pin || !is_there_already) {
            self.waits(Change::ReorderThread(asked), By::Someone, None);
        }
    }

    pub fn put_off(&mut self, what: todos::What) {
        self.notifications_change(Change::PutOff(PutOff { what }));
    }

    pub fn this_app(&self) -> Option<DeviceId> {
        self.link.as_ref().map(|link| link.paired().device)
    }

    pub fn permission(&self, permission: PermissionId) -> Option<permissions::PermissionRow> {
        permissions::row(&self.index, self.this_app(), permission)
    }

    pub fn decline_permission(&mut self, permission: PermissionId) -> bool {
        let row = self.permission(permission);
        let can_decline = row.is_some_and(|row| row.can_decline);
        if can_decline {
            let asked = DeclinePermission { permission };
            let thread = self.index.permissions[&permission].thread;
            let change = Change::DeclinePermission { thread, asked };
            self.waits(change, By::Someone, None);
        }
        can_decline
    }

    pub fn read(&mut self, thread: ThreadId) -> bool {
        if self.link.is_none() || !self.can_operate() || read_with(&self.index, thread).is_empty() {
            return false;
        }
        let Some(listed) = self.index.threads.get(&thread) else {
            return false;
        };
        let upto = listed.summary.unread.unwrap_or(listed.summary.seq);
        self.tell(ReadThread { thread, upto });
        true
    }

    pub fn see(&mut self, thread: ThreadId, key: &Key, tried: Option<&BeingTried>) -> bool {
        if !self.can_operate() {
            return false;
        }
        let listed = self.index.threads.get(&thread);
        let new = listed.and_then(|its| key.new_in(its, tried));
        let is_new = new.is_some();
        if let Some(what) = new {
            self.tell(MarkPanelSeen { thread, what });
        }
        is_new
    }

    pub fn try_again(&mut self, change: Change) {
        match change {
            Change::Settings(wanted) => self.change(wanted),
            Change::Thread(told) => self.tell(told),
            Change::ClearNotifications(its) => self.clear_notifications(its.ids),
            Change::NoteOpened(its) => self.note_opened(&its.panel),
            Change::ReorderThread(asked) => self.send_reorder(asked),
            Change::DeclinePermission { asked, .. } => {
                self.decline_permission(asked.permission);
            }
            change => self.notifications_change(change),
        }
    }

    pub fn recalls(&mut self) {
        let kept = cached_index::get(&self.local).filter(|_| self.heard_ms == 0);
        if let Some((heard_ms, index)) = kept {
            self.heard_ms = heard_ms;
            self.index.beneath(|known| *known = index);
            self.received_settings();
            self.show_unstarted();
            self.queue.shows_again(&mut self.index);
            self.follow_drawings();
        }
    }

    fn received_settings(&mut self) {
        let state = self.index.saved();
        self.queries.chats(state.chat_ids());
        if let Some(link) = &self.link {
            if !self.has_the_list {
                self.outbox.resolve_starts(state, link.paired().gateway);
            }
            link.chats.update(&self.index, self.has_the_list);
        }
    }

    fn follow_drawings(&mut self) {
        let follows = self.drawings.follow(&self.index.drawings);
        if follows.changed {
            self.notice(Notice::Drawings(self.drawings.all()));
        }
        for sum in follows.asks {
            let Some(link) = &self.link else {
                self.drawings.came(&self.index.drawings, &sum, None);
                continue;
            };
            let (asked, happens) = (link.drawing(sum.clone()), self.happens.clone());
            link.spawn(async move {
                let came = What::Drawing(sum, asked.await);
                let _ = happens.send(Happened(came));
            });
        }
    }

    fn keeps_index_soon(&mut self) {
        let Some(link) = self.link.as_ref().filter(|_| !self.keeps_index_soon) else {
            return;
        };
        self.keeps_index_soon = true;
        let happens = self.happens.clone();
        link.spawn(async move {
            tokio::time::sleep(INDEX_KEPT_EVERY).await;
            let _ = happens.send(Happened(What::KeepsIndex));
        });
    }

    fn keeps_index(&mut self) {
        if !std::mem::take(&mut self.keeps_index_soon) {
            return;
        }
        let heard_ms = match self.has_the_list && self.is_listening {
            true => now_ms(),
            false => self.heard_ms,
        };
        let local = &self.local;
        self.index
            .beneath(|index| cached_index::put(local, heard_ms, index));
    }

    pub fn as_of(&self) -> Option<String> {
        self.cut_off_since_ms().map(query::as_of)
    }

    pub fn has_lost_its_gateway(&self) -> bool {
        self.is_away
    }

    pub fn cut_off_since_ms(&self) -> Option<u64> {
        let is_old = self.is_away && self.heard_ms > 0;
        is_old.then_some(self.heard_ms)
    }

    pub fn shows<K: Query>(&self, its: K) -> LiveQuery<K> {
        let shown = self.queries.shows(its);
        self.queries.follows(&self.index);
        shown
    }

    pub fn cached<K: Query>(&self, its: &K) -> Option<Arc<K::Answer>> {
        self.queries.cached(its)
    }

    pub fn brings<K: Query>(&self, its: &K) {
        self.queries.brings(its);
    }

    fn asks_for_whats_shown(&mut self) {
        let link = self.link.clone().filter(|_| self.is_online);
        let (queries, has_the_list) = (&self.queries, self.has_the_list);
        let next = self
            .index
            .beneath(|index| queries.asks(index, has_the_list, link.as_ref(), now_ms()));
        if next.shows_more {
            self.draws();
        }
        if let Some(link) = link {
            next.asks.into_iter().for_each(|asked| link.spawn(asked));
        }
        if let Some(at) = next.again_ms {
            self.looks_again_at(at);
        }
        self.waits_for_whats_shown();
    }

    fn looks_again_at(&mut self, at_ms: u64) {
        if self.looks_again_ms.is_some_and(|had| had <= at_ms) {
            return;
        }
        let Some(link) = &self.link else {
            return;
        };
        self.looks_again_ms = Some(at_ms);
        let happens = self.happens.clone();
        link.spawn(async move {
            let after = at_ms.saturating_sub(now_ms());
            tokio::time::sleep(Duration::from_millis(after)).await;
            let _ = happens.send(Happened(What::LooksAgain));
        });
    }

    fn draws(&self) {
        let _ = self.happens.send(Happened(What::Draws));
    }

    fn why_no_answer(&self, error: &ClientError) -> String {
        match error.is_no_answer() {
            true => self.cant_reach(),
            false => sentence(&self.why(error)),
        }
    }

    pub fn local(&self) -> &LocalStore {
        &self.local
    }

    fn cant_reach(&self) -> String {
        let gateway = self.gateway_name();
        format!("Can't reach {gateway}. They'll show once it's back.")
    }

    pub fn has_no_list_yet(&self) -> Option<String> {
        match self.has_the_list {
            true => None,
            false if self.is_away => Some(self.cant_reach()),
            false => Some(format!("Connecting to {}.", self.gateway_name())),
        }
    }

    pub fn nothing_new(&self) -> String {
        let none = || "Nothing new.".to_owned();
        self.has_no_list_yet().unwrap_or_else(none)
    }

    pub fn forgets_what_it_knew(&mut self) {
        self.keeps_index_soon = false;
        self.local.clear();
        self.queries.moves_to(self.local.clone());
        self.draws_again();
    }

    fn draws_again(&mut self) {
        self.drawings = ImageCache::on(self.local.clone());
        self.notice(Notice::Drawings(self.drawings.all()));
        self.follow_drawings();
    }

    pub fn cant_ask_for_views(&self) -> bool {
        self.has_heard_from_it && crate::views::needs_a_newer_gateway(&self.index)
    }

    pub fn is_up_to_date(&self) -> bool {
        self.is_online && self.has_the_list
    }

    pub fn knows_a_list(&self) -> bool {
        self.heard_ms > 0
    }

    pub fn connects(&mut self, link: Link) {
        self.is_not_there();
        self.leaves_what_its_doing();
        (self.link, self.is_away) = (Some(link), false);
        self.received_settings();
        self.has_heard_from_it = false;
        self.send_what_waits();
    }

    fn is_not_there(&mut self) {
        (self.is_online, self.has_the_list) = (false, false);
        if let Some(link) = &self.link {
            link.chats.update(&self.index, false);
        }
        self.waits_for_whats_shown();
        self.queries.is_cut_off(None);
    }

    fn is_there(&mut self) {
        (self.is_online, self.has_the_list, self.is_away) = (true, false, false);
        self.queries.is_back();
        self.outbox.is_back();
        self.queue.is_back();
        self.answers.is_back();
    }

    pub fn reaches(&mut self) {
        self.is_there();
        if let Some(link) = &self.link {
            link.chats.update(&self.index, false);
        }
        self.send_what_waits();
    }

    pub fn hears(&mut self, news: News) {
        let mut news = news.at_the_door();
        news.projects_to_chats(self.index.saved());
        let is_state = matches!(news, News::State { .. });
        let is_whole = matches!(news, News::All { .. });
        if is_whole {
            self.news_seq += 1;
            self.all_news_seq = self.news_seq;
            self.space_news_seq.clear();
        } else if let News::Space { space, .. } = &news {
            self.news_seq += 1;
            self.space_news_seq.insert(*space, self.news_seq);
        }
        let is_deleted = match news {
            News::ThreadGone { thread }
            | News::NotOnTheList {
                thread,
                listed: None,
            } => Some(thread),
            _ => None,
        };
        if !self.is_online || (is_whole && self.has_the_list) {
            self.is_there();
        }
        self.has_the_list |= is_whole;
        self.is_listening = true;
        self.has_heard_from_it |= is_whole;
        self.heard_ms = now_ms();
        if is_whole {
            for number in std::mem::take(&mut self.unread_again) {
                self.index.forget(number);
            }
        }
        let now = now_ms();
        match &news {
            News::All { index } => {
                for message in index.held_messages.values().flatten() {
                    self.outbox.has_arrived(message.id, now);
                }
            }
            News::HeldMessages { messages, .. } => {
                for message in messages {
                    self.outbox.has_arrived(message.id, now);
                }
            }
            _ => {}
        }
        let beside = &mut self.beside;
        self.index.beneath(|index| {
            beside.hears(index, news);
            if is_state {
                index.resolve_chat_targets();
            }
        });
        if is_whole || is_state {
            self.received_settings();
        }
        self.show_unstarted();
        if is_whole {
            self.queue.shows_again(&mut self.index);
            self.follow_drawings();
        }
        self.stopping.retain(|thread| {
            self.index
                .threads
                .get(thread)
                .is_some_and(|listed| listed.status.is_in_a_turn())
        });
        if let Some(thread) = is_deleted {
            self.drafts.is_deleted(thread);
            self.local.forgets_thread(thread);
        }
        if is_whole || is_deleted.is_some() {
            let threads: BTreeSet<_> = self
                .index
                .beneath(|index| index.threads.keys().copied().collect());
            self.queries.only(&threads);
            if is_whole {
                self.drafts.tidy(|thread| threads.contains(&thread), now);
                self.local.threads_are(threads);
            }
        }
        self.keeps_index_soon();
        self.send_what_waits();
        self.asks_for_whats_shown();
    }

    pub fn has_open(&mut self, threads: BTreeSet<ThreadId>) {
        if self.beside.is_open(threads) {
            self.has_changed = true;
            self.bring_whats_needed();
        }
    }

    pub fn brought(&self, thread: ThreadId) -> Brought<'_> {
        self.beside.brought(&self.index, thread)
    }

    pub fn asks_again_for(&mut self, thread: ThreadId) {
        self.beside.tries_again(thread);
        self.bring_whats_needed();
    }

    fn bring_whats_needed(&mut self) {
        let waits = self.outbox.threads().chain(self.answers.threads());
        let waits = waits.chain(self.queue.threads());
        let (waits, beside) = (waits.collect(), &mut self.beside);
        self.index.beneath(|index| beside.needs(index, waits));
        let Some(link) = self.link.clone().filter(|_| self.is_online) else {
            return;
        };
        for thread in self.beside.asks(&self.index) {
            let (asked, happens) = (
                link.ask(GetThread {
                    thread,
                    knows_spaces: true,
                    knows_chats: true,
                }),
                self.happens.clone(),
            );
            link.spawn(async move {
                let came = What::Came(thread, asked.await);
                let _ = happens.send(Happened(came));
            });
        }
    }

    pub fn stop_listening(&mut self) {
        let was_current = self.has_the_list && self.is_listening;
        self.is_listening = false;
        if was_current {
            self.heard_ms = now_ms();
            self.keeps_index_soon = true;
            self.keeps_index();
        }
    }

    pub fn is_cut_off(&mut self) {
        self.stop_listening();
        self.is_not_there();
        self.is_away = true;
        self.queries.is_cut_off(Some(self.cant_reach()));
        self.keeps_index();
    }

    pub fn was_refused(&mut self) {
        self.is_not_there();
        self.leaves_what_its_doing();
        self.queue.forget_all();
        self.has_changed = true;
    }

    pub fn starts_over(&mut self) {
        self.index.start_over();
        self.received_settings();
        self.heard_ms = 0;
        self.beside.start_over();
        self.queue.forget_all();
        self.forgets_what_it_knew();
        self.stopping.clear();
        self.leaves_what_its_doing();
        self.news_seq += 1;
        self.all_news_seq = self.news_seq;
        self.space_news_seq.clear();
    }

    pub(super) fn space_seq(&self, space: SpaceId) -> u64 {
        self.space_news_seq
            .get(&space)
            .copied()
            .unwrap_or(self.all_news_seq)
    }

    pub(super) fn bump_space_seq(&mut self, space: SpaceId) {
        self.news_seq += 1;
        self.space_news_seq.insert(space, self.news_seq);
    }

    pub fn has_changed(&mut self) -> bool {
        std::mem::take(&mut self.has_changed)
    }

    pub fn forgets(&mut self) {
        self.is_not_there();
        self.link = None;
        self.starts_over();
        self.drafts.forget_all();
        self.outbox.forget_all();
        self.answers.forget_all();
    }

    pub fn swap_stores(&mut self, stores: Stores) {
        self.is_not_there();
        self.leaves_what_its_doing();
        self.link = None;
        self.index.start_over();
        self.received_settings();
        self.beside.start_over();
        self.stopping.clear();
        (self.outbox, self.answers, self.queue) = (stores.outbox, stores.answers, stores.queue);
        self.drafts = stores.drafts;
        (self.local, self.keeps_index_soon) = (stores.local, false);
        let wakes_outbox = self.happens.clone();
        self.outbox.set_wake(Box::new(move || {
            let _ = wakes_outbox.send(Happened(What::OutboxSaved));
        }));
        self.outbox.set_local(self.local.clone());
        (self.is_away, self.heard_ms) = (false, 0);
        self.queries.moves_to(self.local.clone());
        self.draws_again();
    }

    pub fn finish_keeping(&mut self) {
        self.keeps_index();
        self.flush_outbox();
        self.lets_drafts_go();
        self.drafts.flush();
        self.queue.flush();
        self.local.flush();
    }

    pub fn is_online(&self) -> bool {
        self.is_online
    }

    pub fn flush_drafts(&mut self) {
        self.flush_outbox();
        self.lets_drafts_go();
        self.drafts.flush();
    }

    fn flush_outbox(&mut self) {
        let notices = self.outbox.flush();
        if !notices.is_empty() {
            self.has_changed = true;
            for notice in notices {
                self.notice(self.outbox_notice(notice));
            }
        }
    }

    pub fn drafts(&self) -> &Drafts {
        &self.drafts
    }

    pub fn types(&mut self, of: &Of, text: &str) -> bool {
        let is_changed = self.drafts.types(of, text, now_ms());
        self.has_changed |= is_changed;
        self.tells_unsaved_drafts();
        is_changed
    }

    pub fn set_reply_to(&mut self, of: &Of, reply_to: Option<meh_proto::event::ReplyTo>) -> bool {
        self.set_reply_to_with_snapshot(of, reply_to, None)
    }

    pub fn set_artifact_origin(&mut self, of: &Of, origin: Option<ArtifactMessageOrigin>) -> bool {
        let changed = self.drafts.set_artifact_origin(of, origin, now_ms());
        self.has_changed |= changed;
        changed
    }

    pub fn prefill_artifact_message(
        &mut self,
        of: &Of,
        origin: ArtifactMessageOrigin,
        text: &str,
    ) -> bool {
        let changed = self
            .drafts
            .prefill_artifact_message(of, origin, text, now_ms());
        self.has_changed |= changed;
        self.tells_unsaved_drafts();
        changed
    }

    pub fn replace_artifact_message(
        &mut self,
        of: &Of,
        origin: ArtifactMessageOrigin,
        text: &str,
        needs_project: bool,
    ) -> bool {
        let changed =
            self.drafts
                .replace_artifact_message(of, origin, text, needs_project, now_ms());
        self.has_changed |= changed;
        self.tells_unsaved_drafts();
        changed
    }

    pub fn set_reply_to_with_snapshot(
        &mut self,
        of: &Of,
        reply_to: Option<meh_proto::event::ReplyTo>,
        snapshot: Option<Vec<u8>>,
    ) -> bool {
        let is_changed = self
            .drafts
            .set_reply_to_with_snapshot(of, reply_to, snapshot, now_ms());
        self.has_changed |= is_changed;
        self.tells_unsaved_drafts();
        is_changed
    }

    pub fn replace_prompt(
        &mut self,
        text: &str,
        source: Option<PromptSource>,
        needs_project: bool,
    ) -> bool {
        let is_changed = self
            .drafts
            .replace_prompt(text, source, needs_project, now_ms());
        self.has_changed |= is_changed;
        self.tells_unsaved_drafts();
        is_changed
    }

    pub fn clear_prompt_source(&mut self, of: &Of) -> bool {
        let is_changed = self.drafts.clear_prompt_source(of, now_ms());
        self.has_changed |= is_changed;
        self.tells_unsaved_drafts();
        is_changed
    }

    pub fn clear_needs_project(&mut self) -> bool {
        let is_changed = self.drafts.clear_needs_project(now_ms());
        self.has_changed |= is_changed;
        self.tells_unsaved_drafts();
        is_changed
    }

    pub fn puts_back(&mut self, of: &Of, words: &str) {
        self.drafts.puts_words_back(of, words, now_ms());
        self.has_changed = true;
    }

    pub fn attaches(&mut self, of: &Of, file: Arrived) {
        self.drafts.attaches(of, file, now_ms());
        self.has_changed = true;
    }

    pub fn detaches(&mut self, of: &Of, file: FileId) {
        self.has_changed |= self.drafts.detaches(of, file, now_ms());
    }

    fn tells_unsaved_drafts(&mut self) {
        if let Some(error) = self.drafts.couldnt_save() {
            self.notice(Notice::Problem(Problem::once(UNSAVED, error)));
        }
    }

    pub fn has_said(&mut self, said: &Posted) {
        self.has_changed |= self.drafts.has_said(said, now_ms());
    }

    fn lets_drafts_go(&mut self) {
        if !self.drafts.has_left() {
            return;
        }
        let mut needed: BTreeSet<_> = self.outbox.origins_not_kept().collect();
        if !self.answers.is_kept() {
            needed.extend(self.answers.origins().map(Origin::draft));
        }
        self.drafts.lets_go(&needed);
    }

    fn takes_the_draft_of(&mut self, message: MessageId, origin: Option<Origin>) {
        let is_kept = self.outbox.is_kept(message);
        self.drafts.takes(origin, is_kept, now_ms());
    }

    pub fn write(&mut self, thread: ThreadId, written: impl Into<Written>) -> Option<MessageId> {
        let gateway = self.link.as_ref()?.paired().gateway;
        let listed = self.index.threads.get(&thread)?;
        let written = written.into();
        let origin = written.origin.clone();
        let space = listed.target.space().filter(|_| is_starting(listed));
        let (outbox, now) = (&mut self.outbox, now_ms());
        let id = match space {
            Some(space) => outbox.say_in_space(gateway, space, written, &self.index, now)?,
            None => outbox.say(gateway, thread, listed, written, now),
        };
        self.takes_the_draft_of(id, origin);
        if self.stopping.contains(&thread) {
            self.outbox.unqueue(id);
        }
        self.has_changed = true;
        Some(id)
    }

    pub fn write_artifact_message(
        &mut self,
        thread: ThreadId,
        artifact: ArtifactMessageOrigin,
        text: impl Into<String>,
        origin: Option<Origin>,
    ) -> Option<MessageId> {
        let gateway = self.link.as_ref()?.paired().gateway;
        let listed = self.index.threads.get(&thread)?;
        let id =
            self.outbox
                .say_from_artifact(gateway, artifact, thread, listed, text.into(), now_ms());
        self.takes_the_draft_of(id, origin);
        if self.stopping.contains(&thread) {
            self.outbox.unqueue(id);
        }
        self.has_changed = true;
        Some(id)
    }

    pub fn artifacts(&self) -> &ArtifactStore {
        &self.artifacts
    }

    pub fn artifacts_mut(&mut self) -> &mut ArtifactStore {
        &mut self.artifacts
    }

    pub fn start(
        &mut self,
        mut start: StartThread,
        written: impl Into<Written>,
    ) -> Option<MessageId> {
        let gateway = self.link.as_ref()?.paired().gateway;
        let shown = shown_to_live_in(&self.index, &start);
        start.habitat = Some(start.habitat_requirement().resolve(shown));
        self.has_changed = true;
        let written = written.into();
        let origin = written.origin.clone();
        let id = self.outbox.start(gateway, start, written, now_ms());
        self.takes_the_draft_of(id, origin);
        Some(id)
    }

    pub fn waiting(&self) -> usize {
        let gateway = self.link.as_ref().map(|link| link.paired().gateway);
        gateway.map_or(0, |gateway| self.outbox.waiting(gateway))
    }

    pub fn unsent(&self, thread: ThreadId) -> Vec<Row> {
        let gateway = self.gateway_name();
        self.outbox
            .rows(thread, &self.index, &gateway, self.is_online)
    }

    pub fn answering(&self, thread: ThreadId) -> Option<Answering> {
        let gateway = self.gateway_name();
        let waits = (!self.is_online).then(|| format!("Waiting for {gateway}"));
        if let Some(answer) = self.answers.on_its_way(thread) {
            return Some(Answering {
                question: answer.question,
                text: answer.text.clone(),
                waits,
            });
        }
        let held = self.index.held_answers.get(&thread)?.last()?;
        let worker = self.index.threads.get(&thread)?.worker;
        let is_away = !self.index.device(worker).is_online();
        let device = is_away.then(|| self.index.state.device_name(worker));
        Some(Answering {
            question: held.question,
            text: held.answer.clone(),
            waits: waits.or(device.map(|device| format!("Waiting for {device}"))),
        })
    }

    pub fn not_sent(&self) -> BTreeSet<ThreadId> {
        let mut all = self.outbox.not_sent();
        for (thread, messages) in &self.index.held_messages {
            if messages.iter().any(|msg| msg.not_sent.is_some()) {
                all.insert(*thread);
            }
        }
        all
    }

    pub fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    pub fn change_unsent(&mut self, said: &WebviewCall, edit: Option<EditId>) -> Option<Changed> {
        let id = match said {
            WebviewCall::EditMessage { message, .. }
            | WebviewCall::RemoveMessage { message }
            | WebviewCall::BeginEdit { message }
            | WebviewCall::LeaveEdit { message }
            | WebviewCall::SendNow { message }
            | WebviewCall::TakeBack { message } => *message,
            _ => return None,
        };
        let outbox = &mut self.outbox;
        let unsent = outbox.get(id).filter(|_| outbox.holds(id))?;
        let starts_in = match &unsent.to {
            To::NewThread(start) => Some(self.index.state.resolve_target(start.target)),
            To::Thread { .. } | To::Space { .. } | To::ArtifactMessage { .. } => None,
        };
        let thread = unsent.thread();
        let may_be_there = outbox.may_be_in_its_thread(id);
        self.has_changed = true;
        let now = now_ms();
        match said {
            WebviewCall::TakeBack { .. } => {
                let back = starts_in.filter(|_| !outbox.is_going(id));
                return Some(back.map_or(Changed::Stays, |_| Changed::GoesBack(id)));
            }
            WebviewCall::EditMessage { text, .. } => {
                if outbox.is_held(id) {
                    outbox.send_now(id, &self.index, now);
                }
                outbox.reword(id, text, edit, now);
            }
            WebviewCall::BeginEdit { .. } => outbox.begin_edit(id, edit?),
            WebviewCall::LeaveEdit { .. } => outbox.leave_edit(id, edit?),
            WebviewCall::SendNow { .. } => outbox.send_now(id, &self.index, now),
            _ => outbox.remove(id, now),
        }
        if may_be_there
            && matches!(
                said,
                WebviewCall::BeginEdit { .. } | WebviewCall::LeaveEdit { .. }
            )
        {
            let told = said.tells(thread, &[], &[], edit);
            told.into_iter().for_each(|told| self.tell(told));
        }
        self.send_what_waits();
        let is_gone = !self.outbox.holds(id);
        let never_started = starts_in.filter(|_| is_gone);
        Some(never_started.map_or(Changed::Stays, Changed::NeverStarted))
    }

    pub fn has_arrived(&mut self, message: MessageId) {
        self.outbox.has_arrived(message, now_ms());
    }

    pub fn takes_back(&mut self, message: MessageId) -> Option<FilledIn> {
        let unsent = self.outbox.get(message)?;
        let (To::NewThread(start), Some(again)) = (&unsent.to, Start::again(unsent)) else {
            return None;
        };
        let back = FilledIn {
            thread: start.id,
            target: self.index.state.resolve_target(start.target),
            start: again,
            text: words(&unsent.content),
        };
        let content = &unsent.content;
        let pending_files = unsent.pending_files().to_vec();
        let returned = Returned {
            back: Back::Message(message),
            draft: unsent.origin().map(Origin::draft),
        };
        let drafts = &mut self.drafts;
        let put_back = drafts.puts_back_with_files(
            &Of::New,
            &back.text,
            content,
            &pending_files,
            Some(returned),
            now_ms(),
        );
        if let Err(error) = put_back {
            let what = "Couldn't change that message";
            self.notice(Notice::Problem(Problem::once(what, error)));
            return None;
        }
        self.outbox.remove(message, now_ms());
        self.has_changed = true;
        self.send_what_waits();
        Some(back)
    }

    pub fn continues(&mut self, thread: ThreadId) -> Option<FilledIn> {
        let (target, start) = Start::after(&self.index, thread)?;
        let title = &self.index.threads.get(&thread)?.summary.title;
        let mut text = compose::continues(thread, title);
        match self.drafts.text(&Of::New).contains(&text) {
            true => text.clear(),
            false => self.puts_back(&Of::New, &text),
        }
        Some(FilledIn {
            thread,
            target,
            start,
            text,
        })
    }

    fn notice(&self, notice: Notice) {
        let _ = self.happens.send(Happened(What::Notice(Box::new(notice))));
    }

    pub fn send_what_waits(&mut self) {
        self.bring_whats_needed();
        let not_known = self.beside.not_known(&self.index);
        if let Some(link) = self.link.clone().filter(|_| self.is_online) {
            let gateway = link.paired().gateway;
            let now = now_ms();
            let outbox = &mut self.outbox;
            let gone = match self.has_the_list {
                true => self
                    .index
                    .beneath(|index| outbox.tidy(index, &not_known, gateway, now)),
                false => vec![],
            };
            for gone in gone {
                let (what, why) = match gone {
                    Gone::Thread => ("Couldn't send your message", "its thread was deleted"),
                    Gone::Project => ("Couldn't start your thread", "its project was removed"),
                    Gone::Space => ("Couldn't send your message", "its space was deleted"),
                    Gone::Gateway => ("Couldn't send your message", "it was for another gateway"),
                };
                self.notice(Notice::Problem(Problem::once(what, why)));
            }
            let queue = &self.queue;
            let holds_up = |thread, at_ms| queue.holds_up(thread, at_ms);
            for errand in self.outbox.next(&self.index, gateway, now, holds_up) {
                self.send_one(errand, &link);
            }
        }
        if let Some(link) = self.link.clone() {
            self.send_changes(&link);
            self.settle_answers(&link, &not_known);
            self.look_again_soon(&link);
        }
        self.lets_drafts_go();
        self.tells_unsaved_drafts();
        if let Some(error) = self.outbox.couldnt_keep() {
            let what = "Couldn't keep your message on this device";
            self.notice(Notice::Problem(Problem::once(what, error)));
        }
        self.show_unstarted();
    }

    pub fn space_start(&self, thread: ThreadId) -> Option<(SpaceId, Start)> {
        self.outbox.space_start(&self.index, thread)
    }

    pub fn change_space_start(&mut self, space: SpaceId, change: impl FnOnce(&mut Start)) {
        self.outbox.change_space_start(&self.index, space, change);
        self.show_unstarted();
    }

    fn show_unstarted(&mut self) {
        let outbox = &mut self.outbox;
        self.has_changed |= self.index.beneath(|index| outbox.show(index));
    }

    fn send_one(&self, errand: Errand, link: &Link) {
        let (id, happens) = (errand.id, self.happens.clone());
        let mut unsure = Unsure(Some((id, happens)));
        let going = errand.run(link.clone());
        let going = async move { unsure.tell(going.await) };
        link.spawn(going.in_current_span());
    }

    fn look_again_soon(&mut self, link: &Link) {
        let is_waiting =
            self.outbox.is_waiting() || self.queue.is_waiting() || self.answers.is_waiting();
        if self.is_looking || !self.is_online || !is_waiting {
            return;
        }
        self.is_looking = true;
        let happens = self.happens.clone();
        link.spawn(async move {
            tokio::time::sleep(LOOKS_AT_WHAT_WAITS_EVERY).await;
            let _ = happens.send(Happened(What::Looks));
        });
    }

    fn outbox_notice(&self, notice: outbox::Notice) -> Notice {
        match notice {
            outbox::Notice::NotSent(thread, why) => {
                let title = match crate::path(&self.index, thread) {
                    Some((_, title)) => format!("“{title}”"),
                    None => "a thread".to_owned(),
                };
                let what = format!("Couldn't send your message to {title}");
                Notice::NotSent(thread, Problem::once(what, why.why()))
            }
            outbox::Notice::NotChanged(told, why) => {
                let what = Change::Thread(told).didnt_happen(&self.index);
                Notice::Problem(Problem::once(what, why))
            }
        }
    }

    fn went(&mut self, id: MessageId, outcome: Outcome) -> Vec<Notice> {
        let notice = self
            .outbox
            .went(id, outcome, now_ms())
            .map(|notice| self.outbox_notice(notice));
        self.send_what_waits();
        notice.into_iter().collect()
    }

    fn outbox_saved(&mut self) -> Vec<Notice> {
        let (notices, changed) = self.outbox.poll_saved_with_change();
        self.has_changed |= changed || !notices.is_empty();
        let notices: Vec<_> = notices
            .into_iter()
            .map(|notice| self.outbox_notice(notice))
            .collect();
        self.send_what_waits();
        notices
    }

    pub fn happened(&mut self, Happened(what): Happened) -> Vec<Notice> {
        self.has_changed |= matches!(what, What::ChangeWent(..) | What::Went(..));
        match what {
            What::ChangeWent(number, answer) => self.change_went(number, answer),
            What::NoNewsOf(shown) => {
                if self.index.forget(shown) {
                    self.has_changed = true;
                    tracing::warn!("a change was made, but no news of it came");
                }
                vec![]
            }
            What::Went(id, outcome) => self.went(id, outcome),
            What::OutboxSaved => self.outbox_saved(),
            What::AnswerWent(number, answer) => {
                let words = answer
                    .as_ref()
                    .err()
                    .map(|error| self.why_not_answered(error));
                let why = |_: &ClientError| words.unwrap_or_default();
                let drafts = &mut self.drafts;
                let puts_back = |answer: &Answer| {
                    let Some(words) = &answer.typed else {
                        return Ok(());
                    };
                    let of = answer.origin.as_ref().map(|its| its.of.clone());
                    let of = of.unwrap_or(Of::Thread(answer.thread));
                    let returned = Returned {
                        back: answer.back(),
                        draft: answer.origin.as_ref().map(Origin::draft),
                    };
                    drafts.puts_back(&of, words, &[], Some(returned), now_ms())
                };
                let notice = self.answers.went(number, answer, why, puts_back, now_ms());
                self.settled(notice)
            }
            What::Came(thread, answer) => {
                let answer = answer.map(|found| found.threads);
                let beside = &mut self.beside;
                self.index
                    .beneath(|index| beside.came(index, thread, answer));
                self.has_changed = true;
                if let Some(link) = self.link.as_ref().filter(|_| beside.has_failed(thread)) {
                    let happens = self.happens.clone();
                    link.spawn(async move {
                        tokio::time::sleep(ASKS_FOR_A_THREAD_AGAIN_AFTER).await;
                        let _ = happens.send(Happened(What::AsksAgain(thread)));
                    });
                }
                self.send_what_waits();
                vec![]
            }
            What::AsksAgain(thread) => {
                self.asks_again_for(thread);
                vec![]
            }
            What::Known(told) => {
                if let Told::Came(came) = told {
                    let why = came.error().map(|error| self.why_no_answer(error));
                    self.queries.came(*came, why, now_ms());
                    self.has_changed = true;
                }
                self.asks_for_whats_shown();
                vec![]
            }
            What::LooksAgain => {
                (self.looks_again_ms, self.has_changed) = (None, true);
                self.asks_for_whats_shown();
                vec![]
            }
            What::Draws => {
                self.has_changed = true;
                vec![]
            }
            What::Drawing(sum, answer) => {
                let listed = &self.index.drawings;
                let all = self.drawings.came(listed, &sum, answer.ok());
                all.map(Notice::Drawings).into_iter().collect()
            }
            What::KeepsIndex => {
                self.keeps_index();
                vec![]
            }
            What::Notice(notice) => vec![*notice],
            What::OpensPage(which, url) => self.opens_page(&which, url),
            What::Acted(ends) => ends(self),
            What::Different(which) => {
                self.are_different(&which);
                vec![]
            }
            What::Unheard(gateway, problem) => self.is_unheard(gateway, *problem),
            What::Looks => {
                self.is_looking = false;
                self.queue.goes_on();
                self.send_what_waits();
                vec![]
            }
        }
    }

    fn settled(&mut self, notice: Option<answers::Notice>) -> Vec<Notice> {
        let notice = notice.map(|notice| self.about_an_answer(notice));
        self.send_what_waits();
        notice.into_iter().collect()
    }
}

struct Unsure(Option<(MessageId, UnboundedSender<Happened>)>);

impl Unsure {
    fn tell(&mut self, outcome: Outcome) {
        if let Some((id, happens)) = self.0.take() {
            let _ = happens.send(Happened(What::Went(id, outcome)));
        }
    }
}

impl Drop for Unsure {
    fn drop(&mut self) {
        self.tell(Outcome::Unsure);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        link::stub_gateway::Says,
        local::{collections::ThreadAnswers, pack_json},
        sidebar::tests::Bench,
    };
    use base64::{Engine as _, prelude::BASE64_STANDARD};
    use meh_link::{
        api::{HeldAnswer, ScreenRef, There, ThreadOrder, devices::GetLoad, threads::DeleteThread},
        client::Paired,
        keys::DeviceKey,
        shared::Device,
        tls::GatewayCertificate,
    };
    use meh_proto::{
        content::Block,
        id::{DeviceId, QuestionId},
    };
    use serde_json::json;

    const NOBODY_LISTENS: &str = "https://127.0.0.1:9/";

    fn link() -> Link {
        let certificate = GatewayCertificate::generate().unwrap().fingerprint();
        let key = DeviceKey::generate();
        let paired: Paired = serde_json::from_value(json!({
            "device": DeviceId::made_at(1), "gateway": DeviceId::made_at(2),
            "gateway_key": key.public(), "gateway_name": "atlas",
            "addresses": [NOBODY_LISTENS], "certificate": BASE64_STANDARD.encode(certificate),
        }))
        .unwrap();
        Link::new(paired, key, tokio::runtime::Handle::current()).unwrap()
    }

    pub fn board(bench: Bench) -> (ClientState, UnboundedReceiver<Happened>) {
        let (mut board, happened) = ClientState::new(Stores::memory());
        board.index.beneath(|index| *index = bench.index);
        board.link = Some(link());
        (board, happened)
    }

    fn answer(thread: ThreadId, question: QuestionId, answer: &str) -> AnswerQuestion {
        AnswerQuestion {
            thread,
            question,
            answer: answer.to_owned(),
        }
    }

    fn pin(thread: ThreadId) -> PinThread {
        let pinned = true;
        PinThread { thread, pinned }
    }

    #[tokio::test]
    async fn icons_are_asked_for_again_once_what_was_kept_is_cleared() {
        let (mut board, mut happened) = board(Bench::new());
        let sum = meh_link::icons::sum_of(b"one");
        let drawings = [("acme".to_owned(), sum.clone())];
        board.index.beneath(|its| its.drawings = drawings.into());
        board.follow_drawings();
        board.happened(Happened(What::Drawing(sum.clone(), Ok(b"one".to_vec()))));
        assert_eq!(*board.drawings.all()["acme"], *b"one");

        while happened.try_recv().is_ok() {}
        board.forgets_what_it_knew();
        let Happened(What::Notice(told)) = happened.recv().await.unwrap() else {
            panic!("the icons it had are gone first");
        };
        assert!(matches!(*told, Notice::Drawings(all) if all.is_empty()));
        let asked = happened.recv().await.unwrap().0;
        assert!(matches!(asked, What::Drawing(its, _) if its == sum));
    }

    #[tokio::test]
    async fn a_gateway_that_doesnt_know_a_request_is_named_as_too_old() {
        let (board, _) = board(Bench::new());
        let why = |code| {
            let message = "no".into();
            board.why(&ClientError::Refused { code, message })
        };
        let too_old = "atlas needs a newer mehd for this";
        assert_eq!(why(ErrorCode::UnknownRequest), too_old);
        assert_eq!(why(ErrorCode::Refused), "no");
    }

    #[tokio::test]
    async fn drafts_go_with_a_thread_off_the_list_but_stay_when_the_gateway_removes_this_device() {
        let (mut board, _happened) = board(Bench::new());
        let thread = ThreadId::made_at(1);
        board.types(&Of::Thread(thread), "Never mind");
        board.types(&Of::New, "This stays");
        board.hears(News::NotOnTheList {
            thread,
            listed: None,
        });
        let left: Vec<_> = board.drafts().iter().map(|(of, _)| of.clone()).collect();
        assert_eq!(left, [Of::New]);
        board.was_refused();
        let left: Vec<_> = board.drafts().iter().map(|(of, _)| of.clone()).collect();
        assert_eq!(left, [Of::New]);
        board.forgets();
        assert_eq!(board.drafts().iter().count(), 0);
    }

    #[tokio::test]
    async fn continuing_a_thread_names_it_once_above_what_you_typed() {
        let mut bench = Bench::new();
        let thread = bench.thread("Fix the race", |_| {});
        let (mut board, _happened) = board(bench);
        board.types(&Of::New, "And test it");
        let its = board.continues(thread).unwrap();
        let words = format!("Continue “Fix the race”: {}", crate::link_to(thread));
        assert_eq!(its.text, words);
        let both = format!("{words}\n\nAnd test it");
        assert_eq!(board.drafts().text(&Of::New), both);
        assert_eq!(board.continues(thread).unwrap().text, "");
        assert_eq!(board.drafts().text(&Of::New), both);
        assert!(board.continues(ThreadId::made_at(99)).is_none());
    }

    fn refused() -> Result<(), ClientError> {
        let (code, message) = (ErrorCode::Refused, "it can't be pinned".into());
        Err(ClientError::Refused { code, message })
    }

    #[tokio::test]
    async fn an_older_gateway_only_pins_what_is_dropped_on_pinned() {
        let mut bench = Bench::new();
        let [one, two] = ["One", "Two"].map(|title| bench.thread(title, |s| s.pinned = true));
        let recent = bench.thread("Recent", |_| {});
        let (_, space) = bench.space("Launch");
        let (mut board, _happened) = board(bench);
        assert!(!board.can_reorder_threads());
        board.reorder_thread(one, Some(two));
        board.reorder_thread(space, None);
        assert_eq!(board.queue.threads().count(), 0);
        board.reorder_thread(recent, Some(one));
        assert_eq!(board.queue.threads().collect::<Vec<_>>(), [recent]);
        assert!(board.index.threads[&recent].summary.pinned);
        assert_eq!(board.change_went(1, Ok(())), []);

        let order = ThreadOrder::default();
        board.hears(News::ThreadOrder { order });
        assert!(board.can_reorder_threads());
        board.reorder_thread(two, Some(one));
        assert_eq!(board.queue.threads().count(), 0, "it's there already");
        board.reorder_thread(one, Some(two));
        assert_eq!(board.index.thread_order.as_ref().unwrap().pinned.len(), 3);
        let notices = board.change_went(2, refused());
        let [Notice::Problem(problem)] = &notices[..] else {
            panic!("{notices:?}");
        };
        assert_eq!(problem.what, "Couldn't move “One”");
        assert_eq!(problem.again, None, "it'd be refused again");
        assert_eq!(board.index.thread_order, Some(ThreadOrder::default()));
    }

    #[tokio::test]
    async fn a_dropped_row_moves_pins_or_unpins_as_its_section_takes_it() {
        let mut bench = Bench::new();
        let [_, recent] = ["Quiet", "Recent"].map(|title| bench.thread(title, |_| {}));
        let [three, two, one] =
            ["Three", "Two", "One"].map(|title| bench.thread(title, |s| s.pinned = true));
        let (_, space) = bench.space("Launch");
        let (mut board, _happened) = board(bench);
        let order = ThreadOrder::default();
        board.hears(News::ThreadOrder { order });
        let mut showing = Showing::default();
        let mut drops = |showing: &Showing, thread, group, before| {
            let asked = board.queue.threads().count();
            board.drop_row(showing, thread, group, before);
            let pinned = sidebar::rows_in(&board.index, showing, OrderedSection::Pinned);
            (pinned, board.queue.threads().count() - asked)
        };
        let nothing = (vec![one, two, three], 0);
        assert_eq!(drops(&showing, one, Group::Pinned, Some(two)), nothing);
        assert_eq!(drops(&showing, space, Group::Pinned, Some(two)), nothing);
        assert_eq!(drops(&showing, recent, Group::Recent, None), nothing);
        let (pinned, _) = drops(&showing, one, Group::Pinned, None);
        assert_eq!(pinned, [two, three, one]);
        let (pinned, _) = drops(&showing, recent, Group::Pinned, Some(three));
        assert_eq!(pinned, [two, recent, three, one]);
        let (pinned, _) = drops(&showing, two, Group::Recent, None);
        assert_eq!(pinned, [recent, three, one]);
        showing.folded_groups.insert(Group::Pinned);
        let (pinned, _) = drops(&showing, two, Group::Pinned, None);
        assert_eq!(pinned, [two, recent, three, one], "it's on top");
    }

    #[tokio::test]
    async fn an_app_that_may_only_read_moves_and_pins_nothing() {
        let mut bench = Bench::new();
        let [_, one] = ["Two", "One"].map(|title| bench.thread(title, |s| s.pinned = true));
        let recent = bench.thread("Recent", |_| {});
        let (_, space) = bench.space("Launch");
        bench.space("Beside it");
        bench.index.thread_order = Some(ThreadOrder::default());
        let (mut board, _happened) = board(bench);
        let own = board.this_app().unwrap();
        let key = DeviceKey::generate().public();
        let its = Device::new("air".into(), DeviceKind::App, key);
        let showing = Showing::default();
        let mut may = |scopes: &[&str]| {
            let may = Some(scopes.iter().map(|&scope| scope.to_owned()).collect());
            let its = Device { may, ..its.clone() };
            board
                .index
                .beneath(|index| index.state.devices.insert(own, its));
            let sections = sidebar::sections(&board.index, &showing, now_ms());
            let rows = sections.iter().flat_map(|section| &section.rows);
            let is_movable = rows.map(|row| {
                let targets = board.drop_targets(&sections, row.thread);
                assert_eq!(targets.is_empty(), !board.can_drag(row), "{}", row.title);
                board.can_drag(row)
            });
            let is_movable: BTreeSet<_> = is_movable.collect();
            let moves = [one, space].map(|thread| {
                let down = board.move_by_one(&showing, thread, Direction::Down);
                down.is_some()
            });
            board.drop_row(&showing, recent, Group::Pinned, Some(one));
            let is_pinned = board.index.threads[&recent].summary.pinned;
            (is_movable, moves, is_pinned)
        };
        assert_eq!(may(&["read"]), ([false].into(), [false; 2], false));
        assert_eq!(may(&["read", "operate"]), ([true].into(), [true; 2], true));
    }

    #[tokio::test]
    async fn a_move_is_offered_again_only_while_it_can_still_work() {
        let mut bench = Bench::new();
        let [one, two] = ["One", "Two"].map(|title| bench.thread(title, |s| s.pinned = true));
        let (mut board, _happened) = board(bench);
        let order = ThreadOrder::default();
        board.hears(News::ThreadOrder { order });
        let failed = || {
            let (code, message) = (ErrorCode::Failed, "it couldn't be saved".into());
            Err(ClientError::Refused { code, message })
        };
        let again = |notices: Vec<Notice>| match &notices[..] {
            [Notice::Problem(problem)] => problem.again.clone(),
            notices => panic!("{notices:?}"),
        };
        let asked = Change::ReorderThread(ReorderThread {
            thread: one,
            before: Some(two),
            pin: false,
        });
        board.reorder_thread(one, Some(two));
        assert_eq!(again(board.change_went(1, failed())), Some(asked.clone()));
        board.try_again(asked.clone());
        assert_eq!(again(board.change_went(2, refused())), None);

        for (number, gone) in [(3, one), (4, two)] {
            let there = board.index.threads[&gone].clone();
            board.try_again(asked.clone());
            let (thread, mut listed) = (gone, Box::new(there.clone()));
            listed.summary.pinned = false;
            board.hears(News::Thread { thread, listed });
            assert_eq!(again(board.change_went(number, failed())), None);
            assert!(!board.index.threads[&gone].summary.pinned);
            let listed = Box::new(there);
            board.hears(News::Thread { thread, listed });
        }
    }

    #[tokio::test]
    async fn a_move_of_what_another_app_unpinned_never_pins_it() {
        let mut bench = Bench::new();
        let [one, two] = ["One", "Two"].map(|title| bench.thread(title, |s| s.pinned = true));
        let (mut board, _happened) = board(bench);
        let order = ThreadOrder::default();
        board.hears(News::ThreadOrder { order });
        board.reorder_thread(one, Some(two));
        let is_pinned = |board: &ClientState| board.index.threads[&one].summary.pinned;
        let mut listed = Box::new(board.index.threads[&one].clone());
        listed.summary.pinned = false;
        let thread = one;
        board.hears(News::Thread { thread, listed });
        assert!(!is_pinned(&board));
        let notices = board.change_went(1, refused());
        assert!(matches!(notices[..], [Notice::Problem(_)]), "{notices:?}");
        let (thread, before, pin) = (one, Some(two), false);
        board.try_again(Change::ReorderThread(ReorderThread {
            thread,
            before,
            pin,
        }));
        assert!(!is_pinned(&board), "it's the same move again");
        assert_eq!(board.change_went(2, Ok(())), []);

        board.reorder_thread(one, Some(two));
        assert!(is_pinned(&board), "someone dropped it on Pinned");
    }

    fn its_back(board: &mut ClientState) {
        let index = Box::new(board.index.beneath(|index| index.clone()));
        board.hears(News::All { index });
    }

    #[tokio::test]
    async fn a_deleted_threads_copies_stay_until_the_gateway_says_its_gone() {
        let mut bench = Bench::new();
        let thread = bench.thread("Fix the race", |_| {});
        let (mut board, _happened) = board(bench);
        let key = (thread, "its answer".to_owned());
        let kept = |board: &ClientState| board.local().items::<ThreadAnswers>().get(&key).is_some();
        let answer = pack_json(b"1").unwrap();
        board.local().items::<ThreadAnswers>().put(&key, answer);
        board.tell(DeleteThread { thread });
        assert!(!board.index.threads.contains_key(&thread), "it shows");
        its_back(&mut board);
        assert!(!board.index.threads.contains_key(&thread));
        assert!(kept(&board));
        board.hears(News::ThreadGone { thread });
        assert!(!kept(&board));
    }

    #[tokio::test]
    async fn what_the_gateway_refuses_is_put_back_and_can_be_tried_again() {
        let mut bench = Bench::new();
        let thread = bench.thread("Fix the race", |_| {});
        let (mut board, _happened) = board(bench);
        board.tell(pin(thread));
        assert!(board.index.threads[&thread].summary.pinned, "it shows");
        let notices = board.change_went(1, refused());
        assert!(!board.index.threads[&thread].summary.pinned);
        let problem = Problem {
            what: "Couldn't pin “Fix the race”".into(),
            why: "it can't be pinned".into(),
            again: Some(Change::Thread(pin(thread).into())),
        };
        assert_eq!(notices, [Notice::Problem(problem)]);
    }

    #[tokio::test]
    async fn a_message_the_gateway_couldnt_deliver_is_one_that_wasnt_sent() {
        let mut bench = Bench::new();
        let thread = bench.thread("Fix the race", |_| {});
        let (mut board, _happened) = board(bench);
        let id = board.write(thread, vec![Block::text("Go on")]).unwrap();
        let held = |not_sent: Option<&str>| {
            let message = json!({
                "id": id, "thread": thread, "at_ms": 1, "content": [], "not_sent": not_sent,
            });
            serde_json::from_value(json!({
                "news": "held_messages", "thread": thread, "messages": [message],
            }))
            .unwrap()
        };
        board.hears(held(None));
        assert_eq!(board.not_sent(), [].into());
        board.hears(held(Some("it has no model")));
        assert_eq!(board.not_sent(), [thread].into());
    }

    #[tokio::test]
    async fn what_waits_goes_as_soon_as_the_gateway_answers() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |_| {});
        let (mut board, _happened) = board(bench);
        its_back(&mut board);
        board.is_cut_off();
        let message = board.write(thread, vec![Block::text("Go on")]).unwrap();
        board.send_what_waits();
        assert!(!board.outbox().is_going(message), "nobody is there");
        board.reaches();
        assert!(board.outbox().is_going(message), "the list isn't here yet");
        assert_eq!(board.nothing_new(), "Connecting to atlas.");
        its_back(&mut board);
        assert_eq!(board.nothing_new(), "Nothing new.");
    }

    #[tokio::test]
    async fn whats_shown_is_only_asked_for_while_the_gateway_is_there() {
        let says = Arc::<Says>::default();
        says.holds("GetLoad");
        let (mut board, mut happened) = board(Bench::new());
        board.connects(says.link());
        its_back(&mut board);
        board.is_cut_off();
        let device = DeviceId::made_at(1);
        let shown = board.shows(GetLoad {
            device,
            knows_spaces: true,
            knows_chats: true,
        });
        shown.now();
        while let Ok(happened) = happened.try_recv() {
            board.happened(happened);
        }
        meh_testing::comes_to_rest().await;
        assert_eq!(says.asked(), [] as [&str; 0]);
        its_back(&mut board);
        meh_testing::comes_to_rest().await;
        assert_eq!(says.asked(), ["GetLoad"]);
    }

    #[tokio::test]
    async fn what_never_got_there_stays_and_nobody_hears_of_it() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |summary| summary.unread = Some(3));
        let (mut board, mut happened) = board(bench);
        its_back(&mut board);
        assert!(board.read(thread));
        assert!(!board.read(thread), "it's read");
        board.tell(pin(thread));
        assert_eq!(board.happened(happened.recv().await.unwrap()), []);
        its_back(&mut board);
        let summary = &board.index.threads[&thread].summary;
        assert!(summary.pinned && summary.unread.is_none());
    }

    #[tokio::test]
    async fn a_read_thats_refused_stays_until_the_gateway_is_back_and_nobody_hears_of_it() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |summary| summary.unread = Some(3));
        let (mut board, _happened) = board(bench);
        assert!(board.read(thread));
        assert_eq!(board.change_went(1, refused()), []);
        assert_eq!(board.index.threads[&thread].summary.unread, None);
        its_back(&mut board);
        assert!(board.read(thread), "it can go again");
    }

    #[tokio::test]
    async fn whats_seen_while_its_offline_waits_and_nobody_hears_if_its_thread_went() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |_| {});
        let screen = ScreenRef {
            by: "browser".into(),
            id: "a".into(),
        };
        let has_open = There {
            screens: vec![screen.clone()],
            ..There::default()
        };
        let listed = bench.index.threads.remove(&thread).unwrap();
        let listed = listed.with(has_open, false);
        bench.index.threads.insert(thread, listed);
        let (mut board, _happened) = board(bench);
        its_back(&mut board);
        board.is_cut_off();
        let ScreenRef { by, id } = screen;
        let key = Key::Screen { by, id };
        let is_new = |board: &ClientState| {
            let listed = &board.index.threads[&thread];
            key.new_in(listed, None).is_some()
        };
        assert!(is_new(&board) && board.see(thread, &key, None));
        assert!(!is_new(&board) && !board.see(thread, &key, None));
        assert_eq!(board.queue.threads().count(), 1);
        its_back(&mut board);
        assert!(!is_new(&board), "it's still on its way");
        assert_eq!(board.change_went(1, refused()), []);
        assert!(!is_new(&board));
        its_back(&mut board);
        assert!(is_new(&board), "the gateway says so");
        assert!(board.see(thread, &key, None));
        board.hears(News::ThreadGone { thread });
        assert_eq!(board.change_went(2, refused()), []);
        assert!(!board.see(thread, &key, None));
    }

    #[tokio::test]
    async fn an_answer_from_before_it_started_over_changes_nothing() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |summary| summary.unread = Some(3));
        let (mut board, _happened) = board(bench);
        let index = board.index.beneath(|index| index.clone());
        board.read(thread);
        board.starts_over();
        board.index.beneath(|it| *it = index);
        board.tell(pin(thread));
        assert_eq!(board.change_went(1, refused()), []);
        its_back(&mut board);
        assert!(board.index.threads[&thread].summary.pinned);
    }

    #[tokio::test]
    async fn what_the_news_already_showed_isnt_said_to_have_failed() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |_| {});
        let (mut board, _happened) = board(bench);
        board.tell(pin(thread));
        board.index.beneath(|index| {
            index.threads.get_mut(&thread).unwrap().summary.pinned = true;
        });
        assert_eq!(board.change_went(1, refused()), []);
        assert!(board.index.threads[&thread].summary.pinned);
    }

    #[tokio::test]
    async fn an_answer_is_on_its_way_until_the_gateway_has_it() {
        let question = QuestionId::made_at(5);
        let mut bench = Bench::new();
        let thread = bench.thread("a", |summary| summary.question = Some(question));
        let (mut board, mut happened) = board(bench);
        board.has_changed();
        assert!(board.answer(answer(thread, question, "Yes"), None));
        assert!(board.has_changed() && !board.has_changed());
        let waits = |board: &ClientState| board.answering(thread).unwrap().waits;
        assert_eq!(waits(&board).as_deref(), Some("Waiting for atlas"));
        assert!(
            !board.answer(answer(thread, question, "No"), None),
            "one at a time"
        );
        its_back(&mut board);
        assert_eq!(waits(&board), None);
        assert_eq!(board.happened(happened.recv().await.unwrap()), []);
        let asks = board.index.threads[&thread].summary.question;
        assert_eq!(asks, Some(question), "it asks until the agent has it");
        assert!(board.answers().is_going(question));
    }

    #[tokio::test]
    async fn an_answer_the_gateway_holds_is_on_its_way_in_every_app() {
        let question = QuestionId::made_at(5);
        let mut bench = Bench::new();
        let thread = bench.thread("a", |_| {});
        let worker = bench.index.threads[&thread].worker;
        let (mut board, _happened) = board(bench);
        let held = HeldAnswer {
            question,
            answer: "Yes".into(),
            by: DeviceId::made_at(9),
            at_ms: 1,
            is_typed: true,
        };
        let news = |answers| News::HeldAnswers { thread, answers };
        board.hears(news(vec![held]));
        board.index.beneath(|index| {
            index.workers.entry(worker).or_default().online = false;
        });
        let its = board.answering(thread).unwrap();
        assert_eq!((its.question, its.text.as_str()), (question, "Yes"));
        let name = board.index.state.device_name(worker);
        assert_eq!(its.waits, Some(format!("Waiting for {name}")));
        board.hears(news(vec![]));
        assert_eq!(board.answering(thread), None);
    }

    #[tokio::test]
    async fn stop_keeps_earlier_outbox_messages_queued_and_unqueues_what_comes_after() {
        let mut bench = Bench::new();
        let thread = bench.thread("a", |summary| {
            let seq = summary.seq + 1;
            summary
                .apply(&meh_proto::event::Event {
                    seq,
                    at_ms: 1,
                    kind: meh_proto::event::EventKind::TurnStarted,
                })
                .unwrap();
        });
        let (mut board, _happened) = board(bench);
        let before = board.write(thread, vec![Block::text("before")]).unwrap();
        let is_queued = |board: &ClientState, id| {
            board
                .outbox()
                .rows(thread, &board.index, "atlas", true)
                .into_iter()
                .find(|row| row.id == id)
                .unwrap()
                .queued
        };
        assert!(is_queued(&board, before));
        board.tell(meh_link::api::threads::StopThread { thread });
        assert!(is_queued(&board, before), "written before Stop");
        let after = board.write(thread, vec![Block::text("after")]).unwrap();
        assert!(is_queued(&board, before), "still queued");
        assert!(!is_queued(&board, after), "written after Stop");
    }
}
