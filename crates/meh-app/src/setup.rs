pub mod add_device;
mod bring;
mod clones;
mod extensions;
pub mod first_run;
mod handoff;
mod installer;
mod let_in;
mod like_ssh;
mod meet;
mod new_project;
mod profile;
mod reach;
pub mod servers;
mod stage;
mod welcome;

use crate::{
    face::Face,
    hub::{Hub, Status},
    look::look,
    names,
    over::Then,
    rows::{self, Row},
    shell::{At, Shell},
    terminal::Terminal,
    titlebar,
    ui::{self, Weight, busy, failed, mono, sentence, trouble_line, working},
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};
use meh_client::acts::{AddsProfiles, NotDone};
use meh_client::{connectors, now_ms, reach::nobody_answers_at, words};
use meh_desktop::{
    installer::Installer,
    setup::{self, Listing, Offer, Sources},
    ssh,
    standing::Standing,
    wsl,
};
use meh_link::{
    api::{
        CloneFolders, ErrorCode, Index,
        agents::Presence,
        devices::{DeviceState, GetIndex},
        extensions::OfferedExtension,
        profiles::{AddProfile, GetAccounts, ProfileSource, SignedInAccount},
        projects::{AddProject, AddProjectFrom, ProjectOffer, StartProject, UseProjectFolder},
    },
    client::{self, Client, ClientError, Paired},
    habitat::{HabitatKind, is_signed_in_on},
    keys::DeviceKey,
    pairing::Code,
    problem::Reason,
    shared::{GITHUB, UsedIn},
};
use meh_proto::{
    id::{DeviceId, ProfileId, ProjectId},
    profile::Harness,
};
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use {
    add_device::NewDevice,
    bring::Bring,
    let_in::LetIn,
    like_ssh::Place,
    meet::Looking,
    new_project::Making,
    profile::Adding,
    reach::{Reaching, SwitchTo},
    stage::Stage,
};

const TO_ADD_A_PROFILE: Pixels = px(540.);

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Here,
    Wsl(String),
}

pub enum Step {
    Bring(Box<Bring>),
    Clones {
        worker: DeviceId,
        folders: Option<CloneFolders>,
        moves: bool,
    },
    Folder {
        project: ProjectId,
        worker: DeviceId,
        moves: bool,
    },
    Welcome,
    Meet,
    LetIn(Box<LetIn>),
    LikeSsh(Place),
    Choose,
    Another {
        whose: Whose,
        code: Code,
        by_hand: bool,
        typed: usize,
    },
    TooHere {
        place: Pick,
        settles: Option<DeviceId>,
    },
    Project {
        worker: Option<DeviceId>,
        listing: Listing,
        chosen: Option<Offer>,
    },
    Extensions {
        offers: Vec<OfferedExtension>,
    },
    New(Making),
    Computer(Box<NewDevice>),
    Joined {
        worker: DeviceId,
        agents: Agents,
    },
    Profile(Adding),
    Connector,
    Skills,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Own,
    New,
    Either,
}

#[derive(Default)]
pub struct Agents {
    found: Option<Vec<SignedInAccount>>,
    asked: Option<Vec<String>>,
}

fn added(found: SignedInAccount) -> AddProfile {
    let SignedInAccount {
        harness, account, ..
    } = found;
    AddProfile {
        id: ProfileId::made_at(now_ms()),
        group: None,
        from: ProfileSource::Found { harness, account },
    }
}

impl Agents {
    fn asks(&mut self, its: &DeviceState) -> bool {
        let installed = its.agents_here();
        let has_some = !installed.is_empty() || its.has_its_agents;
        if !its.is_online() || !has_some || self.asked.as_ref() == Some(&installed) {
            return false;
        }
        self.asked = Some(installed);
        true
    }
}

pub struct Settling {
    gateway: DeviceId,
    agents: Agents,
}

pub struct Setup {
    pub id: u64,
    pub step: Step,
    pub face: Option<Entity<Face>>,
    pub picked: Option<Pick>,
    pub here: Option<Standing>,
    pub systems: Option<Vec<wsl::System>>,
    pub looking: Option<Looking>,
    pub servers: Vec<String>,
    pub shares: Option<bool>,
    pub stage: Stage,
    pub field: Entity<InputState>,
    pub second: Entity<InputState>,
    pub waiting: bool,
    pub trouble: Option<String>,
    pub group: Option<String>,
    pub used_in: UsedIn,
    pub leaving: Option<String>,
    pub reaching: Option<Reaching>,
    pub switch_to: Option<SwitchTo>,
    pub shows_every_system: bool,
    pub is_a_device: bool,
    pub is_a_copy: bool,
    pub is_back: bool,
    pub before: Option<Box<Setup>>,
    pub installer: Option<Result<Installer, String>>,
}

pub enum Moved {
    No,
    Done,
    Connected(DeviceId),
    AskAccounts(DeviceId),
    Installed,
    AskProjects(Sources),
    Joined(DeviceId),
    Paired(Vec<DeviceId>),
}

fn new_field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<InputState> {
    let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    listen(&field, window, cx);
    field
}

pub fn listen(field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Shell>) {
    cx.subscribe_in(field, window, |shell, _, event, window, cx| match event {
        InputEvent::PressEnter { .. } => shell.setup_next(window, cx),
        InputEvent::Change => {
            shell.setup_typed(window, cx);
            shell.offer_servers(window, cx);
        }
        InputEvent::Blur => shell.left_the_server(window, cx),
        InputEvent::Focus => {}
    })
    .detach();
}

impl Step {
    pub fn another(whose: Whose) -> Self {
        Self::Another {
            whose,
            code: Code::generate(),
            by_hand: false,
            typed: 0,
        }
    }
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn standing_here() -> Option<Standing> {
    (!wsl::is_here()).then(setup::standing_here).flatten()
}

impl Setup {
    pub fn again(hub: &Entity<Hub>, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut setup = Self::another_gateway(hub, window, cx);
        setup.step = Step::another(Whose::Either);
        setup.start_typing("atlas", window, cx);
        setup
    }

    pub fn another_gateway(
        hub: &Entity<Hub>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let leaving = Some(hub.read(cx).gateway_name());
        Self {
            leaving,
            ..Self::unpaired(hub, window, cx)
        }
    }

    pub fn new(
        step: Step,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        Self {
            id: next_id(),
            step,
            face: None,
            picked: None,
            here: None,
            systems: Some(vec![]),
            looking: None,
            servers: vec![],
            shares: None,
            stage: Stage::Asking,
            field: new_field(placeholder, window, cx),
            second: new_field("ABC234", window, cx),
            waiting: false,
            trouble: None,
            group: None,
            used_in: UsedIn::default(),
            leaving: None,
            reaching: None,
            switch_to: None,
            shows_every_system: false,
            is_a_device: false,
            is_a_copy: false,
            is_back: false,
            before: None,
            installer: None,
        }
    }

    pub fn start_typing(&self, like: &'static str, window: &mut Window, cx: &mut Context<Shell>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(like, window, cx);
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
    }

    pub fn first(hub: &Entity<Hub>, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut setup = Self::unpaired(hub, window, cx);
        setup.step = Step::Meet;
        if !hub.read(cx).prefs.welcomed {
            setup.step = Step::Welcome;
            setup.face = Some(cx.new(|_| Face::new()));
        }
        setup
    }

    fn unpaired(hub: &Entity<Hub>, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        look_for_systems(cx);
        let answered = hub.read(cx).prefs.diagnostics.share.unwrap_or_default();
        Self {
            face: Some(cx.new(|_| Face::beside_questions())),
            here: standing_here(),
            systems: (!wsl::is_here()).then(Vec::new),
            shares: meh_telemetry::is_built_in().then_some(answered),
            ..Self::new(Step::Choose, "https://…", window, cx)
        }
    }

    pub fn worker(&self) -> Option<DeviceId> {
        match &self.step {
            Step::Profile(adding) => adding.signing_in_on(),
            Step::Joined { worker, .. } => Some(*worker),
            _ => None,
        }
    }

    pub fn is_dialog(&self) -> bool {
        !self.is_first_run() && !matches!(self.step, Step::Project { .. })
    }

    fn leaves_when_you_click_away(&self) -> bool {
        matches!(&self.step, Step::Profile(adding) if adding.is_choosing())
    }

    pub fn is_first_run(&self) -> bool {
        self.face.is_some()
    }

    pub fn closable(&self) -> bool {
        let is_done = match &self.step {
            Step::Joined { .. } => true,
            Step::Profile(adding) => adding.has_added_it(),
            _ => false,
        };
        !self.is_first_run() && !is_done
    }

    pub fn profile(
        adding: Adding,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        Self {
            group,
            ..Self::new(Step::Profile(adding), "", window, cx)
        }
    }

    pub fn connector(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self::new(Step::Connector, "https://mcp.example.com", window, cx)
    }

    pub fn skills(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self::new(Step::Skills, "getsentry/skills", window, cx)
    }

    pub fn hub_changed(&mut self, hub: &Entity<Hub>, cx: &App) -> Moved {
        let hub = hub.read(cx);
        let was_let_in = self.stage.is_let_in();
        self.stage = self.stage.with(&hub.status);
        match &mut self.step {
            Step::Choose | Step::LetIn(_) | Step::Another { .. } if self.stage.is_let_in() => {
                match &hub.status {
                    Status::Online if hub.index.state.real_projects().next().is_some() => {
                        Moved::Done
                    }
                    Status::Online => {
                        let gateway = hub.link.as_ref().map(|link| link.paired().gateway);
                        gateway.map_or(Moved::No, Moved::Connected)
                    }
                    Status::TooOld => Moved::Done,
                    Status::Connecting
                    | Status::Offline(_)
                    | Status::Refused(_)
                    | Status::Suspended => Moved::No,
                }
            }
            Step::Choose | Step::LetIn(_) | Step::Another { .. } if was_let_in => {
                self.waiting = false;
                if let Status::Refused(why) = &hub.status {
                    self.trouble = Some(why.clone());
                }
                Moved::No
            }
            Step::Profile(adding) if adding.has_its_agent(hub) => Moved::Installed,
            Step::Computer(new) => match new.has_paired(&hub.index.state.devices) {
                Some(devices) => Moved::Paired(devices),
                None => new
                    .has_joined(&hub.index, self.reaching.is_some())
                    .map_or(Moved::No, Moved::Joined),
            },
            Step::New(making) => {
                making.worker = making.worker.or(online(hub).first().copied());
                Moved::No
            }
            Step::Joined { worker, agents } => match agents.asks(&hub.index.device(*worker)) {
                true => Moved::AskAccounts(*worker),
                false => Moved::No,
            },
            Step::Project {
                worker, listing, ..
            } => {
                *worker = worker.or_else(|| online(hub).first().copied());
                let asks = listing.asks(*worker, connectors::who_uses(&hub.index, GITHUB));
                asks.map_or(Moved::No, Moved::AskProjects)
            }
            _ => Moved::No,
        }
    }
}

pub fn online(hub: &Hub) -> Vec<DeviceId> {
    let all = hub.index.workers.keys().copied();
    all.filter(|id| hub.index.device(*id).is_online()).collect()
}

fn look_for_systems(cx: &mut Context<Shell>) {
    if !wsl::is_here() {
        return;
    }
    let systems = cx.background_spawn(async { wsl::systems() });
    cx.spawn(async move |shell, cx| {
        let systems = systems.await;
        let _ = shell.update(cx, |shell, cx| shell.found_systems(systems, cx));
    })
    .detach();
}

impl Shell {
    pub fn setup_moved(&mut self, moved: Moved, window: &mut Window, cx: &mut Context<Self>) {
        let settles = match &moved {
            Moved::Done if self.hub.read(cx).status == Status::Online => Some(None),
            Moved::Connected(gateway) => Some(Some(*gateway)),
            _ => None,
        };
        if let Some(settles) = settles
            && let Some(place) = self.may_run_here_too()
            && let Some(setup) = &mut self.setup
        {
            setup.waiting = false;
            setup.step = Step::TooHere { place, settles };
            return cx.notify();
        }
        match moved {
            Moved::No => {}
            Moved::Done => {
                self.say_it_shares_anyway(cx);
                self.close_setup(window, cx);
            }
            Moved::Paired(devices) => {
                self.close_setup(window, cx);
                if let [app] = devices[..] {
                    let name = self.hub.read(cx).device_name(app);
                    self.done_unseen(format!("{name} connected"), cx);
                }
            }
            Moved::Connected(gateway) => {
                self.say_it_shares_anyway(cx);
                self.settling = Some(Settling {
                    gateway,
                    agents: Agents::default(),
                });
                let face = self.setup.take().and_then(|setup| setup.face);
                let next = self.project_step(window, cx);
                self.setup = Some(Setup { face, ..next });
                self.setup_shown(window, cx);
                self.settle(window, cx);
            }
            Moved::AskAccounts(worker) => self.find_accounts(worker, window, cx),
            Moved::Installed => self.agent_installed(window, cx),
            Moved::AskProjects(of) => self.list_projects(of, window, cx),
            Moved::Joined(worker) => {
                if let Some(setup) = &mut self.setup {
                    (setup.waiting, setup.trouble, setup.reaching) = (false, None, None);
                    setup.is_back = matches!(&setup.step, Step::Computer(new) if new.knew(worker));
                    setup.step = Step::Joined {
                        worker,
                        agents: Agents::default(),
                    };
                    let step = setup.hub_changed(&self.hub.clone(), cx);
                    self.setup_moved(step, window, cx);
                }
            }
        }
    }

    fn new_agents(&mut self, on: DeviceId) -> Option<&mut Agents> {
        if let Some(Setup {
            step: Step::Joined { worker, agents },
            ..
        }) = &mut self.setup
            && *worker == on
        {
            return Some(agents);
        }
        let settling = self.settling.as_mut();
        let settling = settling.filter(|settling| settling.gateway == on)?;
        Some(&mut settling.agents)
    }

    fn say_it_shares_anyway(&mut self, cx: &mut Context<Self>) {
        let setup = self.setup.as_ref();
        if let Some(words) = setup.and_then(|setup| self.shares_anyway(setup, cx)) {
            self.cant(words, cx);
        }
    }

    pub fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(Settling { gateway, agents }) = &mut self.settling else {
            return;
        };
        let gateway = *gateway;
        let its = hub.index.device(gateway);
        if agents.asks(&its) {
            return self.find_accounts(gateway, window, cx);
        }
        let has_a_profile = !hub.index.state.profiles.is_empty();
        let is_settled = agents
            .found
            .as_ref()
            .is_some_and(|found| its.has_its_agents && (found.is_empty() || has_a_profile));
        if is_settled {
            self.settling = None;
        }
    }

    fn why_it_waits(&self, cx: &App) -> Option<String> {
        let gateway = self.settling.as_ref()?.gateway;
        let its = self.hub.read(cx).index.device(gateway);
        its.why_an_agent_is_missing().map(str::to_owned)
    }

    pub fn is_getting_agents_ready(&self, cx: &App) -> bool {
        self.settling.is_some() && self.why_it_waits(cx).is_none()
    }

    pub fn why_no_agent_is_ready(&self, cx: &App) -> Option<String> {
        let is_first = self.hub.read(cx).index.state.profiles.is_empty();
        let why = self.why_it_waits(cx).filter(|_| is_first)?;
        Some(sentence(&why))
    }

    fn find_accounts(&mut self, worker: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.link(cx) else { return };
        let there = self
            .new_agents(worker)
            .and_then(|agents| agents.asked.clone());
        let asked = link.ask(GetAccounts { device: worker });
        self.ask_either(asked, window, cx, move |shell, accounts, window, cx| {
            let accounts = accounts.unwrap_or_else(|error| {
                shell.failed("Couldn't look for your accounts", &error, cx);
                vec![]
            });
            let agents = shell.new_agents(worker);
            if agents.as_ref().is_some_and(|agents| agents.asked != there) {
                return;
            }
            let known = agents.and_then(|agents| agents.found.replace(accounts.clone()));
            let known = known.unwrap_or_default();
            let is_known = |its: &SignedInAccount| {
                let mut known = known.iter();
                known.any(|it| it.harness == its.harness && it.account.is(&its.account))
            };
            let new = accounts.into_iter();
            let new = new.filter(|its| its.profiles.is_empty() && !is_known(its));
            let new: Vec<_> = new.map(added).collect();
            if !new.is_empty() {
                shell.add_accounts(new, window, cx);
            }
            shell.settle(window, cx);
        });
    }

    fn add_accounts(&mut self, new: Vec<AddProfile>, window: &mut Window, cx: &mut Context<Self>) {
        let adds = AddsProfiles(new.clone());
        self.does_then(adds, window, cx, |shell, added, _, cx| {
            if !matches!(added, Some(Ok(_))) {
                shell.settling = None;
            }
            let Some(Err(NotDone { problem, .. })) = added else {
                return Ok(());
            };
            let again: Then = Rc::new(move |shell: &mut Self, window, cx| {
                shell.add_accounts(new.clone(), window, cx)
            });
            shell.failed_for_now(problem.what, &problem.why, Some(again), cx);
            Ok(())
        });
    }

    fn list_projects(&mut self, of: Sources, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.link(cx) else { return };
        for asks in of.looks() {
            let (of, look) = (of.clone(), asks.look);
            self.ask_either(link.ask(asks), window, cx, move |shell, listed, _, _| {
                if let Some(page) = shell.project_page()
                    && let Step::Project { listing, .. } = &mut page.step
                {
                    listing.heard(&of, look, listed);
                }
            });
        }
    }

    fn project_page(&mut self) -> Option<&mut Setup> {
        let setup = self.setup.as_mut()?;
        match setup.step {
            Step::Project { .. } => Some(setup),
            _ => setup.before.as_deref_mut(),
        }
    }

    pub fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup = Some(self.project_step(window, cx));
        self.setup_shown(window, cx);
    }

    fn project_step(&self, window: &mut Window, cx: &mut Context<Self>) -> Setup {
        let step = Step::Project {
            worker: None,
            listing: Listing::default(),
            chosen: None,
        };
        let like = "Search, or paste a repo URL or a folder's path";
        Setup::new(step, like, window, cx)
    }

    pub fn page_of_setup(&self) -> Option<&Setup> {
        let setup = self.setup.as_ref()?;
        let all = [Some(setup), setup.before.as_deref()];
        all.into_iter().flatten().find(|setup| !setup.is_dialog())
    }

    pub fn stay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.as_ref().is_some_and(|setup| !setup.waiting) {
            self.setup = None;
            self.focus_main(window, cx);
            self.hub.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub fn use_another_gateway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup = Some(Setup::another_gateway(&self.hub, window, cx));
        self.setup_shown(window, cx);
    }

    pub fn setup_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_over(window, cx);
        self.let_go_of_page(cx);
        if let Some(setup) = &mut self.setup {
            let moved = setup.hub_changed(&self.hub.clone(), cx);
            setup.field.update(cx, |field, cx| field.focus(window, cx));
            self.setup_moved(moved, window, cx);
        }
        cx.notify();
    }

    pub fn close_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_servers(cx);
        self.end_handoff(cx);
        self.leave_bring(cx);
        self.setup = self
            .setup
            .take()
            .and_then(|setup| setup.before)
            .map(|it| *it);
        if self.setup.is_some() {
            return self.setup_shown(window, cx);
        }
        if self.at == At::Nothing {
            self.new_thread(window, cx);
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn setup_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.setup else { return };
        if setup.waiting {
            return;
        }
        setup.trouble = None;
        let typed = setup.field.read(cx).value().trim().to_owned();
        match &setup.step {
            Step::Welcome => {
                self.hub.update(cx, |hub, cx| {
                    hub.remember(cx, |prefs| prefs.welcomed = true)
                });
                setup.step = Step::Meet;
                if let Some(face) = &setup.face {
                    face.update(cx, |face, cx| face.step_aside(cx));
                }
                self.meet(cx);
            }
            Step::LikeSsh(place) => {
                let place = place.clone();
                self.set_up_at(place, window, cx);
            }
            Step::Meet | Step::LetIn(_) | Step::Choose | Step::TooHere { .. } | Step::Bring(_) => {}
            Step::Clones { .. } | Step::Folder { .. } if typed.is_empty() => {}
            Step::Clones { worker, moves, .. } => {
                let (worker, moves) = (*worker, *moves);
                self.save_clones(worker, typed, moves, window, cx)
            }
            Step::Folder {
                project,
                worker,
                moves,
            } => {
                let asked = UseProjectFolder {
                    project: *project,
                    device: *worker,
                    path: Some(typed),
                    move_repo: *moves,
                };
                self.save_folder(asked, window, cx)
            }
            Step::Another { .. }
                if !setup::is_only_a_code(&typed)
                    && ssh::is_host(&typed)
                    && !setup::is_an_address(&typed) =>
            {
                self.reach(typed, window, cx)
            }
            Step::Another { code, by_hand, .. } => {
                if let Some(scenario) = meh_client::mock::parse_link(&typed) {
                    self.hub.update(cx, |hub, cx| hub.enter_mock(scenario, cx));
                    self.setup = None;
                    cx.notify();
                    return;
                }
                let own = by_hand.then(|| code.clone());
                let beside = setup.second.read(cx).value().trim().to_owned();
                match client::read_invitation(&typed) {
                    _ if typed.is_empty() => {}
                    None if setup::is_only_a_code(&typed) => {
                        setup.trouble =
                            Some("That's only the code. Paste the whole link.".into())
                    }
                    _ if setup::is_a_command(&typed) => {
                        setup.trouble = Some(
                            "That's the command. Run it on the other device, then paste the link it prints"
                                .into(),
                        )
                    }
                    None => {
                        setup.trouble = Some("That isn't a device or a link.".into())
                    }
                    Some((addresses, code)) => match code.or_else(|| beside.parse().ok()).or(own) {
                        Some(code) => self.pair_in(None, addresses, code, cx),
                        None if beside.is_empty() => {}
                        None => {
                            setup.trouble =
                                Some("That isn't a code. It's 6 letters and numbers.".into())
                        }
                    },
                }
            }
            Step::Project { worker, .. } => {
                let worker = *worker;
                let mut offers = self.project_offers(cx);
                if !offers.is_empty() && (!typed.is_empty() || offers.len() == 1) {
                    self.take_offer(offers.remove(0), window, cx);
                } else if offers.is_empty() && StartProject::read_name(&typed).is_ok() {
                    self.ask_about_new(worker, &typed, None, window, cx);
                }
            }
            Step::Extensions { .. } => self.leave_extensions(window, cx),
            Step::New(_) => self.new_next(window, cx),
            Step::Computer(_) => self.new_device_next(typed, window, cx),
            Step::Joined { worker, .. } => {
                let worker = *worker;
                self.leave_joined(worker, window, cx);
            }
            Step::Profile(_) => self.profile_next(window, cx),
            Step::Connector => self.connector_next(&typed, window, cx),
            Step::Skills => self.skills_next(&typed, window, cx),
        }
        cx.notify();
    }

    fn setup_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(setup) = &mut self.setup else { return };
        if setup.waiting {
            return;
        }
        (setup.trouble, setup.switch_to) = (None, None);
        match &mut setup.step {
            Step::Project { chosen, .. } => *chosen = None,
            Step::Computer(new) if new.asks_for_a_code() => self.typed_new_code(window, cx),
            Step::Another { typed, .. } => {
                let now = setup.field.read(cx).value();
                let is_pasted = now.len() > *typed + 1 && now.contains("://");
                *typed = now.len();
                if is_pasted {
                    self.setup_next(window, cx);
                }
            }
            _ => {}
        }
    }

    pub fn share_from_the_start(&mut self, share: bool, cx: &mut Context<Self>) {
        let mut is_for_the_next_gateway = false;
        if let Some(setup) = &mut self.setup {
            setup.shares = Some(share);
            is_for_the_next_gateway = setup.leaving.is_some() && !setup.stage.is_let_in();
        }
        if !is_for_the_next_gateway {
            self.hub
                .update(cx, |hub, cx| hub.answer_diagnostics(share, cx));
        }
        cx.notify();
    }

    pub fn keep_diagnostics_answer(&mut self, cx: &mut Context<Self>) {
        if let Some(share) = self.setup.as_ref().and_then(|setup| setup.shares) {
            self.share_from_the_start(share, cx);
        }
    }

    pub fn run_agents_on(&mut self, pick: Pick, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.as_mut().filter(|setup| !setup.waiting) else {
            return;
        };
        (setup.trouble, setup.picked) = (None, Some(pick.clone()));
        self.keep_diagnostics_answer(cx);
        self.set_up_here(pick, cx);
        cx.notify();
    }

    pub fn reach_another(&mut self, whose: Whose, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.as_mut().filter(|setup| !setup.waiting) else {
            return;
        };
        (setup.trouble, setup.picked) = (None, None);
        setup.step = Step::another(whose);
        setup.start_typing("atlas", window, cx);
        self.look_for_servers(window, cx);
        self.keep_diagnostics_answer(cx);
        cx.notify();
    }

    pub fn back_to_the_start(&mut self, cx: &mut Context<Self>) {
        self.close_servers(cx);
        if let Some(setup) = self.setup.as_mut().filter(|it| !it.stage.is_let_in()) {
            let first = match setup.is_someones_first() {
                true => Step::Meet,
                false => Step::Choose,
            };
            (setup.id, setup.waiting) = (next_id(), false);
            (setup.trouble, setup.step, setup.picked) = (None, first, None);
            setup.here = standing_here();
        }
        self.meet(cx);
        cx.notify();
    }

    fn found_systems(&mut self, systems: Vec<wsl::System>, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup {
            setup.systems = Some(systems);
        }
        self.meet(cx);
        cx.notify();
    }

    pub fn set_up_here(&mut self, what: Pick, cx: &mut Context<Self>) {
        let leaves = self
            .setup
            .as_ref()
            .is_some_and(|setup| setup.leaving.is_some() || setup.belongs_to(&what).is_some());
        let system = match what {
            Pick::Here => None,
            Pick::Wsl(system) => Some(system),
        };
        let code = Code::generate();
        let id = self.setup.as_ref().map(|setup| setup.id);
        if let Some(setup) = &mut self.setup {
            setup.waiting = true;
        }
        let within = system.clone();
        let started = cx.background_spawn(async move {
            match within {
                Some(system) => wsl::set_up(&system, &code, leaves),
                None => setup::set_up_here(&code, leaves).map(|link| (link, code)),
            }
        });
        cx.spawn(async move |shell, cx| {
            let started = started.await;
            let _ = shell.update(cx, |shell, cx| match started {
                _ if shell.setup.as_ref().map(|setup| setup.id) != id => {}
                Ok((link, code)) => {
                    let read = client::read_invitation(&link);
                    let addresses = read.map_or(vec![], |(addresses, _)| addresses);
                    shell.pair_in(system, addresses, code, cx)
                }
                Err(error) => {
                    let words = match error.reason() {
                        Some(Reason::HasAnotherGateway {
                            gateway,
                            answers: true,
                        }) => format!("It still belongs to {gateway}. Remove it there first."),
                        _ => error.to_string(),
                    };
                    shell.setup_failed(words, cx);
                    look_for_systems(cx);
                }
            });
        })
        .detach();
    }

    pub fn setup_failed(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup {
            (setup.waiting, setup.trouble) = (false, Some(error));
        }
        cx.notify();
    }

    pub(crate) fn setup_waits_no_more(&mut self) {
        if let Some(setup) = &mut self.setup {
            setup.waiting = false;
        }
    }

    pub fn pair_in(
        &mut self,
        system: Option<String>,
        addresses: Vec<String>,
        code: Code,
        cx: &mut Context<Self>,
    ) {
        let Some(last) = addresses.last().filter(|address| !address.is_empty()) else {
            return self.setup_failed("That isn't a device or a link.".into(), cx);
        };
        let (device, key) = (DeviceId::made_at(now_ms()), DeviceKey::generate());
        let new_key = key.clone();
        let is_leaving = self.is_connected(cx);
        let id = self.setup.as_ref().map(|setup| setup.id);
        if let Some(setup) = &mut self.setup {
            setup.waiting = true;
        }
        let runtime = self.hub.read(cx).runtime();
        let port = setup::port_of(last);
        let local = system.as_ref().map(|_| format!("127.0.0.1:{port}"));
        let its_key = key.clone();
        let pairing = async move {
            let pair = |address: String| {
                let (code, key) = (&code, &key);
                async move { setup::pair(&address, code, device, key, setup::own_name()).await }
            };
            if let Some(local) = local
                && let Ok(paired) = pair(local).await
            {
                return Ok(paired);
            }
            let (mut unreachable, mut refused) = (vec![], None);
            for address in addresses {
                match pair(address).await {
                    Ok(paired) => return Ok(paired),
                    Err(ClientError::Unreachable { address }) => unreachable.push(address),
                    Err(error) => {
                        refused.get_or_insert(error.to_string());
                    }
                }
            }
            if let Some(refused) = refused {
                return Err(refused);
            }
            let nobody = nobody_answers_at(&unreachable);
            Err(format!(
                "{nobody} If its address changed, put the new one in the link. A firewall there has to let port {port} in."
            ))
        };
        let pairing = runtime.spawn(async move {
            let paired = pairing.await?;
            if !is_leaving {
                return Ok((paired, None));
            }
            let index = async {
                Client::new(paired.clone(), its_key)?
                    .ask(GetIndex::OURS)
                    .await
            };
            let index: Index = index
                .await
                .map_err(|error: ClientError| error.to_string())?;
            Ok((paired, Some(index)))
        });
        cx.spawn(async move |shell, cx| {
            let paired = pairing.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = shell.update(cx, |shell, cx| match paired {
                Ok((paired, _))
                    if shell.setup.as_ref().map(|setup| setup.id) != id
                        || shell
                            .setup
                            .as_ref()
                            .is_some_and(|setup| setup.stage.is_let_in()) =>
                {
                    shell.forget_there(paired, new_key, cx);
                }
                Err(_) if shell.setup.as_ref().map(|setup| setup.id) != id => {}
                Ok((paired, index)) => {
                    let wsl = system.map(|system| wsl::InWsl {
                        gateway: paired.gateway,
                        system,
                        port,
                    });
                    match index {
                        Some(index) => shell.ask_what_to_bring(paired, new_key, wsl, &index, cx),
                        None => shell.switch_to(paired, new_key, wsl, cx),
                    }
                }
                Err(error) => shell.setup_failed(words::sentence(&error), cx),
            });
        })
        .detach();
    }

    pub fn switch_to(
        &mut self,
        paired: Paired,
        key: DeviceKey,
        wsl: Option<wsl::InWsl>,
        cx: &mut Context<Self>,
    ) {
        let switched = self
            .hub
            .update(cx, |hub, cx| hub.switch(paired, key, wsl, cx));
        if let Err(error) = switched {
            let error = format!("Couldn't save this app's key: {error}");
            return self.setup_failed(error, cx);
        }
        self.leave_everything(cx);
        if let Some(setup) = &mut self.setup {
            setup.stage = Stage::LetIn;
        }
        self.keep_diagnostics_answer(cx);
        self.hub.update(cx, |_, cx| cx.notify());
    }

    pub fn project_offers(&self, cx: &App) -> Vec<Offer> {
        let Some(Setup {
            step: Step::Project { listing, .. },
            field,
            ..
        }) = self.page_of_setup()
        else {
            return vec![];
        };
        setup::offers(&listing.known.offers, &field.read(cx).value())
    }

    pub fn take_offer(&mut self, offer: Offer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.as_mut().filter(|setup| !setup.waiting) else {
            return;
        };
        let Step::Project { worker, chosen, .. } = &mut setup.step else {
            return;
        };
        *chosen = Some(offer.clone());
        let worker = *worker;
        setup.trouble = None;
        let (path, remote) = match offer {
            Offer::Listed(ProjectOffer { path, remote, .. }) => (path, remote),
            Offer::Clone { remote, .. } => (None, Some(remote)),
            Offer::Folder { path, .. } => (Some(path), None),
        };
        let from = match (path, remote, worker) {
            (Some(path), _, Some(device)) => AddProjectFrom::Folder { device, path },
            (None, Some(remote), _) => AddProjectFrom::Remote { remote },
            (_, _, _) => {
                setup.trouble = Some("No device is online.".into());
                return cx.notify();
            }
        };
        self.finish_project(from, window, cx);
    }

    pub fn look_for_projects_on(
        &mut self,
        worker: DeviceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut asks = None;
        if let Some(setup) = &mut self.setup
            && let Step::Project {
                worker: on,
                listing,
                chosen,
            } = &mut setup.step
        {
            (*on, *chosen, *listing) = (Some(worker), None, Listing::default());
            let github = connectors::who_uses(&self.hub.read(cx).index, GITHUB);
            asks = listing.asks(*on, github);
            setup.trouble = None;
            setup.field.update(cx, |field, cx| field.focus(window, cx));
        }
        if let Some(of) = asks {
            self.list_projects(of, window, cx);
        }
        cx.notify();
    }

    fn finish_project(
        &mut self,
        from: AddProjectFrom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(setup) = &mut self.setup {
            setup.waiting = true;
        }
        let folder = match &from {
            AddProjectFrom::Folder { device, path } => Some((*device, path.clone())),
            _ => None,
        };
        let project = ProjectId::made_at(now_ms());
        let adds = AddProject { project, from };
        self.does_then(adds, window, cx, |shell, added, window, cx| {
            let Some(added) = added else {
                shell.setup_waits_no_more();
                return Ok(());
            };
            let is_open = shell.setup.is_some();
            match (added, folder) {
                (Ok(added), _) => shell.leave_projects(Some(added.project), window, cx),
                (Err(not_done), _) if !is_open => return Err(not_done),
                (Err(not_done), Some((worker, path)))
                    if not_done.code == Some(ErrorCode::NotARepository) =>
                {
                    shell.look_for_new(worker, path, not_done.why, window, cx);
                }
                (Err(not_done), _) => {
                    shell.setup_failed(not_done.words(), cx);
                    if let Some(setup) = &shell.setup {
                        setup.field.update(cx, |field, cx| field.focus(window, cx));
                    }
                }
            }
            Ok(())
        });
    }

    pub fn render_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let Some(setup) = self.page_of_setup() else {
            return div().into_any_element();
        };
        let says_it_itself = matches!(setup.step, Step::Project { .. });
        let trouble = setup.trouble.clone().filter(|_| !says_it_itself);
        if let Some(face) = setup.face.clone() {
            return self.render_first_run(&face, window, cx);
        }
        let content = match &setup.step {
            Step::Project { .. } => {
                let mut content = self.render_which_project("Add a project", cx);
                content.push(self.foot(None, vec![], cx));
                content
            }
            _ => vec![],
        };
        div()
            .id("setup")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(look.ink)
            .overflow_y_scrollbar()
            .id("setup")
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.))
            .pb(px(44.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .min_h(px(44.))
                    .max_h((window.viewport_size().height * 0.2).max(px(44.))),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .max_w(px(620.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .children(content)
                    .children(trouble.map(|trouble| trouble_line(&trouble, cx))),
            )
            .into_any_element()
    }

    pub fn render_setup_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let setup = self.setup.as_ref().filter(|setup| setup.is_dialog())?;
        let is_too_soon = matches!(&setup.step, Step::Profile(it) if it.is_getting_a_page());
        let trouble = setup.trouble.as_ref().filter(|_| !is_too_soon);
        let trouble = trouble.map(|trouble| trouble_line(trouble, cx));
        let leaves = setup.leaves_when_you_click_away();
        let (title, mut content) = match &setup.step {
            Step::Connector => self.render_add_connector(setup, cx),
            Step::Skills => self.render_add_skills(setup, cx),
            Step::Computer(_) => self.render_add_device(window, cx),
            Step::Joined { worker, agents } => self.render_joined(*worker, agents, cx),
            Step::Bring(_) => self.render_bring(cx),
            Step::Clones {
                worker,
                folders,
                moves,
            } => self.render_clones(*worker, folders.as_ref(), *moves, cx),
            Step::Folder {
                project,
                worker,
                moves,
            } => self.render_folder(*project, *worker, *moves, cx),
            Step::New(making) => self.render_new_project(making, cx),
            _ => self.render_add_profile(cx),
        };
        let foot = content.pop();
        let size = window.viewport_size();
        let top = (size.height * 0.14).min(px(120.));
        let keeps_its_size = matches!(&setup.step, Step::Profile(it) if it.is_new());
        let most = size.height - top - px(24.);
        let dialog = ui::popup(cx)
            .id("setup-dialog")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(px(520.).min(size.width - px(40.)))
            .max_h(most)
            .when(keeps_its_size, |dialog| {
                dialog.h(TO_ADD_A_PROFILE.min(most))
            })
            .overflow_y_scroll()
            .p(px(20.))
            .gap(px(18.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(content)
            .children(trouble)
            .children(foot.map(|foot| div().mt_auto().child(foot)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let dialog = ui::float(dialog, "setup-dialog", &self.holes, cx);
        let shade = ui::shade(cx)
            .id("shade")
            .flex()
            .justify_center()
            .items_start()
            .pt(top)
            .children(titlebar::drag_strip(&self.grip, window).map(Div::occlude))
            .when(leaves, |shade| {
                let leave = cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                    shell.close_setup(window, cx)
                });
                shade.on_mouse_down(MouseButton::Left, leave)
            })
            .child(dialog);
        Some(deferred(shade).with_priority(5).into_any_element())
    }

    pub fn foot(
        &self,
        aside: Option<AnyElement>,
        buttons: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let closable = self.setup.as_ref().is_some_and(Setup::closable);
        let cancel = closable.then(|| {
            ui::button("close-setup", "Cancel", Weight::Quiet, cx)
                .text_color(look(cx).quiet)
                .on_click(cx.listener(|shell, _, window, cx| shell.close_setup(window, cx)))
        });
        let is_dialog = self.setup.as_ref().is_some_and(Setup::is_dialog);
        let back = self.back_to_accounts(cx);
        let cancel = cancel.filter(|_| back.is_none());
        div()
            .when(!is_dialog, |foot| foot.pt(px(10.)))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex().flex_1().min_w_0().pr(px(12.)).children(aside))
            .children(cancel)
            .children(back)
            .children(buttons)
            .into_any_element()
    }

    pub fn next_button(
        &self,
        label: impl Into<SharedString>,
        ready: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let setup = self.setup.as_ref();
        let waiting = setup.is_some_and(|setup| setup.waiting);
        let is_its_own = setup.is_some_and(|setup| setup.picked.is_none());
        ui::button("next", label, Weight::Main, cx)
            .when(waiting || !ready, |button| button.opacity(0.5))
            .children(names::off(waiting || !ready))
            .children(working(waiting && is_its_own, Weight::Main, cx))
            .on_click(cx.listener(move |shell, _, window, cx| {
                if ready {
                    shell.setup_next(window, cx);
                }
            }))
            .into_any_element()
    }

    pub fn agent_lines(
        &self,
        worker: DeviceId,
        agents: &Agents,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let its = self.hub.read(cx).index.device(worker).into_owned();
        let problems = its.problems.iter();
        let mut lines: Vec<_> = problems.map(|it| failed(it.clone(), cx)).collect();
        if its.is_looking_for_agents() {
            if lines.is_empty() {
                lines.push(busy("Looking for the agents you use", cx));
            }
            return lines;
        }
        let state = &self.hub.read(cx).index.state;
        let used = state
            .agents_on()
            .filter(|harness| its.presence(*harness) != Presence::Absent);
        let used: Vec<_> = used.collect();
        if used.is_empty() {
            let sign_in = ui::button("sign-in-here", "Sign in", Weight::Plain, cx).on_click(
                cx.listener(move |shell, _, window, cx| shell.add_profile_on(worker, window, cx)),
            );
            let nobody = Row::new("No agent is signed in here").control(sign_in);
            lines.push(rows::group([nobody.render(cx)]));
            return lines;
        }
        let rows = used.into_iter().filter_map(|harness| {
            let detail = self.agent_detail(worker, harness, agents, cx)?;
            let mark = ui::agent(harness, &look(cx));
            Some(
                Row::new(harness.name())
                    .lead(mark)
                    .detail(detail)
                    .render(cx),
            )
        });
        let rows: Vec<_> = rows.collect();
        if !rows.is_empty() {
            lines.push(rows::group(rows));
        }
        lines
    }

    fn agent_detail(
        &self,
        worker: DeviceId,
        harness: Harness,
        agents: &Agents,
        cx: &App,
    ) -> Option<String> {
        let index = &self.hub.read(cx).index;
        match index.device(worker).presence(harness) {
            Presence::Here => {}
            Presence::Coming | Presence::Unknown => return Some("Installing".into()),
            Presence::ComingOrFailed | Presence::Failed | Presence::Absent => return None,
        }
        let Some(found) = &agents.found else {
            return Some("Looking for who's signed in".into());
        };
        let mine = found.iter().filter(|account| account.harness == harness);
        let mine: Vec<_> = mine
            .map(|found| words::signed_in(&index.state, harness, &found.account))
            .collect();
        if !mine.is_empty() {
            return Some(mine.join(". "));
        }
        let lent = index.state.profiles.iter().find(|(id, profile)| {
            profile.harness == harness
                && profile.account.is_shared()
                && is_signed_in_on(index, HabitatKind::Worktree, worker, **id)
        });
        Some(match lent {
            Some((_, profile)) => format!("Uses {}, through your gateway", profile.name),
            None => "Not signed in".into(),
        })
    }

    pub fn command_box(&self, command: String, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(look.deep)
            .child(command_words(&command).flex_1())
            .child(self.copies(command, cx))
            .into_any_element()
    }

    pub fn long_command_box(
        &self,
        command: String,
        about: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = command_words(&command)
            .p(px(12.))
            .rounded(px(8.))
            .bg(look(cx).deep);
        let under = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(ui::quiet(about, cx).min_w_0())
            .child(self.copies(command, cx).flex_none());
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(words)
            .child(under)
            .into_any_element()
    }

    fn copies(&self, command: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = format!("copy {command}");
        self.copy_button(id.clone(), "Copy", cx)
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.copy(id.clone(), command.clone(), cx);
            }))
    }
}

fn command_words(command: &str) -> Div {
    let pipes_stay_whole = command.replace("| ", "|\u{a0}");
    let words = pipes_stay_whole.split(' ');
    div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .gap_x(px(7.5))
        .line_height(relative(1.5))
        .children(words.map(|word| mono(word.to_owned()).max_w_full()))
}

pub fn terminal_box(terminal: Entity<Terminal>) -> AnyElement {
    div()
        .w_full()
        .h(px(320.))
        .rounded(px(8.))
        .overflow_hidden()
        .child(terminal)
        .into_any_element()
}
