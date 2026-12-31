use crate::{
    icons::Icons, logos, notifications::Tag, pairing_approval::WHAT_IT_GETS, setup::Pick,
    shell::At, speech::Speech, theme, toasts, updates::AppUpdates,
};
use gpui_kit::*;
use meh_client::actions::{Act, Doing};
use meh_client::{
    access_revoked::{AccessRevoked, AccessRevokedStore},
    answers::Answer,
    attachments,
    client_state::{ClientState, FilledIn, Happened, Notice, Problem, Stores},
    conversation_status::OutOfReach,
    device_alerts::{self, About, Ask},
    devices::{self, RESTARTS_WITHIN},
    drafts::{self, Arrived, Brings, Of},
    fleet_fixture::FleetFixture,
    link::{Link, Network, Told},
    notifications::{self, History},
    pending_changes::Change,
    presence::PresenceTracker,
    reachability::Reachability,
    settings::Wanted,
    sidebar::{Group, Showing, is_archived},
    sign_ins,
    tabs::Key,
    theme::Theme,
    thread_cache::ThreadCache,
    thread_commands::ToThread,
};
use meh_client_mock::{Mock, Pacing, Scenario};
use meh_desktop::{
    prefs::{Folder, Prefs},
    setup,
    updater::Updater,
    wsl,
};
use meh_link::api::updates::UpdateDevices;
use meh_link::{
    api::{
        News, Why,
        members::TurnAway,
        notifications::{SayHere, SayWhatRings},
        settings::Change as Setting,
        sign_ins::SignInTo,
        todos::What,
        views::BeingTried,
    },
    client::Paired,
    keys::DeviceKey,
    pairing::DeviceKind,
    shared::PromptSource,
    trust_alert::TrustAlert,
};
use meh_proto::id::{DeviceId, FileId, MessageId, QuestionId, ThreadId};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Deref,
    time::{Duration, Instant},
};

const USED_FOR: Duration = Duration::from_secs(60);

pub struct TroubleLine {
    pub icon: &'static str,
    pub is_warning: bool,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Online,
    Offline(String),
    Refused(String),
    Suspended,
    TooOld,
}

pub enum AppStateEvent {
    Problem(Problem),
    Open(At, WindowId),
    Moved(String),
    Reconnected,
    Left(Option<EntityId>),
    Back,
    Unsent(ThreadId, Problem),
    NotAnswered(Box<Answer>, Problem),
}

const APPROVE: &str = "approve";
pub const NOT_MINE: &str = "not mine";

pub struct MockLaunch {
    pub scenario: Scenario,
    pub pacing: Pacing,
    pub theme: Option<Theme>,
    pub size: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAttachment {
    pub id: u64,
    pub name: String,
    pub is_picture: bool,
}

pub struct AppState {
    pub folder: Folder,
    mock: Option<Mock>,
    pub prefs: Prefs,
    pub key: DeviceKey,
    pub device: DeviceId,
    network: Network,
    pub board: ClientState,
    pending_attachments: BTreeMap<Of, Vec<PendingAttachment>>,
    next_pending_attachment: u64,
    draft_generations: BTreeMap<Of, u64>,
    hearing: Option<Task<()>>,
    pub copies: ThreadCache,
    pub(crate) icons: Icons,
    untold: VecDeque<Problem>,
    crowd: Option<FleetFixture>,
    pub status: Status,
    shut_out: AccessRevokedStore,
    pub updates: AppUpdates,
    pub speech: Entity<Speech>,
    pub starting: bool,
    pub start_failed: Option<String>,
    pub hosted_here: bool,
    tried: bool,
    gone_since: Option<Instant>,
    here: Option<DeviceId>,
    awake_for: BTreeSet<DeviceId>,
    answered: bool,
    following: Option<Task<()>>,
    saving: Option<Task<()>>,
    notified: BTreeMap<Tag, Vec<ThreadId>>,
    used: Option<Instant>,
    pub you: PresenceTracker,
    saying_here: Option<(Instant, Task<()>)>,
    pub approving: Option<DeviceId>,
    pub signs_in_to: Option<SignInTo>,
    pub last_used: Option<WindowId>,
    pub answered_in: BTreeMap<QuestionId, WindowId>,
    pub on_screen: Option<ThreadId>,
    open: BTreeMap<WindowId, BTreeSet<ThreadId>>,
    pub moves_to: Option<DeviceId>,
    pub cancels_move: bool,
}

impl EventEmitter<AppStateEvent> for AppState {}

impl Deref for AppState {
    type Target = ClientState;

    fn deref(&self) -> &ClientState {
        &self.board
    }
}

struct Shared(Entity<AppState>);
impl Global for Shared {}

pub fn hub(cx: &App) -> Entity<AppState> {
    cx.global::<Shared>().0.clone()
}

fn ring(tag: Tag, title: String, text: &str, cx: &App) {
    tracing::info!(%tag, "showed a notification");
    cx.show_system_notification(SystemNotification {
        tag: tag.to_string().into(),
        title: title.into(),
        body: text.to_owned().into(),
        actions: vec![],
    });
}

fn keep_awake(system: String, cx: &App) {
    cx.background_spawn(async move {
        if let Err(error) = wsl::keep_awake(&system) {
            tracing::warn!("exception.message" = %error, "couldn't keep WSL awake");
        }
    })
    .detach();
}

impl AppState {
    fn new(
        folder: Folder,
        prefs: Prefs,
        key: DeviceKey,
        device: DeviceId,
        stores: Stores,
        shut_out: AccessRevokedStore,
        cx: &mut App,
    ) -> anyhow::Result<Entity<Self>> {
        let network = Network::start()?;
        let copies = ThreadCache::on(&stores.local);
        let speech = cx.new(|cx| Speech::new(&folder, network.handle(), cx));
        let (board, mut happened) = ClientState::new(stores);
        let status = match shut_out.get() {
            Some(AccessRevoked::Blocked) => Status::Suspended,
            Some(AccessRevoked::Removed) => Status::Refused("This computer was removed.".into()),
            None => Status::Connecting,
        };
        let hub = cx.new(|_| Self {
            folder,
            mock: None,
            prefs,
            key,
            device,
            network,
            board,
            pending_attachments: BTreeMap::new(),
            next_pending_attachment: 0,
            draft_generations: BTreeMap::new(),
            hearing: None,
            copies,
            icons: Icons::default(),
            untold: VecDeque::new(),
            crowd: None,
            status,
            shut_out,
            updates: AppUpdates::new(None),
            speech,
            starting: false,
            start_failed: None,
            gone_since: None,
            hosted_here: false,
            tried: false,
            here: None,
            awake_for: BTreeSet::new(),
            answered: false,
            following: None,
            saving: None,
            notified: BTreeMap::new(),
            used: None,
            you: PresenceTracker::default(),
            saying_here: None,
            approving: None,
            signs_in_to: None,
            last_used: None,
            answered_in: BTreeMap::new(),
            on_screen: None,
            open: BTreeMap::new(),
            moves_to: None,
            cancels_move: false,
        });
        cx.set_global(Shared(hub.clone()));
        hub.update(cx, |hub, cx| {
            hub.hearing = Some(cx.spawn(async move |hub, cx| {
                while let Some(it) = happened.recv().await {
                    if hub.update(cx, |hub, cx| hub.happened(it, cx)).is_err() {
                        return;
                    }
                }
            }));
        });
        Ok(hub)
    }

    pub fn start(cx: &mut App) -> anyhow::Result<Entity<Self>> {
        let folder = Folder::usual();
        let mut prefs = folder.load()?;
        let key = folder.key()?;
        let device = *prefs
            .device
            .get_or_insert_with(|| DeviceId::made_at(meh_client::now_ms()));
        prefs.diagnostics.apply(prefs.install);
        let crowd = FleetFixture::pretended();
        let stores = match crowd {
            Some(_) => Stores::memory(),
            None => Stores::open_after(&folder.0, |_| Ok(prefs.older_drafts()))?,
        };
        let shut_out = match crowd {
            Some(_) => AccessRevokedStore::memory(),
            None => AccessRevokedStore::open(&folder.0),
        };
        if drafts::folder(&folder.0).exists() {
            prefs.forgets_older_drafts();
        }
        folder.save(&prefs)?;
        let hub = Self::new(folder, prefs, key, device, stores, shut_out, cx)?;
        hub.update(cx, |hub, cx| {
            hub.crowd = crowd;
            hub.updates = AppUpdates::new(Updater::new(&hub.folder));
            if let Some(paired) = hub.prefs.paired.clone() {
                match hub.shut_out.get() {
                    Some(AccessRevoked::Removed) => {}
                    Some(AccessRevoked::Blocked) => {
                        hub.connect(paired, cx);
                    }
                    None => {
                        hub.board.recalls();
                        hub.limit_copies();
                        hub.connect(paired, cx);
                    }
                }
            } else {
                hub.shut_out.set(None);
            }
            hub.keep_app_updated(cx);
            let wanted = hub.prefs.speech;
            hub.speech.update(cx, |speech, cx| speech.start(wanted, cx));
            hub.find_carried(cx);
        });
        Ok(hub)
    }

    pub fn start_mock(launch: MockLaunch, cx: &mut App) -> anyhow::Result<Entity<Self>> {
        let folder = Folder(std::path::PathBuf::new());
        let mock = Mock::new(launch.scenario, launch.pacing);
        let paired = mock.paired().clone();
        let key = DeviceKey::generate();
        let device = paired.device;
        let mut prefs = Prefs::default();
        prefs.paired = Some(paired);
        prefs.theme = launch.theme;
        if let Some([width, height]) = launch.size {
            prefs.window.bounds = Some([0., 0., width, height]);
        }
        let stores = Stores::memory();
        let hub = Self::new(
            folder,
            prefs,
            key,
            device,
            stores,
            AccessRevokedStore::memory(),
            cx,
        )?;
        hub.update(cx, |hub, cx| {
            let link = mock.link(hub.network.handle());
            hub.mock = Some(mock);
            hub.follow_link(link, cx);
        });
        Ok(hub)
    }

    pub fn is_mock(&self) -> bool {
        self.mock.is_some()
    }

    pub fn enter_mock(&mut self, scenario: Scenario, cx: &mut Context<Self>) {
        let mock = Mock::new(scenario, Pacing::Interactive);
        let paired = mock.paired().clone();
        self.mock = Some(mock.clone());
        self.following = None;
        self.saving = None;
        self.updates = AppUpdates::new(None);
        self.crowd = None;
        self.hosted_here = false;
        self.tried = true;
        self.here = None;
        self.awake_for.clear();
        self.answered = true;
        self.device = paired.device;
        self.key = DeviceKey::generate();
        let theme = self.prefs.theme;
        let window = self.prefs.window.clone();
        let mut prefs = Prefs::default();
        prefs.device = Some(self.device);
        prefs.paired = Some(paired);
        prefs.theme = theme;
        prefs.window = window;
        prefs.welcomed = true;
        self.prefs = prefs;
        let stores = Stores::memory();
        self.copies.moves_to(&stores.local);
        self.board.swap_stores(stores);
        self.follow_link(mock.link(self.network.handle()), cx);
        self.shut_out = AccessRevokedStore::memory();
        self.status = Status::Connecting;
        cx.notify();
    }

    pub fn runtime(&self) -> tokio::runtime::Handle {
        self.network.handle()
    }

    pub fn fails_as(&self) -> &'static str {
        match self.status {
            Status::Online => "refused",
            _ => "away",
        }
    }

    pub fn shut_out(&self) -> Option<AccessRevoked> {
        self.shut_out.get()
    }

    pub fn trouble(&self) -> Option<String> {
        let name = self.gateway_name();
        matches!(self.status, Status::Offline(_)).then(|| match self.is_gateway_updating() {
            true => format!("Updating {name}"),
            false => format!("Can't reach {name}"),
        })
    }

    pub fn why_not_online(&self) -> Option<String> {
        let name = self.gateway_name();
        match self.status {
            Status::Online => None,
            Status::Connecting => Some(format!("Connecting to {name}")),
            Status::Offline(_) | Status::Refused(_) | Status::Suspended | Status::TooOld => {
                self.trouble().or(Some(format!("Can't reach {name}")))
            }
        }
    }

    pub fn trouble_line(&self) -> Option<TroubleLine> {
        match &self.status {
            Status::Offline(_) if !self.is_gateway_updating() => Some(TroubleLine {
                icon: meh_client::icons::OFFLINE,
                is_warning: false,
                words: format!("Can't reach {}", self.gateway_name()),
            }),
            Status::TooOld => Some(TroubleLine {
                icon: meh_client::icons::UPDATE_AVAILABLE,
                is_warning: true,
                words: "meh is too old".into(),
            }),
            _ => None,
        }
    }

    pub fn cut_off(&self) -> Option<OutOfReach> {
        Some(OutOfReach {
            says: self.trouble()?,
            since_ms: self.board.cut_off_since_ms()?,
        })
    }

    pub fn is_gateway_updating(&self) -> bool {
        let gateway = self.board.link.as_ref().map(|link| link.paired().gateway);
        gateway.zip(self.gone_since).is_some_and(|(id, since)| {
            devices::is_restarting(&self.board.index, id, since.elapsed())
        })
    }

    fn draws_once_it_should_be_back(cx: &mut Context<Self>) {
        cx.spawn(async move |hub, cx| {
            cx.background_executor().timer(RESTARTS_WITHIN).await;
            let _ = hub.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub fn remember(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Prefs)) {
        let was = self.prefs.clone();
        change(&mut self.prefs);
        if was == self.prefs {
            return;
        }
        if was.finishes_quietly != self.prefs.finishes_quietly {
            self.say_what_rings();
        }
        self.saving = Some(cx.spawn(async move |hub, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = hub.update(cx, Self::save);
        }));
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        if self.is_mock() {
            return;
        }
        if let Err(error) = self.folder.save(&self.prefs) {
            let what = "Couldn't save this window's settings";
            self.has_a_problem(Problem::once(what, error.to_string()), cx);
        }
    }

    pub fn switch(
        &mut self,
        paired: Paired,
        key: DeviceKey,
        wsl: Option<wsl::InWsl>,
        initiator: Option<EntityId>,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        let had_gateway = self.prefs.paired.is_some();
        let key = self.folder.keep_key(&key)?;
        if had_gateway {
            self.forget_gateway(initiator, cx);
        }
        (self.device, self.key) = (paired.device, key);
        self.prefs.device = Some(self.device);
        self.prefs.wsl = wsl;
        self.shut_out.set(None);
        self.pair(paired, cx);
        Ok(())
    }

    fn forget_gateway(&mut self, initiator: Option<EntityId>, cx: &mut Context<Self>) {
        cx.emit(AppStateEvent::Left(initiator));
        self.clear_delivered_notifications(cx);
        self.board.forgets();
        self.forget_copies(cx);
        self.pending_attachments.clear();
        self.untold.clear();
        self.awake_for.clear();
        self.answered_in.clear();
        self.signs_in_to = None;
        self.approving = None;
        self.open.clear();
        self.on_screen = None;
        self.moves_to = None;
        self.cancels_move = false;
        self.prefs.forget_gateway();
    }

    pub fn replace_key(
        &mut self,
        paired: Paired,
        key: DeviceKey,
        wsl: Option<wsl::InWsl>,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        let key = self.folder.keep_key(&key)?;
        (self.device, self.key) = (paired.device, key);
        self.prefs.device = Some(self.device);
        self.shut_out.set(None);
        self.reconnect(paired, wsl, cx);
        Ok(())
    }

    pub fn reconnect(&mut self, paired: Paired, wsl: Option<wsl::InWsl>, cx: &mut Context<Self>) {
        if wsl.is_some() {
            self.prefs.wsl = wsl;
        }
        self.pair(paired, cx);
        cx.emit(AppStateEvent::Reconnected);
    }

    pub fn identity(&self) -> Option<(DeviceId, DeviceId)> {
        let paired = self.board.link.as_ref()?.paired();
        Some((paired.device, paired.gateway))
    }

    fn in_wsl(&self, gateway: DeviceId) -> Option<&wsl::InWsl> {
        let wsl = self.prefs.wsl.as_ref();
        wsl.filter(|wsl| wsl.gateway == gateway)
    }

    pub fn gateway_here(&self) -> Option<Pick> {
        let gateway = self.prefs.paired.as_ref()?.gateway;
        let system = self.in_wsl(gateway).map(|wsl| wsl.system.clone());
        self.hosted_here
            .then(|| system.map_or(Pick::Here, Pick::Wsl))
    }

    pub fn pair(&mut self, paired: Paired, cx: &mut Context<Self>) {
        self.prefs.paired = Some(paired.clone());
        self.save(cx);
        self.connect(paired, cx);
    }

    fn connect(&mut self, mut paired: Paired, cx: &mut Context<Self>) {
        if !self.shut_out.is_shut_out() {
            self.status = Status::Connecting;
        }
        self.here = setup::worker_here();
        self.answered = false;
        self.awake_for.clear();
        let in_wsl = self.in_wsl(paired.gateway).cloned();
        let here = in_wsl.as_ref().map(wsl::InWsl::address);
        let here = here.or_else(|| setup::address_here(paired.gateway));
        (self.hosted_here, self.start_failed) = (here.is_some(), None);
        if let Some(address) = here {
            paired.is_now_at(address);
        }
        let link = match Link::new(paired, self.key.clone(), self.network.handle()) {
            Ok(link) => link,
            Err(error) => {
                self.status = Status::Refused(error.to_string());
                return cx.notify();
            }
        };
        self.follow_link(link, cx);
        self.icons.reset_in_flight();
        self.bring_icons(cx);
        if in_wsl.is_some() {
            self.start_gateway(cx);
        }
        cx.notify();
    }

    fn follow_link(&mut self, link: Link, cx: &mut Context<Self>) {
        let mut following = link.follow();
        self.board.connects(link);
        self.following = Some(cx.spawn(async move |hub, cx| {
            while let Some(told) = following.news.recv().await {
                if hub.update(cx, |hub, cx| hub.told(told, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    pub fn start_gateway(&mut self, cx: &mut Context<Self>) {
        self.tried = true;
        let gateway = self.board.link.as_ref().map(|link| link.paired().gateway);
        match gateway.and_then(|gateway| self.in_wsl(gateway)).cloned() {
            Some(wsl) => self.starting(cx, move || wsl::keep(&wsl.system)),
            None => self.starting(cx, setup::start_here),
        }
    }

    fn keep_wsl_awake(&mut self, cx: &mut Context<Self>) {
        if self.is_mock() {
            return;
        }
        let devices = self.board.index.state.devices.iter();
        let computers = devices.filter(|(_, device)| device.kind == DeviceKind::Computer);
        let ours: BTreeSet<_> = computers.map(|(id, _)| *id).collect();
        if !wsl::is_here() || self.awake_for == ours {
            return;
        }
        self.awake_for = ours.clone();
        let found = cx.background_spawn(async { wsl::devices() });
        cx.spawn(async move |hub, cx| {
            let found = found.await;
            let _ = hub.update(cx, |hub, cx| {
                if hub.awake_for != ours {
                    return;
                }
                let is_ours = |device| ours.contains(&device);
                let awake = wsl::worth_keeping(&hub.prefs.awake, found, is_ours);
                hub.remember(cx, |prefs| prefs.awake.clone_from(&awake));
                for wsl::Awake { device, system } in awake {
                    if hub.in_wsl(device).is_none() {
                        keep_awake(system, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn keep_new_one_awake(&mut self, new: wsl::Awake, cx: &mut Context<Self>) {
        let system = new.system.clone();
        self.remember(cx, |prefs| {
            prefs.awake.retain(|known| known.system != new.system);
            prefs.awake.push(new);
        });
        keep_awake(system, cx);
    }

    pub fn reach(&self) -> Reachability {
        let Some(gateway) = self.board.link.as_ref().map(|link| link.paired().gateway) else {
            return Reachability::ItsNetwork;
        };
        let is_in_wsl_here = self.in_wsl(gateway).is_some();
        Reachability::of(&self.board.index, gateway, is_in_wsl_here)
    }

    pub fn is_shut_in(&self) -> bool {
        self.reach() == Reachability::OnlyItsPc
    }

    pub(crate) fn told(&mut self, told: Told, cx: &mut Context<Self>) {
        if !matches!(told, Told::Reached | Told::News(_)) {
            self.board.is_cut_off();
        }
        match told {
            Told::Reached => {
                if self.shut_out.is_shut_out() {
                    self.shut_out.set(None);
                    if !self.board.knows_a_list() {
                        self.board.recalls();
                    }
                }
                self.board.reaches();
                if let Status::Connecting | Status::Offline(_) | Status::Suspended = self.status {
                    self.status = match self.board.knows_a_list() {
                        true => Status::Online,
                        false => Status::Connecting,
                    };
                }
                (self.start_failed, self.gone_since) = (None, None);
                self.tried = true;
            }
            Told::News(News::Alert {
                thread,
                why,
                text,
                threads,
            }) => match threads.len() {
                0 | 1 => self.alert(thread, why, &text, cx),
                _ => self.alert_of_many(threads, &text, cx),
            },
            Told::News(News::SignInAlert { to }) => self.alert_to_sign_in(to, cx),
            Told::News(News::DeviceAlert { device, about }) => {
                self.alert_about_a_device(device, about, cx);
            }
            Told::News(News::DoorAlert { device }) => self.alert_at_the_door(device, cx),
            Told::News(news) => {
                let settings = matches!(news, News::All { .. } | News::State { .. });
                let spaces_changed = matches!(news, News::Space { .. });
                let is_back = matches!(news, News::All { .. });
                let has_icons = settings || spaces_changed || matches!(news, News::Icons { .. });
                if is_back && self.shut_out.is_shut_out() {
                    self.shut_out.set(None);
                }
                self.status = Status::Online;
                if is_back && self.board.has_an_older_gateway() {
                    self.answered = false;
                }
                let crowd = &self.crowd;
                self.board.hears(news);
                self.board
                    .index
                    .beneath(|index| crowd.iter().for_each(|crowd| crowd.join(index)));
                if settings {
                    self.limit_copies();
                    self.follow_settings(cx);
                } else if spaces_changed {
                    self.follow_diagnostics(cx);
                }
                if is_back {
                    cx.emit(AppStateEvent::Back);
                    self.say_what_rings();
                    self.icons.reset_in_flight();
                }
                self.updates.follow(&self.board.index);
                self.learn_addresses(cx);
                self.clear_answered(cx);
                self.keep_copies(is_back);
                if has_icons {
                    self.bring_icons(cx);
                }
            }
            Told::Offline(_) if self.starting => {}
            Told::Offline(why) => {
                if self.gone_since.is_none() {
                    self.gone_since = Some(Instant::now());
                    Self::draws_once_it_should_be_back(cx);
                }
                self.status = Status::Offline(why);
                self.start_here(cx);
            }
            Told::Refused(why) => {
                self.shut_out.set(Some(AccessRevoked::Removed));
                self.status = Status::Refused(why);
                self.clear_delivered_notifications(cx);
                self.board.was_refused();
            }
            Told::Suspended => {
                self.shut_out.set(Some(AccessRevoked::Blocked));
                self.status = Status::Suspended;
                self.clear_delivered_notifications(cx);
            }
            Told::TooOld if self.status == Status::TooOld => {}
            Told::TooOld => {
                self.status = Status::TooOld;
                self.update_app(cx);
            }
            Told::Moved(paired) => {
                let name = paired.gateway_name.clone();
                self.pair(*paired, cx);
                self.moves_to = None;
                cx.emit(AppStateEvent::Moved(name));
            }
        }
        cx.notify();
    }

    fn limit_copies(&self) {
        let most = self.board.index.state.advanced.app_cache_bytes;
        self.board.local().set_most(most);
    }

    fn keep_copies(&self, is_back: bool) {
        if is_back {
            self.copies.is_back();
        }
        if let Some(link) = &self.board.link {
            self.copies.keep_up(link, &self.board.index);
        }
    }

    fn forget_copies(&mut self, cx: &mut Context<Self>) {
        self.copies.forget();
        self.forget_icons(cx);
    }

    pub fn takes_back(&mut self, message: MessageId, cx: &mut Context<Self>) -> Option<FilledIn> {
        cx.notify();
        self.board.takes_back(message)
    }

    pub fn continues(&mut self, thread: ThreadId, cx: &mut Context<Self>) -> Option<FilledIn> {
        cx.notify();
        self.board.continues(thread)
    }

    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        self.follow_diagnostics(cx);
        self.follow_automatic_updates(cx);
        self.keep_wsl_awake(cx);
    }

    fn learn_addresses(&mut self, cx: &mut Context<Self>) {
        let learned = self
            .link
            .as_ref()
            .and_then(|link| link.learn(&self.board.index.state));
        if let (Some(addresses), Some(paired)) = (learned, &mut self.prefs.paired) {
            paired.addresses = addresses;
            self.save(cx);
        }
    }

    pub fn keep_addresses(&mut self, cx: &mut Context<Self>) {
        let addresses = self.board.link.as_ref().map(Link::addresses);
        if let (Some(addresses), Some(paired)) = (addresses, &mut self.prefs.paired) {
            paired.addresses = addresses;
            self.save(cx);
        }
    }

    fn start_here(&mut self, cx: &mut Context<Self>) {
        if self.is_mock() {
            return;
        }
        if !self.tried && self.hosted_here {
            self.start_gateway(cx);
        }
    }

    fn starting(
        &mut self,
        cx: &mut Context<Self>,
        start: impl FnOnce() -> Result<(), setup::LocalError> + Send + 'static,
    ) {
        (self.starting, self.start_failed) = (true, None);
        self.status = Status::Connecting;
        let started = cx.background_spawn(async move { start() });
        cx.spawn(async move |hub, cx| {
            let started = started.await;
            let _ = hub.update(cx, |hub, cx| {
                hub.starting = false;
                if let (Err(error), Status::Connecting) = (started, &hub.status) {
                    hub.start_failed = Some(error.why_it_didnt_start());
                    hub.status = Status::Offline(error.to_string());
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn alert(&mut self, thread: ThreadId, why: Why, text: &str, cx: &mut Context<Self>) {
        if self.shut_out().is_some() {
            return;
        }
        if cx.active_window().is_some() && self.on_screen == Some(thread) {
            return;
        }
        let Some(title) = meh_client::title_and_where(&self.board.index, thread) else {
            return;
        };
        ring(Tag::Thread(thread), title, text, cx);
        let threads = if why == Why::NeedsYou
            || self.board.index.notifications.unread.contains_key(&thread)
        {
            vec![thread]
        } else {
            vec![]
        };
        self.notified.insert(Tag::Thread(thread), threads);
    }

    fn alert_of_many(&mut self, threads: Vec<ThreadId>, titles: &str, cx: &mut Context<Self>) {
        if self.shut_out().is_some() {
            return;
        }
        let Some(first) = threads.first() else {
            return;
        };
        let tag = Tag::Several(*first);
        ring(tag, notifications::many_finished(threads.len()), titles, cx);
        self.notified.insert(tag, threads);
    }

    fn alert_to_sign_in(&mut self, to: SignInTo, cx: &mut Context<Self>) {
        if self.shut_out().is_some() {
            return;
        }
        let row = sign_ins::row(&self.board.index, to);
        if let Some(row) = row.filter(|_| cx.active_window().is_none()) {
            ring(Tag::SignIn(to), row.words(), "", cx);
            self.notified.insert(Tag::SignIn(to), vec![]);
        }
    }

    fn alert_about_a_device(
        &mut self,
        device: DeviceId,
        about: TrustAlert,
        cx: &mut Context<Self>,
    ) {
        if self.shut_out().is_some() {
            return;
        }
        let its = About::Concern(about);
        let mut asks = self.asks().into_iter();
        let is_asked = asks.any(|it| it.device == device && it.about == its);
        if !is_asked || cx.active_window().is_some() {
            return;
        }
        let tag = Tag::Device(device, about);
        ring(
            tag,
            self.ask_line(its, device),
            device_alerts::advice(its),
            cx,
        );
        self.notified.insert(tag, vec![]);
    }

    pub fn may(&self, scope: meh_link::api::Scope) -> bool {
        meh_client::devices::may(&self.board.index, self.device, DeviceKind::App, scope)
    }

    pub fn is_trusted_admin(&self) -> bool {
        meh_client::devices::is_trusted_admin(&self.board.index, self.device)
    }

    fn alert_at_the_door(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        if self.shut_out().is_some() || !self.is_trusted_admin() {
            return;
        }
        let mut waiting = self.board.index.waiting.iter();
        let its = waiting.find(|it| it.device == device);
        let Some(its) = its.filter(|_| cx.active_window().is_none()) else {
            return;
        };
        let action = |id: &'static str, label: &'static str| SystemNotificationAction {
            id: id.into(),
            label: label.into(),
        };
        let tag = Tag::Door(device);
        cx.show_system_notification(SystemNotification {
            tag: tag.to_string().into(),
            title: format!("Let {} in?", its.name).into(),
            body: WHAT_IT_GETS.into(),
            actions: vec![action(APPROVE, "Approve"), action(NOT_MINE, "Not mine")],
        });
        self.notified.insert(tag, vec![]);
    }

    fn say_what_rings(&self) {
        self.board.says(SayWhatRings {
            needs_you: true,
            finished: !self.prefs.finishes_quietly,
        });
    }

    pub fn put_off(&mut self, whats: Vec<What>, cx: &mut Context<Self>) {
        whats.into_iter().for_each(|what| self.board.put_off(what));
        self.clear_answered(cx);
        cx.notify();
    }

    pub fn is_used(&mut self, cx: &mut Context<Self>) {
        let is_known = self.used.is_some_and(|at| at.elapsed() < USED_FOR);
        if self.board.link.is_some() && !is_known {
            self.board.says(SayHere::default());
            self.used = Some(Instant::now());
            self.remember(cx, |prefs| prefs.used_ms = Some(meh_client::now_ms()));
        }
    }

    pub fn says_where_you_are(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(thread) = self.you.says(now) {
            self.board.says(SayHere {
                thread: Some(thread),
            });
            let is_over = is_archived(&self.board.index, thread);
            self.remember(cx, |prefs| {
                prefs.used_ms = Some(meh_client::now_ms());
                if prefs.thread == Some(thread) {
                    prefs.was_over = is_over;
                }
            });
        }
        let last = self.prefs.thread;
        let listed = last.and_then(|last| self.board.index.threads.get(&last));
        let is_open = listed.is_some_and(|listed| listed.summary.archived.is_none());
        if self.prefs.was_over && is_open {
            self.remember(cx, |prefs| prefs.was_over = false);
        }
        let due = self.you.says_in(now).map(|wait| now + wait);
        let is_known = |due| self.saying_here.as_ref().is_some_and(|(at, _)| *at <= due);
        let Some(due) = due.filter(|due| !is_known(*due)) else {
            return;
        };
        let says = cx.spawn(async move |hub, cx| {
            cx.background_executor()
                .timer(due.saturating_duration_since(now))
                .await;
            let _ = hub.update(cx, |hub, cx| {
                hub.saying_here = None;
                hub.says_where_you_are(cx);
            });
        });
        self.saying_here = Some((due, says));
    }

    pub fn asks(&self) -> Vec<Ask> {
        device_alerts::all(&self.board.index, self.device)
    }

    pub fn ask_line(&self, about: About, device: DeviceId) -> String {
        let name = match device == self.device {
            true => "This app".to_owned(),
            false => self.device_name(device),
        };
        device_alerts::line(about, &[name])
    }

    pub fn approve(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        self.approving = Some(device);
        cx.notify();
    }

    pub fn update_devices(&mut self, devices: Vec<DeviceId>, cx: &mut Context<Self>) {
        for id in &devices {
            self.asked_to_start(*id, cx);
        }
        let doing = self.does(
            UpdateDevices {
                devices: devices.clone(),
            },
            cx,
        );
        cx.spawn(async move |hub, cx| {
            let ended = doing.ended().await;
            let _ = hub.update(cx, |hub, cx| {
                let didnt = |id: &DeviceId| match &ended {
                    Some(Ok(all)) => all.get(id).is_some_and(|its| its.problem.is_some()),
                    _ => true,
                };
                let didnt: Vec<_> = devices.into_iter().filter(didnt).collect();
                didnt.into_iter().for_each(|id| hub.didnt_start(id, cx));
            });
        })
        .detach();
    }

    pub fn turn_away(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        drop(self.does(TurnAway { device }, cx));
    }

    pub fn does<A: Act>(&mut self, act: A, cx: &mut Context<Self>) -> Doing<A> {
        cx.notify();
        self.board.does(act)
    }

    pub fn has_a_problem(&mut self, problem: Problem, cx: &mut Context<Self>) {
        if !cx.windows().is_empty() {
            return cx.emit(AppStateEvent::Problem(problem));
        }
        self.untold.push_back(problem);
        let over = self.untold.len().saturating_sub(toasts::MOST);
        self.untold.drain(..over);
    }

    pub fn takes_untold(&mut self) -> VecDeque<Problem> {
        std::mem::take(&mut self.untold)
    }

    fn clear_delivered_notifications(&mut self, cx: &mut Context<Self>) {
        let mut tags: BTreeSet<Tag> = std::mem::take(&mut self.notified).into_keys().collect();
        for &thread in self.board.index.threads.keys() {
            tags.insert(Tag::Thread(thread));
            tags.insert(Tag::Several(thread));
        }
        for waiting in &self.board.index.waiting {
            tags.insert(Tag::Door(waiting.device));
        }
        for tag in tags {
            cx.dismiss_system_notification(&tag.to_string()).detach();
        }
        self.approving = None;
        self.signs_in_to = None;
    }

    fn clear_answered(&mut self, cx: &mut Context<Self>) {
        let waits = |thread: &ThreadId| {
            let listed = self.board.index.threads.get(thread);
            let needs_you = listed.is_some_and(|it| it.status.needs.is_some());
            needs_you || self.board.index.notifications.unread.contains_key(thread)
        };
        let wanted: BTreeSet<_> = sign_ins::wanted(&self.board.index).collect();
        let at_the_door = |device: &DeviceId| {
            let mut waiting = self.board.index.waiting.iter();
            waiting.any(|it| it.device == *device)
        };
        let asks = device_alerts::all(&self.board.index, self.device);
        let is_asked = |device: &DeviceId, about: &TrustAlert| {
            let about = About::Concern(*about);
            asks.iter()
                .any(|it| it.device == *device && it.about == about)
        };
        let answered = self.notified.extract_if(.., |tag, threads| match tag {
            Tag::SignIn(to) => !wanted.contains(to),
            Tag::Door(device) => !at_the_door(device),
            Tag::Device(device, about) => !is_asked(device, about),
            _ => !threads.iter().any(waits),
        });
        for (tag, _) in answered {
            cx.dismiss_system_notification(&tag.to_string()).detach();
        }
        self.approving = self.approving.filter(at_the_door);
    }

    pub fn change(&mut self, wanted: impl Into<Wanted>, cx: &mut Context<Self>) {
        self.board.change(wanted);
        cx.notify();
    }

    pub fn note_opened(&mut self, panel: &str, cx: &mut Context<Self>) {
        self.board.note_opened(panel);
        cx.notify();
    }

    pub fn has_open(
        &mut self,
        window: WindowId,
        threads: BTreeSet<ThreadId>,
        cx: &mut Context<Self>,
    ) {
        match threads.is_empty() {
            true => drop(self.open.remove(&window)),
            false => drop(self.open.insert(window, threads)),
        }
        self.board
            .has_open(self.open.values().flatten().copied().collect());
        if self.board.has_changed() {
            cx.notify();
        }
    }

    pub fn read(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        if self.board.read(thread) {
            cx.notify();
        }
    }

    pub fn see(
        &mut self,
        thread: ThreadId,
        key: &Key,
        tried: Option<&BeingTried>,
        cx: &mut Context<Self>,
    ) {
        if self.board.see(thread, key, tried) {
            cx.notify();
        }
    }

    pub fn tell(&mut self, told: impl Into<ToThread>, cx: &mut Context<Self>) {
        self.board.tell(told);
        cx.notify();
    }

    pub fn reorder_thread(
        &mut self,
        thread: ThreadId,
        before: Option<ThreadId>,
        cx: &mut Context<Self>,
    ) {
        self.board.reorder_thread(thread, before);
        cx.notify();
    }

    pub fn drop_row(
        &mut self,
        showing: &Showing,
        thread: ThreadId,
        group: Group,
        before: Option<ThreadId>,
        cx: &mut Context<Self>,
    ) {
        self.board.drop_row(showing, thread, group, before);
        cx.notify();
    }

    pub fn read_notifications(
        &mut self,
        ids: Vec<String>,
        history: Option<&History>,
        cx: &mut Context<Self>,
    ) {
        self.board.read_notifications(ids, history);
        cx.notify();
    }

    pub fn clear_notifications(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.board.clear_notifications(ids);
        cx.notify();
    }

    pub fn see_notifications(&mut self, cx: &mut Context<Self>) {
        if notifications::news(&self.board.index, self.device).is_some() {
            self.board.see_notifications();
            cx.notify();
        }
    }

    pub fn types(&mut self, of: &Of, text: &str, cx: &mut Context<Self>) {
        let is_new = self.board.drafts().text(of) != text;
        if let Of::Thread(thread) = of
            && is_new
        {
            self.you.is_written_in(*thread);
            self.says_where_you_are(cx);
        }
        if self.board.types(of, text) {
            cx.notify();
        }
    }

    pub fn draft_generation(&self, of: &Of) -> u64 {
        self.draft_generations.get(of).copied().unwrap_or(0)
    }

    pub fn replace_prompt(
        &mut self,
        text: &str,
        source: Option<PromptSource>,
        cx: &mut Context<Self>,
    ) {
        *self.draft_generations.entry(Of::New).or_default() += 1;
        self.pending_attachments.remove(&Of::New);
        self.board.replace_prompt(text, source, false);
        cx.notify();
    }

    pub fn replace_artifact_message(
        &mut self,
        of: &Of,
        origin: meh_proto::artifact::ArtifactMessageOrigin,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        *self.draft_generations.entry(of.clone()).or_default() += 1;
        self.pending_attachments.remove(of);
        self.board.replace_artifact_message(of, origin, text, false);
        cx.notify();
    }

    pub fn clear_prompt_source(&mut self, of: &Of, cx: &mut Context<Self>) {
        if self.board.clear_prompt_source(of) {
            cx.notify();
        }
    }

    pub fn attach<R>(&mut self, of: Of, reads: Vec<(String, R)>, cx: &mut Context<Self>)
    where
        R: FnOnce() -> Result<(String, Vec<u8>), String> + Send + 'static,
    {
        if reads.is_empty() {
            return;
        }
        let mut jobs = Vec::with_capacity(reads.len());
        let pending = self.pending_attachments.entry(of.clone()).or_default();
        for (name, read) in reads {
            self.next_pending_attachment += 1;
            let id = self.next_pending_attachment;
            let is_picture = attachments::picture(&name).is_some();
            pending.push(PendingAttachment {
                id,
                name,
                is_picture,
            });
            jobs.push((id, read));
        }
        cx.notify();
        let generation = self.draft_generations.get(&of).copied().unwrap_or(0);
        let keeper = self.board.drafts().keeper();
        cx.spawn(async move |hub, cx| {
            for (id, read) in jobs {
                let is_still_pending = hub
                    .read_with(cx, |hub, _| hub.has_pending_attachment(&of, id))
                    .unwrap_or(false);
                if !is_still_pending {
                    continue;
                }
                let keeper = keeper.clone();
                let kept = cx.background_spawn(async move {
                    let (name, bytes) = read()?;
                    keeper.keep(&name, Brings::Bytes(bytes), meh_client::now_ms())
                });
                let kept = kept.await;
                let _ = hub.update(cx, |hub, cx| hub.arrived(&of, id, generation, kept, cx));
            }
        })
        .detach();
    }

    fn has_pending_attachment(&self, of: &Of, id: u64) -> bool {
        self.pending_attachments
            .get(of)
            .is_some_and(|list| list.iter().any(|item| item.id == id))
    }

    fn take_pending_attachment(&mut self, of: &Of, id: u64) -> bool {
        let Some(list) = self.pending_attachments.get_mut(of) else {
            return false;
        };
        let Some(index) = list.iter().position(|item| item.id == id) else {
            return false;
        };
        list.remove(index);
        if list.is_empty() {
            self.pending_attachments.remove(of);
        }
        true
    }

    fn arrived(
        &mut self,
        of: &Of,
        pending_id: u64,
        generation: u64,
        kept: Result<Arrived, String>,
        cx: &mut Context<Self>,
    ) {
        let was_pending = self.take_pending_attachment(of, pending_id);
        let current = self.draft_generations.get(of).copied().unwrap_or(0);
        if !was_pending || generation != current {
            if let Ok(file) = kept {
                file.discard();
            }
            cx.notify();
            return;
        }
        match kept {
            Ok(file) => self.board.attaches(of, file),
            Err(error) => {
                let problem = Problem::once("Couldn't attach that", error);
                self.has_a_problem(problem, cx);
            }
        }
        cx.notify();
    }

    pub fn pending_attachments(&self, of: &Of) -> &[PendingAttachment] {
        self.pending_attachments.get(of).map_or(&[], Vec::as_slice)
    }

    pub fn cancel_pending_attachment(&mut self, of: &Of, id: u64, cx: &mut Context<Self>) {
        if self.take_pending_attachment(of, id) {
            cx.notify();
        }
    }

    pub fn is_arriving(&self, of: &Of) -> bool {
        self.pending_attachments
            .get(of)
            .is_some_and(|list| !list.is_empty())
    }

    pub fn detaches(&mut self, of: &Of, file: FileId, cx: &mut Context<Self>) {
        self.board.detaches(of, file);
        cx.notify();
    }

    pub fn set_reply_to(
        &mut self,
        of: &Of,
        reply_to: Option<meh_proto::event::ReplyTo>,
        cx: &mut Context<Self>,
    ) {
        self.set_reply_to_with_snapshot(of, reply_to, None, cx);
    }

    pub fn set_reply_to_with_snapshot(
        &mut self,
        of: &Of,
        reply_to: Option<meh_proto::event::ReplyTo>,
        snapshot: Option<Vec<u8>>,
        cx: &mut Context<Self>,
    ) {
        self.board
            .set_reply_to_with_snapshot(of, reply_to, snapshot);
        cx.notify();
    }

    pub fn try_again(&mut self, change: Change, cx: &mut Context<Self>) {
        self.board.try_again(change);
        cx.notify();
    }

    fn happened(&mut self, happened: Happened, cx: &mut Context<Self>) {
        let changes_nothing_shown = happened.changes_nothing_shown();
        for notice in self.board.happened(happened) {
            match notice {
                Notice::Problem(problem) => self.has_a_problem(problem, cx),
                Notice::NotSent(thread, problem) => cx.emit(AppStateEvent::Unsent(thread, problem)),
                Notice::NotAnswered(answer, problem) => {
                    cx.emit(AppStateEvent::NotAnswered(Box::new(answer), problem));
                }
                Notice::Answered(_) => {}
                Notice::Opens(url) => cx.open_url(&url),
                Notice::Drawings(drawings) => logos::bring(&drawings),
                Notice::SettingsAreBack => {
                    self.follow_settings(cx);
                    self.clear_answered(cx);
                }
                Notice::SpacesChanged => {
                    self.follow_diagnostics(cx);
                    self.bring_icons(cx);
                }
            }
        }
        if !changes_nothing_shown {
            cx.notify();
        }
    }

    pub fn answer_diagnostics(&mut self, share: bool, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.diagnostics.share = Some(share));
        self.prefs.diagnostics.apply(self.prefs.install);
        if self.status == Status::Online {
            self.follow_diagnostics(cx);
        }
    }

    fn follow_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.is_mock() {
            return;
        }
        let state = &self.board.index.state;
        let ours = &self.prefs.diagnostics;
        if state.diagnostics.share.is_some() || ours.share.is_none() {
            let (theirs, install) = (state.diagnostics.clone(), state.install);
            let no_basic = state.no_basic_telemetry;
            self.remember(cx, |prefs| {
                (prefs.diagnostics, prefs.install) = (theirs, install);
                prefs.no_basic_telemetry = no_basic;
            });
            self.board.index.state.apply_to_reports();
        } else if !self.answered && self.may(meh_link::api::Scope::Admin) {
            let level = ours.level(self.prefs.no_basic_telemetry);
            self.answered = true;
            self.board.change_by_itself(Setting::Telemetry { level });
        }
    }

    pub fn theme(&self) -> Theme {
        self.prefs.theme.unwrap_or_default()
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.theme = Some(theme));
        theme::apply(theme, cx);
    }

    pub fn set_less_motion(&mut self, less: bool, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.system_less_motion = less);
        cx.set_reduce_motion(less);
    }

    pub fn device_name(&self, device: DeviceId) -> String {
        self.board
            .index
            .state
            .devices
            .get(&device)
            .map_or_else(|| "a removed device".into(), |d| d.name.clone())
    }

    pub fn is_here(&self, worker: DeviceId) -> bool {
        self.here == Some(worker) || self.in_wsl(worker).is_some()
    }

    fn system_of(&self, device: DeviceId) -> Option<String> {
        let known = self.prefs.awake.iter().find(|it| it.device == device);
        let known = known.map(|known| known.system.clone());
        known.or_else(|| devices::system_on(&self.board.index, device, &setup::own_name()))
    }

    pub fn place_here(&self, device: DeviceId) -> Option<Pick> {
        if wsl::is_here() {
            return self.system_of(device).map(Pick::Wsl);
        }
        (setup::worker_here() == Some(device)).then_some(Pick::Here)
    }

    pub fn device_in(&self, place: &Pick) -> Option<DeviceId> {
        let ours = self.board.index.state.devices.keys().copied();
        let mut its: Vec<_> = ours
            .filter(|id| self.place_here(*id).as_ref() == Some(place))
            .collect();
        its.sort_by_key(|id| (self.board.index.device(*id).is_online(), *id));
        its.pop()
    }
}
