mod adopting;
mod answering;
mod archiving;
mod by_agents;
mod changing;
mod chunked_reports;
mod delivering;
mod expiring;
mod folders;
mod habitats;
mod in_another_project;
mod panel_updates;
mod reordering;
mod starting_later;
mod state_machine;
mod turned_off;
mod waiting;
mod waits;

use super::{
    Sent, begin_edit, delete_thread, edit_message, leave_edit, mark_unread, read_thread,
    remove_message, send_message, send_or_queue, sending::sends, starts,
};
use crate::{
    Gateway, GatewayError, Result,
    components::threads,
    shared::{
        access::Caller,
        api::{listens, relayed},
    },
    test_harness::{Bench, Laptop, Worker, allow_writes, at_once, hello, joins, summary},
};
use axum::http::HeaderMap;
use futures_core::Stream as _;
use meh_link::{
    api::{
        GatewayRequest, Listed, Report, Scope, StartThread, ThreadCommand, ThreadRequest,
        WorkerInfo,
        file_transfer::FileBundle,
        gateway_rpc,
        threads::{
            AsksAThread as _, BeginEdit, DeleteThread, EditMessage, FollowThread, Held,
            InterruptThread, LeaveEdit, Line, MarkUnread, ReadThread, ReadTrail, RemoveMessage,
            SendMessage, StopThread, StopTrial, There,
        },
    },
    rpc::{RpcError, RpcErrorKind},
    shared::{Profile, Project, Where},
};
use meh_proto::{
    content::Block,
    event::{Archived, Event, EventKind, Live, ModelChoice},
    id::{ChatId, DeviceId, EditId, MessageId, ParcelId, ProfileId, ProjectId, ThreadId},
    profile::{Account, Harness},
    thread::{ActivityLog, Summary, ThreadTarget},
};
use meh_testing::soon;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::LazyLock};
use tokio::{sync::watch, task::JoinHandle};

struct Home {
    bench: Bench,
    gateway: Gateway,
    near: Worker,
    far: Worker,
    laptop: Laptop,
    start: StartThread,
    is_older: bool,
}

static WRITTEN: LazyLock<MessageId> = LazyLock::new(|| MessageId::made_at(4));

fn start_of(thread: ThreadId) -> impl Fn(&GatewayRequest) -> bool {
    move |what| matches!(what, GatewayRequest::Start(gateway_rpc::Start { start, .. }) if start.id == thread)
}

fn message(id: MessageId) -> impl Fn(&GatewayRequest) -> bool {
    move |what| {
        let GatewayRequest::Thread(gateway_rpc::Thread { command, .. }) = what else {
            return false;
        };
        let send = |command: &ThreadCommand| matches!(command, ThreadCommand::Send { id: its, .. } if *its == Some(id));
        matches!(command, ThreadRequest::ThreadCommand(command) if send(command))
    }
}

impl Home {
    fn new() -> Self {
        let bench = Bench::new();
        let gateway = bench.gateway.clone();
        let (near, far) = (Worker::joins(&gateway, 2), Worker::joins(&gateway, 3));
        let laptop = Laptop::joins(&gateway);
        let (project, profile) = (ProjectId::made_at(1), ProfileId::made_at(1));
        let added = bench.edits(|state| {
            let its = Project {
                name: "api".into(),
                remote: Some("https://example.com/api.git".into()),
                ..Project::default()
            };
            state.projects.insert(project, its);
            let account = Account::Subscription {
                email: None,
                plan: None,
                organization: None,
            };
            let its = Profile {
                name: "Codex".into(),
                harness: Harness::Codex,
                account,
                group: None,
            };
            state.profiles.insert(profile, its);
        });
        added.unwrap();
        let start = StartThread {
            id: ThreadId::made_at(1),
            on: Where::Anywhere,
            target: project.into(),
            profile,
            choice: ModelChoice {
                model: "m".into(),
                effort: None,
            },
            content: vec![Block::text("Fix the race")],
            parent: None,
            sender: None,
            artifact: None,
            title: None,
            notes: Default::default(),
            message: Some(MessageId::made_at(1)),
            may_wait: false,
            habitat: None,
            prompt_source: None,
        };
        let home = Self {
            bench,
            gateway,
            near,
            far,
            laptop,
            start,
            is_older: false,
        };
        home.says_hello(&home.near, true);
        home.says_hello(&home.far, false);
        home
    }

    fn project(&self) -> ProjectId {
        self.start.target.project().unwrap()
    }

    fn says_hello(&self, worker: &Worker, has_checkout: bool) {
        let mut info = WorkerInfo {
            online: true,
            ..WorkerInfo::default()
        };
        info.threads.keeps_goals = !self.is_older;
        info.threads.runs_goal_actions = !self.is_older;
        info.threads.pauses_goals = !self.is_older;
        info.threads.starts_in_others = !self.is_older;
        info.threads.sets_parents = !self.is_older;
        info.threads.knows_replies = !self.is_older;
        info.threads.knows_artifact_messages = !self.is_older;
        info.threads.knows_artifact_starts = !self.is_older;
        info.threads.knows_artifact_diagnostics = !self.is_older;
        info.agents.profiles.insert(self.start.profile);
        info.agents.installed = vec![Harness::Codex.name().into()];
        if has_checkout {
            info.projects.has.insert(self.project());
        }
        worker.reports(&self.gateway, hello(info, []));
    }

    fn starts(&self) -> JoinHandle<Result<DeviceId>> {
        let (gateway, start) = (self.gateway.clone(), self.start.clone());
        tokio::spawn(async move { starts(&gateway, None, start, None, None).await })
    }

    fn someone(&self) -> Caller {
        let caller = self.gateway.lets_in(self.laptop.id, &[Scope::Admin]);
        caller.unwrap()
    }

    fn sends(
        &self,
        by: Option<Caller>,
        id: MessageId,
        seen: Option<u64>,
    ) -> JoinHandle<Result<()>> {
        let (gateway, thread) = (self.gateway.clone(), self.start.id);
        let sent = Sent {
            id,
            content: vec![Block::text("Look again")],
            from: None,
            artifact: None,
            asked_by: None,
            seen,
            reply_to: None,
        };
        tokio::spawn(async move {
            let sends = sends(&gateway, by.as_ref(), thread, &sent, None);
            sends.await.map(drop)
        })
    }

    fn removes(&self, message: MessageId) -> JoinHandle<Result<()>> {
        let (gateway, thread) = (self.gateway.clone(), self.start.id);
        let remove = RemoveMessage { thread, message };
        tokio::spawn(remove_message(gateway, self.someone(), remove))
    }

    fn link_drops(&mut self) {
        let gateway = self.gateway.clone();
        gateway.unlink(self.near.id, self.near.link);
        self.near.comes_back(&gateway);
        self.says_hello(&self.near, true);
    }

    fn restarts(&mut self) {
        self.gateway = self.bench.opened_again();
        self.near.comes_back(&self.gateway);
        self.far.comes_back(&self.gateway);
    }

    fn lists(&self) {
        self.lists_as(None);
    }

    fn lists_as(&self, unread: Option<u64>) {
        let mut summary = summary(self.start.profile);
        summary.unread = unread;
        self.says(&self.near, self.start.id, summary);
    }

    fn works(&self) {
        tokio::spawn(self.gateway.clone().works());
    }

    fn is_off(&self) {
        self.gateway.unlink(self.near.id, self.near.link);
    }

    fn its(&self) -> Summary {
        summary(self.start.profile)
    }

    fn has(&self, on: &Worker, threads: &[(ThreadId, Summary)]) {
        let its = threads.iter().cloned();
        let index = self.gateway.index();
        let info = index.workers.get(&on.id);
        let info = info.cloned().unwrap_or_default();
        let its = its.map(|(id, its)| (id, (self.project(), its)));
        on.reports(&self.gateway, hello(info, its.collect::<BTreeMap<_, _>>()));
    }

    fn comes_back_with(&mut self, threads: &[(ThreadId, Summary)]) {
        self.near.comes_back(&self.gateway);
        self.has(&self.near, threads);
    }

    fn writes(&self, seen: Option<u64>) -> impl Future<Output = Result<()>> + Send + use<> {
        let asked = SendMessage {
            thread: self.start.id,
            id: *WRITTEN,
            content: vec![Block::text("Look again")],
            seen,
            reply_to: None,
        };
        send_message(self.gateway.clone(), self.someone(), asked)
    }

    fn deletes(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let asked = DeleteThread {
            thread: self.start.id,
        };
        delete_thread(self.gateway.clone(), self.someone(), asked)
    }

    fn reads(&self, upto: u64) -> Result<()> {
        let thread = self.start.id;
        let read = ReadThread { thread, upto };
        at_once(read_thread(self.gateway.clone(), self.someone(), read))
    }

    fn listed(&self) -> Listed {
        self.gateway.index().threads[&self.start.id].clone()
    }

    fn unread(&self) -> Option<u64> {
        self.listed().summary.unread
    }
}

fn say(id: MessageId, seen: Option<u64>) -> ThreadCommand {
    ThreadCommand::Send {
        id: Some(id),
        content: vec![Block::text("Look again")],
        from: None,
        artifact: None,
        seen,
        saw: Default::default(),
        reply_to: None,
    }
}

fn is_told(told: ThreadCommand) -> impl Fn(&GatewayRequest) -> bool {
    let told = ThreadRequest::from(told);
    move |what| matches!(what, GatewayRequest::Thread(gateway_rpc::Thread { command, .. }) if *command == told)
}

fn is_reading(what: &GatewayRequest) -> bool {
    matches!(what, GatewayRequest::Read(_))
}

fn kind<T: std::fmt::Debug>(refused: Result<T>) -> RpcErrorKind {
    match refused {
        Err(GatewayError::Worker(RpcError { kind, .. })) => kind,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_start_asked_for_again_goes_to_the_same_device_also_after_a_restart() {
    let mut home = Home::new();
    let its = home.start.id;
    let _lost = home.starts();
    home.near.is_asked(start_of(its)).await;

    home.restarts();
    home.says_hello(&home.near, false);
    home.says_hello(&home.far, true);
    let again = home.starts();
    let order = home.near.is_asked(start_of(its)).await;
    home.near.answers(&home.gateway, order, &its);
    assert_eq!(soon(again).await.unwrap().unwrap(), home.near.id);
    assert!(home.far.wasnt_asked(start_of(its)));
}

#[tokio::test]
async fn an_edit_gets_through_a_link_that_drops() {
    let mut home = Home::new();
    home.lists();
    let (message, edit) = (MessageId::made_at(1), EditId::made_at(1));
    let begins = |home: &Home| {
        let asked = BeginEdit {
            thread: home.start.id,
            message,
            edit,
        };
        tokio::spawn(begin_edit(home.gateway.clone(), home.someone(), asked))
    };
    let begin = || is_told(ThreadCommand::BeginEdit { message, edit });
    let beginning = begins(&home);
    home.near.is_asked(begin()).await;
    home.link_drops();
    let order = home.near.is_asked(begin()).await;
    assert!(!beginning.is_finished());
    home.near.answers(&home.gateway, order, &Value::Null);
    soon(beginning).await.unwrap().unwrap();
    home.lists();

    let content = vec![Block::text("better")];
    let asked = EditMessage {
        thread: home.start.id,
        message,
        content: content.clone(),
        edit: Some(edit),
    };
    let sending = tokio::spawn(edit_message(home.gateway.clone(), home.someone(), asked));
    let edits = || {
        is_told(ThreadCommand::Edit {
            message,
            content: content.clone(),
            edit: Some(edit),
        })
    };
    home.near.is_asked(edits()).await;
    home.link_drops();
    let order = home.near.is_asked(edits()).await;
    let why = RpcError::new(RpcErrorKind::Taken, "the agent has it");
    home.near.refuses(&home.gateway, order, why);
    assert_eq!(kind(soon(sending).await.unwrap()), RpcErrorKind::Taken);
}

#[tokio::test]
async fn a_start_its_device_refused_may_go_to_another() {
    let mut home = Home::new();
    let its = home.start.id;
    let starting = home.starts();
    let order = home.near.is_asked(start_of(its)).await;
    let why = "it couldn't be cloned".into();
    home.near.refuses(&home.gateway, order, why);
    assert_eq!(kind(soon(starting).await.unwrap()), RpcErrorKind::Other);

    home.restarts();
    home.says_hello(&home.near, false);
    home.says_hello(&home.far, true);
    let again = home.starts();
    let order = home.far.is_asked(start_of(its)).await;
    home.far.answers(&home.gateway, order, &its);
    assert_eq!(soon(again).await.unwrap().unwrap(), home.far.id);
}

#[tokio::test]
async fn one_refusal_doesnt_free_a_start_that_was_asked_for_twice() {
    let mut home = Home::new();
    let its = home.start.id;
    let first = home.starts();
    let one = home.near.is_asked(start_of(its)).await;
    let second = home.starts();
    let other = home.near.is_asked(start_of(its)).await;
    let why = "it couldn't be cloned".into();
    home.near.refuses(&home.gateway, one, why);
    soon(first).await.unwrap().unwrap_err();

    home.says_hello(&home.near, false);
    home.says_hello(&home.far, true);
    let third = home.starts();
    let last = home.near.is_asked(start_of(its)).await;
    for order in [other, last] {
        home.near.answers(&home.gateway, order, &its);
    }
    soon(second).await.unwrap().unwrap();
    soon(third).await.unwrap().unwrap();
    assert!(home.far.wasnt_asked(start_of(its)));
}

#[tokio::test]
async fn a_start_that_cant_be_saved_isnt_sent() {
    let mut home = Home::new();
    let its = home.start.id;
    let before = home.bench.everything();
    let database = home.bench.refuse_write(1);
    let refused = soon(home.starts()).await.unwrap().unwrap_err();
    assert!(matches!(refused, GatewayError::Store(_)), "{refused}");
    allow_writes(&database);
    assert_eq!(home.bench.everything(), before);
    assert!(home.near.wasnt_asked(start_of(its)));
    assert!(home.far.wasnt_asked(start_of(its)));
}

#[tokio::test]
async fn a_start_that_comes_after_its_thread_was_deleted_is_refused() {
    let mut home = Home::new();
    home.lists();
    home.deletes().await.unwrap();
    for _ in 0..2 {
        let refused = soon(home.starts()).await.unwrap();
        assert_eq!(kind(refused), RpcErrorKind::Gone);
        home.restarts();
        home.says_hello(&home.near, true);
    }
    let its = home.start.id;
    assert!(home.near.wasnt_asked(start_of(its)));
}

#[tokio::test]
async fn what_a_device_says_was_deleted_isnt_started_elsewhere() {
    let mut home = Home::new();
    let its = home.start.id;
    let starting = home.starts();
    let order = home.near.is_asked(start_of(its)).await;
    let why = RpcError::new(RpcErrorKind::Gone, "this thread was deleted");
    home.near.refuses(&home.gateway, order, why);
    soon(starting).await.unwrap().unwrap_err();
    assert_eq!(kind(soon(home.starts()).await.unwrap()), RpcErrorKind::Gone);
}

#[tokio::test]
async fn where_a_start_went_is_known_for_thirty_days() {
    let mut home = Home::new();
    let database = Connection::open(home.bench.database()).unwrap();
    let day = 24 * 60 * 60 * 1000;
    let (old, newer) = (ThreadId::made_at(2), ThreadId::made_at(3));
    for (thread, days) in [(old, 31), (newer, 29)] {
        let at_ms = crate::now_ms() - days * day;
        let held = json!({"on": home.far.id, "at_ms": at_ms});
        let keep = "INSERT INTO kept (kind, id, held) VALUES ('placed', ?1, ?2)";
        let its = [thread.to_string(), held.to_string()];
        database.execute(keep, its).unwrap();
    }
    home.restarts();
    home.says_hello(&home.near, true);
    let its = home.start.id;
    let _starting = home.starts();
    home.near.is_asked(start_of(its)).await;
    let core = home.gateway.core();
    let goes_to = |thread| core.parts.threads.starts.placed_on(thread).unwrap();
    assert_eq!(goes_to(old), None);
    assert_eq!(goes_to(newer), Some(home.far.id));
}

#[tokio::test]
async fn an_agents_message_is_sent_again_as_the_same_when_the_link_drops() {
    let mut home = Home::new();
    home.lists();
    let id = MessageId::made_at(4);
    let sending = home.sends(None, id, None);
    home.near.is_asked(message(id)).await;
    home.link_drops();
    let order = home.near.is_asked(message(id)).await;
    assert!(!sending.is_finished());
    home.near.answers(&home.gateway, order, &());
    soon(sending).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_second_try_waits_for_the_first() {
    let mut home = Home::new();
    home.lists();
    let id = MessageId::made_at(4);
    let first = home.sends(Some(home.someone()), id, None);
    let order = home.near.is_asked(message(id)).await;
    let second = home.sends(Some(home.someone()), id, None);
    meh_testing::comes_to_rest().await;
    assert!(
        home.near
            .wasnt_asked(|what| matches!(what, GatewayRequest::Thread(_)))
    );
    home.near.answers(&home.gateway, order, &());
    soon(first).await.unwrap().unwrap();
    let order = home
        .near
        .is_asked(|what| matches!(what, GatewayRequest::Thread(_)));
    let order = order.await;
    home.near.answers(&home.gateway, order, &());
    soon(second).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_thread_its_device_lost_isnt_taken_for_deleted() {
    let home = Home::new();
    home.lists();
    home.says_hello(&home.near, true);
    let core = home.gateway.core();
    assert!(!core.index.threads.contains_key(&home.start.id));
    assert!(core.parts.threads.starts.placed_on(home.start.id).is_ok());
}

#[tokio::test]
async fn an_open_thread_goes_on_where_another_device_has_it() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    home.has(&home.far, &[(thread, home.its())]);
    let asked = FollowThread {
        thread,
        after: 0,
        turns: None,
        widgets: false,
        widgets_after: None,
    };
    let (_until_out, session) = watch::channel(());
    let its = (home.gateway.clone(), home.someone(), asked);
    let headers = HeaderMap::new();
    let open = listens(its, session, &headers, threads::follow_thread);
    let open = open.await.unwrap();
    home.says_hello(&home.near, true);
    assert_eq!(home.listed().worker, home.far.id);
    let watches = |on| {
        move |what: &GatewayRequest| {
            matches!(what, GatewayRequest::Watch(gateway_rpc::Watch { thread: its, watch })
                if *its == thread && *watch == on)
        }
    };
    home.far.is_asked(watches(true)).await;
    home.far.is_asked(is_reading).await;
    drop(open);
    home.far.is_asked(watches(false)).await;
}

#[tokio::test]
async fn a_second_follower_hears_the_cached_live_status_until_an_event_clears_it() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    let asked = FollowThread {
        thread,
        after: 0,
        turns: None,
        widgets: false,
        widgets_after: None,
    };
    let (_until_out, session) = watch::channel(());
    let headers = HeaderMap::new();
    let first = listens(
        (home.gateway.clone(), home.someone(), asked),
        session.clone(),
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    home.near
        .is_asked(|what| matches!(what, GatewayRequest::Watch(_)))
        .await;
    let read = home.near.is_asked(is_reading).await;
    home.near.answers(&home.gateway, read, &json!([]));

    let live = Live::Thinking {
        summary: Some("Comparing layouts".into()),
    };
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: live.clone(),
        },
    );

    let second = listens(
        (home.gateway.clone(), home.someone(), asked),
        session.clone(),
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    let read = home.near.is_asked(is_reading).await;
    home.near.answers(&home.gateway, read, &json!([]));
    let mut body = second.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("Comparing layouts") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    assert!(seen.contains(r#""type":"caught_up""#), "{seen}");
    let caught = seen.find(r#""type":"caught_up""#).unwrap();
    let thought = seen.find("Comparing layouts").unwrap();
    assert!(caught < thought, "{seen}");

    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking { summary: None },
        },
    );
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Next layout".into()),
            },
        },
    );
    while !seen.contains("Next layout") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    assert!(!seen.contains(r#"{"live":"thinking"}"#), "{seen}");

    home.near.reports(
        &home.gateway,
        Report::Event {
            thread,
            event: Event {
                seq: 1,
                at_ms: 1,
                kind: EventKind::AgentMessage {
                    id: MessageId::made_at(1),
                    content: vec![Block::text("Done.")],
                },
            },
        },
    );
    let third = listens(
        (home.gateway.clone(), home.someone(), asked),
        session,
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    let read = home.near.is_asked(is_reading).await;
    home.near.answers(&home.gateway, read, &json!([]));
    let mut body = third.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains(r#""type":"caught_up""#) {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    assert!(!seen.contains("Comparing layouts"), "{seen}");
    drop(first);
}

#[tokio::test]
async fn catch_up_does_not_resurrect_obsolete_live_status_or_duplicate_current_one() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    let asked = FollowThread {
        thread,
        after: 0,
        turns: None,
        widgets: false,
        widgets_after: None,
    };
    let (_until_out, session) = watch::channel(());
    let headers = HeaderMap::new();
    let first = listens(
        (home.gateway.clone(), home.someone(), asked),
        session.clone(),
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    home.near
        .is_asked(|what| matches!(what, GatewayRequest::Watch(_)))
        .await;
    let read = home.near.is_asked(is_reading).await;

    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Obsolete thought".into()),
            },
        },
    );
    let completion = Event {
        seq: 1,
        at_ms: 1,
        kind: EventKind::AgentMessage {
            id: MessageId::made_at(1),
            content: vec![Block::text("Finished.")],
        },
    };
    home.near.reports(
        &home.gateway,
        Report::Event {
            thread,
            event: completion.clone(),
        },
    );
    home.near.answers(&home.gateway, read, &json!([completion]));
    let read = home.near.is_asked(is_reading).await;
    home.near.answers(&home.gateway, read, &json!([]));
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Fresh thought".into()),
            },
        },
    );

    let mut body = first.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("Fresh thought") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    assert!(!seen.contains("Obsolete thought"), "{seen}");
    assert_eq!(seen.matches("Fresh thought").count(), 1, "{seen}");

    let second = listens(
        (home.gateway.clone(), home.someone(), asked),
        session,
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    let read = home.near.is_asked(is_reading).await;
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Single delivery".into()),
            },
        },
    );
    home.near.answers(&home.gateway, read, &json!([]));
    let mut body = second.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("Single delivery") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("After catch up".into()),
            },
        },
    );
    while !seen.contains("After catch up") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    assert_eq!(seen.matches("Single delivery").count(), 1, "{seen}");
    assert_eq!(seen.matches("After catch up").count(), 1, "{seen}");
}

#[tokio::test]
async fn buffered_live_text_from_before_catch_up_does_not_erase_current_thought() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    let asked = FollowThread {
        thread,
        after: 0,
        turns: None,
        widgets: false,
        widgets_after: None,
    };
    let (_until_out, session) = watch::channel(());
    let headers = HeaderMap::new();
    let open = listens(
        (home.gateway.clone(), home.someone(), asked),
        session,
        &headers,
        threads::follow_thread,
    )
    .await
    .unwrap();
    home.near
        .is_asked(|what| matches!(what, GatewayRequest::Watch(_)))
        .await;
    let read = home.near.is_asked(is_reading).await;

    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Text {
                message: MessageId::made_at(1),
                append: "Old streamed text".into(),
            },
        },
    );
    let completion = Event {
        seq: 1,
        at_ms: 1,
        kind: EventKind::AgentMessage {
            id: MessageId::made_at(1),
            content: vec![Block::text("Old streamed text")],
        },
    };
    home.near.reports(
        &home.gateway,
        Report::Event {
            thread,
            event: completion.clone(),
        },
    );
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Next step thought".into()),
            },
        },
    );
    home.near.answers(&home.gateway, read, &json!([completion]));
    let read = home.near.is_asked(is_reading).await;
    home.near.answers(&home.gateway, read, &json!([]));

    let mut body = open.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("Next step thought") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    home.near.reports(
        &home.gateway,
        Report::Live {
            thread,
            live: Live::Thinking {
                summary: Some("Follow up thought".into()),
            },
        },
    );
    while !seen.contains("Follow up thought") {
        let bytes = soon(std::future::poll_fn(|cx| {
            std::pin::Pin::new(&mut body).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        seen.push_str(&String::from_utf8_lossy(&bytes));
    }
    let caught = seen.find(r#""type":"caught_up""#).unwrap();
    let after = &seen[caught..];
    assert!(!after.contains("Old streamed text"), "{after}");
    assert_eq!(after.matches("Next step thought").count(), 1, "{after}");
    assert_eq!(after.matches("Follow up thought").count(), 1, "{after}");
}

#[tokio::test]
async fn what_you_read_while_its_device_is_off_stays_read_and_it_hears_so() {
    let mut home = Home::new();
    home.lists_as(Some(5));
    home.gateway.unlink(home.near.id, home.near.link);
    assert!(home.bench.refused_at_each_write(|| home.reads(6)) > 1);
    assert_eq!(home.unread(), None);

    home.restarts();
    assert_eq!(home.unread(), None);
    home.lists_as(Some(5));
    assert_eq!(home.unread(), None, "what was read came back");
    home.lists_as(Some(9));
    assert_eq!(home.unread(), Some(9), "it went on after that");

    home.reads(9).unwrap();
    let heard = is_told(ThreadCommand::Read { upto: 9 });
    home.near.is_asked(heard).await;
    home.lists_as(None);
    home.lists_as(Some(8));
    assert_eq!(
        home.unread(),
        Some(8),
        "its device knew, and says otherwise"
    );
}

#[tokio::test]
async fn a_thread_marked_unread_isnt_read_again_by_what_you_read_before() {
    let mut home = Home::new();
    home.lists_as(Some(5));
    home.reads(5).unwrap();
    let thread = home.start.id;
    let asked = MarkUnread { thread };
    let marking = tokio::spawn(mark_unread(home.gateway.clone(), home.someone(), asked));
    let told = home.near.is_asked(is_told(ThreadCommand::Unread)).await;
    home.near.answers(&home.gateway, told, &Value::Null);
    soon(marking).await.unwrap().unwrap();
    home.lists_as(Some(5));
    assert_eq!(home.unread(), Some(5));
}

#[tokio::test]
async fn read_time_survives_offline_workers_restarts_and_takeovers() {
    let mut home = Home::new();
    let thread = home.start.id;
    home.lists_as(Some(5));
    assert_eq!(home.listed().read_at_ms, None);

    home.reads(3).unwrap();
    assert_eq!(home.unread(), Some(5));
    assert_eq!(
        home.listed().read_at_ms,
        None,
        "stale upto leaves it unread"
    );

    home.gateway.unlink(home.near.id, home.near.link);
    home.reads(5).unwrap();
    let first_read = home.listed().read_at_ms.expect("gateway stamped read time");
    assert_eq!(home.unread(), None);

    home.reads(5).unwrap();
    assert_eq!(
        home.listed().read_at_ms,
        Some(first_read),
        "duplicate read leaves read time alone"
    );

    home.restarts();
    assert_eq!(home.listed().read_at_ms, Some(first_read));

    home.near.comes_back(&home.gateway);
    home.lists_as(None);
    assert_eq!(
        home.listed().read_at_ms,
        Some(first_read),
        "worker acknowledgement keeps gateway read time"
    );

    home.gateway.unlink(home.near.id, home.near.link);
    mark_unread(home.gateway.clone(), home.someone(), MarkUnread { thread })
        .await
        .unwrap();
    assert!(home.unread().is_some());
    home.reads(u64::MAX).unwrap();
    let second_read = home.listed().read_at_ms.unwrap();
    assert!(second_read >= first_read);
    home.near.comes_back(&home.gateway);
    home.lists_as(None);
    assert_eq!(
        home.listed().read_at_ms,
        Some(second_read),
        "offline unread-then-read survives reconnect"
    );

    let mut copy = home.listed().summary;
    copy.seq += 1;
    home.has(&home.far, &[(thread, copy)]);
    home.has(&home.near, &[]);
    assert_eq!(home.listed().worker, home.far.id);
    assert_eq!(
        home.listed().read_at_ms,
        Some(second_read),
        "copy taking over keeps gateway read time"
    );
}

#[tokio::test]
async fn a_thread_comes_with_what_its_device_has_of_it() {
    let home = Home::new();
    home.lists();
    let thread = home.start.id;
    let mut info = home.gateway.index().workers[&home.near.id].clone();
    info.threads.line = Some(Line {
        most: 2,
        threads: vec![ThreadId::made_at(9), thread],
    });
    home.near
        .reports(&home.gateway, Report::Info { info: info.clone() });
    let there = There {
        is_stale: true,
        branch: Some("meh/fix-it".into()),
        ..There::default()
    };
    let has = |held, is_stale| There {
        held: Some(held),
        is_stale,
        ..there.clone()
    };
    let there = there.clone();
    home.near
        .reports(&home.gateway, Report::There { thread, there });
    let in_line = Held::Limit { most: 2, ahead: 1 };
    assert_eq!(home.listed().there, has(in_line, true));
    home.lists_as(Some(5));
    assert_eq!(home.listed().there, has(in_line, true));
    home.gateway.unlink(home.near.id, home.near.link);
    assert_eq!(home.listed().there, has(Held::Away, false));
    let again = home.bench.opened_again();
    assert_eq!(again.index().threads[&thread].there, has(Held::Away, false));
}

#[tokio::test]
async fn a_trail_is_there_when_its_device_is_off_and_asked_for_only_when_its_old_or_not_whole() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    let reads = |home: &Home| {
        let (gateway, caller) = (home.gateway.clone(), home.someone());
        tokio::spawn(threads::read_trail(gateway, caller, ReadTrail { thread }))
    };
    let trail = |seq| ActivityLog {
        seq,
        made_by: ActivityLog::MADE_BY,
        answer: Some(format!("answer {seq}")),
        ..ActivityLog::default()
    };
    let asks = |what: &GatewayRequest| matches!(what, GatewayRequest::Trail(_));
    let newer = reads(&home);
    let order = home.near.is_asked(asks).await;
    home.near.answers(&home.gateway, order, &trail(1));
    assert_eq!(newer.await.unwrap().unwrap(), trail(1));
    let leaves = |by: &Worker, trail| {
        let trail = Box::new(trail);
        by.reports(&home.gateway, Report::Trail { thread, trail });
    };
    let left = |by: &Worker, seq| leaves(by, trail(seq));
    leaves(
        &home.near,
        ActivityLog {
            made_by: ActivityLog::MADE_BY - 1,
            ..trail(1)
        },
    );
    let whole = reads(&home);
    let order = home.near.is_asked(asks).await;
    home.near.answers(&home.gateway, order, &trail(1));
    assert_eq!(whole.await.unwrap().unwrap(), trail(1));
    left(&home.near, 1);
    left(&home.far, 7);
    assert_eq!(reads(&home).await.unwrap().unwrap(), trail(1));
    assert!(home.near.wasnt_asked(asks));
    left(&home.near, 0);
    home.gateway.unlink(home.near.id, home.near.link);
    assert_eq!(reads(&home).await.unwrap().unwrap(), trail(1));
}

#[tokio::test]
async fn a_change_that_was_cut_off_goes_again_if_its_safe_and_is_never_said_to_be_undone() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    let asked = StopTrial { thread };
    let stops = asked.command();
    let trying = tokio::spawn(relayed(home.gateway.clone(), home.someone(), asked));
    home.near.is_asked(is_told(stops.clone())).await;
    home.link_drops();
    let order = home.near.is_asked(is_told(stops)).await;
    home.near.answers(&home.gateway, order, &Value::Null);
    soon(trying).await.unwrap().unwrap();

    home.lists();
    let asked = InterruptThread {
        thread,
        messages: vec![MessageId::made_at(1)],
        keeps_what_runs: true,
    };
    let interrupts = asked.clone().command();
    let trying = tokio::spawn(relayed(home.gateway.clone(), home.someone(), asked));
    home.near.is_asked(is_told(interrupts.clone())).await;
    home.link_drops();
    let order = home.near.is_asked(is_told(interrupts)).await;
    home.near.answers(&home.gateway, order, &Value::Null);
    soon(trying).await.unwrap().unwrap();

    home.lists();
    let stop = || is_told(ThreadCommand::Stop);
    let asked = StopThread { thread };
    let stopping = tokio::spawn(relayed(home.gateway.clone(), home.someone(), asked));
    home.near.is_asked(stop()).await;
    home.link_drops();
    let refused = soon(stopping).await.unwrap().unwrap_err();
    assert!(matches!(refused, GatewayError::CutOff(_)), "{refused}");
    assert!(home.near.wasnt_asked(stop()));
}

#[tokio::test]
async fn a_trail_left_while_the_gateway_was_away_is_asked_for_once_its_back() {
    let mut home = Home::new();
    home.lists();
    let thread = home.start.id;
    home.gateway.unlink(home.near.id, home.near.link);
    let mut its = home.its();
    its.seq = 9;
    home.comes_back_with(&[(thread, its)]);
    let asks = |what: &GatewayRequest| matches!(what, GatewayRequest::Trail(_));
    let order = home.near.is_asked(asks).await;
    let trail = ActivityLog {
        seq: 9,
        made_by: ActivityLog::MADE_BY,
        ..ActivityLog::default()
    };
    home.near.answers(&home.gateway, order, &trail);
    let kept = async || {
        let reads = ReadTrail { thread };
        let read = threads::read_trail(home.gateway.clone(), home.someone(), reads);
        read.await.ok()
    };
    home.gateway.unlink(home.near.id, home.near.link);
    meh_testing::until(kept, |kept| *kept == Some(trail.clone())).await;
}

#[tokio::test]
async fn a_trail_nobody_ever_saw_isnt_said_to_be_empty_while_its_device_is_off() {
    let home = Home::new();
    home.lists();
    let thread = home.start.id;
    home.gateway.unlink(home.near.id, home.near.link);
    let read = threads::read_trail(home.gateway.clone(), home.someone(), ReadTrail { thread });
    let refused = soon(read).await.unwrap_err();
    assert!(refused.is_off(), "{refused}");
}

#[tokio::test]
async fn accepted_start_thread_learns_prompt_project_only_for_matching_account_and_real_project() {
    use crate::{Keep, While, base::secrets::SecretId, workflows::threads::start_thread};
    use meh_link::shared::{ChatRoom, PromptSource, SignedIn, ToolOwner};
    use meh_proto::extension::{ExtensionId, Package};

    let mut home = Home::new();
    let project = home.project();
    let chat = ChatId::made_at(77);
    let extension: ExtensionId = "own:acme".parse().unwrap();
    home.gateway
        .keeps("own:acme", Package::new(r#"{"name":"Acme"}"#, "a"));
    home.gateway
        .core()
        .save(While::ItsTheGateway, Keep::ForSure, |step| {
            let secret = SecretId::SignIn {
                whose: ToolOwner::Extension(extension),
            };
            step.secrets().set(&secret, "tok".into(), None)?;
            step.edit(|state| {
                let installation = state.installation("own:acme");
                state.accounts.insert(
                    extension,
                    SignedIn {
                        installation,
                        since_ms: 10,
                        is_over: false,
                    },
                );
                state.chats.insert(chat, ChatRoom::default());
                Ok(())
            })
        })
        .unwrap();
    home.says_hello(&home.near, true);

    let captured = home
        .gateway
        .index()
        .state
        .prompt_source(extension, "org/api".into())
        .expect("captured source");

    let mut refused = home.start.clone();
    refused.id = ThreadId::made_at(100);
    refused.content = vec![];
    refused.prompt_source = Some(captured.clone());
    assert!(
        start_thread(home.gateway.clone(), home.someone(), refused)
            .await
            .is_err()
    );
    assert_eq!(
        home.gateway
            .index()
            .state
            .prompt_project(extension, "org/api"),
        None
    );

    let to_chats_id = ThreadId::made_at(101);
    let mut to_chats = home.start.clone();
    to_chats.id = to_chats_id;
    to_chats.target = chat.into();
    to_chats.prompt_source = Some(captured.clone());
    let mut info = home.gateway.index().workers[&home.near.id].clone();
    info.threads.knows_chats = true;
    home.near
        .reports(&home.gateway, hello(info, BTreeMap::new()));
    let going = tokio::spawn(start_thread(home.gateway.clone(), home.someone(), to_chats));
    let order = home
        .near
        .is_asked(|what| matches!(what, GatewayRequest::Start(_)))
        .await;
    home.near.answers(&home.gateway, order, &to_chats_id);
    soon(going).await.unwrap().unwrap();
    assert_eq!(
        home.gateway
            .index()
            .state
            .prompt_project(extension, "org/api"),
        None
    );

    let stale_id = ThreadId::made_at(102);
    let mut stale_account = home.start.clone();
    stale_account.id = stale_id;
    stale_account.prompt_source = Some(PromptSource {
        account_since_ms: Some(5),
        ..captured.clone()
    });
    let going = tokio::spawn(start_thread(
        home.gateway.clone(),
        home.someone(),
        stale_account,
    ));
    let order = home
        .near
        .is_asked(|what| matches!(what, GatewayRequest::Start(_)))
        .await;
    home.near.answers(&home.gateway, order, &stale_id);
    soon(going).await.unwrap().unwrap();
    assert_eq!(
        home.gateway
            .index()
            .state
            .prompt_project(extension, "org/api"),
        None
    );

    let accepted_id = ThreadId::made_at(103);
    let mut accepted = home.start.clone();
    accepted.id = accepted_id;
    accepted.prompt_source = Some(captured);
    let going = tokio::spawn(start_thread(home.gateway.clone(), home.someone(), accepted));
    let order = home
        .near
        .is_asked(|what| matches!(what, GatewayRequest::Start(_)))
        .await;
    home.near.answers(&home.gateway, order, &accepted_id);
    soon(going).await.unwrap().unwrap();
    assert_eq!(
        home.gateway
            .index()
            .state
            .prompt_project(extension, "org/api"),
        Some(project)
    );

    home.restarts();
    assert_eq!(
        home.gateway
            .index()
            .state
            .prompt_project(extension, "org/api"),
        Some(project)
    );
}
