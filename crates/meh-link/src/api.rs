pub mod activity;
pub mod agents;
pub mod artifacts;
pub mod automations;
pub mod background_jobs;
pub mod command_proxy;
pub mod connector_skills;
pub mod connectors;
mod derived_states;
pub mod devices;
pub mod endpoint;
pub mod error;
pub mod exports;
pub mod extensions;
pub mod file_transfer;
pub mod files;
pub mod flags;
pub mod gateway_migration;
pub mod gateway_rpc;
pub mod github;
pub mod icons;
pub mod mcp;
pub mod members;
pub mod mismatches;
pub mod notifications;
pub mod panel_unseen;
pub mod permissions;
pub mod profiles;
pub mod project_guide;
pub mod projects;
pub mod provider_keys;
mod reported_threads;
pub mod scope;
pub mod screen;
pub mod settings;
pub mod sign_ins;
pub mod skill_sources;
pub mod skills;
pub mod spaces;
pub mod terminals;
pub mod thread_activity;
pub mod thread_order;
pub mod thread_rpc;
pub mod threads;
pub mod todos;
pub mod tools;
pub mod updates;
pub mod usage;
pub mod views;
pub mod worker_commands;
pub mod worker_rpc;

pub use agents::{AgentFailure, AgentVersion, AgentsThere, NextAgent, OwnSignIn};
pub use artifacts::Artifacts;
pub use automations::{
    AutomationFinding, AutomationFindings, AutomationSummary, Automations, ListedAutomation,
};
pub use connectors::{ConnectorUse, ConnectorsThere, Heard};
pub use derived_states::DerivedStates;
pub use devices::{AppInfo, InWsl, WorkerInfo};
pub use endpoint::Endpoint;
pub use error::{ErrorCode, Problem};
pub use gateway_rpc::{GatewayEnvelope, GatewayRequest};
pub use github::{GitHub, GitHubRepository};
pub use notifications::{LastHere, Notification, Notifications};
pub use panel_unseen::{PanelItem, UnseenItems};
pub use projects::ProjectsThere;
pub use scope::Scope;
pub use screen::{
    AgentIsAt, Area, Button, Choice, Drew, Frame, Held, ICON_OF_SCREENS, InTurn, Input,
    MouseButton, MouseIs, OnScreen, Open, Picture, Pointed, Said, ScreenRef, Shows, Takes,
};
pub use skill_sources::OffSkill;
pub use spaces::{SpaceSummary, Spaces, SpacesThere};
pub use thread_order::{OrderedSection, ThreadOrder};
pub use thread_rpc::{ThreadCommand, ThreadRequest};
pub use threads::{
    AlsoPushed, HeardPr, HeldAnswer, HeldMessage, Left, Line, MOST_ALSO_PUSHED, NotSent, Pushed,
    There, ThreadsThere,
};
pub use updates::{AskedUpdate, NewVersion, UpdateThere};
pub use worker_commands::WorkerCommand;
pub use worker_rpc::WorkerRequest;

use crate::{
    habitat::HabitatKind,
    icons::Icon,
    keys::PublicKey,
    pairing::Bytes,
    rpc::{RpcResult, sent},
    shared::{McpServer, Profile, PromptSource, State, Where},
    system_load::SystemLoad,
    trust_alert::TrustAlert,
};
use meh_proto::{
    artifact::ArtifactSummary,
    command::Command,
    compact_events::Turn,
    compat_serde::{PreserveUnknown, known, lenient_de, those_known},
    content::Block,
    event::{
        Archived, Event, EventKind, Live, ModelChoice, PullRequest, Sender, SubthreadEnd, TurnEnd,
        Usage,
    },
    extension::ExtensionMetadata,
    id::{
        ArtifactId, AutomationId, AutomationRunId, ChatId, ConnectorId, DeviceId, MessageId,
        PermissionId, ProfileId, ProjectId, QuestionId, SpaceId, ThreadId,
    },
    pr::{PrCard, PrId},
    profile::{Account, Harness, Model},
    quota::Reading,
    skills::Skill,
    thread::{ActivityLog, OnItsDevice, Status, Summary, ThreadTarget, WaitsForYou},
    ui::{PageKey, PageUnread},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub const DEFAULT_PORT: u16 = 7433;
pub const ANNOUNCED_AS: &str = "_meh._tcp.local.";
pub const OLDEST_API: u32 = 2;

pub fn proof_of_key(gateway: DeviceId, challenge: &Bytes) -> Vec<u8> {
    [gateway.to_string().as_bytes(), b"\0", &challenge.0].concat()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub gateway: DeviceId,
    pub key: PublicKey,
    pub name: String,
    pub addresses: Vec<String>,
    pub certificate: Bytes,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub state: State,
    pub threads: Threads,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub spaces: Spaces,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub artifacts: Artifacts,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub automations: Automations,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub automation_findings: AutomationFindings,
    pub workers: BTreeMap<DeviceId, WorkerInfo>,
    pub quotas: BTreeMap<ProfileId, Vec<Reading>>,
    #[serde(default)]
    pub sign_ins: BTreeMap<ConnectorId, ConnectorSignIn>,
    #[serde(default)]
    pub apps: BTreeMap<DeviceId, AppInfo>,
    #[serde(default)]
    pub loads: BTreeMap<DeviceId, SystemLoad>,
    #[serde(default, deserialize_with = "known")]
    pub prs: BTreeMap<PrId, PrCard>,
    #[serde(default)]
    pub github: GitHub,
    #[serde(default, deserialize_with = "those_known")]
    pub skill_sources: Vec<skill_sources::SkillSource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub extension_catalogs: String,
    #[serde(default)]
    pub updates: Option<updates::Updates>,
    #[serde(default, deserialize_with = "those_known")]
    pub underway: Vec<updates::UpdateProgress>,
    #[serde(default)]
    pub has_nightlies: bool,
    #[serde(default)]
    pub can_share: bool,
    #[serde(default)]
    pub notifications: Notifications,
    #[serde(
        default,
        deserialize_with = "meh_proto::compat_serde::if_known",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_here: Option<LastHere>,
    #[serde(default)]
    pub newest_agents: NewestAgents,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub newest_commands: BTreeMap<String, String>,
    #[serde(default)]
    pub icons: BTreeMap<String, Icon>,
    #[serde(default)]
    pub drawings: BTreeMap<String, String>,
    #[serde(
        default,
        deserialize_with = "views::if_there",
        skip_serializing_if = "Option::is_none"
    )]
    pub views: Option<Vec<views::Place>>,
    #[serde(
        default,
        deserialize_with = "meh_proto::compat_serde::if_known",
        skip_serializing_if = "Option::is_none"
    )]
    pub panels_opened: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "meh_proto::compat_serde::if_known",
        skip_serializing_if = "Option::is_none"
    )]
    pub thread_order: Option<ThreadOrder>,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub pages_unread: BTreeMap<PageKey, PageUnread>,
    #[serde(default)]
    pub models: agents::Models,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub agent_sign_ins: BTreeMap<ProfileId, profiles::AgentSignIn>,
    #[serde(default)]
    pub connector_tools: BTreeMap<ConnectorId, String>,
    #[serde(default, deserialize_with = "known")]
    pub connectors: BTreeMap<ConnectorId, connectors::ConnectorState>,
    #[serde(default, deserialize_with = "known")]
    pub services: BTreeMap<String, connectors::ConnectorState>,
    #[serde(default, rename = "wanted_sign_ins", deserialize_with = "those_known")]
    pub todos: Vec<todos::Todo>,
    #[serde(default)]
    pub states: Option<DerivedStates>,
    #[serde(default)]
    pub work: background_jobs::JobStates,
    #[serde(default)]
    pub questions: Vec<members::Question>,
    #[serde(default)]
    pub waiting: Vec<members::Waiting>,
    #[serde(default)]
    pub may_answer: BTreeSet<DeviceId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_messages: bool,
    #[serde(
        default,
        deserialize_with = "lenient_de::those_known_of_each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub held_messages: BTreeMap<ThreadId, Vec<HeldMessage>>,
    #[serde(
        default,
        deserialize_with = "lenient_de::those_known_of_each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub held_answers: BTreeMap<ThreadId, Vec<HeldAnswer>>,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub permissions: BTreeMap<PermissionId, permissions::PermissionRequest>,
    #[serde(
        default,
        deserialize_with = "lenient_de::those_known_of_each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub awaited_sign_ins: BTreeMap<ThreadId, Vec<permissions::AwaitedSignIn>>,
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub starting: BTreeMap<ThreadId, Starting>,
    #[serde(
        default,
        deserialize_with = "meh_proto::compat_serde::if_known",
        skip_serializing_if = "Option::is_none"
    )]
    pub slow_move: Option<gateway_migration::SlowMove>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub knows_extensions: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub knows_chats: bool,
}

fn is_zero_u32(it: &u32) -> bool {
    *it == 0
}

impl Index {
    pub fn open_permission(&self, thread: ThreadId) -> Option<permissions::OpenPermission> {
        let its = self
            .permissions
            .iter()
            .filter(|(_, its)| its.thread == thread);
        let open = its.map(|(id, its)| permissions::OpenPermission {
            id: *id,
            state: its.state,
            asked_ms: its.asked_ms,
        });
        open.filter(|its| its.asks().is_some())
            .max_by_key(|its| (its.is_waiting(), its.asked_ms, its.id))
    }

    pub fn waiting_permission(
        &self,
        thread: ThreadId,
    ) -> Option<(PermissionId, &permissions::PermissionRequest)> {
        let its = self.open_permission(thread)?;
        let request = self.permissions.get(&its.id)?;
        its.is_waiting().then_some((its.id, request))
    }

    fn has_permission_of(&mut self, thread: ThreadId) {
        let open = self.open_permission(thread);
        if let Some(listed) = self.threads.get_mut(&thread) {
            listed.permission = open;
        }
    }
}

pub type NewestAgents = BTreeMap<String, NewestAgent>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewestAgent {
    pub version: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub elsewhere: BTreeMap<String, String>,
    pub as_of_ms: u64,
    pub trouble: Option<String>,
}

impl NewestAgent {
    pub fn on(&self, info: &WorkerInfo) -> &str {
        let its = info.system();
        let its = its.and_then(|system| self.elsewhere.get(system.name()));
        its.unwrap_or(&self.version)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "whose", rename_all = "snake_case")]
pub enum Whose {
    Thread {
        thread: ThreadId,
    },
    New {
        #[serde(flatten)]
        target: ThreadTarget,
        profile: ProfileId,
        on: Where,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantSkills {
    pub of: Whose,
    pub wait: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsThere {
    pub skills: Vec<Skill>,
    #[serde(rename = "can_turn_on", skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<OffSkill>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<Command>,
    pub is_all: bool,
    pub is_looking: bool,
}

pub type Threads = BTreeMap<ThreadId, Listed>;

pub fn ancestors(
    thread: ThreadId,
    parent: impl Fn(ThreadId) -> Option<ThreadId>,
) -> impl Iterator<Item = ThreadId> {
    let (mut seen, mut last) = (BTreeSet::from([thread]), thread);
    std::iter::from_fn(move || {
        last = parent(last).filter(|id| seen.insert(*id))?;
        Some(last)
    })
}

pub fn descendants<'a, Below: IntoIterator<Item = &'a ThreadId>>(
    thread: ThreadId,
    just_below: impl Fn(ThreadId) -> Below,
) -> Vec<ThreadId> {
    let mut found = vec![thread];
    let mut seen = BTreeSet::from([thread]);
    let mut next = 0;
    while let Some(parent) = found.get(next) {
        let its = just_below(*parent).into_iter();
        next += 1;
        found.extend(its.filter(|id| seen.insert(**id)));
    }
    found.remove(0);
    found
}

pub struct Families(BTreeMap<ThreadId, Vec<ThreadId>>);

impl Families {
    pub fn new(parents: impl IntoIterator<Item = (ThreadId, Option<ThreadId>)>) -> Self {
        let mut just_below = BTreeMap::<_, Vec<_>>::new();
        for (thread, parent) in parents {
            if let Some(parent) = parent {
                just_below.entry(parent).or_default().push(thread);
            }
        }
        Self(just_below)
    }

    pub fn of(all: &Threads) -> Self {
        Self::new(all.iter().map(|(id, its)| (*id, its.summary.parent)))
    }

    pub fn below(&self, thread: ThreadId) -> Vec<ThreadId> {
        descendants(thread, |id| self.0.get(&id).into_iter().flatten())
    }
}

pub fn family(all: &Threads, thread: ThreadId) -> Vec<ThreadId> {
    Families::of(all).below(thread)
}

pub fn archived_along(all: &Threads, thread: ThreadId) -> Vec<ThreadId> {
    match all.get(&thread).and_then(|its| its.target.space()) {
        Some(_) => vec![],
        None => family(all, thread),
    }
}

pub fn with_families(
    all: &BTreeMap<ThreadId, (ThreadTarget, Option<ThreadId>)>,
    target: impl Into<ThreadTarget>,
) -> BTreeSet<ThreadId> {
    let target = target.into();
    let parent = |id| all.get(&id)?.1.filter(|parent| all.contains_key(parent));
    let root = |id| ancestors(id, parent).last().unwrap_or(id);
    let of_target = all.iter().filter(|(_, (its, _))| *its == target);
    let roots: BTreeSet<_> = of_target.map(|(id, _)| root(*id)).collect();
    let all = all.keys().copied();
    all.filter(|id| roots.contains(&root(*id))).collect()
}

pub fn threads_in(index: &Index, target: impl Into<ThreadTarget>) -> Vec<ThreadId> {
    let target = target.into();
    let all = index.threads.iter();
    let open = all.filter(|(_, its)| its.target == target && its.summary.archived.is_none());
    let open: BTreeSet<_> = open.map(|(id, _)| *id).collect();
    let parent = |id| {
        let its = index.threads[&id].summary.parent;
        its.filter(|it| open.contains(it))
    };
    let top = |id| ancestors(id, parent).last().unwrap_or(id);
    let mut sorted: Vec<_> = open.iter().copied().collect();
    sorted.sort_by_cached_key(|id| (Reverse(top(*id)), *id));
    sorted
}

pub fn threads_below(all: &Threads, thread: ThreadId) -> Vec<ThreadId> {
    let is_archived = |id| {
        let its = all.get(&id);
        its.is_some_and(|its| its.summary.archived.is_some())
    };
    let mut below = family(all, thread);
    below.retain(|id| is_archived(*id) == is_archived(thread));
    below
}

pub fn read_with(index: &Index, thread: ThreadId) -> Vec<(ThreadId, u64)> {
    let has_news = |id: &ThreadId| {
        let news = index.notifications.unread.get(id);
        news.is_some_and(|news| !news.what.needs_you())
    };
    let its = index.threads.iter().filter(|(id, listed)| {
        let summary = &listed.summary;
        let is_below = summary.parent == Some(thread) && listed.status.is_unread;
        let is_it = **id == thread && summary.unread.is_some();
        let is_near = **id == thread || summary.parent == Some(thread);
        is_it || is_below || (is_near && has_news(id))
    });
    its.map(|(id, listed)| (*id, listed.summary.unread.unwrap_or(listed.summary.seq)))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub worker: DeviceId,
    #[serde(flatten)]
    pub target: ThreadTarget,
    pub summary: Summary,
    #[serde(default, skip_serializing_if = "There::is_plain")]
    pub there: There,
    #[serde(default, skip_serializing_if = "Status::is_plain")]
    pub status: Status,
    #[serde(default)]
    pub whats_new: Option<UnseenItems>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at_ms: Option<u64>,
    #[serde(
        default,
        deserialize_with = "lenient_de::or_usual",
        skip_serializing_if = "Option::is_none"
    )]
    pub automation: Option<ListedAutomation>,
    #[serde(skip)]
    pub permission: Option<permissions::OpenPermission>,
}

impl Listed {
    pub fn new(worker: DeviceId, target: impl Into<ThreadTarget>, summary: Summary) -> Self {
        Self {
            worker,
            target: target.into(),
            summary: summary.truncate(),
            there: There::default(),
            status: Status::default(),
            whats_new: Some(UnseenItems::default()),
            read_at_ms: None,
            automation: None,
            permission: None,
        }
        .with(There::default(), false)
    }

    pub fn is_hidden_automation(&self) -> bool {
        self.automation.is_some_and(|its| !its.promoted)
    }

    pub fn on(mut self, thread: ThreadId, info: Option<&WorkerInfo>) -> Self {
        self.there.held = info.and_then(|info| info.keeps_waiting(thread));
        self.there.is_stale &= info.is_some_and(|info| info.online);
        self.says_how_it_is(info.is_none_or(WorkerInfo::is_away));
        self
    }

    pub fn with(mut self, there: There, is_away: bool) -> Self {
        self.hears(there);
        self.says_how_it_is(is_away);
        self
    }

    pub fn changes(&mut self, change: impl FnOnce(&mut Summary)) {
        change(&mut self.summary);
        self.says_how_it_is(self.status.is_away);
    }

    pub fn asks_permission(&mut self, open: Option<permissions::OpenPermission>) {
        self.permission = open;
        self.says_how_it_is(self.status.is_away);
    }

    pub fn happens(&mut self, events: Vec<EventKind>, at_ms: u64) {
        self.changes(|summary| {
            let seq = summary.seq;
            for kind in events {
                let event = Event {
                    seq: summary.seq + 1,
                    at_ms,
                    kind,
                };
                let _ = summary.apply(&event);
            }
            summary.seq = seq;
        });
    }

    pub fn once_archived(&self, why: Archived) -> Vec<EventKind> {
        if self.summary.archived.is_some() {
            return vec![];
        }
        let stops = self
            .status
            .is_in_a_turn()
            .then(|| EventKind::turn_finished(TurnEnd::Interrupted, Usage::default()));
        let archived = EventKind::archived(why);
        stops.into_iter().chain([archived]).collect()
    }

    fn says_how_it_is(&mut self, is_away: bool) {
        let is_in_line = self.there.held.is_some();
        let there = OnItsDevice {
            is_in_line,
            is_away,
            has_left_something: !self.there.left.is_empty(),
        };
        let status = Status::of(&self.summary, there);
        let asks = self.permission.and_then(permissions::OpenPermission::asks);
        self.status = asks.map_or(status, |asks| status.asks_permission(asks));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PutAway {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for_you: Option<WaitsForYou>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_held: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expired_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectorSignIn {
    pub who: Option<String>,
    pub is_over: bool,
    pub since_ms: Option<u64>,
    pub scopes: Vec<String>,
    pub can_sign_out: bool,
}

impl News {
    #[must_use]
    pub fn at_the_door(mut self) -> Self {
        match &mut self {
            Self::All { index } => index.state.only_facts(),
            Self::State { state, .. } => state.only_facts(),
            _ => {}
        }
        self
    }
}

impl Index {
    pub fn lacks_its_sign_in(&self, whose: crate::shared::ToolOwner) -> bool {
        let is_signed_in = |id| self.sign_ins.contains_key(&id);
        self.state.signs_in(whose) && !whose.connector().is_some_and(is_signed_in)
    }

    pub fn card_of(&self, pr: &PullRequest) -> Option<&PrCard> {
        let by_name = pr.id().and_then(|id| self.prs.get(&id));
        by_name.or_else(|| self.prs.values().find(|card| card.url == pr.url))
    }

    pub fn apply(&mut self, news: News) {
        match news {
            News::All { index: all } => {
                *self = *all;
                let whose = self.permissions.values().map(|its| its.thread);
                for thread in whose.collect::<BTreeSet<_>>() {
                    self.has_permission_of(thread);
                }
            }
            News::State {
                state,
                questions,
                may_answer,
                views,
            } => {
                self.questions = questions;
                self.may_answer = may_answer;
                self.views = views;
                self.state = *state;
                let devices = &self.state.devices;
                self.workers.retain(|id, _| devices.contains_key(id));
                self.loads.retain(|id, _| devices.contains_key(id));
                self.apps.retain(|id, _| devices.contains_key(id));
                let profiles = &self.state.profiles;
                self.quotas.retain(|id, _| profiles.contains_key(id));
            }
            News::Thread { thread, listed } => {
                self.threads.insert(thread, *listed);
                self.has_permission_of(thread);
            }
            News::Space { space, summary } => {
                match summary {
                    Some(summary) => drop(self.spaces.insert(space, *summary)),
                    None => drop(self.spaces.remove(&space)),
                }
                self.state.spaces = spaces::refs(&self.spaces);
            }
            News::Artifact { artifact, summary } => match summary {
                Some(summary) => drop(self.artifacts.insert(artifact, *summary)),
                None => drop(self.artifacts.remove(&artifact)),
            },
            News::Automation {
                automation,
                summary,
            } => match summary {
                Some(summary) => drop(self.automations.insert(automation, *summary)),
                None => drop(self.automations.remove(&automation)),
            },
            News::AutomationFinding { run, finding } => match finding {
                Some(finding) => drop(self.automation_findings.insert(run, *finding)),
                None => drop(self.automation_findings.remove(&run)),
            },
            News::ThreadGone { thread } => {
                self.threads.remove(&thread);
                self.held_messages.remove(&thread);
                self.held_answers.remove(&thread);
                self.awaited_sign_ins.remove(&thread);
                self.permissions.retain(|_, its| its.thread != thread);
            }
            News::HeldMessages { thread, messages } => match messages.is_empty() {
                true => drop(self.held_messages.remove(&thread)),
                false => drop(self.held_messages.insert(thread, messages)),
            },
            News::HeldAnswers { thread, answers } => match answers.is_empty() {
                true => drop(self.held_answers.remove(&thread)),
                false => drop(self.held_answers.insert(thread, answers)),
            },
            News::AwaitedSignIns { thread, awaited } => match awaited.is_empty() {
                true => drop(self.awaited_sign_ins.remove(&thread)),
                false => drop(self.awaited_sign_ins.insert(thread, awaited)),
            },
            News::Permission {
                permission,
                request,
            } => {
                let was = match request {
                    Some(request) => {
                        let thread = request.thread;
                        self.permissions.insert(permission, *request);
                        Some(thread)
                    }
                    None => self.permissions.remove(&permission).map(|its| its.thread),
                };
                if let Some(thread) = was {
                    self.has_permission_of(thread);
                }
            }
            News::Starting { thread, starting } => match starting {
                Some(starting) => drop(self.starting.insert(thread, *starting)),
                None => drop(self.starting.remove(&thread)),
            },
            News::LeftTheList { threads } => {
                self.threads.retain(|id, _| !threads.contains(id));
            }
            News::Worker { worker, info } => {
                if !info.online {
                    self.loads.remove(&worker);
                }
                self.workers.insert(worker, *info);
            }
            News::Load { worker, load } => drop(self.loads.insert(worker, load)),
            News::App { app, info } => drop(self.apps.insert(app, info)),
            News::Quota { profile, readings } => drop(self.quotas.insert(profile, readings)),
            News::SignIns { sign_ins } => self.sign_ins = sign_ins,
            News::Models { profile, models } => match models {
                Some(models) => drop(self.models.insert(profile, models)),
                None => drop(self.models.remove(&profile)),
            },
            News::DeviceIs { device, state } => {
                derived_states::keep(&mut self.said().devices, device, state.map(|its| *its));
            }
            News::ProfileIs { profile, state } => {
                derived_states::keep(&mut self.said().profiles, profile, state.map(|its| *its));
            }
            News::ExtensionIs { extension, state } => {
                derived_states::keep(&mut self.said().extensions, extension, state);
            }
            News::TagIs { tag, state } => {
                if let Some(tags) = &mut self.said().tags {
                    derived_states::keep(tags, tag, state);
                }
            }
            News::Icons { icons } => self.icons = icons,
            News::ConnectorTools { connector, sum } => match sum {
                Some(sum) => drop(self.connector_tools.insert(connector, sum)),
                None => drop(self.connector_tools.remove(&connector)),
            },
            News::Connector { connector, state } => match state {
                Some(state) => drop(self.connectors.insert(connector, *state)),
                None => drop(self.connectors.remove(&connector)),
            },
            News::Service { extension, state } => match state {
                Some(state) => drop(self.services.insert(extension, *state)),
                None => drop(self.services.remove(&extension)),
            },
            News::AgentSignIn { profile, is } => {
                derived_states::keep(&mut self.agent_sign_ins, profile, is);
            }
            News::Todos { todos } => self.todos = todos,
            News::Pr { pr, card } => match card {
                Some(card) => drop(self.prs.insert(pr, *card)),
                None => drop(self.prs.remove(&pr)),
            },
            News::GitHub { github } => self.github = github,
            News::SkillSources { sources } => self.skill_sources = sources,
            News::ExtensionCatalogs { mark } => self.extension_catalogs = mark,
            News::Work { key, doing } => match doing {
                Some(doing) => drop(self.work.insert(key, doing)),
                None => drop(self.work.remove(&key)),
            },
            News::Waiting { waiting } => self.waiting = waiting,
            News::Updates {
                updates,
                underway,
                has_nightlies,
                can_share,
            } => {
                (self.updates, self.underway) = (Some(updates), underway);
                (self.has_nightlies, self.can_share) = (has_nightlies, can_share);
            }
            News::NewestAgents { newest_agents } => self.newest_agents = newest_agents,
            News::NewestCommands { newest_commands } => self.newest_commands = newest_commands,
            News::Notified {
                thread,
                notification: Some(is),
            } => drop(self.notifications.unread.insert(thread, *is)),
            News::Notified { thread, .. } => drop(self.notifications.unread.remove(&thread)),
            News::NotificationsSeen { at_ms } => self.notifications.seen_ms = at_ms,
            News::NotificationsCleared { at_ms } => self.notifications.cleared_ms = at_ms,
            News::UpdatesFinished { at_ms } => self.notifications.updated_ms = at_ms,
            News::Flags { unread } => self.notifications.flags = unread,
            News::LastHere { last_here } => self.last_here = last_here,
            News::SlowMove { slow_move } => self.slow_move = slow_move,
            News::PanelsOpened { newest_first } => self.panels_opened = Some(newest_first),
            News::ThreadOrder { order } => self.thread_order = Some(order),
            News::PagesUnread { unread } => self.pages_unread = unread,
            News::NotOnTheList { .. }
            | News::Alert { .. }
            | News::SignInAlert { .. }
            | News::DeviceAlert { .. }
            | News::DoorAlert { .. }
            | News::Moved { .. } => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "news", rename_all = "snake_case")]
pub enum News {
    All {
        index: Box<Index>,
    },
    State {
        state: Box<State>,
        #[serde(default)]
        questions: Vec<members::Question>,
        #[serde(default)]
        may_answer: BTreeSet<DeviceId>,
        #[serde(
            default,
            deserialize_with = "views::if_there",
            skip_serializing_if = "Option::is_none"
        )]
        views: Option<Vec<views::Place>>,
    },
    Thread {
        thread: ThreadId,
        listed: Box<Listed>,
    },
    ThreadGone {
        thread: ThreadId,
    },
    Space {
        space: SpaceId,
        summary: Option<Box<SpaceSummary>>,
    },
    Artifact {
        artifact: ArtifactId,
        summary: Option<Box<ArtifactSummary>>,
    },
    Automation {
        automation: AutomationId,
        summary: Option<Box<AutomationSummary>>,
    },
    AutomationFinding {
        run: AutomationRunId,
        finding: Option<Box<AutomationFinding>>,
    },
    HeldMessages {
        thread: ThreadId,
        #[serde(deserialize_with = "those_known")]
        messages: Vec<HeldMessage>,
    },
    HeldAnswers {
        thread: ThreadId,
        answers: Vec<HeldAnswer>,
    },
    Permission {
        permission: PermissionId,
        request: Option<Box<permissions::PermissionRequest>>,
    },
    AwaitedSignIns {
        thread: ThreadId,
        #[serde(deserialize_with = "those_known")]
        awaited: Vec<permissions::AwaitedSignIn>,
    },
    Starting {
        thread: ThreadId,
        starting: Option<Box<Starting>>,
    },
    LeftTheList {
        threads: Vec<ThreadId>,
    },
    NotOnTheList {
        thread: ThreadId,
        listed: Option<Box<Listed>>,
    },
    Worker {
        worker: DeviceId,
        info: Box<WorkerInfo>,
    },
    App {
        app: DeviceId,
        info: AppInfo,
    },
    Load {
        worker: DeviceId,
        load: SystemLoad,
    },
    Quota {
        profile: ProfileId,
        readings: Vec<Reading>,
    },
    Models {
        profile: ProfileId,
        models: Option<agents::ModelsOf>,
    },
    AgentSignIn {
        profile: ProfileId,
        is: Option<profiles::AgentSignIn>,
    },
    SignIns {
        sign_ins: BTreeMap<ConnectorId, ConnectorSignIn>,
    },
    DeviceIs {
        device: DeviceId,
        state: Option<Box<devices::DeviceState>>,
    },
    ProfileIs {
        profile: ProfileId,
        state: Option<Box<profiles::ProfileState>>,
    },
    ExtensionIs {
        extension: String,
        state: Option<extensions::ExtensionState>,
    },
    TagIs {
        tag: String,
        state: Option<devices::TagState>,
    },
    Icons {
        icons: BTreeMap<String, Icon>,
    },
    ConnectorTools {
        connector: ConnectorId,
        sum: Option<String>,
    },
    Connector {
        connector: ConnectorId,
        state: Option<Box<connectors::ConnectorState>>,
    },
    Service {
        extension: String,
        state: Option<Box<connectors::ConnectorState>>,
    },
    #[serde(rename = "wanted_sign_ins")]
    Todos {
        #[serde(rename = "wanted", deserialize_with = "those_known")]
        todos: Vec<todos::Todo>,
    },
    Pr {
        pr: PrId,
        card: Option<Box<PrCard>>,
    },
    #[serde(rename = "github")]
    GitHub {
        github: GitHub,
    },
    SkillSources {
        sources: Vec<skill_sources::SkillSource>,
    },
    ExtensionCatalogs {
        mark: String,
    },
    Work {
        key: background_jobs::JobKey,
        doing: Option<background_jobs::JobStatus>,
    },
    Waiting {
        waiting: Vec<members::Waiting>,
    },
    Updates {
        updates: updates::Updates,
        #[serde(default, deserialize_with = "those_known")]
        underway: Vec<updates::UpdateProgress>,
        #[serde(default)]
        has_nightlies: bool,
        #[serde(default)]
        can_share: bool,
    },
    NewestAgents {
        newest_agents: NewestAgents,
    },
    NewestCommands {
        newest_commands: BTreeMap<String, String>,
    },
    Alert {
        thread: ThreadId,
        why: Why,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        threads: Vec<ThreadId>,
    },
    SignInAlert {
        #[serde(flatten)]
        to: sign_ins::SignInTo,
    },
    DeviceAlert {
        device: DeviceId,
        about: TrustAlert,
    },
    DoorAlert {
        device: DeviceId,
    },
    Notified {
        thread: ThreadId,
        notification: Option<Box<Notification>>,
    },
    NotificationsSeen {
        at_ms: u64,
    },
    NotificationsCleared {
        at_ms: u64,
    },
    UpdatesFinished {
        at_ms: u64,
    },
    Flags {
        #[serde(deserialize_with = "those_known")]
        unread: Vec<flags::FlagEntry>,
    },
    LastHere {
        last_here: Option<LastHere>,
    },
    SlowMove {
        slow_move: Option<gateway_migration::SlowMove>,
    },
    PanelsOpened {
        newest_first: Vec<String>,
    },
    ThreadOrder {
        order: ThreadOrder,
    },
    PagesUnread {
        #[serde(
            default,
            deserialize_with = "known",
            skip_serializing_if = "BTreeMap::is_empty"
        )]
        unread: BTreeMap<PageKey, PageUnread>,
    },
    Moved {
        to: Box<Moved>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    NeedsYou,
    Failed,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnosis {
    pub report: String,
    pub problems: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnPage {
    pub summary: Summary,
    pub turns: Vec<Turn>,
    pub before: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "meh_proto::widget::by_seq"
    )]
    pub widgets: BTreeMap<u64, meh_proto::widget::Widget>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub widgets_complete: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ThreadNews {
    Turns {
        page: Box<TurnPage>,
    },
    Event {
        #[serde(deserialize_with = "lenient_de::event")]
        event: Event,
    },
    Widgets {
        #[serde(
            default,
            skip_serializing_if = "BTreeMap::is_empty",
            with = "meh_proto::widget::by_seq"
        )]
        widgets: BTreeMap<u64, meh_proto::widget::Widget>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        complete: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(u64, u64)>,
    },
    Live {
        live: Live,
    },
    CaughtUp,
    Offline,
    Gone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartThread {
    pub id: ThreadId,
    pub on: Where,
    #[serde(flatten, deserialize_with = "project_or_chat")]
    pub target: ThreadTarget,
    pub profile: ProfileId,
    pub choice: ModelChoice,
    pub content: Vec<Block>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Sender>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<meh_proto::artifact::ArtifactMessageOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "ExtensionMetadata::is_empty")]
    pub notes: ExtensionMetadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<MessageId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_wait: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub habitat: Option<HabitatKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_source: Option<PromptSource>,
}

fn project_or_chat<'de, D: serde::Deserializer<'de>>(from: D) -> Result<ThreadTarget, D::Error> {
    match ThreadTarget::deserialize(from)? {
        ThreadTarget::Space(_) => Err(serde::de::Error::custom(
            "a space starts its own thread, so name a project or a chat",
        )),
        target @ (ThreadTarget::Project(_) | ThreadTarget::Chat(_)) => Ok(target),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Starting {
    pub start: StartThread,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<DeviceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<MessageId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_begun: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SuggestionAct {
    Start,
    Here,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TerminalAction {
    Read,
    Type { bytes: Bytes },
    Resize { rows: u16, columns: u16 },
    Close,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerminalChunk {
    pub at: u64,
    pub bytes: Bytes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetch {
    pub port: u16,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default = "nothing")]
    pub body: Bytes,
}

fn nothing() -> Bytes {
    Bytes(vec![])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundAccount {
    pub harness: Harness,
    pub account: Account,
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundServer {
    pub id: String,
    pub name: String,
    pub server: McpServer,
    pub from: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub unset: BTreeSet<String>,
}

impl FoundServer {
    pub const IN_REPOSITORY: &str = ".mcp.json";

    pub fn settings_of(harness: Harness) -> String {
        format!("{}'s settings", harness.name())
    }

    pub fn program(from: &str) -> &str {
        from.strip_suffix("'s settings").unwrap_or(from)
    }

    pub fn is_from_own_settings(&self) -> bool {
        self.from != Self::IN_REPOSITORY
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundRepository {
    pub path: String,
    #[serde(default)]
    pub shown: String,
    pub name: String,
    pub remote: Option<String>,
    #[serde(default)]
    pub touched_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_for: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unstarted {
    pub path: String,
    #[serde(default)]
    pub shown: String,
    pub name: String,
    #[serde(default)]
    pub is_there: bool,
    #[serde(default)]
    pub files: Option<LooseFiles>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_repositories: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MadeProject {
    pub path: String,
    pub is_folder: bool,
}

impl<'de> Deserialize<'de> for MadeProject {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Path(String),
            Full {
                path: String,
                #[serde(default)]
                is_folder: bool,
            },
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Path(path) => Self {
                path,
                is_folder: false,
            },
            Wire::Full { path, is_folder } => Self { path, is_folder },
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LooseFiles {
    pub count: usize,
    pub bytes: u64,
    #[serde(default)]
    pub worth_a_look: Vec<LooseFile>,
    #[serde(default)]
    pub mark: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LooseFile {
    pub path: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloneFolders {
    pub own: String,
    pub found: Vec<CloneFolder>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneFolder {
    pub path: String,
    pub repositories: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsableProfile {
    pub id: ProfileId,
    pub name: String,
    pub harness: Harness,
    pub devices: Vec<String>,
    #[serde(default)]
    pub models: Vec<Model>,
    #[serde(default)]
    pub no_models_because: Option<String>,
    #[serde(default)]
    pub state: profiles::ProfileState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Commits {
    pub branch: String,
    pub commit: String,
    pub bundle: Bytes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct Finished {
    pub thread: ThreadId,
    pub parent: ThreadId,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub end: SubthreadEnd,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_you: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Box<Asks>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_space: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_chat: Option<ChatId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<Box<meh_proto::event::Delivered>>,
}

impl Finished {
    pub fn from_target(&self) -> Result<Option<ThreadTarget>, &'static str> {
        match (self.from_project, self.from_space, self.from_chat) {
            (None, None, None) => Ok(None),
            (Some(id), None, None) => Ok(Some(id.into())),
            (None, Some(id), None) => Ok(Some(id.into())),
            (None, None, Some(id)) => Ok(Some(id.into())),
            _ => Err("a subthread is in exactly one project, space or chat"),
        }
    }

    pub fn from(mut self, target: Option<ThreadTarget>) -> Self {
        self.from_project = target.and_then(|its| its.project());
        self.from_space = target.and_then(|its| its.space());
        self.from_chat = target.and_then(|its| its.chat());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct Asks {
    pub id: QuestionId,
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_the_person: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownProject {
    pub name: String,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_for_chats: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_folder: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeenFolder {
    pub path: String,
    pub repository: KnownProject,
    #[serde(default)]
    pub used_for: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Bytes>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "report", rename_all = "snake_case")]
pub enum Report {
    Hello {
        info: WorkerInfo,
        #[serde(with = "reported_threads")]
        threads: BTreeMap<ThreadId, (ThreadTarget, Summary)>,
        #[serde(default)]
        projects: BTreeMap<ProjectId, KnownProject>,
        #[serde(default)]
        profiles: PreserveUnknown<BTreeMap<ProfileId, Profile>>,
        #[serde(default)]
        there: BTreeMap<ThreadId, There>,
        #[serde(default)]
        parts: usize,
    },
    Threads {
        #[serde(with = "reported_threads")]
        threads: BTreeMap<ThreadId, (ThreadTarget, Summary)>,
        #[serde(default)]
        there: BTreeMap<ThreadId, There>,
    },
    Info {
        info: WorkerInfo,
    },
    Load {
        load: SystemLoad,
    },
    Answer {
        order: u64,
        #[serde(flatten, with = "sent")]
        result: RpcResult,
    },
    Thread {
        thread: ThreadId,
        #[serde(flatten)]
        target: ThreadTarget,
        summary: Box<Summary>,
    },
    There {
        thread: ThreadId,
        there: There,
    },
    ThreadGone {
        thread: ThreadId,
    },
    Trail {
        thread: ThreadId,
        trail: Box<ActivityLog>,
    },
    Event {
        thread: ThreadId,
        event: Event,
    },
    Live {
        thread: ThreadId,
        live: Live,
    },
    Quota {
        profile: ProfileId,
        readings: Vec<Reading>,
    },
    Models {
        models: BTreeMap<ProfileId, agents::ModelsSaid>,
    },
    Alert {},
    Terminal {
        terminal: String,
        chunk: TerminalChunk,
    },
    Ask {
        ask: u64,
        what: WorkerRequest,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reports {
    pub link: u64,
    pub reports: Vec<Report>,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Hidden(pub String);

impl<'de> Deserialize<'de> for Hidden {
    fn deserialize<D: serde::Deserializer<'de>>(said: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(said)? {
            serde_json::Value::String(text) => Ok(Self(text)),
            _ => Err(serde::de::Error::custom("a key has to be text")),
        }
    }
}

impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lent(pub BTreeMap<String, String>);

impl std::fmt::Debug for Lent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lent ")?;
        f.debug_set().entries(self.0.keys()).finish()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Linked {
    pub link: u64,
    #[serde(default)]
    pub threads_at_once: Option<usize>,
    #[serde(default)]
    pub knows_chats: bool,
}

pub const THREADS_AT_ONCE: usize = 500;

#[cfg(test)]
mod wire;

#[cfg(test)]
mod tests {
    use super::{
        updates::{Act, UpdateState, Updating},
        *,
    };
    use crate::build::Build;

    #[test]
    fn what_a_command_leaves_goes_to_and_from_older_devices() {
        let read = |text: &str| serde_json::from_str::<Option<PutAway>>(text).unwrap();
        assert_eq!(read("null"), None);
        assert_eq!(read(r#"{"unsaved":[]}"#), Some(PutAway::default()));
        let newer = read(r#"{"unsaved":[],"waits_for_you":"a_reason_from_later"}"#);
        assert_eq!(newer.unwrap().waits_for_you, Some(WaitsForYou::Unknown));
        let archived = serde_json::to_string(&PutAway::default()).unwrap();
        assert_eq!(archived, "{}");
    }

    #[test]
    fn a_family_ends_even_if_two_devices_disagree_who_is_above() {
        let [one, other] = [1, 2].map(ThreadId::made_at);
        let families = Families::new([(one, Some(other)), (other, Some(one))]);
        assert_eq!(families.below(one), [other]);
        assert_eq!(families.below(other), [one]);
        let parent = |id| Some(if id == one { other } else { one });
        assert!(ancestors(one, parent).eq([other]));
        let below_both = ThreadId::made_at(3);
        assert!(ancestors(below_both, parent).eq([one, other]));
        assert!(ancestors(one, |_| None).eq([]));
    }

    #[test]
    fn a_family_is_whole_however_many_projects_it_spans() {
        let [web, api] = [1, 2].map(|at| ThreadTarget::Project(ProjectId::made_at(at)));
        let [top, below, lowest, other] = [1, 2, 3, 4].map(ThreadId::made_at);
        let all = [
            (top, (web, None)),
            (below, (api, Some(top))),
            (lowest, (web, Some(below))),
            (other, (api, None)),
        ];
        let all = BTreeMap::from(all);
        assert_eq!(with_families(&all, web), [top, below, lowest].into());
        assert_eq!(with_families(&all, api), all.keys().copied().collect());
        assert_eq!(with_families(&all, ProjectId::made_at(3)), [].into());
    }

    #[test]
    fn an_agent_that_failed_says_why() {
        let failure = |is_outdated| AgentFailure {
            why: "no network".into(),
            is_outdated,
            is_given: false,
        };
        let missing = "Codex isn't installed yet: no network. It keeps trying";
        assert_eq!(failure(false).words("Codex"), missing);
        let outdated = "Codex is too old: no network. It keeps trying";
        assert_eq!(failure(true).words("Codex"), outdated);
    }

    fn says(new: &NewVersion, is_automatic: bool) -> Option<String> {
        Updating::by_itself(new, is_automatic).failure()
    }

    #[test]
    fn a_version_that_was_rolled_back_says_why() {
        let mut new = NewVersion {
            version: "0.4.4".into(),
            rolled_back: Some("stopped 3 times".into()),
            ..NewVersion::default()
        };
        let why = "0.4.4 stopped 3 times, so meh rolled it back.";
        let again = format!("{why} It'll try again within a day.");
        assert_eq!(says(&new, true), Some(again));
        assert_eq!(says(&new, false).as_deref(), Some(why));
        new.version = "0.4.4-dev.9".into();
        let why = "build 9 stopped 3 times, so meh rolled it back.";
        assert_eq!(says(&new, true).as_deref(), Some(why), "its app has it");
    }

    #[test]
    fn a_device_says_what_its_getting_and_what_didnt_work_there() {
        let build = |version: &str, sum: &str| Build {
            file: "mehd-linux-x64".into(),
            version: version.into(),
            sum: sum.into(),
            size: 7,
            ..Build::default()
        };
        let new = |sum: &str| NewVersion {
            version: "0.4.4".into(),
            sum: sum.into(),
            ..NewVersion::default()
        };
        assert!(new("a").brings(&build("0.4.4", "a")));
        assert!(!new("a").brings(&build("0.4.4", "another of that number")));

        let failed = |failed_ms, new: NewVersion| NewVersion {
            problem: Some("no network".into()),
            failed_ms,
            ..new
        };
        let crashed = |new: NewVersion| NewVersion {
            rolled_back: Some("crashed".into()),
            ..new
        };
        for new in [crashed(new("a")), failed(None, new("a"))] {
            assert!(!new.brings(&build("0.4.3", "b")));
        }

        let had_no_room = NewVersion {
            again_ms: Some(2),
            ..failed(Some(1), new("a"))
        };
        assert!(had_no_room.went_wrong());
        assert!(!had_no_room.went_back(), "it can still work");
        assert!(had_no_room.brings(&build("0.4.4", "a")), "it tries itself");
        let why = "0.4.4 is out. no network. It'll try again within a day.";
        assert_eq!(says(&had_no_room, true).as_deref(), Some(why));
    }

    #[test]
    fn a_step_from_a_newer_gateway_is_still_a_state() {
        let sent = r#"{"is": {"step": "resting", "later": 1}, "can": "update", "later": 1}"#;
        let read: UpdateState = serde_json::from_str(sent).unwrap();
        assert_eq!((read.is, read.can), (Updating::Unknown, Some(Act::Update)));
    }

    #[test]
    fn a_profile_only_a_newer_meh_knows_is_left_out_and_the_rest_is_read() {
        let key = serde_json::json!({"type": "api_key", "ends": "1234"});
        let profile = |harness: &str, account: &serde_json::Value| serde_json::json!({"name": harness, "harness": harness, "account": account});
        let known = ProfileId::made_at(1);
        let mut index = serde_json::to_value(Index::default()).unwrap();
        index["state"]["profiles"] = serde_json::json!({
            known.to_string(): profile("codex", &key),
            ProfileId::made_at(2).to_string(): profile("from_later", &key),
            ProfileId::made_at(3).to_string(): profile("codex", &serde_json::json!({"type": "from_later"})),
        });
        let State { profiles, .. } = &serde_json::from_value::<Index>(index).unwrap().state;
        assert!(profiles.keys().eq([&known]));
    }

    #[test]
    fn secrets_are_never_described_or_printed() {
        let bytes = Bytes(b"sk-ant-secret".into());
        let commands = [
            WorkerCommand::from(worker_commands::SetKey {
                harness: Harness::Codex,
                key: Hidden("sk-ant-secret".into()),
            }),
            worker_commands::Terminal {
                terminal: "t".into(),
                action: TerminalAction::Type { bytes },
            }
            .into(),
        ];
        for command in commands {
            let described = command.describe().unwrap();
            assert!(!described.contains("secret"), "{described}");
            let printed = format!("{command:?}");
            assert!(!printed.contains("sk-ant"), "{printed}");
            assert!(!printed.contains("115, 107"), "{printed}");
        }
        let lent = Lent(BTreeMap::from([("a key".into(), "sk-ant-secret".into())]));
        assert_eq!(format!("{lent:?}"), r#"Lent {"a key"}"#);
    }

    #[test]
    fn thread_news_turns_and_widgets_round_trip_with_numeric_seq_keys() {
        let widget = meh_proto::widget::Widget {
            title: "MEH-S".into(),
            link: None,
            blocks: vec![meh_proto::widget::WidgetBlock::Quiet {
                text: "last seen 1m ago".into(),
            }],
        };
        let summary = meh_testing::thread_summary("t", ProfileId::made_at(1), 1);
        let turns = ThreadNews::Turns {
            page: Box::new(TurnPage {
                summary,
                turns: vec![],
                before: None,
                widgets: BTreeMap::from([(5, widget.clone())]),
                widgets_complete: true,
            }),
        };
        let raw = serde_json::to_string(&turns).unwrap();
        let decoded: ThreadNews = serde_json::from_str(&raw).unwrap();
        assert_eq!(decoded, turns);

        let batch = ThreadNews::Widgets {
            widgets: BTreeMap::from([(11, widget)]),
            complete: true,
            range: Some((1, 12)),
        };
        let raw_batch = serde_json::to_string(&batch).unwrap();
        let decoded_batch: ThreadNews = serde_json::from_str(&raw_batch).unwrap();
        assert_eq!(decoded_batch, batch);
    }
}
