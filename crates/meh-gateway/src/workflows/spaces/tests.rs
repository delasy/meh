use super::{
    briefs::{get_space_brief, put_space_brief},
    creating::create_space,
    deleting::delete_space,
    editing::{set_space_icon, update_space},
    files::{delete_space_file, get_space_files, put_space_file},
    memory::{get_space_memory, put_space_memory},
    messages::send_to_space,
};
use crate::{
    Gateway, GatewayError, Keep, Result, While,
    components::spaces,
    shared::access::Caller,
    test_harness::{self, Bench, Laptop, Worker, at_once, summary},
    workflows::{
        for_agents::{self, AgentGateway},
        index_stream::get_index,
        threads::{
            archive_thread, pin_thread, rename_thread, reorder_thread, searches, suggest_title,
        },
    },
};
use meh_link::{
    api::{
        GatewayRequest, Index, OrderedSection, Report, Scope, SpaceSummary, StartThread,
        ThreadCommand, ThreadRequest, WorkerInfo, WorkerRequest,
        devices::GetIndex,
        gateway_rpc,
        members::{RemoveDevice, ReplaceDevice},
        projects::RemoveProject,
        settings::{Change, Grouped},
        spaces::{
            CreateSpace, DeleteSpace, DeleteSpaceFile, GetSpaceBrief, GetSpaceFiles,
            GetSpaceMemory, PutSpaceBrief, PutSpaceFile, PutSpaceMemory, SendToSpace, SentToSpace,
            SetSpaceIcon, SpaceChange, SpaceIconOverride, SpaceInputs, SpaceMemory,
            SpaceMemorySnapshot, UpdateSpace,
        },
        thread_order::ReorderThread,
        threads::{ArchiveThread, PinThread, RenameThread, SearchThreads, SuggestTitle},
        worker_commands::{DeleteSpaceFolder, WorkerCommand},
        worker_rpc,
    },
    pairing::Bytes,
    rpc::{RpcError, RpcErrorKind},
    search::Results,
    shared::{Profile, Project, ProjectIconOverride, Where},
};
use meh_proto::{
    content::Block,
    event::{Archived, ModelChoice},
    id::{DeviceId, MessageId, ProfileId, ProjectId, SpaceId, ThreadId},
    profile::{Account, Harness},
    thread::{Summary, ThreadTarget},
};
use meh_testing::{PatchSummary as _, soon};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use tokio::task::JoinHandle;

const RED_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#dc281e"/></svg>"##;
const BLUE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#1e64dc"/></svg>"##;

struct Office {
    bench: Bench,
    gateway: Gateway,
    near: Worker,
    far: Worker,
    laptop: Laptop,
    space: SpaceId,
    api: ProjectId,
    profile: ProfileId,
}

fn message_id(at: u64) -> MessageId {
    format!("{at:026}").parse().unwrap()
}

fn is_command(is: impl Fn(&WorkerCommand) -> bool) -> impl Fn(&GatewayRequest) -> bool {
    move |what| matches!(what, GatewayRequest::Worker(gateway_rpc::Worker { command }) if is(command))
}

fn makes_folder(what: &GatewayRequest) -> bool {
    is_command(|command| matches!(command, WorkerCommand::CreateSpaceFolder(_)))(what)
}

fn deletes_folder(space: SpaceId) -> impl Fn(&GatewayRequest) -> bool {
    is_command(
        move |command| matches!(command, WorkerCommand::DeleteSpaceFolder(DeleteSpaceFolder { space: its }) if *its == space),
    )
}

fn starts_space(what: &GatewayRequest) -> bool {
    matches!(what, GatewayRequest::StartSpace(_))
}

fn told(thread: ThreadId, is: impl Fn(&ThreadCommand) -> bool) -> impl Fn(&GatewayRequest) -> bool {
    move |what| {
        let GatewayRequest::Thread(its) = what else {
            return false;
        };
        its.thread == thread
            && matches!(&its.command, ThreadRequest::ThreadCommand(command) if is(command))
    }
}

fn is_sent(id: MessageId) -> impl Fn(&ThreadCommand) -> bool {
    move |command| matches!(command, ThreadCommand::Send { id: its, .. } if *its == Some(id))
}

fn why<T: std::fmt::Debug>(refused: Result<T>) -> (RpcErrorKind, String) {
    match refused {
        Err(GatewayError::Worker(RpcError { kind, words })) => (kind, words),
        other => panic!("{other:?}"),
    }
}

fn snapshot(text: &str) -> SpaceMemorySnapshot {
    SpaceMemorySnapshot {
        text: text.into(),
        content_hash: meh_link::icons::sum_of(text.as_bytes()),
        oversized: false,
        observed_at_ms: 7,
    }
}

impl Office {
    fn new() -> Self {
        let bench = Bench::new();
        let gateway = bench.gateway.clone();
        let (near, far) = (Worker::joins(&gateway, 2), Worker::joins(&gateway, 3));
        let laptop = Laptop::joins(&gateway);
        let (api, profile) = (ProjectId::made_at(1), ProfileId::made_at(1));
        let added = bench.edits(|state| {
            let its = Project {
                name: "api".into(),
                remote: Some("https://example.com/api.git".into()),
                ..Project::default()
            };
            state.projects.insert(api, its);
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
        let office = Self {
            bench,
            gateway,
            near,
            far,
            laptop,
            space: SpaceId::made_at(1),
            api,
            profile,
        };
        office.says_hello(&office.near, &[]);
        office.says_hello(&office.far, &[]);
        office
    }

    fn info(&self, folders: &[SpaceId]) -> WorkerInfo {
        let mut info = WorkerInfo {
            online: true,
            ..WorkerInfo::default()
        };
        info.threads.hears_once = true;
        info.threads.sets_parents = true;
        info.threads.starts_in_others = true;
        info.threads.tells_of_each = true;
        info.agents.profiles.insert(self.profile);
        info.agents.installed = vec![Harness::Codex.name().into()];
        info.spaces.is_supported = true;
        info.spaces.folders = folders.iter().copied().collect();
        info
    }

    fn hello(info: WorkerInfo, threads: &[(ThreadId, ThreadTarget, Summary)]) -> Report {
        let mut report = test_harness::hello(info, []);
        if let Report::Hello { threads: there, .. } = &mut report {
            let threads = threads.iter().cloned();
            there.extend(threads.map(|(id, on, its)| (id, (on, its))));
        }
        report
    }

    fn says_hello(&self, worker: &Worker, folders: &[SpaceId]) {
        worker.reports(&self.gateway, Self::hello(self.info(folders), &[]));
    }

    fn someone(&self) -> Caller {
        self.gateway
            .lets_in(self.laptop.id, &[Scope::Admin])
            .unwrap()
    }

    fn asked(&self) -> CreateSpace {
        CreateSpace {
            id: self.space,
            name: " Launch ".into(),
            owner_device_id: self.near.id,
            group: None,
            linked_projects: [self.api].into(),
            icon: None,
            brief: Some("Ship it".into()),
        }
    }

    fn creates(&self, asked: CreateSpace) -> JoinHandle<Result<SpaceSummary>> {
        tokio::spawn(create_space(self.gateway.clone(), self.someone(), asked))
    }

    async fn with_a_space() -> Self {
        let mut office = Self::new();
        let creating = office.creates(office.asked());
        let order = office.near.is_asked(makes_folder).await;
        office.near.answers(&office.gateway, order, &());
        soon(creating).await.unwrap().unwrap();
        office.says_hello(&office.near, &[office.space]);
        office
    }

    async fn makes_another(&mut self, number: u64) -> ThreadId {
        self.space = SpaceId::made_at(number);
        let creating = self.creates(self.asked());
        let order = self.near.is_asked(makes_folder).await;
        self.near.answers(&self.gateway, order, &());
        soon(creating).await.unwrap().unwrap().thread_id
    }

    fn moves(&self, thread: ThreadId, before: Option<ThreadId>) -> Result<()> {
        let pin = false;
        let asked = ReorderThread {
            thread,
            before,
            pin,
        };
        at_once(reorder_thread(self.gateway.clone(), self.someone(), asked))
    }

    async fn with_a_space_that_began() -> Self {
        let office = Self::with_a_space().await;
        office.lists_space(|_| {});
        office
    }

    fn is(&self) -> SpaceSummary {
        self.gateway.index().spaces[&self.space].clone()
    }

    fn lists(&self, on: &Worker, thread: ThreadId, target: ThreadTarget, its: Summary) {
        let summary = Box::new(its);
        let report = Report::Thread {
            thread,
            target,
            summary,
        };
        on.reports(&self.gateway, report);
    }

    fn lists_space(&self, change: impl FnOnce(&mut Summary)) {
        let mut its = summary(self.profile);
        its.seq = self
            .gateway
            .index()
            .threads
            .get(&self.is().thread_id)
            .map_or(1, |its| its.summary.seq + 1);
        change(&mut its);
        self.lists(&self.near, self.is().thread_id, self.space.into(), its);
    }

    fn has_a_child(&self) -> ThreadId {
        let child = ThreadId::made_at(50);
        let mut its = summary(self.profile);
        its.parent = Some(self.is().thread_id);
        self.lists(&self.far, child, self.api.into(), its);
        child
    }

    fn message(&self, at: u64) -> SendToSpace {
        SendToSpace {
            space: self.space,
            id: message_id(at),
            content: vec![Block::text("Plan the launch")],
            profile: Some(self.profile),
            choice: Some(ModelChoice {
                model: "m".into(),
                effort: None,
            }),
            seen: None,
            reply_to: None,
        }
    }

    fn sends(&self, message: SendToSpace) -> JoinHandle<Result<SentToSpace>> {
        tokio::spawn(send_to_space(self.gateway.clone(), self.someone(), message))
    }

    async fn updates(&self, change: SpaceChange) -> Result<SpaceSummary> {
        let asked = UpdateSpace {
            space: self.space,
            changes: vec![change],
        };
        update_space(self.gateway.clone(), self.someone(), asked).await
    }

    async fn reads_memory(&self) -> Result<SpaceMemory> {
        let asked = GetSpaceMemory { space: self.space };
        get_space_memory(self.gateway.clone(), self.someone(), asked).await
    }

    fn deletes(&self, delete_children: bool) -> JoinHandle<Result<()>> {
        self.deletes_only(delete_children, None)
    }

    fn deletes_only(
        &self,
        delete_children: bool,
        expected_children: Option<BTreeSet<ThreadId>>,
    ) -> JoinHandle<Result<()>> {
        let asked = DeleteSpace {
            space: self.space,
            delete_children,
            expected_children,
        };
        tokio::spawn(delete_space(self.gateway.clone(), self.someone(), asked))
    }

    fn works(&self) {
        tokio::spawn(self.gateway.clone().works());
    }

    async fn asks(
        &self,
        by: DeviceId,
        what: impl Into<WorkerRequest>,
    ) -> std::result::Result<Value, RpcError> {
        for_agents::answers(&AgentGateway::new(self.gateway.clone(), by), what.into()).await
    }

    async fn index_for(&self, asked: GetIndex) -> Index {
        get_index(self.gateway.clone(), self.someone(), asked)
            .await
            .unwrap()
    }
}

fn older() -> GetIndex {
    GetIndex {
        knows_spaces: false,
        ..GetIndex::OURS
    }
}

#[tokio::test]
async fn a_space_is_there_once_its_device_made_the_folder() {
    let mut office = Office::new();
    let creating = office.creates(office.asked());
    let order = office.near.is_asked(makes_folder).await;
    assert!(office.gateway.index().spaces.is_empty());
    office.near.answers(&office.gateway, order, &());
    let made = soon(creating).await.unwrap().unwrap();
    assert_eq!(made, office.is());
    assert_eq!(
        (&*made.name, made.owner_device_id, made.inputs_rev),
        ("Launch", office.near.id, 1)
    );
    assert!(!made.has_begun && !made.unavailable);
    let brief = GetSpaceBrief {
        space: office.space,
    };
    let brief = get_space_brief(office.gateway.clone(), office.someone(), brief);
    let brief = brief.await.unwrap();
    assert_eq!(brief.text, "Ship it");
    for part in ["Launch", "api", "## Brief", "Ship it"] {
        assert!(brief.rendered_preview.contains(part), "{part}");
    }

    let again = soon(office.creates(office.asked())).await.unwrap().unwrap();
    assert_eq!(again, made, "asking again doesn't make another");
    assert_eq!(office.is(), made);
    assert!(office.near.wasnt_asked(makes_folder));
    assert_eq!(office.bench.opened_again().index().spaces.len(), 1);
}

#[tokio::test]
async fn two_that_ask_for_the_same_space_at_once_get_one() {
    let mut office = Office::new();
    let both = [0, 1].map(|_| office.creates(office.asked()));
    let order = office.near.is_asked(makes_folder).await;
    office.near.answers(&office.gateway, order, &());
    let mut made = vec![];
    for one in both {
        made.push(soon(one).await.unwrap().unwrap().thread_id);
    }
    assert_eq!(made[0], made[1]);
    assert!(office.near.wasnt_asked(makes_folder));
}

#[tokio::test]
async fn a_space_is_only_made_as_it_can_be() {
    let mut office = Office::new();
    let edited = office.bench.edits(|state| {
        state.projects.get_mut(&office.api).unwrap().group = Some("Work".into());
    });
    edited.unwrap();
    let unlinked = || CreateSpace {
        linked_projects: BTreeSet::new(),
        ..office.asked()
    };
    let glyph = |glyph: &str| {
        Some(SpaceIconOverride {
            glyph: Some(glyph.into()),
            ..SpaceIconOverride::default()
        })
    };
    let refused = [
        (office.asked(), "api isn't in the space's group"),
        (
            CreateSpace {
                icon: glyph("skull"),
                ..unlinked()
            },
            "that icon isn't one of meh's",
        ),
        (
            CreateSpace {
                brief: Some("a".repeat(64 * 1024 + 1)),
                ..unlinked()
            },
            "a brief can have 64 KB at most",
        ),
        (
            CreateSpace {
                owner_device_id: DeviceId::made_at(99),
                ..unlinked()
            },
            "that device was removed",
        ),
    ];
    for (asked, expected) in refused {
        let refused = soon(office.creates(asked)).await.unwrap().unwrap_err();
        assert_eq!(refused.to_string(), expected);
    }
    let mut older = office.info(&[]);
    older.spaces.is_supported = false;
    office
        .near
        .reports(&office.gateway, Office::hello(older, &[]));
    let refused = soon(office.creates(unlinked())).await.unwrap();
    assert_eq!(why(refused).0, RpcErrorKind::TooOld);
    assert!(office.near.wasnt_asked(makes_folder));

    office.says_hello(&office.near, &[]);
    let creating = office.creates(CreateSpace {
        linked_projects: BTreeSet::new(),
        ..office.asked()
    });
    let order = office.near.is_asked(makes_folder).await;
    let full = RpcError::from("the disk is full");
    office.near.refuses(&office.gateway, order, full);
    let refused = soon(creating).await.unwrap();
    assert_eq!(why(refused).1, "the disk is full");
    assert!(office.gateway.index().spaces.is_empty());
}

#[tokio::test]
async fn a_folder_goes_again_if_the_space_cant_be_kept() {
    let mut office = Office::new();
    office.works();
    let creating = office.creates(office.asked());
    let order = office.near.is_asked(makes_folder).await;
    let database = office.bench.refuse("INSERT ON spaces");
    office.near.answers(&office.gateway, order, &());
    assert!(soon(creating).await.unwrap().is_err());
    crate::test_harness::allow(&database);
    let space = office.space;
    let order = office.near.is_asked(deletes_folder(space)).await;
    office.near.answers(&office.gateway, order, &());
    assert!(office.gateway.index().spaces.is_empty());
}

#[tokio::test]
async fn a_folder_goes_if_nobody_heard_that_it_was_made() {
    let mut office = Office::new();
    let creating = office.creates(office.asked());
    office.near.is_asked(makes_folder).await;
    let owners = [office.near.id, office.far.id];
    let left_on = |gateway: &Gateway| {
        let its = gateway.core().view().read(|db| {
            owners
                .map(|owner| spaces::deletions_on(db, owner))
                .into_iter()
                .collect::<std::result::Result<Vec<_>, _>>()
        });
        its.unwrap()
    };
    let expected = [[office.space].into(), BTreeSet::new()];
    assert_eq!(left_on(&office.bench.opened_again()), expected);

    office.gateway.unlink(office.near.id, office.near.link);
    assert!(soon(creating).await.unwrap().is_err());
    office.works();
    let elsewhere = CreateSpace {
        owner_device_id: office.far.id,
        ..office.asked()
    };
    let refused = soon(office.creates(elsewhere)).await.unwrap();
    assert!(why(refused).1.contains("still being removed"));

    office.near.comes_back(&office.gateway);
    office.says_hello(&office.near, &[office.space]);
    let space = office.space;
    let order = office.near.is_asked(deletes_folder(space)).await;
    office.near.answers(&office.gateway, order, &());
    let left = async || left_on(&office.gateway);
    meh_testing::until(left, |left| left.iter().all(BTreeSet::is_empty)).await;
}

#[tokio::test]
async fn only_what_the_agent_reads_makes_its_instructions_newer() {
    let office = Office::with_a_space().await;
    let icon = SpaceIconOverride {
        glyph: Some("rocket".into()),
        ..SpaceIconOverride::default()
    };
    let icon = Some(icon);
    let its = office.updates(SpaceChange::Icon { icon }).await.unwrap();
    assert_eq!(its.inputs_rev, 1);
    assert_eq!(its.icon.unwrap().glyph.as_deref(), Some("rocket"));
    let name = "Big launch".to_owned();
    let its = office.updates(SpaceChange::Name { name }).await.unwrap();
    assert_eq!((its.inputs_rev, &*its.name), (2, "Big launch"));
    assert_eq!(
        office.gateway.index().state.spaces[&office.space].name,
        "Big launch"
    );
    let its = office
        .updates(SpaceChange::LinkedProjects {
            linked_projects: BTreeSet::new(),
        })
        .await
        .unwrap();
    assert_eq!(its.inputs_rev, 3);
}

#[tokio::test]
async fn a_project_that_leaves_the_group_is_no_longer_linked() {
    let removed = Office::with_a_space().await;
    let project = removed.api;
    removed.gateway.set(RemoveProject { project }).unwrap();
    let moved = Office::with_a_space().await;
    let moves = Change::Group {
        of: Grouped::Project(moved.api),
        group: Some("Work".into()),
    };
    moved.gateway.set(moves).unwrap();
    for office in [removed, moved] {
        let its = office.is();
        assert_eq!((its.linked_projects.len(), its.inputs_rev), (0, 2));
    }
    let office = Office::with_a_space().await;
    let group = Some("Work".to_owned());
    let its = office.updates(SpaceChange::Group { group }).await.unwrap();
    assert_eq!((its.linked_projects.len(), its.inputs_rev), (0, 2));
}

#[tokio::test]
async fn a_brief_that_changed_meanwhile_isnt_overwritten() {
    let mut office = Office::with_a_space().await;
    let (gateway, someone, space) = (office.gateway.clone(), office.someone(), office.space);
    let puts = |text: &str, expected_hash: &str| {
        let asked = PutSpaceBrief {
            space,
            text: text.into(),
            expected_hash: expected_hash.into(),
        };
        put_space_brief(gateway.clone(), someone.clone(), asked)
    };
    let first = meh_link::icons::sum_of(b"Ship it");
    let second = puts("Ship it on Friday", &first).await.unwrap();
    assert_eq!(office.is().inputs_rev, 2);
    assert_eq!(
        why(puts("Never ship it", &first).await).0,
        RpcErrorKind::MovedOn
    );
    let again = puts("Ship it on Friday", &first).await.unwrap();
    assert_eq!(again, second, "what was sent twice was already saved");
    assert_eq!(office.is().inputs_rev, 2);
    let hears = move |what: &GatewayRequest| {
        let GatewayRequest::Spaces(gateway_rpc::Spaces { spaces }) = what else {
            return false;
        };
        let its = spaces.get(&space);
        its.is_some_and(|its: &SpaceInputs| its.brief == "Ship it on Friday" && its.inputs_rev == 2)
    };
    office.near.is_asked(hears).await;
}

#[tokio::test]
async fn the_first_message_starts_the_space_once_however_many_come() {
    let mut office = Office::with_a_space().await;
    let thread = office.is().thread_id;
    let first = office.sends(office.message(1));
    let order = office.near.is_asked(starts_space).await;
    let second = office.sends(office.message(2));
    let retried = office.sends(office.message(1));
    office.lists_space(|_| {});
    office.near.answers(&office.gateway, order, &thread);
    assert_eq!(soon(first).await.unwrap().unwrap().thread, thread);
    assert!(office.is().has_begun);
    let mut came = BTreeSet::new();
    for _ in 0..2 {
        let order = soon(async {
            loop {
                let order = office.near.orders.recv().await.unwrap();
                assert!(!starts_space(&order.what), "it started twice");
                let is_message =
                    |command: &ThreadCommand| matches!(command, ThreadCommand::Send { .. });
                if told(thread, is_message)(&order.what) {
                    break order;
                }
            }
        })
        .await;
        for at in [1, 2] {
            if told(thread, is_sent(message_id(at)))(&order.what) {
                came.insert(at);
            }
        }
        office.near.answers(&office.gateway, order.id, &Value::Null);
    }
    assert_eq!(came, [1, 2].into());
    for one in [second, retried] {
        assert_eq!(soon(one).await.unwrap().unwrap().thread, thread);
    }
}

#[tokio::test]
async fn a_space_begins_on_its_own_device_or_says_why_not() {
    let mut office = Office::with_a_space().await;
    let without = SendToSpace {
        profile: None,
        ..office.message(1)
    };
    let refused = soon(office.sends(without)).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("pick a profile"), "{refused}");
    office.gateway.unlink(office.near.id, office.near.link);
    let refused = soon(office.sends(office.message(1))).await.unwrap();
    assert!(refused.unwrap_err().is_off());
    assert!(office.far.wasnt_asked(starts_space));

    office.near.comes_back(&office.gateway);
    office.says_hello(&office.near, &[]);
    assert!(office.is().unavailable, "its folder is gone");
    let refused = soon(office.sends(office.message(1))).await.unwrap();
    assert_eq!(why(refused).0, RpcErrorKind::Gone);
    office.says_hello(&office.near, &[office.space]);
    assert!(!office.is().unavailable);
    let _sending = office.sends(office.message(1));
    office.near.is_asked(starts_space).await;
}

#[tokio::test]
async fn an_older_app_sees_what_a_space_started_but_not_the_space() {
    let office = Office::with_a_space_that_began().await;
    let (thread, child) = (office.is().thread_id, office.has_a_child());
    let ours = office.index_for(GetIndex::OURS).await;
    assert!(ours.threads.contains_key(&thread) && ours.threads.contains_key(&child));
    assert_eq!(ours.spaces.len(), 1);
    let older = office.index_for(older()).await;
    assert!(older.spaces.is_empty() && older.state.spaces.is_empty());
    assert_eq!(older.threads.keys().collect::<Vec<_>>(), [&child]);
}

#[tokio::test]
async fn a_worker_sees_its_own_space_and_another_not() {
    let office = Office::with_a_space_that_began().await;
    let sees = async |device| {
        let caller = office.gateway.lets_in(device, &[Scope::Member]).unwrap();
        let index = get_index(office.gateway.clone(), caller, GetIndex::OURS);
        let index = index.await.unwrap();
        (index.spaces.len(), index.threads.len())
    };
    assert_eq!(sees(office.near.id).await, (1, 1));
    assert_eq!(sees(office.far.id).await, (0, 0));
}

#[tokio::test]
async fn an_older_worker_gets_no_thread_it_cant_read() {
    let office = Office::with_a_space_that_began().await;
    let (thread, child) = (office.is().thread_id, office.has_a_child());
    let known = async || {
        let asked = worker_rpc::Threads {
            target: office.api.into(),
            only: None,
            in_its_group: true,
            with_families: true,
        };
        let known = office.asks(office.far.id, asked).await.unwrap();
        let known = known.as_object().unwrap().keys().cloned();
        known.collect::<BTreeSet<_>>()
    };
    let both = [thread, child].map(|id| id.to_string());
    assert_eq!(known().await, both.clone().into());
    let mut older = office.info(&[]);
    older.spaces.is_supported = false;
    let mut its = summary(office.profile);
    its.parent = Some(thread);
    let threads = [(child, office.api.into(), its)];
    office
        .far
        .reports(&office.gateway, Office::hello(older, &threads));
    assert_eq!(known().await, [both[1].clone()].into());
}

#[tokio::test]
async fn a_space_starts_a_project_wherever_that_runs() {
    let mut office = Office::with_a_space_that_began().await;
    let only_far = office.bench.edits(|state| {
        let api = state.projects.get_mut(&office.api).unwrap();
        api.remote = None;
    });
    only_far.unwrap();
    let mut far = office.info(&[]);
    far.projects.has.insert(office.api);
    office.far.reports(&office.gateway, Office::hello(far, &[]));
    let projects = worker_rpc::Projects {
        target: office.space.into(),
    };
    let listed = office.asks(office.near.id, projects).await.unwrap();
    assert_eq!(listed[0]["id"], office.api.to_string());

    let start = StartThread {
        id: ThreadId::made_at(60),
        on: Where::Anywhere,
        target: office.api.into(),
        profile: office.profile,
        choice: ModelChoice {
            model: "m".into(),
            effort: None,
        },
        content: vec![Block::text("Fix the race")],
        parent: Some(office.is().thread_id),
        sender: None,
        artifact: None,
        title: None,
        notes: Default::default(),
        message: Some(MessageId::made_at(9)),
        may_wait: false,
        habitat: None,
        prompt_source: None,
    };
    let asked = worker_rpc::Start {
        start: Box::new(start),
        from: None,
        parcel: None,
    };
    let agent = AgentGateway::new(office.gateway.clone(), office.near.id);
    let _starting = tokio::spawn(async move { for_agents::answers(&agent, asked.into()).await });
    let is_it = |what: &GatewayRequest| matches!(what, GatewayRequest::Start(start) if start.in_another_project && start.from.is_none());
    office.far.is_asked(is_it).await;
}

#[tokio::test]
async fn a_space_that_is_archived_leaves_what_it_started_open() {
    let mut office = Office::with_a_space_that_began().await;
    let (thread, child) = (office.is().thread_id, office.has_a_child());
    let asked = ArchiveThread { thread };
    let archiving = tokio::spawn(archive_thread(
        office.gateway.clone(),
        office.someone(),
        asked,
    ));
    let archives = |command: &ThreadCommand| matches!(command, ThreadCommand::Archive);
    let order = office.near.is_asked(told(thread, archives)).await;
    office.lists_space(|its| its.archived = Some(Archived::ByHand));
    office
        .near
        .answers(&office.gateway, order, &meh_link::api::PutAway::default());
    soon(archiving).await.unwrap().unwrap();
    let index = office.gateway.index();
    assert_eq!(index.threads[&child].summary.archived, None);
    assert!(
        office
            .far
            .wasnt_asked(|what| matches!(what, GatewayRequest::ArchiveWithParent(_)))
    );
    assert_eq!(
        index.threads[&thread].summary.archived,
        Some(Archived::ByHand)
    );
}

#[tokio::test]
async fn a_deleted_space_stays_until_its_folder_is_gone() {
    let mut office = Office::with_a_space_that_began().await;
    let child = office.has_a_child();
    office.works();
    office.gateway.unlink(office.near.id, office.near.link);
    soon(office.deletes(false)).await.unwrap().unwrap();
    assert!(office.is().deleting);
    let brief = PutSpaceBrief {
        space: office.space,
        text: "Too late".into(),
        expected_hash: String::new(),
    };
    let refused = put_space_brief(office.gateway.clone(), office.someone(), brief).await;
    assert_eq!(why(refused).1, "that space is being deleted");
    assert!(office.bench.opened_again().index().spaces[&office.space].deleting);
    let detached =
        |command: &ThreadCommand| matches!(command, ThreadCommand::SetParent { parent: None });
    office.far.is_asked(told(child, detached)).await;
    assert!(office.gateway.index().threads.contains_key(&child));

    office.near.comes_back(&office.gateway);
    office.says_hello(&office.near, &[office.space]);
    assert!(!office.is().unavailable);
    let space = office.space;
    let order = office.near.is_asked(deletes_folder(space)).await;
    office.near.answers(&office.gateway, order, &());
    let index = async || office.gateway.index();
    meh_testing::until(index, |index| index.spaces.is_empty()).await;
    assert!(office.bench.opened_again().index().spaces.is_empty());
}

#[tokio::test]
async fn a_space_keeps_the_place_someone_gave_it_until_its_deleted() {
    let mut office = Office::with_a_space_that_began().await;
    let (was, first) = (office.space, office.is().thread_id);
    let second = office.makes_another(2).await;
    let (old, first_space) = (summary(office.profile), was);
    let there = [(first, first_space.into(), old)];
    let info = office.info(&[first_space, office.space]);
    office
        .near
        .reports(&office.gateway, Office::hello(info, &there));
    office.lists_space(|_| {});
    let in_order = |index: &Index| index.threads_in(OrderedSection::Spaces);
    assert_eq!(in_order(&office.gateway.index()), [first, second]);

    let asked = ReorderThread {
        thread: second,
        before: Some(first),
        pin: true,
    };
    let moved = reorder_thread(office.gateway.clone(), office.someone(), asked);
    moved.await.unwrap();
    let index = office.bench.opened_again().index();
    assert_eq!(in_order(&index), [second, first]);
    let order = index.thread_order.unwrap();
    assert_eq!(order.pinned, [], "a space is never pinned");
    assert!(office.near.wasnt_asked(told(second, |command| matches!(
        command,
        ThreadCommand::Pin { .. }
    ))));

    soon(office.deletes(false)).await.unwrap().unwrap();
    office.works();
    let order = office.near.is_asked(deletes_folder(office.space)).await;
    office.near.answers(&office.gateway, order, &());
    let index = async || office.gateway.index();
    let index = meh_testing::until(index, |index| index.spaces.len() == 1).await;
    assert_eq!(index.thread_order.unwrap().spaces, [first]);
}

#[tokio::test]
async fn spaces_that_havent_begun_are_moved_and_keep_their_places() {
    let mut office = Office::with_a_space().await;
    let garden = office.is().thread_id;
    let kitchen = office.makes_another(2).await;
    let attic = office.makes_another(3).await;
    let in_order = |index: &Index| index.threads_in(OrderedSection::Spaces);
    let is_in_order = |office: &Office, order: &[ThreadId]| {
        let index = office.gateway.index();
        assert_eq!(in_order(&index), order);
        assert_eq!(index.thread_order.unwrap().spaces, order);
        let index = office.bench.opened_again().index();
        assert_eq!(in_order(&index), order, "after a restart");
    };
    assert!(office.gateway.index().threads.is_empty());
    assert_eq!(
        in_order(&office.gateway.index()),
        [garden, kitchen, attic],
        "as they were made"
    );
    office.moves(garden, None).unwrap();
    is_in_order(&office, &[kitchen, attic, garden]);
    let audited = office.bench.audited();
    let moved = format!("reordered thread {garden} \"Launch\"");
    assert!(audited.contains(&moved), "{audited:?}");
    office.moves(garden, Some(attic)).unwrap();
    is_in_order(&office, &[kitchen, garden, attic]);
    assert_eq!(
        why(office.moves(garden, Some(ThreadId::made_at(9)))).0,
        RpcErrorKind::Other
    );

    let cellar = office.makes_another(4).await;
    is_in_order(&office, &[kitchen, garden, attic, cellar]);
    office.says_hello(&office.near, &[office.space]);
    office.lists_space(|_| {});
    assert!(office.gateway.index().threads.contains_key(&cellar));
    office.moves(cellar, Some(kitchen)).unwrap();
    office.moves(attic, Some(garden)).unwrap();
    is_in_order(&office, &[cellar, kitchen, attic, garden]);

    let device = office.near.id;
    office.gateway.set(RemoveDevice { device }).unwrap();
    assert!(office.gateway.index().threads.is_empty());
    is_in_order(&office, &[cellar, kitchen, attic, garden]);
    soon(office.deletes(false)).await.unwrap().unwrap();
    is_in_order(&office, &[kitchen, attic, garden]);
}

#[tokio::test]
async fn a_space_cant_be_pinned() {
    let office = Office::with_a_space_that_began().await;
    let pins = |pinned| {
        let thread = office.is().thread_id;
        let asked = PinThread { thread, pinned };
        pin_thread(office.gateway.clone(), office.someone(), asked)
    };
    let refused = why(pins(true).await).1;
    assert_eq!(
        refused,
        "a space is always at the top, so it can't be pinned"
    );
    let renamed = rename_thread(
        office.gateway.clone(),
        office.someone(),
        RenameThread {
            thread: office.is().thread_id,
            title: "Other".into(),
            was: None,
        },
    )
    .await;
    assert_eq!(why(renamed).1, "rename the space instead");
    let suggested = suggest_title(
        office.gateway.clone(),
        office.someone(),
        SuggestTitle {
            thread: office.is().thread_id,
            current: None,
        },
    )
    .await;
    assert_eq!(why(suggested).1, "rename the space instead");
    let agent = AgentGateway::new(office.gateway.clone(), office.near.id);
    let from = meh_proto::event::Sender {
        thread: office.is().thread_id,
        title: "Home".into(),
    };
    let agent_renamed = agent
        .rename_thread(office.is().thread_id, "Other".into(), from)
        .await;
    assert_eq!(why(agent_renamed).1, "rename the space instead");
}

#[tokio::test]
async fn what_a_space_started_is_deleted_only_if_you_say_so() {
    let mut office = Office::with_a_space_that_began().await;
    let child = office.has_a_child();
    office.works();
    let refused = soon(office.deletes_only(true, Some(BTreeSet::new()))).await;
    assert_eq!(why(refused.unwrap()).0, RpcErrorKind::MovedOn);
    assert!(office.gateway.index().threads.contains_key(&child));
    let expected = Some([child].into());
    soon(office.deletes_only(true, expected))
        .await
        .unwrap()
        .unwrap();
    let deletes = |command: &ThreadCommand| matches!(command, ThreadCommand::Delete);
    office.far.is_asked(told(child, deletes)).await;
}

#[tokio::test]
async fn a_space_whose_device_was_removed_keeps_what_the_gateway_knows() {
    let office = Office::with_a_space().await;
    let memory = worker_rpc::SpaceMemory {
        space: office.space,
        snapshot: snapshot("Fridays"),
    };
    office.asks(office.near.id, memory).await.unwrap();
    let device = office.near.id;
    office.gateway.set(RemoveDevice { device }).unwrap();
    assert!(office.is().unavailable);
    let memory = office.reads_memory().await.unwrap();
    assert_eq!(
        (
            &*memory.text,
            memory.as_of_ms,
            memory.is_live,
            memory.unavailable
        ),
        ("Fridays", Some(7), false, true)
    );
    let brief = GetSpaceBrief {
        space: office.space,
    };
    let brief = get_space_brief(office.gateway.clone(), office.someone(), brief);
    assert_eq!(brief.await.unwrap().text, "Ship it");
    assert_eq!(
        why(soon(office.sends(office.message(1))).await.unwrap()).0,
        RpcErrorKind::Gone
    );
    soon(office.deletes(false)).await.unwrap().unwrap();
    assert!(office.gateway.index().spaces.is_empty(), "nobody has it");
}

#[tokio::test]
async fn a_space_moves_to_another_device_only_with_its_folder() {
    for has_folder in [true, false] {
        let office = Office::with_a_space().await;
        let folders: &[_] = if has_folder { &[office.space] } else { &[] };
        office.says_hello(&office.far, folders);
        let (old, new) = (office.near.id, office.far.id);
        let replaces = ReplaceDevice { device: new, old };
        let replaced = office.gateway.with(|core| {
            core.save(While::ItsTheGateway, Keep::ForSure, |step| {
                step.replace(&replaces)
            })
        });
        replaced.unwrap();
        let its = office.is();
        let owner = if has_folder { new } else { old };
        assert_eq!((its.owner_device_id, its.unavailable), (owner, !has_folder));
        office.says_hello(&office.far, &[office.space]);
        let its = office.is();
        assert_eq!((its.owner_device_id, its.unavailable), (new, false));
    }
}

#[tokio::test]
async fn a_space_is_found_again_on_the_device_after_the_next() {
    let office = Office::with_a_space().await;
    let last = Worker::joins(&office.gateway, 4);
    office.says_hello(&last, &[office.space]);
    let replaces = |device, old| {
        let replaced = office.gateway.with(|core| {
            core.save(While::ItsTheGateway, Keep::ForSure, |step| {
                step.replace(&ReplaceDevice { device, old })
            })
        });
        replaced.unwrap();
        office.is()
    };
    assert!(replaces(office.far.id, office.near.id).unavailable);
    let its = replaces(last.id, office.far.id);
    assert_eq!((its.owner_device_id, its.unavailable), (last.id, false));
}

#[tokio::test]
async fn an_older_app_finds_words_only_where_it_can_look() {
    let mut office = Office::with_a_space_that_began().await;
    let (space, child) = (office.is().thread_id, office.has_a_child());
    let is_search = |what: &GatewayRequest| matches!(what, GatewayRequest::Search(_));
    for knows_spaces in [false, true] {
        let search = SearchThreads {
            chat: None,
            knows_chats: true,
            words: "race".into(),
            project: None,
            space: None,
            kind: None,
            file: None,
            knows_spaces,
        };
        let mut answers = searches(&office.gateway, &office.someone().into(), &search);
        let hit = |thread| json!([{"thread": thread, "seq": 1, "at_ms": 1, "line": "the race"}]);
        if knows_spaces {
            let order = office.near.is_asked(is_search).await;
            office.near.answers(&office.gateway, order, &hit(space));
        }
        let order = office.far.is_asked(is_search).await;
        office.far.answers(&office.gateway, order, &hit(child));
        let expected_replies = if knows_spaces { 2 } else { 1 };
        for _ in 0..expected_replies {
            let Some(Results::Hits {
                worker,
                hits,
                threads,
            }) = soon(answers.recv()).await
            else {
                panic!("nothing found");
            };
            let found: Vec<_> = hits.iter().map(|hit| hit.thread).collect();
            let expected = if worker == office.far.id {
                vec![child]
            } else {
                vec![space]
            };
            assert_eq!(found, expected);
            assert!(knows_spaces || !threads.contains_key(&space));
        }
        assert!(soon(answers.recv()).await.is_none());
        if !knows_spaces {
            assert!(office.near.wasnt_asked(is_search));
        }
    }
}

#[tokio::test]
async fn a_device_that_only_has_a_folder_of_the_same_name_doesnt_take_the_space() {
    let office = Office::with_a_space().await;
    office.says_hello(&office.near, &[]);
    office.says_hello(&office.far, &[office.space]);
    let its = office.is();
    assert_eq!(
        (its.owner_device_id, its.unavailable),
        (office.near.id, true)
    );
}

#[tokio::test]
async fn a_memory_comes_from_its_device_or_as_it_last_was() {
    let mut office = Office::with_a_space().await;
    let memory = worker_rpc::SpaceMemory {
        space: office.space,
        snapshot: snapshot("Fridays"),
    };
    let refused = office.asks(office.far.id, memory.clone()).await;
    assert!(refused.unwrap_err().words.contains("on another device"));
    office.asks(office.near.id, memory).await.unwrap();

    let asked = GetSpaceMemory {
        space: office.space,
    };
    let reading = tokio::spawn(get_space_memory(
        office.gateway.clone(),
        office.someone(),
        asked,
    ));
    let reads = is_command(|command| matches!(command, WorkerCommand::ReadSpaceMemory(_)));
    let order = office.near.is_asked(reads).await;
    let live = SpaceMemory {
        text: "Mondays".into(),
        ..SpaceMemory::default()
    };
    office.near.answers(&office.gateway, order, &live);
    let read = soon(reading).await.unwrap().unwrap();
    assert!(read.is_live && read.text == "Mondays");

    office.gateway.unlink(office.near.id, office.near.link);
    let read = office.reads_memory().await.unwrap();
    assert!(!read.is_live && read.text == "Fridays" && !read.unavailable);
}

#[tokio::test]
async fn a_memory_isnt_changed_while_the_space_works() {
    let mut office = Office::with_a_space_that_began().await;
    let puts = |office: &Office| {
        let asked = PutSpaceMemory {
            space: office.space,
            text: "Mondays".into(),
            expected_hash: String::new(),
        };
        tokio::spawn(put_space_memory(
            office.gateway.clone(),
            office.someone(),
            asked,
        ))
    };
    office.lists_space(|its| {
        its.patch("running", true);
    });
    let refused = soon(puts(&office)).await.unwrap();
    assert_eq!(why(refused).0, RpcErrorKind::NotYet);
    let writes = is_command(|command| matches!(command, WorkerCommand::WriteSpaceMemory(_)));
    assert!(office.near.wasnt_asked(&writes));
    office.lists_space(|_| {});
    let putting = puts(&office);
    let order = office.near.is_asked(writes).await;
    let written = SpaceMemory {
        text: "Mondays".into(),
        ..SpaceMemory::default()
    };
    office.near.answers(&office.gateway, order, &written);
    let written = soon(putting).await.unwrap().unwrap();
    assert!(written.is_live && written.as_of_ms.is_some());
}

#[tokio::test]
async fn files_are_asked_of_the_spaces_own_device() {
    let mut office = Office::with_a_space().await;
    let asked = GetSpaceFiles {
        space: office.space,
        path: "plan/a.md".into(),
    };
    let _reading = tokio::spawn(get_space_files(
        office.gateway.clone(),
        office.someone(),
        asked,
    ));
    let reads = |command: &WorkerCommand| matches!(command, WorkerCommand::ReadSpaceFiles(its) if its.path == "plan/a.md");
    office.near.is_asked(is_command(reads)).await;
}

#[tokio::test]
async fn an_icon_you_gave_a_space_is_there_until_you_take_it_away() {
    let office = Office::with_a_space().await;
    let asked = SetSpaceIcon {
        space: office.space,
        bytes: Bytes(RED_SVG.to_vec()),
    };
    let icon = set_space_icon(office.gateway.clone(), office.someone(), asked);
    let icon = icon.await.unwrap();
    let png = |gateway: &Gateway| {
        gateway.with(|core| super::spaces::icon_png(&core.view(), &icon.sum).is_some())
    };
    assert!(png(&office.gateway) && png(&office.bench.opened_again()));
    let kept = SpaceIconOverride {
        base: ProjectIconOverride {
            image: Some(icon.clone()),
            label: Some("La".into()),
            ..ProjectIconOverride::default()
        },
        glyph: None,
    };
    let icon_change = |icon| SpaceChange::Icon { icon };
    let its = office.updates(icon_change(Some(kept))).await.unwrap();
    assert_eq!(its.icon.unwrap().base.image, Some(icon.clone()));
    assert!(png(&office.gateway));
    let its = office.updates(icon_change(None)).await.unwrap();
    assert_eq!(its.icon, None);
    assert!(!png(&office.gateway) && !png(&office.bench.opened_again()));
}

#[tokio::test]
async fn space_icon_changes_broadcast_news_and_serve_latest_png() {
    use meh_link::api::News;
    let office = Office::with_a_space().await;
    let (_, mut news) = office.gateway.with(|core| core.view().follow());
    let next_space_news = |news: &mut tokio::sync::broadcast::Receiver<_>| {
        let mut last = None;
        while let Ok((_, event)) = news.try_recv() {
            if let News::Space {
                space,
                summary: Some(summary),
            } = event
                && space == office.space
            {
                last = Some(*summary);
            }
        }
        last.expect("expected News::Space broadcast")
    };
    let png = |sum: &str| {
        office
            .gateway
            .with(|core| super::spaces::icon_png(&core.view(), sum))
    };

    let first = set_space_icon(
        office.gateway.clone(),
        office.someone(),
        SetSpaceIcon {
            space: office.space,
            bytes: Bytes(RED_SVG.to_vec()),
        },
    )
    .await
    .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(
        seen.icon.as_ref().and_then(|it| it.base.image.as_ref()),
        Some(&first)
    );
    assert!(png(&first.sum).is_some());

    let second = set_space_icon(
        office.gateway.clone(),
        office.someone(),
        SetSpaceIcon {
            space: office.space,
            bytes: Bytes(BLUE_SVG.to_vec()),
        },
    )
    .await
    .unwrap();
    assert_ne!(first.sum, second.sum);
    let seen = next_space_news(&mut news);
    assert_eq!(
        seen.icon.as_ref().and_then(|it| it.base.image.as_ref()),
        Some(&second)
    );
    assert!(png(&second.sum).is_some());
    assert!(png(&first.sum).is_none());

    let tinted = SpaceIconOverride {
        base: ProjectIconOverride {
            tint: Some(3),
            ..ProjectIconOverride::default()
        },
        glyph: Some("rocket".into()),
    };
    office
        .updates(SpaceChange::Icon {
            icon: Some(tinted.clone()),
        })
        .await
        .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.icon.as_ref(), Some(&tinted));
    assert!(png(&second.sum).is_none());

    let monogram = SpaceIconOverride {
        base: ProjectIconOverride {
            label: Some("HL".into()),
            tint: Some(4),
            image: None,
        },
        glyph: None,
    };
    office
        .updates(SpaceChange::Icon {
            icon: Some(monogram.clone()),
        })
        .await
        .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.icon.as_ref(), Some(&monogram));

    office
        .updates(SpaceChange::Icon { icon: None })
        .await
        .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.icon, None);
}

#[tokio::test]
async fn moving_a_space_to_a_group_ensures_that_group_has_a_chat_room() {
    let office = Office::with_a_space().await;
    let group = Some("Personal".to_owned());
    assert!(office.gateway.index().state.chat_in(&group).is_none());
    let change = SpaceChange::Group {
        group: group.clone(),
    };
    office.updates(change).await.unwrap();
    let chat = office
        .gateway
        .index()
        .state
        .chat_in(&group)
        .expect("moving a space ensures a chat room for its group");
    assert_eq!(
        office.bench.opened_again().index().state.chat_in(&group),
        Some(chat)
    );
}

#[tokio::test]
async fn startup_backfills_a_chat_room_for_an_existing_space_group() {
    let office = Office::with_a_space().await;
    let group = Some("Personal".to_owned());
    office
        .updates(SpaceChange::Group {
            group: group.clone(),
        })
        .await
        .unwrap();
    let before = office.gateway.index().state.chat_in(&group).unwrap();
    let deleted = office
        .gateway
        .with(|core| {
            core.save(While::ItsTheGateway, Keep::ForSure, |step| {
                let deleted = step
                    .tx()
                    .execute(
                        "DELETE FROM settings WHERE kind = 'chat' AND id = ?1",
                        [before.to_string()],
                    )
                    .map_err(crate::StoreError::from)?;
                Ok(deleted)
            })
        })
        .unwrap();
    assert_eq!(deleted, 1);

    let reopened = office.bench.opened_again();
    let backfilled = reopened
        .index()
        .state
        .chat_in(&group)
        .expect("opening the gateway backfills missing chat rooms for existing spaces");
    assert_ne!(backfilled, before);
}

#[tokio::test]
async fn an_agent_in_a_space_updates_only_its_own_space_with_same_group_projects() {
    use meh_link::api::spaces::{SpaceIconChange, UpdatedSpace};

    let office = Office::with_a_space_that_began().await;
    let web = ProjectId::made_at(2);
    let work_project = ProjectId::made_at(3);
    office
        .bench
        .edits(|state| {
            state.projects.insert(
                web,
                Project {
                    name: "web".into(),
                    ..Project::default()
                },
            );
            state.projects.insert(
                work_project,
                Project {
                    name: "secret".into(),
                    group: Some("Work".into()),
                    ..Project::default()
                },
            );
        })
        .unwrap();

    let space_thread = office.is().thread_id;
    let child_thread = office.has_a_child();
    let base = || worker_rpc::UpdateSpace {
        space: office.space,
        thread: space_thread,
        name: None,
        brief: None,
        link_projects: BTreeSet::new(),
        unlink_projects: BTreeSet::new(),
        icon: None,
    };

    let refused = office
        .asks(
            office.far.id,
            worker_rpc::UpdateSpace {
                name: Some("Hijacked".into()),
                ..base()
            },
        )
        .await
        .unwrap_err();
    assert!(
        refused
            .words
            .contains("only a space or one of its subthreads"),
        "{refused}"
    );

    let unrelated = ThreadId::made_at(55);
    office.lists(
        &office.far,
        unrelated,
        office.api.into(),
        summary(office.profile),
    );

    for (device, wrong_thread) in [
        (office.near.id, child_thread),
        (office.near.id, ThreadId::made_at(999)),
        (office.far.id, unrelated),
    ] {
        let refused = office
            .asks(
                device,
                worker_rpc::UpdateSpace {
                    thread: wrong_thread,
                    name: Some("Hijacked".into()),
                    ..base()
                },
            )
            .await
            .unwrap_err();
        assert!(
            refused
                .words
                .contains("only a space or one of its subthreads")
                || refused.words.contains("only speak for its own threads"),
            "{refused}"
        );
    }

    let subthread_updated: UpdatedSpace = serde_json::from_value(
        office
            .asks(
                office.far.id,
                worker_rpc::UpdateSpace {
                    thread: child_thread,
                    brief: Some("Updated from subthread".into()),
                    ..base()
                },
            )
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(subthread_updated.inputs.brief, "Updated from subthread");

    let refused = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                link_projects: [work_project].into(),
                ..base()
            },
        )
        .await
        .unwrap_err();
    assert!(
        refused.words.contains("isn't in the space's group"),
        "{refused}"
    );

    assert!(office.asks(office.near.id, base()).await.is_err());
    assert!(
        office
            .asks(
                office.near.id,
                worker_rpc::UpdateSpace {
                    link_projects: [web].into(),
                    unlink_projects: [web].into(),
                    ..base()
                },
            )
            .await
            .is_err()
    );

    let updated_val = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                name: Some("Q3 Launch".into()),
                brief: Some("Ship v2 on Friday".into()),
                link_projects: [web].into(),
                unlink_projects: [office.api].into(),
                icon: Some(SpaceIconChange::Set {
                    icon: SpaceIconOverride {
                        base: ProjectIconOverride {
                            tint: Some(2),
                            label: Some("ql".into()),
                            image: None,
                        },
                        glyph: Some("rocket".into()),
                    },
                }),
                ..base()
            },
        )
        .await
        .unwrap();
    let updated: UpdatedSpace = serde_json::from_value(updated_val).unwrap();
    assert_eq!(updated.summary.name, "Q3 Launch");
    assert_eq!(updated.summary.linked_projects, [web].into());
    assert_eq!(updated.inputs.brief, "Ship v2 on Friday");
    assert_eq!(updated.inputs.inputs_rev, updated.summary.inputs_rev);
    assert!(updated.summary.inputs_rev > 1);
    assert_eq!(
        updated.summary.icon,
        Some(SpaceIconOverride {
            base: ProjectIconOverride {
                tint: Some(2),
                label: Some("QL".into()),
                image: None,
            },
            glyph: Some("rocket".into()),
        })
    );
    assert_eq!(
        office.gateway.index().state.spaces[&office.space].name,
        "Q3 Launch"
    );

    let rev_before = updated.summary.inputs_rev;
    let svg = Bytes(
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#1b2a4a"/><circle cx="32" cy="32" r="20" fill="#f4b942"/></svg>"##
            .to_vec(),
    );
    let uploaded_val = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                icon: Some(SpaceIconChange::Upload { bytes: svg }),
                ..base()
            },
        )
        .await
        .unwrap();
    let uploaded: UpdatedSpace = serde_json::from_value(uploaded_val).unwrap();
    let uploaded_sum = uploaded
        .summary
        .icon
        .as_ref()
        .and_then(|icon| icon.base.image.as_ref())
        .map(|image| image.sum.clone())
        .expect("uploaded icon image metadata");
    assert_eq!(uploaded.summary.inputs_rev, rev_before);
    assert!(
        office
            .gateway
            .with(|core| crate::components::spaces::icon_png(&core.view(), &uploaded_sum))
            .is_some()
    );

    let bad_upload = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                icon: Some(SpaceIconChange::Upload {
                    bytes: Bytes(b"not an image".to_vec()),
                }),
                ..base()
            },
        )
        .await
        .unwrap_err();
    assert!(!bad_upload.words.is_empty());

    let reset_val = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                icon: Some(SpaceIconChange::Reset),
                ..base()
            },
        )
        .await
        .unwrap();
    let reset: UpdatedSpace = serde_json::from_value(reset_val).unwrap();
    assert_eq!(reset.summary.icon, None);
    assert_eq!(reset.summary.inputs_rev, rev_before);
    assert!(
        office
            .gateway
            .with(|core| crate::components::spaces::icon_png(&core.view(), &uploaded_sum))
            .is_none()
    );

    office.works();
    office.gateway.unlink(office.near.id, office.near.link);
    soon(office.deletes(false)).await.unwrap().unwrap();
    let refused = office
        .asks(
            office.near.id,
            worker_rpc::UpdateSpace {
                name: Some("Too late".into()),
                ..base()
            },
        )
        .await
        .unwrap_err();
    assert!(refused.words.contains("being deleted"), "{refused}");
}

#[tokio::test]
async fn memory_and_file_edits_broadcast_news_without_bumping_inputs_rev_and_survive_space_edits() {
    use meh_link::api::News;
    let mut office = Office::with_a_space().await;
    let initial_inputs_rev = office.is().inputs_rev;
    let (_, mut news) = office.gateway.with(|core| core.view().follow());
    let next_space_news = |news: &mut tokio::sync::broadcast::Receiver<_>| {
        let mut last = None;
        while let Ok((_, event)) = news.try_recv() {
            if let News::Space {
                space,
                summary: Some(summary),
            } = event
                && space == office.space
            {
                last = Some(*summary);
            }
        }
        last.expect("expected News::Space broadcast")
    };

    let putting_mem = tokio::spawn(put_space_memory(
        office.gateway.clone(),
        office.someone(),
        PutSpaceMemory {
            space: office.space,
            text: "Release Tuesdays".into(),
            expected_hash: String::new(),
        },
    ));
    let order = office
        .near
        .is_asked(is_command(|cmd| {
            matches!(cmd, WorkerCommand::WriteSpaceMemory(_))
        }))
        .await;
    office.near.answers(
        &office.gateway,
        order,
        &SpaceMemory {
            text: "Release Tuesdays".into(),
            content_hash: "mem-hash-1".into(),
            ..SpaceMemory::default()
        },
    );
    soon(putting_mem).await.unwrap().unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(seen.files_rev, 0);
    assert_eq!(seen.inputs_rev, initial_inputs_rev);

    let putting_file = tokio::spawn(put_space_file(
        office.gateway.clone(),
        office.someone(),
        PutSpaceFile {
            space: office.space,
            path: "notes.md".into(),
            bytes: Bytes(b"hi".to_vec()),
        },
    ));
    let order = office
        .near
        .is_asked(is_command(|cmd| {
            matches!(cmd, WorkerCommand::WriteSpaceFile(_))
        }))
        .await;
    office.near.answers(&office.gateway, order, &());
    soon(putting_file).await.unwrap().unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.files_rev, 1);
    assert_eq!(seen.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(seen.inputs_rev, initial_inputs_rev);

    let deleting_file = tokio::spawn(delete_space_file(
        office.gateway.clone(),
        office.someone(),
        DeleteSpaceFile {
            space: office.space,
            path: "notes.md".into(),
        },
    ));
    let order = office
        .near
        .is_asked(is_command(|cmd| {
            matches!(cmd, WorkerCommand::RemoveSpaceFile(_))
        }))
        .await;
    office.near.answers(&office.gateway, order, &());
    soon(deleting_file).await.unwrap().unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.files_rev, 2);
    assert_eq!(seen.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(seen.inputs_rev, initial_inputs_rev);

    let renamed = office
        .updates(SpaceChange::Name {
            name: "Renamed".into(),
        })
        .await
        .unwrap();
    assert_eq!(renamed.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(renamed.files_rev, 2);
    let _ = next_space_news(&mut news);

    set_space_icon(
        office.gateway.clone(),
        office.someone(),
        SetSpaceIcon {
            space: office.space,
            bytes: Bytes(RED_SVG.to_vec()),
        },
    )
    .await
    .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(seen.files_rev, 2);

    let brief_before = get_space_brief(
        office.gateway.clone(),
        office.someone(),
        GetSpaceBrief {
            space: office.space,
        },
    )
    .await
    .unwrap();
    put_space_brief(
        office.gateway.clone(),
        office.someone(),
        PutSpaceBrief {
            space: office.space,
            text: "Updated brief".into(),
            expected_hash: brief_before.content_hash,
        },
    )
    .await
    .unwrap();
    let seen = next_space_news(&mut news);
    assert_eq!(seen.memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(seen.files_rev, 2);
    assert_eq!(office.is().memory_hash.as_deref(), Some("mem-hash-1"));
    assert_eq!(office.is().files_rev, 2);
}

#[tokio::test]
async fn delayed_put_space_memory_reply_does_not_overwrite_newer_snapshot_hash() {
    use meh_link::api::News;
    let mut office = Office::with_a_space().await;
    let (_, mut news) = office.gateway.with(|core| core.view().follow());
    let mut drain_space_news = || {
        let mut seen = vec![];
        while let Ok((_, event)) = news.try_recv() {
            if let News::Space {
                space,
                summary: Some(summary),
            } = event
                && space == office.space
            {
                seen.push(*summary);
            }
        }
        seen
    };

    let putting_v1 = tokio::spawn(put_space_memory(
        office.gateway.clone(),
        office.someone(),
        PutSpaceMemory {
            space: office.space,
            text: "V1".into(),
            expected_hash: String::new(),
        },
    ));
    let order = office
        .near
        .is_asked(is_command(|cmd| {
            matches!(cmd, WorkerCommand::WriteSpaceMemory(_))
        }))
        .await;

    super::takes_snapshot(
        &office.gateway,
        office.near.id,
        office.space,
        SpaceMemorySnapshot {
            text: "V2".into(),
            content_hash: "hash-v2".into(),
            oversized: false,
            observed_at_ms: 2,
        },
    )
    .unwrap();
    let events = drain_space_news();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].memory_hash.as_deref(), Some("hash-v2"));

    office.near.answers(
        &office.gateway,
        order,
        &SpaceMemory {
            text: "V1".into(),
            content_hash: "hash-v1".into(),
            ..SpaceMemory::default()
        },
    );
    soon(putting_v1).await.unwrap().unwrap();

    assert!(drain_space_news().is_empty());
    assert_eq!(office.is().memory_hash.as_deref(), Some("hash-v2"));

    super::takes_snapshot(
        &office.gateway,
        office.near.id,
        office.space,
        SpaceMemorySnapshot {
            text: "V1".into(),
            content_hash: "hash-v1".into(),
            oversized: false,
            observed_at_ms: 3,
        },
    )
    .unwrap();
    let events = drain_space_news();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].memory_hash.as_deref(), Some("hash-v1"));
}

#[tokio::test]
async fn persisted_gateway_db_with_spaces_false_loads_with_spaces_enabled() {
    let mut office = Office::new();
    let db = rusqlite::Connection::open(office.gateway.folder().join("gateway.db")).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO settings (kind, id, json) VALUES ('advanced', '', ?1)",
        [r#"{"spaces":false,"automations":true}"#],
    )
    .unwrap();
    drop(db);

    let reopened = office.bench.opened_again();
    let advanced = reopened.index().state.advanced;
    assert!(advanced.automations);
    assert!(advanced.spaces_for_an_older_mehd);
    assert_eq!(json!(advanced)["spaces"], json!(true));

    office.gateway = reopened;
    office.near.comes_back(&office.gateway);
    office.says_hello(&office.near, &[]);
    let creating = office.creates(office.asked());
    let order = office.near.is_asked(makes_folder).await;
    office.near.answers(&office.gateway, order, &());
    let made = soon(creating).await.unwrap().unwrap();
    assert_eq!(made.name, "Launch");
}

#[tokio::test]
async fn a_phone_with_operate_scope_and_no_admin_can_create_a_space() {
    let mut office = Office::new();
    let phone = test_harness::joins(
        &office.gateway,
        42,
        "iphone",
        meh_link::pairing::DeviceKind::Phone,
    );
    assert!(
        office.gateway.lets_in(phone, &[Scope::Admin]).is_err(),
        "a phone never has Admin scope"
    );
    let caller = office.gateway.lets_in(phone, &[Scope::Operate]).unwrap();
    let creating = tokio::spawn(create_space(office.gateway.clone(), caller, office.asked()));
    let order = office.near.is_asked(makes_folder).await;
    office.near.answers(&office.gateway, order, &());
    let made = soon(creating).await.unwrap().unwrap();
    assert_eq!(made, office.is());
    assert_eq!(made.name, "Launch");
}
