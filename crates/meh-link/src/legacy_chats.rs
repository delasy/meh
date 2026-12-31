#[cfg(test)]
mod tests;

use crate::{
    api::{
        Finished, GatewayRequest, Index, Listed, News, Report, StartThread, Starting,
        WorkerCommand, WorkerInfo, WorkerRequest,
        activity::{Activity, GetActivity, Part},
        settings::{Change, ChangeSettings},
        skills::{GetChatSkills, GetProjectSkills},
        threads::{ArchivedThread, ListThreads, ListedThread, SearchThreads, SearchTitles},
        usage::{TurnUsed, Used},
        worker_commands,
        worker_rpc::KnownThread,
    },
    search::Results,
    shared::{ChatRoom, Project, State},
};
use meh_proto::{
    id::{ChatId, ProjectId},
    thread::ThreadTarget,
};
use std::collections::{BTreeMap, BTreeSet};

pub trait Retarget {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget);
}

pub fn as_project(target: ThreadTarget) -> ThreadTarget {
    match target {
        ThreadTarget::Chat(id) => id.as_project().into(),
        ThreadTarget::Project(_) | ThreadTarget::Space(_) => target,
    }
}

pub fn as_chat_in(chats: &BTreeSet<ChatId>) -> impl Fn(ThreadTarget) -> ThreadTarget {
    |target| {
        let chat = target.project().map(ChatId::from_project);
        let chat = chat.filter(|id| chats.contains(id));
        chat.map_or(target, ThreadTarget::Chat)
    }
}

impl From<ChatRoom> for Project {
    fn from(chat: ChatRoom) -> Self {
        Self {
            name: chat.name(),
            is_for_chats: true,
            group: chat.group,
            limits: chat.limits,
            connectors: chat.connectors,
            choices: chat.choices,
            ..Self::default()
        }
    }
}

impl From<Project> for ChatRoom {
    fn from(project: Project) -> Self {
        Self {
            group: project.group,
            limits: project.limits,
            connectors: project.connectors,
            choices: project.choices,
        }
    }
}

impl State {
    pub fn is_legacy_chat(&self, project: ProjectId) -> bool {
        !self.projects.contains_key(&project)
            && self.chats.contains_key(&ChatId::from_project(project))
    }

    pub fn resolve_target(&self, target: impl Into<ThreadTarget>) -> ThreadTarget {
        let target = target.into();
        let chat = target.project().filter(|id| self.is_legacy_chat(*id));
        chat.map_or(target, |id| ChatId::from_project(id).into())
    }

    pub fn chat_ids(&self) -> BTreeSet<ChatId> {
        let chats = self.chats.keys().copied();
        chats
            .filter(|id| !self.projects.contains_key(&id.as_project()))
            .collect()
    }

    pub fn chats_to_projects(&mut self) {
        for (id, chat) in std::mem::take(&mut self.chats) {
            self.projects
                .entry(id.as_project())
                .or_insert_with(|| chat.into());
        }
    }

    pub fn projects_to_chats(&mut self) {
        let legacy = self.projects.extract_if(.., |_, its| its.is_for_chats);
        for (id, project) in legacy {
            self.chats
                .entry(ChatId::from_project(id))
                .or_insert_with(|| project.into());
        }
    }
}

impl WorkerInfo {
    pub fn takes_chat(&self, chat: ChatId) -> bool {
        self.threads.knows_chats || self.projects.has.contains(&chat.as_project())
    }

    fn projects_to_chats(&mut self, state: &State) {
        if self.threads.knows_chats {
            self.projects.has.retain(|id| !state.is_legacy_chat(*id));
        }
    }

    pub fn chats_to_projects(&mut self, chats: &BTreeSet<ChatId>) {
        if self.threads.knows_chats {
            let chats = chats.iter().map(|id| id.as_project());
            self.projects.has.extend(chats);
        }
    }
}

impl Index {
    pub fn projects_to_chats(&mut self) {
        self.state.projects_to_chats();
        self.resolve_chat_targets();
    }

    pub fn resolve_chat_targets(&mut self) {
        for info in self.workers.values_mut() {
            info.projects_to_chats(&self.state);
        }
        let resolve = |target| self.state.resolve_target(target);
        self.threads.retarget(&resolve);
        self.starting.retarget(&resolve);
    }

    pub fn chats_to_projects(&mut self) {
        let chats = self.state.chat_ids();
        for info in self.workers.values_mut() {
            info.chats_to_projects(&chats);
        }
        self.state.chats_to_projects();
        self.threads.retarget(&as_project);
        self.starting.retarget(&as_project);
        self.knows_chats = false;
    }
}

impl GetChatSkills {
    pub fn as_project(&self) -> GetProjectSkills {
        GetProjectSkills {
            project: self.chat.as_project(),
            profile: self.profile,
            on: self.on.clone(),
            wait: self.wait,
        }
    }
}

impl ChangeSettings {
    pub fn chats_to_projects(&mut self) {
        for change in &mut self.changes {
            if let Change::ChatChoice { chat, by, choice } = change {
                *change = Change::ProjectChoice {
                    project: chat.as_project(),
                    by: std::mem::take(by),
                    choice: choice.take(),
                };
            }
        }
    }
}

impl Activity {
    pub fn projects_to_chats(&mut self, chats: &BTreeSet<ChatId>) {
        let moved = self
            .projects
            .extract_if(.., |part| chats.contains(&ChatId::from_project(part.id)));
        for part in moved {
            self.part_counts.projects = self.part_counts.projects.saturating_sub(1);
            self.part_counts.chats += 1;
            self.chats.push(Part {
                id: ChatId::from_project(part.id),
                name: part.name,
                amounts: part.amounts,
            });
        }
    }

    pub fn chats_to_projects(&mut self) {
        self.part_counts.projects += std::mem::take(&mut self.part_counts.chats);
        let chats = std::mem::take(&mut self.chats).into_iter();
        self.projects.extend(chats.map(|part| Part {
            id: part.id.as_project(),
            name: part.name,
            amounts: part.amounts,
        }));
    }
}

impl<T: Retarget> Retarget for Box<T> {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        (**self).retarget(change);
    }
}

impl<T: Retarget> Retarget for Option<T> {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        self.iter_mut().for_each(|its| its.retarget(change));
    }
}

impl<T: Retarget> Retarget for Vec<T> {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        self.iter_mut().for_each(|its| its.retarget(change));
    }
}

impl<K, V: Retarget> Retarget for BTreeMap<K, V> {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        self.values_mut().for_each(|its| its.retarget(change));
    }
}

impl<T> Retarget for (ThreadTarget, T) {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        self.0.retarget(change);
    }
}

impl Retarget for ThreadTarget {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        *self = change(*self);
    }
}

macro_rules! has_a_target {
    ($($holder:ty),+ $(,)?) => {$(
        impl Retarget for $holder {
            fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
                self.target.retarget(change);
            }
        }
    )+};
}

has_a_target!(
    Listed,
    StartThread,
    TurnUsed,
    Used,
    ArchivedThread,
    worker_commands::Skills,
);

macro_rules! has_a_target_filter {
    ($($holder:ty),+ $(,)?) => {$(
        impl Retarget for $holder {
            fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
                let target = self.target().map(change);
                self.project = target.and_then(|its| its.project());
                self.chat = target.and_then(|its| its.chat());
            }
        }
    )+};
}

has_a_target_filter!(ListThreads, SearchTitles, GetActivity);

impl Retarget for SearchThreads {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        let target = self.target().map(change);
        self.only_in(target);
    }
}

impl Retarget for Starting {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        self.start.retarget(change);
    }
}

impl Retarget for Finished {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        let project = self.from_project.map(|id| change(id.into()));
        let chat = self.from_chat.map(|id| change(id.into()));
        if let Some(target) = project.xor(chat) {
            self.from_project = target.project();
            self.from_chat = target.chat();
        }
    }
}

macro_rules! has_a_listed {
    ($($holder:ty),+ $(,)?) => {$(
        impl Retarget for $holder {
            fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
                self.listed.retarget(change);
            }
        }
    )+};
}

has_a_listed!(ListedThread, KnownThread);

impl Retarget for Results {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        if let Self::Hits { threads, .. } = self {
            threads.retarget(change);
        }
    }
}

impl Retarget for WorkerRequest {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        match self {
            Self::Computers(its) => its.target.retarget(change),
            Self::Profiles(its) => its.target.retarget(change),
            Self::Projects(its) => its.target.retarget(change),
            Self::Threads(its) => its.target.retarget(change),
            Self::Start(its) => its.start.retarget(change),
            Self::Search(its) => {
                its.search.retarget(change);
                its.in_group_of.retarget(change);
            }
            Self::Finished(its) => its.finished.retarget(change),
            Self::TurnsUsed(its) => its.turns.retarget(change),
            Self::Thread(_)
            | Self::Pr(_)
            | Self::OpenPr(_)
            | Self::Pushed(_)
            | Self::ChangePr(_)
            | Self::WantSkill(_)
            | Self::GitHubToken(_)
            | Self::Mismatches(_)
            | Self::Measured(_)
            | Self::TryExtension(_)
            | Self::ReadPanel(_)
            | Self::Permission(_)
            | Self::SpaceMemory(_)
            | Self::ReadSpaceContext(_)
            | Self::ReadSpaceFile(_)
            | Self::UpdateSpace(_)
            | Self::Describe(_)
            | Self::Commits(_)
            | Self::ReadSettings(_)
            | Self::CreateArtifact(_)
            | Self::EditArtifact(_)
            | Self::ReadArtifact(_)
            | Self::MutateArtifactState(_)
            | Self::ListArtifacts(_)
            | Self::ManageArtifact(_)
            | Self::ListAutomations(_)
            | Self::ProposeCreateAutomation(_)
            | Self::ProposeUpdateAutomation(_)
            | Self::ReportAutomationRun(_)
            | Self::EvalArtifact(_) => {}
        }
    }
}

impl Retarget for Report {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        match self {
            Self::Hello { threads, .. } | Self::Threads { threads, .. } => threads.retarget(change),
            Self::Thread { target, .. } => target.retarget(change),
            Self::Ask { what, .. } => what.retarget(change),
            Self::Info { .. }
            | Self::Load { .. }
            | Self::Answer { .. }
            | Self::There { .. }
            | Self::ThreadGone { .. }
            | Self::Trail { .. }
            | Self::Event { .. }
            | Self::Live { .. }
            | Self::Quota { .. }
            | Self::Models { .. }
            | Self::Alert {}
            | Self::Terminal { .. } => {}
        }
    }
}

impl Retarget for WorkerCommand {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        match self {
            Self::Skills(its) => its.retarget(change),
            Self::KnownRepositories(_)
            | Self::KnownCloneFolders(_)
            | Self::LookForNew(_)
            | Self::CloneTo(_)
            | Self::UseFolder(_)
            | Self::Checkout(_)
            | Self::FindAccounts(_)
            | Self::FindServers(_)
            | Self::UseAgent(_)
            | Self::UpdateAgent(_)
            | Self::Models(_)
            | Self::ReadGuide(_)
            | Self::ReadGuidePart(_)
            | Self::ReadGuideFile(_)
            | Self::FindProjectIcon(_)
            | Self::SetKey(_)
            | Self::BeginAgentSignIn(_)
            | Self::WhoSignedIn(_)
            | Self::UseAgentPlatform(_)
            | Self::DebugReport(_)
            | Self::Diagnose(_)
            | Self::LookForUpdate(_)
            | Self::Update(_)
            | Self::TakeBuild(_)
            | Self::TakePart(_)
            | Self::PullBuild(_)
            | Self::CouldHost(_)
            | Self::CanReach(_)
            | Self::CheckExtension(_)
            | Self::CreateSpaceFolder(_)
            | Self::DeleteSpaceFolder(_)
            | Self::ReadSpaceMemory(_)
            | Self::WriteSpaceMemory(_)
            | Self::ReadSpaceFiles(_)
            | Self::WriteSpaceFile(_)
            | Self::RemoveSpaceFile(_)
            | Self::Terminal(_) => {}
        }
    }
}

impl Retarget for GatewayRequest {
    fn retarget(&mut self, change: &impl Fn(ThreadTarget) -> ThreadTarget) {
        match self {
            Self::Others(its) => its.are.retarget(change),
            Self::Start(its) => its.start.retarget(change),
            Self::StartInSandbox(its) => its.start.start.retarget(change),
            Self::Search(its) => {
                its.search.retarget(change);
                its.targets.retarget(change);
            }
            Self::Finished(its) => its.finished.retarget(change),
            Self::Worker(its) => its.command.retarget(change),
            Self::State(_)
            | Self::Notice(_)
            | Self::NewestAgents(_)
            | Self::Lend(_)
            | Self::TryChatGpt(_)
            | Self::LookAtConnector(_)
            | Self::CancelElicitation(_)
            | Self::Elicit(_)
            | Self::DescribeConnector(_)
            | Self::CopyOfSkill(_)
            | Self::LookAtFolder(_)
            | Self::MakeProject(_)
            | Self::SecretsOfFound(_)
            | Self::TakeOver(_)
            | Self::Moved(_)
            | Self::Pr(_)
            | Self::Prs(_)
            | Self::Checked(_)
            | Self::FoundPr(_)
            | Self::Skills(_)
            | Self::Thread(_)
            | Self::ShowScreen(_)
            | Self::Read(_)
            | Self::Turns(_)
            | Self::Turn(_)
            | Self::WidgetSteps(_)
            | Self::Trail(_)
            | Self::Things(_)
            | Self::SendFile(_)
            | Self::Watch(_)
            | Self::Answered(_)
            | Self::Describe(_)
            | Self::Commits(_)
            | Self::SurfaceArtifactDiagnostic(_)
            | Self::ArchiveWithParent(_)
            | Self::Spaces(_)
            | Self::StartSpace(_) => {}
        }
    }
}

impl GatewayRequest {
    pub fn chats_to_projects(&mut self) {
        if let Self::State(its) = self {
            its.state.chats_to_projects();
        }
        self.retarget(&as_project);
    }

    pub fn projects_to_chats(&mut self, chats: &BTreeSet<ChatId>) {
        if let Self::State(its) = self {
            its.state.projects_to_chats();
        }
        self.retarget(&as_chat_in(chats));
    }
}

impl News {
    pub fn projects_to_chats(&mut self, known: &State) {
        let resolve = |target| known.resolve_target(target);
        match self {
            Self::All { index } => index.projects_to_chats(),
            Self::State { state, .. } => state.projects_to_chats(),
            Self::Thread { listed, .. } => listed.retarget(&resolve),
            Self::NotOnTheList { listed, .. } => listed.retarget(&resolve),
            Self::Starting { starting, .. } => starting.retarget(&resolve),
            Self::Worker { info, .. } => info.projects_to_chats(known),
            Self::ThreadGone { .. }
            | Self::Space { .. }
            | Self::Artifact { .. }
            | Self::Automation { .. }
            | Self::AutomationFinding { .. }
            | Self::HeldMessages { .. }
            | Self::HeldAnswers { .. }
            | Self::Permission { .. }
            | Self::AwaitedSignIns { .. }
            | Self::LeftTheList { .. }
            | Self::App { .. }
            | Self::Load { .. }
            | Self::Quota { .. }
            | Self::Models { .. }
            | Self::AgentSignIn { .. }
            | Self::SignIns { .. }
            | Self::DeviceIs { .. }
            | Self::ProfileIs { .. }
            | Self::ExtensionIs { .. }
            | Self::TagIs { .. }
            | Self::Icons { .. }
            | Self::ConnectorTools { .. }
            | Self::Connector { .. }
            | Self::Service { .. }
            | Self::Todos { .. }
            | Self::Pr { .. }
            | Self::GitHub { .. }
            | Self::SkillSources { .. }
            | Self::ExtensionCatalogs { .. }
            | Self::Work { .. }
            | Self::Waiting { .. }
            | Self::Updates { .. }
            | Self::NewestAgents { .. }
            | Self::NewestCommands { .. }
            | Self::Alert { .. }
            | Self::SignInAlert { .. }
            | Self::DeviceAlert { .. }
            | Self::DoorAlert { .. }
            | Self::Notified { .. }
            | Self::NotificationsSeen { .. }
            | Self::NotificationsCleared { .. }
            | Self::UpdatesFinished { .. }
            | Self::Flags { .. }
            | Self::LastHere { .. }
            | Self::SlowMove { .. }
            | Self::PanelsOpened { .. }
            | Self::ThreadOrder { .. }
            | Self::PagesUnread { .. }
            | Self::Moved { .. } => {}
        }
    }

    pub fn chats_to_projects(&mut self, chats: &BTreeSet<ChatId>) {
        match self {
            Self::All { index } => index.chats_to_projects(),
            Self::State { state, .. } => state.chats_to_projects(),
            Self::Thread { listed, .. } => listed.retarget(&as_project),
            Self::NotOnTheList { listed, .. } => listed.retarget(&as_project),
            Self::Starting { starting, .. } => starting.retarget(&as_project),
            Self::Worker { info, .. } => info.chats_to_projects(chats),
            Self::ThreadGone { .. }
            | Self::Space { .. }
            | Self::Artifact { .. }
            | Self::Automation { .. }
            | Self::AutomationFinding { .. }
            | Self::HeldMessages { .. }
            | Self::HeldAnswers { .. }
            | Self::Permission { .. }
            | Self::AwaitedSignIns { .. }
            | Self::LeftTheList { .. }
            | Self::App { .. }
            | Self::Load { .. }
            | Self::Quota { .. }
            | Self::Models { .. }
            | Self::AgentSignIn { .. }
            | Self::SignIns { .. }
            | Self::DeviceIs { .. }
            | Self::ProfileIs { .. }
            | Self::ExtensionIs { .. }
            | Self::TagIs { .. }
            | Self::Icons { .. }
            | Self::ConnectorTools { .. }
            | Self::Connector { .. }
            | Self::Service { .. }
            | Self::Todos { .. }
            | Self::Pr { .. }
            | Self::GitHub { .. }
            | Self::SkillSources { .. }
            | Self::ExtensionCatalogs { .. }
            | Self::Work { .. }
            | Self::Waiting { .. }
            | Self::Updates { .. }
            | Self::NewestAgents { .. }
            | Self::NewestCommands { .. }
            | Self::Alert { .. }
            | Self::SignInAlert { .. }
            | Self::DeviceAlert { .. }
            | Self::DoorAlert { .. }
            | Self::Notified { .. }
            | Self::NotificationsSeen { .. }
            | Self::NotificationsCleared { .. }
            | Self::UpdatesFinished { .. }
            | Self::Flags { .. }
            | Self::LastHere { .. }
            | Self::SlowMove { .. }
            | Self::PanelsOpened { .. }
            | Self::ThreadOrder { .. }
            | Self::PagesUnread { .. }
            | Self::Moved { .. } => {}
        }
    }
}
