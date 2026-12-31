mod bounds;
mod pending_thread;
mod thread_header;
mod top_row;

use crate::{
    CloseTabOrWindow, CloseWindow, Complete, Confirm, Dismiss, Down, FindFile, FullScreen, GoIn,
    GoOut, Jump, Minimize, MoveTab, NewThread, NextTab, NextThread, NextWaiting, OpenNth,
    OpenSettings, Pick, PreviousTab, PreviousThread, ShowKeys, Talk as TalkAction, ThreadAbove,
    ThreadBelow, ToggleConversationView, ToggleSidePanel, ToggleSidebar, ToggleTerminal, Up,
    ZoomWindow,
    activity::{ActivityEvent, ActivityView},
    app_state::{AppState, AppStateEvent, Status, hub},
    automations::{AutomationsEvent, AutomationsView},
    cards::OpenCard,
    composer::{Composer, PromptEnterGuard, is_plain_enter, is_submit_enter},
    escape_key::EscapeKey,
    file_download::FileDownload,
    html_page::{HtmlView, HtmlViewEvent},
    keys,
    mascot_peek::MascotPeek,
    motion::{News, pace},
    overlays::{Answer, Kind, Overlay, then},
    page::{self, PageEvent},
    page_keys::KeySource,
    pairing_approval::PairingApproval,
    pane_resize::Held,
    panel::{InProjects, Region, Side},
    row_transitions::RowTransitions,
    settings::Fields,
    setup::{Settling, Setup, Step, add_device::Added, first_run::own_name},
    sidebar::ActiveRowDrag,
    speech::{Talk, TalkKey},
    startup_trace::StartupTrace,
    tab_drag::{ActiveTabDrag, TabRects},
    theme::{SLAB, look},
    tips::Tips,
    titlebar,
    toasts::Toasts,
    ui::{self, Holes, Ring, Spots, Weight, heading, sentence},
    ui_inspector::{self, Named, PageAt},
    zoom,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::actions::{Act, Ended, NotDone};
use meh_client::live_sessions::LiveSessions;
use meh_client::session_restore::{SessionRestore, to_reopen};
use meh_client::{
    access_revoked::AccessRevoked,
    agents::turning_on,
    blocks::{self, Clip},
    cards::Cards,
    client_state::Problem,
    compose, connectors,
    conversation::{Around, Waiting, Wants},
    device_alerts::how_to_resume,
    empty_states::{Moment, say},
    link::{Asked, Link},
    sidebar::{self, Direction, Page, Showing},
    skills, spaces, stale_prompts,
    tabs::{Key, local_port, root_of},
    thread_commands::ToThread,
    webview_inbound,
};
use meh_desktop::prefs;
use meh_link::{
    api::{Index, threads::MarkUnread},
    recent_defaults,
    shared::{SourceHash, ToolOwner},
};
use meh_proto::{
    content::Block,
    extension::ExtensionId,
    id::{ArtifactId, ConnectorId, DeviceId, KeyId, ProfileId, ProjectId, ThreadId},
    thread::ThreadTarget,
};
use pending_thread::{By, Coming, returning_to};
use std::{
    cell::Cell,
    collections::BTreeSet,
    rc::Rc,
    time::{Duration, Instant},
};

const MINUTE_MS: u64 = 60_000;
const SPACE_BELOW_TO_ABOVE: f32 = 1.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Nothing,
    Thread(ThreadId),
    New(Option<ThreadTarget>),
    Settings(Page),
    Profile(ProfileId),
    KeyModels(KeyId),
    Connector(ConnectorId),
    ConnectorTools(ToolOwner),
    FoundConnectors,
    AddConnector(ProjectId),
    Skills(SourceHash),
    Device(DeviceId),
    ThreadsOn(DeviceId),
    Project(ProjectId),
    Extension(ProjectId, ExtensionId, Option<meh_proto::extension::PageId>),
    ExtensionSettings(ExtensionId),
    ExtensionRepositories,
    PageOfAccount(ExtensionId, Option<meh_proto::extension::PageId>),
    Artifact(ArtifactId),
    Notifications,
    Automations,
    Activity,
    Words,
    Credits,
    Licenses,
}

impl At {
    pub fn offers_connectors(self) -> bool {
        matches!(
            self,
            Self::Settings(Page::Connectors) | Self::FoundConnectors | Self::AddConnector(_)
        )
    }

    pub fn of(whose: ToolOwner) -> Self {
        match whose {
            ToolOwner::Connector(id) => Self::Connector(id),
            ToolOwner::Extension(id) => Self::ExtensionSettings(id),
        }
    }

    pub fn whose(self) -> Option<ToolOwner> {
        match self {
            Self::Connector(id) => Some(id.into()),
            Self::ExtensionSettings(id) => Some(id.into()),
            Self::ConnectorTools(whose) => Some(whose),
            _ => None,
        }
    }

    pub fn draws_in_an_account(self) -> bool {
        matches!(
            self,
            Self::ExtensionSettings(_) | Self::Settings(Page::Advanced) | Self::PageOfAccount(..)
        )
    }

    pub fn thread(self) -> Option<ThreadId> {
        match self {
            Self::Thread(thread) => Some(thread),
            _ => None,
        }
    }

    pub fn page(self) -> Option<Page> {
        match self {
            Self::Settings(page) => Some(page),
            Self::Profile(_) | Self::KeyModels(_) => Some(Page::Profiles),
            Self::Project(_) | Self::AddConnector(_) => Some(Page::Projects),
            Self::ExtensionRepositories
            | Self::ExtensionSettings(_)
            | Self::ConnectorTools(ToolOwner::Extension(_)) => Some(Page::Extensions),
            Self::Connector(_) | Self::ConnectorTools(_) | Self::FoundConnectors => {
                Some(Page::Connectors)
            }
            Self::Skills(_) => Some(Page::Skills),
            Self::Device(_) | Self::ThreadsOn(_) => Some(Page::Devices),
            Self::Words | Self::Credits | Self::Licenses => Some(Page::General),
            _ => None,
        }
    }

    fn is_hidden_space(self, index: &Index) -> bool {
        self.thread()
            .and_then(|id| index.threads.get(&id))
            .is_some_and(|listed| meh_client::spaces::is_hidden(index, listed.target))
    }

    fn is_in(self, index: &Index) -> bool {
        let state = &index.state;
        match self {
            Self::Thread(thread) => index.threads.contains_key(&thread),
            Self::New(Some(target)) => state.has_target(target),
            Self::Project(id) | Self::AddConnector(id) | Self::Extension(id, ..) => {
                state.projects.contains_key(&id)
            }
            Self::Profile(id) => state.profiles.contains_key(&id),
            Self::KeyModels(key) => state.paid_with(key).next().is_some(),
            Self::ExtensionSettings(id) => {
                state.has_extension(id.as_str()) && state.shows(id.as_str())
            }
            Self::Connector(_) | Self::ConnectorTools(_) => self
                .whose()
                .is_some_and(|its| connectors::row_of(index, its).is_some()),
            Self::PageOfAccount(id, _) => state.has_on(id.as_str()),
            Self::Artifact(id) => index.artifacts.contains_key(&id),
            Self::Skills(mark) => skills::marked(index, mark).is_some(),
            Self::Device(id) | Self::ThreadsOn(id) => state.devices.contains_key(&id),
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TabFocus {
    Restore,
    Conversation,
    Tab(Key),
}

pub const GAP: f32 = 8.;

pub struct Shell {
    pub hub: Entity<AppState>,
    pub page: Entity<page::Page>,
    page_failed: Option<String>,
    pub holes: Holes,
    pub spots: Spots,
    pub room: Rc<Cell<Pixels>>,
    away: Rc<Cell<bool>>,
    pub(crate) is_minimized: bool,
    pub grip: titlebar::Grip,
    pub at: At,
    was_there: bool,
    back: Vec<At>,
    pub composer: Composer,
    pub peek: Option<Entity<MascotPeek>>,
    pub tips: Entity<Tips>,
    pub over: Option<Overlay>,
    pub opened: usize,
    pub news: News,
    pub places: RowTransitions,
    pub toasts: Toasts,
    pub savings: Vec<FileDownload>,
    pub letting_in: Option<PairingApproval>,
    pub side: Side,
    pub(crate) tab_row_root: Option<ThreadId>,
    pub cards: Cards<Box<dyn OpenCard>>,
    pub in_projects: InProjects,
    pub html: Entity<HtmlView>,
    activity: Entity<ActivityView>,
    pub automations: Entity<AutomationsView>,
    pub held: Option<WeakEntity<Held>>,
    pub(crate) row_drag: Option<ActiveRowDrag>,
    pub(crate) sidebar_scroll: ScrollHandle,
    pub(crate) tab_drag: Option<ActiveTabDrag>,
    pub(crate) tab_drag_row: Region,
    pub(crate) split_drag_row: Region,
    pub(crate) tab_drag_rects: TabRects,
    pub(crate) composer_bounds: Region,
    pub(crate) sidebar_pin_bounds: Region,
    pub setup: Option<Setup>,
    pub pairing_from_shut_out: bool,
    was_shut_out: Option<AccessRevoked>,
    pub adding: Vec<Added>,
    pub settling: Option<Settling>,
    pub fields: Fields,
    pub showing: Showing,
    pub kept: prefs::Window,
    pub opened_while_narrow: bool,
    pub was_narrow_workspace: Cell<bool>,
    pub last_tab_closed_at: Option<Instant>,
    pub focus: FocusHandle,
    pub list_focus: FocusHandle,
    pub opener: Option<FocusHandle>,
    region: Region,
    under: Rc<Cell<Pixels>>,
    pub can_join: bool,
    pub chips: Rc<Cell<Bounds<Pixels>>>,
    wanted: Option<(At, By, TabFocus)>,
    returning: Option<SessionRestore>,
    coming: Option<Coming>,
    pub shows_trouble: bool,
    left_unread: Option<ThreadId>,
    _watching: Vec<Subscription>,
    _ticking: Task<()>,
    pub taking_keys: Task<()>,
    pub escape: EscapeKey,
    pub prompt_enter_guard: PromptEnterGuard,
    pub(crate) suppressed_ambient:
        std::collections::HashSet<(ThreadId, crate::composer::AmbientSuppressionKey)>,
    pub talk: Option<Talk>,
    pub talk_key: TalkKey,
    pub(crate) standalone_artifact: Option<(ArtifactId, crate::cards::artifact::ArtifactCard)>,
    pub(crate) artifact_extension:
        Option<crate::overlays::artifact_extension::ArtifactExtensionDialog>,
    launching: Option<StartupTrace>,
}

struct Opening;
impl Global for Opening {}

pub struct Launch(pub Option<StartupTrace>);
impl Global for Launch {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    Beside,
}

pub fn come_back(to: Option<At>, cx: &mut App) {
    let to = to.filter(|_| hub(cx).read(cx).shut_out().is_none());
    if cx.windows().is_empty() {
        if !cx.has_global::<Opening>() {
            let focus = match to {
                Some(At::Thread(_)) => TabFocus::Conversation,
                _ => TabFocus::Restore,
            };
            Shell::open_as(Role::Main, to, focus, cx);
        }
        return cx.activate(true);
    }
    let in_front = cx.window_stack().and_then(|all| all.first().copied());
    let Some(window) = in_front.or_else(|| cx.windows().first().copied()) else {
        return;
    };
    if let Some(at) = to {
        let opens = AppStateEvent::Open(at, window.window_id());
        hub(cx).update(cx, |_, cx| cx.emit(opens));
    } else {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn open(at: Option<At>, cx: &mut App) {
        Self::open_as(Role::Main, at, TabFocus::Restore, cx);
    }

    pub fn open_beside(at: At, cx: &mut App) {
        Self::open_as(Role::Beside, Some(at), TabFocus::Restore, cx);
    }

    fn open_as(role: Role, at: Option<At>, focus: TabFocus, cx: &mut App) {
        let is_main = role == Role::Main;
        let kept = hub(cx).read(cx).prefs.window.clone();
        let titlebar = TitlebarOptions {
            title: Some("meh".into()),
            appears_transparent: cfg!(any(target_os = "macos", windows)),
            traffic_light_position: Some(zoom::lights(cx)),
        };
        let opening = bounds::Opening::new(role, &kept, cx);
        let options = WindowOptions {
            window_bounds: Some(opening.bounds),
            display_id: opening.display,
            titlebar: Some(titlebar),
            app_owns_titlebar_drag: true,
            window_min_size: Some(size(px(560.), px(420.))),
            app_id: Some("meh".into()),
            window_decorations: Some(WindowDecorations::Server),
            #[cfg(target_os = "linux")]
            icon: crate::linux::icon(),
            ..Default::default()
        };
        let build = move |window: &mut Window, cx: &mut App| {
            if is_main {
                bounds::restore(&kept, window, cx);
            }
            cx.new(|cx| Self::new(role, at, focus, kept, window, cx))
        };
        let opened = gpui_kit::open_window(options, cx, build);
        if is_main {
            cx.set_global(Opening);
        }
        cx.spawn(async move |cx| {
            let opened = opened.await;
            if is_main {
                cx.update(|cx| cx.remove_global::<Opening>());
            }
            opened.map(drop)
        })
        .detach_and_log_err(cx);
    }

    fn new(
        role: Role,
        at: Option<At>,
        focus: TabFocus,
        kept: prefs::Window,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = hub(cx);
        let mut watching = vec![
            cx.observe_in(&hub, window, |shell, _, window, cx| {
                shell.hub_changed(window, cx)
            }),
            cx.subscribe_in(
                &hub,
                window,
                |shell, _, event: &AppStateEvent, window, cx| match event {
                    AppStateEvent::Problem(problem) => {
                        if shell.is_the_last_used(window, cx) {
                            shell.show_problem(problem, cx);
                        }
                    }
                    AppStateEvent::Moved(name) => {
                        shell.reopen(window, cx);
                        if shell.is_the_last_used(window, cx) {
                            shell.done_unseen(format!("{name} is your gateway now"), cx);
                        }
                    }
                    AppStateEvent::Reconnected => shell.reopen(window, cx),
                    AppStateEvent::Left(initiator) => {
                        if *initiator == Some(cx.entity_id()) {
                            shell.leave_for_switch(window, cx);
                        } else {
                            shell.leave_everything(window, cx);
                        }
                    }
                    AppStateEvent::Back => {
                        shell.search_again(cx);
                    }
                    AppStateEvent::Unsent(thread, problem) => {
                        if shell.is_the_last_used(window, cx) {
                            shell.say_it_wasnt_sent(*thread, problem, cx);
                        }
                    }
                    AppStateEvent::NotAnswered(answer, problem) => {
                        shell.answer_failed(answer, problem, window, cx);
                    }
                    AppStateEvent::Open(at, by) => {
                        if *by == window.window_handle().window_id() {
                            window.activate_window();
                            match *at {
                                At::Thread(thread) => {
                                    shell.go_to_conversation(thread, window, cx);
                                }
                                at => shell.go(at, window, cx),
                            }
                        }
                    }
                },
            ),
            cx.on_focus_lost(window, |shell, window, cx| {
                if shell.opener.is_some() && shell.opener == window.focused(cx) {
                    return shell.focus_main(window, cx);
                }
                let next = window
                    .focus_lost_restore_target(cx)
                    .unwrap_or_else(|| shell.focus.clone());
                next.focus(window, cx);
            }),
            cx.observe(&hub.read(cx).speech.clone(), |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |shell, window, cx| {
                if !window.is_window_active() {
                    shell.talk_key_lifted(cx);
                    shell.cancel_tab_drag(window, cx);
                } else {
                    shell.is_minimized = false;
                    shell.has_to_be_read_again();
                    if let Some(link) = &shell.hub.read(cx).link {
                        link.look_again();
                    }
                    shell.sync_visible_cards(window, cx);
                    cx.notify();
                }
                shell.see_if_its_front(window, cx);
                shell.read_open(window, cx);
                shell.see_panel(window, cx);
            }),
            {
                let shell = cx.weak_entity();
                window.observe_window_visibility(move |visibility, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        if visibility.is_visible() {
                            shell.is_minimized = false;
                        }
                        shell.sync_visible_cards(window, cx);
                        cx.notify();
                    });
                })
            },
            cx.observe_window_appearance(window, |shell, _, cx| {
                crate::theme::apply(shell.hub.read(cx).theme(), cx);
            }),
        ];
        if role == Role::Main {
            watching.push(bounds::watch(window, cx, |shell: &mut Self, window, cx| {
                shell.keep(cx, |kept| bounds::keep(kept, window));
            }));
        }
        let its_window = window.window_handle().window_id();
        watching.push(cx.on_release(move |shell, cx| {
            shell.hub.update(cx, |hub, cx| {
                hub.has_open(its_window, BTreeSet::new(), cx);
            });
        }));
        let page = page::Page::new(hub.clone(), hub.read(cx).copies.clone(), false, window, cx);
        watching.push(cx.observe(&page, |_, _, cx| cx.notify()));
        watching.push(cx.subscribe_in(
            &page,
            window,
            |shell, page, event, window, cx| match event {
                PageEvent::Wants(thread, wants) => {
                    shell.page_wants(page, *thread, wants, window, cx);
                }
                PageEvent::OpenArtifact(thread, artifact) => {
                    shell.open_artifact_from_tool(*thread, *artifact, window, cx);
                }
                PageEvent::Failed(why) => {
                    shell.page_failed = Some(why.clone());
                    cx.notify();
                }
            },
        ));
        let paired = hub.read(cx).link.is_some();
        let last = hub.read(cx).prefs.thread.map(At::Thread);
        let returning = match at {
            Some(_) => None,
            None => hub.update(cx, |hub, _| {
                hub.you.comes_back();
                returning_to(&hub.prefs)
            }),
        };
        let wanted = at.map(|at| (at, By::Someone, focus));
        let wanted = wanted.or(last.map(|at| (at, By::Itself, TabFocus::Restore)));
        let ticking = cx.spawn(async |shell, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(20))
                    .await;
                if shell.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let html = HtmlView::new(cx);
        watching.push(cx.observe(&html, |_, _, cx| cx.notify()));
        watching.push(
            cx.subscribe_in(&html, window, |shell, _, event, window, cx| match event {
                HtmlViewEvent::Action { frame, action } => {
                    shell.handle_page_action(frame.clone(), action, window, cx);
                }
            }),
        );
        let holes = Holes::default();
        let activity = cx.new(|cx| ActivityView::new(hub.clone(), holes.clone(), cx));
        watching.push(cx.subscribe_in(
            &activity,
            window,
            |shell, _, event, window, cx| match event {
                ActivityEvent::OpenThread(thread) => shell.go(At::Thread(*thread), window, cx),
            },
        ));
        let automations = cx.new(|cx| AutomationsView::new(hub.clone(), cx));
        watching.push(
            cx.subscribe_in(
                &automations,
                window,
                |shell, _, event, window, cx| match event {
                    AutomationsEvent::OpenThread(thread) => {
                        shell.go(At::Thread(*thread), window, cx)
                    }
                    AutomationsEvent::CreateNew => shell.open_create_automation(None, window, cx),
                },
            ),
        );
        let composer = Composer::new(window, cx);
        let mut shell = Self {
            hub,
            page,
            page_failed: None,
            holes,
            spots: Spots::default(),
            room: Rc::default(),
            away: Rc::default(),
            is_minimized: false,
            at: At::Nothing,
            was_there: false,
            back: vec![],
            composer,
            peek: None,
            tips: cx.new(|_| Tips::new()),
            over: None,
            opened: 0,
            news: News::default(),
            places: RowTransitions::default(),
            toasts: Toasts::default(),
            savings: vec![],
            letting_in: None,
            side: Side::default(),
            tab_row_root: None,
            cards: Cards::new(),
            in_projects: InProjects::default(),
            html,
            activity,
            automations,
            held: None,
            row_drag: None,
            sidebar_scroll: ScrollHandle::new(),
            tab_drag: None,
            tab_drag_row: Rc::default(),
            split_drag_row: Rc::default(),
            tab_drag_rects: Rc::default(),
            composer_bounds: Rc::default(),
            sidebar_pin_bounds: Rc::default(),
            setup: None,
            pairing_from_shut_out: false,
            was_shut_out: None,
            adding: vec![],
            settling: None,
            fields: Fields::default(),
            showing: Showing {
                other_expanded: kept.other_threads_open,
                folded_groups: kept
                    .folded_groups
                    .iter()
                    .filter_map(|id| meh_client::sidebar::Group::from_id(id))
                    .collect(),
                ..Showing::default()
            },
            kept,
            opened_while_narrow: false,
            was_narrow_workspace: Cell::new(false),
            last_tab_closed_at: None,
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            opener: None,
            region: Rc::default(),
            under: Rc::default(),
            can_join: false,
            chips: Rc::default(),
            wanted,
            returning,
            coming: None,
            shows_trouble: false,
            left_unread: None,
            _watching: watching,
            _ticking: ticking,
            taking_keys: Task::ready(()),
            grip: titlebar::Grip::default(),
            escape: EscapeKey::default(),
            prompt_enter_guard: PromptEnterGuard::default(),
            suppressed_ambient: std::collections::HashSet::new(),
            talk: None,
            talk_key: TalkKey::default(),
            standalone_artifact: None,
            artifact_extension: None,
            launching: None,
        };
        if role == Role::Main {
            shell.launches(paired, window, cx);
        }
        if !paired {
            shell.setup = Some(Setup::first(&shell.hub, window, cx));
            shell.meet(cx);
        } else if !shell.hub.read(cx).prefs.welcomed {
            shell.hub.update(cx, |hub, cx| {
                hub.remember(cx, |prefs| prefs.welcomed = true)
            });
        }
        shell.focus.focus(window, cx);
        shell.see_if_its_front(window, cx);
        shell.hub_changed(window, cx);
        for problem in shell.hub.update(cx, |hub, _| hub.takes_untold()) {
            shell.show_problem(&problem, cx);
        }
        shell
    }

    fn launches(&mut self, is_paired: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<Launch>() {
            return;
        }
        self.launching = cx.remove_global::<Launch>().0;
        if let Some(launching) = self.launching.as_mut().filter(|_| is_paired) {
            let has_kept = !self.hub.read(cx).index.threads.is_empty();
            launching.connects(has_kept);
        }
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |shell, _, _| {
                shell.launching = shell.launching.take().and_then(StartupTrace::drawn);
            });
        });
    }

    fn follow_launch(&mut self, cx: &App) {
        let Some(launching) = self.launching.take() else {
            return;
        };
        match &self.hub.read(cx).status {
            Status::Connecting => self.launching = Some(launching),
            Status::Online => self.launching = launching.connected(),
            Status::Offline(_) => launching.couldnt_connect("offline"),
            Status::Refused(_) => launching.couldnt_connect("refused"),
            Status::Suspended => launching.couldnt_connect("suspended"),
            Status::TooOld => launching.couldnt_connect("too_old"),
        }
    }

    pub fn see_if_its_front(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.toasts.set_front(window.is_window_active());
        let id = window.window_handle().window_id();
        let on_screen = self.thread_on_screen(cx);
        let is_front = self.toasts.is_front();
        self.hub.update(cx, |hub, cx| {
            if is_front {
                (hub.last_used, hub.on_screen) = (Some(id), on_screen);
                hub.you.shows(on_screen, Instant::now());
                hub.says_where_you_are(cx);
            } else if hub.last_used == Some(id) {
                hub.you.comes_back();
            }
        });
    }

    pub fn is_the_last_used(&self, window: &Window, cx: &App) -> bool {
        let last = self.hub.read(cx).last_used;
        let open: Vec<_> = cx
            .windows()
            .iter()
            .map(AnyWindowHandle::window_id)
            .collect();
        let last = last.filter(|last| open.contains(last));
        last.or(open.first().copied()) == Some(window.window_handle().window_id())
    }

    pub fn link(&self, cx: &App) -> Option<Link> {
        self.hub.read(cx).link.clone()
    }

    pub fn live(&self, cx: &App) -> Option<LiveSessions> {
        self.hub.read(cx).board.live()
    }

    pub fn tell(&self, told: impl Into<ToThread>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.tell(told, cx));
    }

    pub fn put_away(
        &mut self,
        told: impl Into<ToThread>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let told = told.into();
        let away = told.thread();
        let (left, away_root, family_away) = {
            let index = &self.hub.read(cx).index;
            let family_away = meh_link::api::archived_along(&index.threads, away);
            let left = match self.at {
                At::Thread(open) if open == away || family_away.contains(&open) => {
                    Some(sidebar::target_left(index, open, away))
                }
                _ => None,
            };
            let away_root = Some(root_of(index, away))
                .filter(|root| *root != away && !family_away.contains(root));
            (left, away_root, family_away)
        };
        if let Some(root) = away_root {
            self.update_thread_tabs(
                root,
                |tabs| tabs.prune_subthreads(|sub| sub != away && !family_away.contains(&sub)),
                cx,
            );
            self.back
                .retain(|at| !matches!(at, At::Thread(t) if *t == away || family_away.contains(t)));
        }
        self.tell(told, cx);
        if let Some(target) = left {
            match away_root {
                Some(root) => self.return_to_without_back(
                    At::Thread(root),
                    |at| matches!(at, At::Thread(t) if *t == away || family_away.contains(t)),
                    window,
                    cx,
                ),
                None if target.is_none() => self.new_thread(window, cx),
                None => self.go(At::New(target), window, cx),
            }
        }
    }

    pub fn does<A: Act>(&self, act: A, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| drop(hub.does(act, cx)));
    }

    pub fn does_then<A: Act>(
        &self,
        act: A,
        window: &Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(
            &mut Self,
            Option<Ended<A::Answer>>,
            &mut Window,
            &mut Context<Self>,
        ) -> Result<(), NotDone>
        + 'static,
    ) {
        let doing = self.hub.update(cx, |hub, cx| hub.does(act, cx));
        cx.spawn_in(window, async move |shell, cx| {
            let ended = doing.ended().await;
            let heard = shell.update_in(cx, |shell, window, cx| {
                cx.notify();
                then(shell, ended, window, cx)
            });
            if matches!(heard, Ok(Ok(()))) {
                doing.is_heard();
            }
        })
        .detach();
    }

    pub fn stops<A: Act>(&self, which: impl Fn(&A) -> bool, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.board.stops(which);
            cx.notify();
        });
    }

    pub fn is_doing<A: Act>(&self, which: impl Fn(&A) -> bool, cx: &App) -> bool {
        self.hub.read(cx).board.is_doing(which)
    }

    pub fn ask_either<T: 'static>(
        &self,
        asked: impl Future<Output = Result<T, meh_link::client::ClientError>> + 'static,
        window: &Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |shell, cx| {
            let answer = asked.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                let answer = answer.map_err(|error| shell.hub.read(cx).why(&error));
                then(shell, answer, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn keep(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut prefs::Window)) {
        change(&mut self.kept);
        let kept = self.kept.clone();
        self.hub
            .update(cx, |hub, cx| hub.remember(cx, |prefs| prefs.window = kept));
        cx.notify();
    }

    fn hub_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_launch(cx);
        let shut_out = self.hub.read(cx).shut_out();
        if let Some(shut_out) = shut_out {
            window.set_window_title("meh");
            self.stop_talking(cx);
            self.leave_over(window, cx);
            self.let_go_of_page(cx);
            self.tell_whats_open(window, cx);
            if shut_out == AccessRevoked::Removed && !self.pairing_from_shut_out {
                self.pairing_from_shut_out = true;
                self.setup = Some(Setup::removed(&self.hub, window, cx));
                self.setup_shown(window, cx);
            } else if self.pairing_from_shut_out
                && let Some(setup) = &mut self.setup
            {
                let step = setup.hub_changed(&self.hub, cx);
                self.setup_moved(step, window, cx);
            }
            self.was_shut_out = Some(shut_out);
            return cx.notify();
        }
        if self.was_shut_out.take().is_some() {
            if self.pairing_from_shut_out {
                self.pairing_from_shut_out = false;
                self.setup = None;
            }
            let title = match self.at {
                At::Thread(thread) => {
                    meh_client::path(&self.hub.read(cx).index, thread).map(|(_, title)| title)
                }
                At::Extension(..) | At::PageOfAccount(..) => self.name_of_page(cx),
                At::Artifact(id) => self
                    .hub
                    .read(cx)
                    .index
                    .artifacts
                    .get(&id)
                    .map(|its| its.name.clone()),
                _ => None,
            };
            window.set_window_title(&title.unwrap_or_else(|| "meh".into()));
            self.focus_main(window, cx);
        }
        let hub = self.hub.read(cx);
        if hub.status == Status::Online {
            self.shows_trouble = false;
        }
        let known = match hub.status {
            Status::Refused(_) | Status::Suspended | Status::TooOld => false,
            Status::Online => true,
            Status::Connecting | Status::Offline(_) => !hub.index.state.devices.is_empty(),
        };
        self.follow_review(window, cx);
        self.see_if_it_came(window, cx);
        let is_nowhere = self.at == At::Nothing && self.coming.is_none();
        if known && self.setup.is_none() && is_nowhere {
            match self.wanted.take() {
                Some((At::Thread(thread), by, focus)) => {
                    self.waits_for(thread, by, focus, window, cx);
                }
                Some((at, _, _)) => self.go(at, window, cx),
                None => {}
            }
            if self.at == At::Nothing && self.coming.is_none() {
                self.starts_with_a_new_thread(window, cx);
            }
        }
        self.finds_your_place(window, cx);
        if self.at.is_hidden_space(&self.hub.read(cx).index) {
            self.at = At::Nothing;
            self.starts_with_a_new_thread(window, cx);
        }
        self.sync_tabs_from_prefs(window, cx);
        if let At::Thread(thread) = self.at
            && self.hub.read(cx).status == Status::Online
        {
            let exists = self.hub.read(cx).index.threads.contains_key(&thread);
            if !exists {
                let fallback = self.tab_row_root.filter(|root| {
                    *root != thread && self.hub.read(cx).index.threads.contains_key(root)
                });
                if let Some(root) = fallback {
                    self.update_thread_tabs(root, |tabs| tabs.close_subthread(thread), cx);
                    self.return_to_without_back(
                        At::Thread(root),
                        |at| *at == At::Thread(thread),
                        window,
                        cx,
                    );
                } else {
                    self.at = At::Nothing;
                    self.starts_with_a_new_thread(window, cx);
                }
            } else {
                let prev_root = self.tab_row_root;
                let root = root_of(&self.hub.read(cx).index, thread);
                let root_changed = prev_root != Some(root);
                self.tab_row_root = Some(root);
                if root_changed {
                    if let Some(old_root) = prev_root
                        && old_root != root
                        && old_root != thread
                        && !At::Thread(old_root).is_hidden_space(&self.hub.read(cx).index)
                    {
                        self.update_thread_tabs(old_root, |tabs| tabs.close_subthread(thread), cx);
                    }
                    if root != thread {
                        self.update_thread_tabs(
                            root,
                            |tabs| {
                                tabs.open_subthread(thread);
                                tabs.set_active_subthread(Some(thread));
                            },
                            cx,
                        );
                    }
                } else if root != thread
                    && !self
                        .tabs_of_thread(root, self.hub.read(cx))
                        .is_some_and(|tabs| tabs.has_subthread(thread))
                {
                    self.return_to_without_back(
                        At::Thread(root),
                        |at| *at == At::Thread(thread),
                        window,
                        cx,
                    );
                }
                let invalid: Vec<ThreadId> = {
                    let hub = self.hub.read(cx);
                    self.tabs_of_thread(root, hub)
                        .map(|tabs| {
                            tabs.subthreads
                                .iter()
                                .map(|sub| sub.thread)
                                .filter(|&sub| {
                                    sub == root
                                        || !hub.index.threads.contains_key(&sub)
                                        || root_of(&hub.index, sub) != root
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                if !invalid.is_empty() {
                    self.update_thread_tabs(
                        root,
                        |tabs| tabs.prune_subthreads(|sub| !invalid.contains(&sub)),
                        cx,
                    );
                }
            }
        }
        self.leave_if_removed_elsewhere(window, cx);
        if let Some(setup) = &mut self.setup {
            let step = setup.hub_changed(&self.hub, cx);
            self.setup_moved(step, window, cx);
        }
        self.follow_handoff(window, cx);
        self.follow_the_door(window, cx);
        self.see_if_its_front(window, cx);
        self.read_open(window, cx);
        self.keep_up_with_skills(window, cx);
        self.follow_whats_shown(cx);
        self.follow_draft(window, cx);
        self.settle(window, cx);
        self.sign_in_if_told(window, cx);
        self.complete_start(window, cx);
        self.follow_models(cx);
        self.tell_pages_whats_around(cx);
        self.see_if_it_started(window, cx);
        self.side_changed(window, cx);
        self.page_changed(window, cx);
        self.your_threads_changed(cx);
        self.its_view_changed(window, cx);
        self.follow_extension_dialog(window, cx);
        self.follow_artifact_extension_dialog(window, cx);
        cx.notify();
    }

    pub fn read_open(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            self.read_shown(cx);
        }
    }

    pub fn thread_on_screen(&self, cx: &App) -> Option<ThreadId> {
        let is_hidden = self.shows_trouble
            || self.is_covered(cx)
            || self.has_active_tab()
            || self.side.covers_main;
        self.at.thread().filter(|_| !is_hidden)
    }

    fn read_shown(&mut self, cx: &mut Context<Self>) {
        let shown = self.thread_on_screen(cx);
        if let Some(thread) = shown.filter(|thread| self.left_unread != Some(*thread)) {
            self.read(thread, cx);
        }
    }

    pub fn read(&self, thread: ThreadId, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.read(thread, cx));
    }

    fn is_used(&mut self, cx: &mut Context<Self>) {
        self.returning = None;
        let is_front = self.toasts.is_front();
        self.hub.update(cx, |hub, cx| {
            hub.is_used(cx);
            if is_front {
                hub.you.is_used();
                hub.says_where_you_are(cx);
            }
        });
    }

    pub fn leave_unread(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        self.left_unread = Some(thread);
        self.tell(MarkUnread { thread }, cx);
    }

    pub fn tell_pages_whats_around(&self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let devices = hub.index.state.devices.keys().copied();
        let around = Around {
            look: look(cx).its,
            pace: pace(cx),
            workers_here: devices.filter(|device| hub.is_here(*device)).collect(),
        };
        let card_blocks = self.card_blocks(cx);
        for page in std::iter::once(&self.page).chain(card_blocks.iter()) {
            page.update(cx, |page, cx| page.set_up(around.clone(), cx));
        }
        self.page.update(cx, |page, cx| page.shows(cx));
    }

    fn resolve_thread_target(&self, at: At, focus: TabFocus, cx: &App) -> (At, TabFocus) {
        let At::Thread(thread) = at else {
            return (at, focus);
        };
        if focus != TabFocus::Restore {
            return (at, focus);
        }
        let hub = self.hub.read(cx);
        if !hub.index.threads.contains_key(&thread) {
            return (at, focus);
        }
        let root = root_of(&hub.index, thread);
        let is_sidebar_top =
            thread == root || sidebar::top_of(&hub.index, &self.showing, thread) == Some(thread);
        if is_sidebar_top {
            let active_sub = self.tabs_of_thread(root, hub).and_then(|tabs| {
                tabs.active_subthread_in(root, |sub| {
                    hub.index.threads.contains_key(&sub)
                        && root_of(&hub.index, sub) == root
                        && (thread == root
                            || sub == thread
                            || meh_link::api::ancestors(sub, |id| {
                                hub.index.threads.get(&id)?.summary.parent
                            })
                            .any(|ancestor| ancestor == thread))
                })
            });
            if let Some(sub) = active_sub {
                return (At::Thread(sub), TabFocus::Restore);
            }
        }
        (at, focus)
    }

    pub fn go(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.go_with_focus(at, TabFocus::Restore, window, cx);
    }

    pub fn show_activity(
        &mut self,
        asked: meh_client::activity::Asked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        self.activity.update(cx, |view, cx| view.prepare(asked, cx));
        self.go(At::Activity, window, cx);
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn activity_for_test(&self) -> &Entity<ActivityView> {
        &self.activity
    }

    pub(crate) fn go_to_conversation(
        &mut self,
        thread: ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_with_focus(At::Thread(thread), TabFocus::Conversation, window, cx);
    }

    pub(super) fn go_with_focus(
        &mut self,
        at: At,
        focus: TabFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        let (at, focus) = self.resolve_thread_target(at, focus, cx);
        self.in_projects.clear_history();
        self.fields.account_nav.clear();
        self.chooses(at, cx);
        self.moves_to_resolved(at, None, focus, window, cx);
    }

    pub(crate) fn move_to_page_destination(
        &mut self,
        at: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        self.chooses(at, cx);
        self.arrive(at, window, cx);
    }

    pub(super) fn go_with_tab(
        &mut self,
        thread: ThreadId,
        tab: meh_client::tabs::Tab,
        in_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        let at = At::Thread(thread);
        self.chooses(at, cx);
        if self.at == at {
            self.open_tab_in(thread, tab, in_tab, window, cx);
            return;
        }
        self.moves_to_resolved(at, Some((tab, in_tab)), TabFocus::Conversation, window, cx);
    }

    pub(crate) fn go_with_main_key(
        &mut self,
        thread: ThreadId,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        let at = At::Thread(thread);
        self.chooses(at, cx);
        if self.at == at {
            self.select_tab(Some(key), window, cx);
            return;
        }
        self.moves_to_resolved(at, None, TabFocus::Tab(key), window, cx);
    }

    fn moves_to(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.moves_to_with_focus(at, None, TabFocus::Restore, window, cx);
    }

    fn moves_to_with(
        &mut self,
        at: At,
        open_in_tab: Option<(meh_client::tabs::Tab, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.moves_to_resolved(at, open_in_tab, TabFocus::Conversation, window, cx);
    }

    fn moves_to_with_focus(
        &mut self,
        at: At,
        open_in_tab: Option<(meh_client::tabs::Tab, bool)>,
        focus: TabFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (at, focus) = self.resolve_thread_target(at, focus, cx);
        self.moves_to_resolved(at, open_in_tab, focus, window, cx);
    }

    fn moves_to_resolved(
        &mut self,
        at: At,
        open_in_tab: Option<(meh_client::tabs::Tab, bool)>,
        focus: TabFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.shows_trouble) {
            cx.notify();
        }
        self.coming = None;
        if self.at == at {
            if matches!(at, At::Thread(_)) {
                if let Some((tab, in_tab)) = open_in_tab {
                    if let At::Thread(thread) = at {
                        self.open_tab_in(thread, tab, in_tab, window, cx);
                    }
                    return;
                }
                match focus {
                    TabFocus::Tab(key) => {
                        self.select_tab(Some(key), window, cx);
                        return;
                    }
                    TabFocus::Conversation => {
                        if self.has_active_tab() {
                            self.select_tab(None, window, cx);
                        }
                        if self.is_side_alone(window) {
                            self.show_narrow_chat(window, cx);
                        }
                    }
                    TabFocus::Restore => {}
                }
            }
            return self.focus_main(window, cx);
        }
        if let (At::New(_), At::New(Some(target))) = (self.at, at) {
            return self.change_project(target, window, cx);
        }
        if self.hub.read(cx).link.is_none() {
            return;
        }
        if let At::Thread(thread) = at
            && !self.is_there(at, cx)
        {
            self.waits_for(thread, By::Someone, focus, window, cx);
            if let (Some(coming), Some((tab, in_tab))) = (&mut self.coming, open_in_tab) {
                coming.set_opens(tab, in_tab);
            }
            return;
        }
        if self.at != At::Nothing {
            self.back.push(self.at);
        }
        self.arrive_with_focus(at, open_in_tab, focus, window, cx);
    }

    pub fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pages = self.pages(cx);
        let hub = self.hub.read(cx);
        let exists = |project| hub.index.state.projects.contains_key(&project);
        let there = self.back.iter().rev().copied().find(|at| match at {
            At::Thread(thread) => {
                hub.index.threads.contains_key(thread) && !at.is_hidden_space(&hub.index)
            }
            At::New(target) => target.is_none_or(|its| hub.index.state.has_target(its)),
            At::Extension(project, id, page) => exists(*project) && pages.get(*id, *page).is_some(),
            At::PageOfAccount(id, page) => pages.of_account(*id, *page).is_some(),
            At::Artifact(id) => hub.index.artifacts.contains_key(id),
            _ => false,
        });
        match there {
            Some(at) => self.go(at, window, cx),
            None => self.new_thread(window, cx),
        }
    }

    pub fn is_there(&self, at: At, cx: &App) -> bool {
        at.is_in(&self.hub.read(cx).index)
    }

    fn leave_if_removed_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.at.page() else { return };
        let is_there = self.is_there(self.at, cx);
        if self.was_there && !is_there && self.hub.read(cx).status == Status::Online {
            return self.leave_removed(page, window, cx);
        }
        self.was_there |= is_there;
    }

    pub fn leave_removed(&mut self, to: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.arrive(At::Settings(to), window, cx);
    }

    pub fn leave_for_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.at = At::Nothing;
        self.back.clear();
        (self.wanted, self.returning, self.coming, self.shows_trouble) = (None, None, None, false);
        self.left_unread = None;
        self.peek = None;
        self.over = None;
        self.artifact_extension = None;
        self.tab_drag = None;
        self.settling = None;
        self.savings.clear();
        self.letting_in = None;
        self.showing.other_expanded = false;
        self.showing.folded_groups.clear();
        self.kept.folded.clear();
        self.kept.folded_groups.clear();
        if let Some((_, mut card)) = self.standalone_artifact.take() {
            crate::cards::OpenCard::hidden(&mut card, window, cx);
        }
        self.kept.other_threads_open = false;
        self.fields = Fields::default();
        self.activity.update(cx, |view, cx| view.reset(cx));
        self.in_projects = InProjects::default();
        self.page.update(cx, |page, _| page.close());
        self.tab_row_root = None;
        self.side_left();
        self.sync_html_page(window, cx);
        window.set_window_title("meh");
        cx.notify();
    }

    pub fn leave_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup = None;
        self.settling = None;
        self.pairing_from_shut_out = false;
        self.toasts = Toasts::default();
        self.leave_for_switch(window, cx);
    }

    pub fn is_covered(&self, cx: &App) -> bool {
        self.page_of_setup().is_some() || self.hub.read(cx).shut_out().is_some()
    }

    pub fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, card)) = &mut self.standalone_artifact {
            crate::cards::OpenCard::reconnected(card, window, cx);
        }
        let At::Thread(thread) = self.at else { return };
        let place = self.hub.read(cx).prefs.places.get(&thread).cloned();
        self.page.update(cx, |page, cx| {
            page.close();
            page.open(thread, place, cx);
        });
        self.side_lost();
    }

    pub fn go_back_to(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.back.pop_if(|last| *last == at);
        self.chooses(at, cx);
        self.arrive(at, window, cx);
    }

    pub(crate) fn return_to_without_back(
        &mut self,
        at: At,
        forget: impl Fn(&At) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hub.read(cx).shut_out().is_some() {
            return;
        }
        self.back.retain(|item| !forget(item));
        self.back.pop_if(|last| *last == at);
        self.chooses(at, cx);
        self.coming = None;
        if let At::Thread(thread) = at
            && !self.is_there(at, cx)
        {
            self.waits_for(thread, By::Someone, TabFocus::Conversation, window, cx);
            return;
        }
        self.arrive_with_focus(at, None, TabFocus::Conversation, window, cx);
    }

    fn arrive(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.arrive_with_focus(at, None, TabFocus::Restore, window, cx);
    }

    fn arrive_with_focus(
        &mut self,
        at: At,
        open_in_tab: Option<(meh_client::tabs::Tab, bool)>,
        focus: TabFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if at.is_hidden_space(&self.hub.read(cx).index) {
            return self.starts_with_a_new_thread(window, cx);
        }
        self.stop_talking(cx);
        self.setup
            .take_if(|setup| matches!(setup.step, Step::Extensions { .. }));
        self.at = at;
        if let At::Thread(thread) = at {
            let root = root_of(&self.hub.read(cx).index, thread);
            self.tab_row_root = Some(root);
            if root != thread {
                self.update_thread_tabs(
                    root,
                    |tabs| {
                        tabs.open_subthread(thread);
                        tabs.set_active_subthread(Some(thread));
                    },
                    cx,
                );
            }
        } else {
            self.tab_row_root = None;
        }
        self.coming = None;
        self.tell_whats_open(window, cx);
        self.was_there = self.is_there(at, cx);
        self.left_unread = None;
        let is_new = matches!(at, At::New(_));
        self.peek = is_new.then(|| cx.new(MascotPeek::new));
        self.tips.update(cx, |tips, cx| match is_new {
            true => tips.show(cx),
            false => tips.hide(),
        });
        self.shows_trouble = false;
        self.leave_over(window, cx);
        self.artifact_extension = None;
        self.hub.update(cx, |hub, cx| {
            let index = &hub.board.index;
            let thread = to_reopen(index, at.thread(), hub.prefs.thread);
            let was_over = thread.is_some_and(|thread| sidebar::is_archived(index, thread));
            hub.remember(cx, |prefs| {
                (prefs.thread, prefs.was_over) = (thread, was_over);
                if let At::New(Some(target)) = at {
                    prefs.last_project = meh_client::id_across_versions(target);
                }
            });
        });
        let place = match at {
            At::Thread(thread) => self.hub.read(cx).prefs.places.get(&thread).cloned(),
            _ => None,
        };
        self.page.update(cx, |page, cx| match at {
            At::Thread(thread) => page.open(thread, place, cx),
            _ => page.close(),
        });
        self.fill_composer(window, cx);
        self.fields = std::mem::take(&mut self.fields).start_over();
        self.activity
            .update(cx, |view, cx| view.set_active(at == At::Activity, cx));
        self.arrive_at_settings(window, cx);
        self.side_opened_at(focus, window, cx);
        if let (At::Thread(thread), Some((tab, in_tab))) = (at, open_in_tab) {
            self.open_tab_in(thread, tab, in_tab, window, cx);
        }
        self.side.covers_main = self.is_side_alone(window);
        self.sync_standalone_artifact(window, cx);
        self.see_if_its_front(window, cx);
        self.read_shown(cx);
        self.tell_whats_open(window, cx);
        self.page_changed(window, cx);
        self.its_view_changed(window, cx);
        if self.at != at {
            return;
        }
        self.tell_pages_whats_around(cx);
        self.focus_main(window, cx);
        let title = match at {
            At::Thread(thread) => {
                meh_client::path(&self.hub.read(cx).index, thread).map(|(_, title)| title)
            }
            At::Extension(..) | At::PageOfAccount(..) => self.name_of_page(cx),
            At::Artifact(id) => self
                .hub
                .read(cx)
                .index
                .artifacts
                .get(&id)
                .map(|its| its.name.clone()),
            _ => None,
        };
        window.set_window_title(&title.unwrap_or_else(|| "meh".into()));
        cx.notify();
    }

    pub fn new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hub.read(cx).may(meh_link::api::Scope::Operate) {
            return;
        }
        self.chooses(At::New(None), cx);
        self.starts_with_a_new_thread(window, cx);
    }

    fn starts_with_a_new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.at, At::New(_)) {
            return self.moves_to(self.at, window, cx);
        }
        let hub = self.hub.read(cx);
        let state = &hub.index.state;
        let targets: Vec<_> = compose::targets(state).collect();
        if targets.is_empty() {
            self.arrive(At::Nothing, window, cx);
            return self.focus.focus(window, cx);
        }
        let last = hub.prefs.last_project.map(|its| state.resolve_target(its));
        let target = compose::likely_target(targets, last);
        self.moves_to(At::New(target), window, cx);
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.composer.start();
        let picked = start.profile.filter(|_| start.picked.profile);
        let picked = picked.filter(|_| matches!(self.at, At::New(_)));
        let chats = recent_defaults::chats(&self.hub.read(cx).index, picked);
        if chats.is_some() {
            self.go(At::New(chats.map(ThreadTarget::from)), window, cx);
        }
    }

    pub fn focus_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go_of_page(cx);
        self.point_main(window, cx);
    }

    fn point_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(list) = self.fields.licenses.clone() {
            return list.update(cx, |list, cx| list.focus(window, cx));
        }
        match self.at {
            _ if self.focus_extension_dialog(window, cx) => {}
            _ if self.focus_artifact_extension_dialog(window, cx) => {}
            At::Thread(_) if self.expired(cx).is_some() => self.focus.focus(window, cx),
            At::Thread(_) | At::New(_) if self.setup.is_none() && !self.shows_trouble => {
                self.composer.focus(window, cx)
            }
            At::ConnectorTools(_) => match self.search_of_tools() {
                Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
                None => self.focus.focus(window, cx),
            },
            _ => self.focus.focus(window, cx),
        }
    }

    pub fn point_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match &self.over {
            None => return self.point_main(window, cx),
            Some(Overlay::List(list)) if matches!(list.kind, Kind::Skills | Kind::Mentions) => {
                return self.point_main(window, cx);
            }
            Some(Overlay::List(list)) if matches!(list.kind, Kind::Servers) => {
                return self.focus_setup(window, cx);
            }
            Some(Overlay::List(list)) => list.field.clone(),
            Some(Overlay::Dialog(dialog)) => dialog.field.clone(),
            Some(Overlay::Skill(_) | Overlay::Notifications(_)) => None,
        };
        match field {
            Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
            None => self.list_focus.focus(window, cx),
        }
    }

    pub fn let_go_of_page(&self, cx: &App) {
        self.page.read(cx).web().let_go();
        self.let_go_of_cards(cx);
        if let Some((web, _)) = self.html.read(cx).webs(cx) {
            web.let_go();
        }
    }

    fn next_thread(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.listed(cx);
        let open = self
            .at
            .thread()
            .and_then(|id| sidebar::top_of(&self.hub.read(cx).index, &self.showing, id));
        let next = sidebar::next(&sections, open, direction);
        self.open_listed(next, window, cx);
    }

    fn open_nth(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.listed(cx);
        let thread = sections
            .iter()
            .flat_map(|section| &section.rows)
            .map(|row| row.thread)
            .nth(nth - 1);
        self.open_listed(thread, window, cx);
    }

    fn open_listed(
        &mut self,
        thread: Option<ThreadId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(thread) = thread.filter(|_| self.setup.is_none()) {
            self.leave_over(window, cx);
            self.go(At::Thread(thread), window, cx);
            cx.notify();
        }
    }

    fn next_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_screen = self.thread_on_screen(cx);
        let index = &self.hub.read(cx).index;
        let mut waiting = sidebar::waiting(index);
        waiting.extend(sidebar::unread(index));
        let here = waiting.iter().position(|thread| on_screen == Some(*thread));
        let next = waiting.get(here.map_or(0, |at| (at + 1) % waiting.len()));
        match next {
            Some(thread) => {
                if self.setup.is_none() {
                    self.leave_over(window, cx);
                    self.go_to_conversation(*thread, window, cx);
                    cx.notify();
                }
            }
            None => self.cant(say(Moment::AllQuiet, meh_client::now_ms()), cx),
        }
    }

    pub fn show_problem(&mut self, problem: &Problem, cx: &mut Context<Self>) {
        let Problem { what, why, again } = problem;
        let again = again.clone().map(|change| {
            then(move |shell, _, cx| {
                let hub = shell.hub.clone();
                hub.update(cx, |hub, cx| hub.try_again(change.clone(), cx));
            })
        });
        self.failed_for_now(what.clone(), why, again, cx);
    }

    pub fn page_wants(
        &mut self,
        page: &Entity<page::Page>,
        thread: ThreadId,
        wants: &Wants,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(wants, Wants::Entered | Wants::Place(_)) {
            self.hub.update(cx, AppState::is_used);
        }
        if matches!(wants, Wants::Pressed | Wants::Key { .. }) {
            self.is_used(cx);
        } else if matches!(wants, Wants::Place(_)) && self.toasts.is_front() {
            self.hub.update(cx, |hub, cx| {
                hub.you.is_scrolled(Instant::now());
                hub.says_where_you_are(cx);
            });
        }
        match wants {
            Wants::Unsent(changed) => self.unsent_changed(thread, changed, window, cx),
            Wants::Answers { question, .. } => {
                let from = window.window_handle().window_id();
                self.hub
                    .update(cx, |hub, _| hub.answered_in.insert(*question, from));
                self.follow_draft(window, cx);
            }
            Wants::Queues => cx.notify(),
            Wants::ReviewPermission(permission) => {
                self.review_permission(thread, *permission, window, cx);
            }
            Wants::ConnectAwaited(owner, kind) => {
                match kind {
                    meh_client::permissions::AwaitedSignInKind::SignIn => {
                        self.sign_in_to_connector(*owner, window, cx);
                    }
                    meh_client::permissions::AwaitedSignInKind::Key => {
                        if let Some(connector) = owner.connector() {
                            self.open_connector_key_dialog(thread, connector, window, cx);
                        }
                    }
                }
                cx.notify();
            }
            Wants::CancelAwaited(owner) => {
                self.stop_waiting_for(*owner, cx);
                cx.notify();
            }
            Wants::DiscussAutomationFinding(run) => {
                let quote = self
                    .hub
                    .read(cx)
                    .index
                    .automation_findings
                    .get(run)
                    .map(meh_client::automations::discuss_quote);
                if let Some(quote) = quote {
                    let of = meh_client::drafts::Of::Thread(thread);
                    self.hub.update(cx, |hub, cx| {
                        let existing = hub.drafts().text(&of).to_owned();
                        let next = if existing.trim().is_empty() {
                            quote
                        } else {
                            format!("{existing}\n\n{quote}")
                        };
                        hub.types(&of, &next, cx);
                    });
                    self.follow_draft(window, cx);
                    self.let_go_of_page(cx);
                    self.composer.focus(window, cx);
                }
            }
            Wants::DismissAutomationFinding(run) => {
                self.does(
                    meh_link::api::automations::DismissAutomationFindings {
                        runs: vec![*run],
                        automation: None,
                    },
                    cx,
                );
            }
            Wants::PauseAutomation(automation) => {
                self.does(
                    meh_link::api::automations::UpdateAutomation {
                        automation: *automation,
                        patch: meh_link::api::automations::UpdateAutomationPatch {
                            enabled: Some(false),
                            ..meh_link::api::automations::UpdateAutomationPatch::default()
                        },
                    },
                    cx,
                );
            }
            Wants::EditAutomation(automation) => {
                let tab = self
                    .hub
                    .read(cx)
                    .index
                    .automations
                    .get(automation)
                    .map(meh_client::tabs::Tab::automation)
                    .unwrap_or_else(|| {
                        meh_client::tabs::Tab::new(
                            Key::Automation(*automation),
                            "Automation",
                            meh_client::icons::AUTOMATIONS,
                        )
                    });
                self.open_tab_where(tab, false, window, cx);
            }
            Wants::Thread(thread) => self.go(At::Thread(*thread), window, cx),
            Wants::ThreadThing {
                thread,
                at,
                title,
                kind,
                in_tab,
            } => {
                let thing = meh_proto::shown_item::ShownItem {
                    at: meh_proto::shown_item::ShownItemRef {
                        seq: at.seq,
                        index: at.index,
                    },
                    at_ms: 0,
                    kind: *kind,
                    title: Some(title.clone()),
                    url: None,
                    used: None,
                };
                self.go_and_open(
                    *thread,
                    meh_client::tabs::Tab::thing(&thing),
                    *in_tab,
                    window,
                    cx,
                );
            }
            Wants::Link(url) => self.open_link(url, window, cx),
            Wants::LinkOutside(url) => {
                if webview_inbound::opens_outside(url) {
                    cx.open_url(url);
                }
            }
            Wants::Panel(name, detail, in_tab) => {
                self.open_from_page(*name, detail, *in_tab, window, cx);
            }
            Wants::Gallery { items, at, in_tab } => {
                self.open_gallery(items.clone(), *at, *in_tab, window, cx);
            }
            Wants::Screen(screen, in_tab) => self.open_screen(screen, *in_tab, window, cx),
            Wants::SignIn => {
                let threads = &self.hub.read(cx).index.threads;
                if let Some(profile) = threads.get(&thread).map(|it| it.summary.profile) {
                    self.sign_in_to(profile, window, cx);
                }
            }
            Wants::TurnOn => {
                let index = &self.hub.read(cx).index;
                let listed = index.threads.get(&thread);
                let turns_on = listed.and_then(|it| turning_on(index, it.summary.profile));
                if let Some(undo) = turns_on {
                    self.change(undo.change, cx);
                }
            }
            Wants::ChangeLimit => {
                let threads = &self.hub.read(cx).index.threads;
                if let Some(worker) = threads.get(&thread).map(|it| it.worker) {
                    self.go(At::Device(worker), window, cx);
                }
            }
            Wants::Copy(text) => {
                #[expect(clippy::disallowed_methods, reason = "the page shows it was copied")]
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
            Wants::CopyBlock(block) => {
                let asked = page.read(cx).copies_block(*block);
                self.gets_block(asked, window, cx, Self::copy_block);
            }
            Wants::SaveBlock(block) => {
                let asked = page.read(cx).saves_block(*block);
                self.gets_block(asked, window, cx, Self::save_block);
            }
            Wants::CopyFile(path) => {
                let asked = page.read(cx).copies_file(path.clone());
                self.gets_block(asked, window, cx, Self::copy_block);
            }
            Wants::SaveFile(path) => {
                let linked = meh_client::files::Linked {
                    thread,
                    path: path.clone(),
                };
                self.save_file(linked, window, cx);
            }
            Wants::Place(place) => {
                let place = place.clone();
                self.hub.update(cx, |hub, cx| {
                    hub.remember(cx, |prefs| match place {
                        Some(place) => drop(prefs.places.insert(thread, place)),
                        None => drop(prefs.places.remove(&thread)),
                    });
                });
            }
            Wants::Key {
                key,
                ctrl,
                meta,
                alt,
                shift,
            } => {
                self.key_from_page(
                    KeySource::Conversation(thread),
                    key,
                    Modifiers {
                        control: *ctrl,
                        alt: *alt,
                        shift: *shift,
                        platform: *meta,
                        function: false,
                    },
                    window,
                    cx,
                );
            }
            Wants::Released(key) => self.a_key_was_released(&key.to_lowercase(), cx),
            Wants::System { less_motion } => {
                let less = *less_motion;
                self.hub.update(cx, |hub, cx| hub.set_less_motion(less, cx));
            }
            Wants::Pressed => {
                self.a_page_was_pressed(window, cx);
            }
            Wants::Entered => window.defer(cx, |window, cx| {
                let gone = MouseMoveEvent {
                    position: point(px(-1.), px(-1.)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                };
                window.dispatch_event(PlatformInput::MouseMove(gone), cx);
            }),
            Wants::Closable => {
                self.escape.forget_to_ask();
                cx.notify();
            }
            Wants::ReplyTo(reply_to, snapshot) => {
                self.set_explicit_reply(thread, reply_to.clone(), snapshot.clone(), window, cx);
            }
            Wants::GalleryAt(_) => {
                cx.notify();
            }
            Wants::Refresh => {}
        }
    }

    pub(crate) fn set_explicit_reply(
        &mut self,
        thread: ThreadId,
        reply_to: meh_proto::event::ReplyTo,
        snapshot: Option<Vec<u8>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let of = meh_client::drafts::Of::Thread(thread);
        match meh_client::artifact_compose::check_explicit_reply(
            self.hub.read(cx).drafts(),
            &of,
            &reply_to,
        ) {
            meh_client::artifact_compose::ExplicitReplyCheck::Blocked(reason) => {
                self.cant(reason, cx);
                return;
            }
            meh_client::artifact_compose::ExplicitReplyCheck::FocusOnly => {
                self.let_go_of_page(cx);
                self.prompt_enter_guard.arm(Instant::now());
                self.composer.focus(window, cx);
                cx.notify();
                return;
            }
            meh_client::artifact_compose::ExplicitReplyCheck::Allow => {}
        }
        self.suppressed_ambient.remove(&(
            thread,
            crate::composer::ambient_suppression_key(&reply_to.to),
        ));
        self.hub.update(cx, |hub, cx| {
            hub.set_reply_to_with_snapshot(&of, Some(reply_to), snapshot, cx);
        });
        self.let_go_of_page(cx);
        self.prompt_enter_guard.arm(Instant::now());
        self.composer.focus(window, cx);
        cx.notify();
    }

    pub fn is_used_in_a_page(&mut self, cx: &mut Context<Self>) {
        self.hub.update(cx, AppState::is_used);
        self.is_used(cx);
    }

    pub fn blocks_prompt_enter(&mut self) -> bool {
        let in_prompt_context = self.is_confirming() || matches!(self.at, At::New(_));
        self.prompt_enter_guard
            .blocks_action(Instant::now(), in_prompt_context)
    }

    pub fn a_page_was_pressed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.returns_to_request(window, cx) {
            return;
        }
        if !self.has_just_opened_over() && self.leave_over(window, cx) {
            cx.notify();
        } else if self.over.is_none() && self.close_artifact_extension_dialog(window, cx) {
            return;
        }
        self.page_took_focus(window, cx);
    }

    pub fn page_took_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.covers_pages(KeySource::ExtensionPage, cx) && !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thread) = meh_client::read_link(url) {
            return self.go(At::Thread(thread), window, cx);
        }
        if let Some(id) = meh_client::read_extension_page(url) {
            let page = At::ExtensionSettings(id);
            let is_there = self.is_there(page, cx);
            let to = if is_there {
                page
            } else {
                At::Settings(Page::Extensions)
            };
            return self.go(to, window, cx);
        }
        if local_port(url).is_some() && self.side.has_a_thread() {
            return self.open_page(url, window, cx);
        }
        if webview_inbound::opens_outside(url) {
            cx.open_url(url);
        }
    }

    pub(crate) fn gets_block<T: 'static>(
        &mut self,
        asked: Option<(T, Asked<Vec<u8>>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: fn(&mut Self, T, Vec<u8>, &mut Window, &mut Context<Self>),
    ) {
        let Some((its, asked)) = asked else {
            return;
        };
        self.ask_either(
            asked,
            window,
            cx,
            move |shell, bytes, window, cx| match bytes {
                Ok(bytes) => then(shell, its, bytes, window, cx),
                Err(why) => shell.failed("Couldn't get that", &why, cx),
            },
        );
    }

    #[expect(clippy::disallowed_methods, reason = "the page shows it was copied")]
    fn copy_block(&mut self, block: Block, bytes: Vec<u8>, _: &mut Window, cx: &mut Context<Self>) {
        let item = match blocks::clip(&block, bytes) {
            Clip::Text(text) => ClipboardItem::new_string(text),
            Clip::Picture { mime, bytes } => {
                let Some(format) = ImageFormat::from_mime_type(&mime) else {
                    let why = format!("meh can't copy {mime}. Save it instead");
                    return self.failed("Couldn't copy that picture", &why, cx);
                };
                ClipboardItem::new_image(&Image::from_bytes(format, bytes))
            }
        };
        cx.write_to_clipboard(item);
    }

    pub fn trouble(&self, cx: &App) -> Option<String> {
        self.hub.read(cx).trouble()
    }

    pub fn is_disconnected(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        hub.board.cut_off_since_ms().is_some()
            || hub.trouble_line().is_some()
            || hub.shut_out().is_some()
    }

    pub fn trouble_since(&self, cx: &App) -> Option<String> {
        let since = self.hub.read(cx).board.cut_off_since_ms()?;
        let now = meh_client::now_ms();
        let is_worth_saying = now.saturating_sub(since) >= MINUTE_MS;
        is_worth_saying.then(|| meh_client::formatting::age(since, now))
    }

    pub fn show_trouble(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_trouble = true;
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn render_sidebar_toggle(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let name = if self.is_sidebar_hidden(window) {
            "Show the sidebar"
        } else {
            "Hide the sidebar"
        };
        ui::icon_button("sidebar", "panel-left", name, &self.holes, cx)
            .occlude()
            .on_click(cx.listener(|shell, _, window, cx| shell.turn_sidebar(window, cx)))
            .into_any_element()
    }

    fn render_setup_top(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let look = look(cx);
        let setup = self.setup.as_ref();
        let worker = setup
            .and_then(Setup::worker)
            .map(|worker| self.hub.read(cx).device_name(worker));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(titlebar::HEADER))
            .pl(zoom::room_for_lights(window, px(16.), cx))
            .pr(titlebar::room_for_buttons(window, px(16.)))
            .child(wordmark())
            .child(div().flex_1())
            .children(worker.map(|name| {
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(look.quiet)
                    .child(name)
            }))
            .children(
                self.trouble(cx)
                    .map(|words| div().text_size(px(12.)).text_color(look.quiet).child(words)),
            )
    }

    fn render_pane_info(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.shows_trouble
            || matches!(
                self.hub.read(cx).status,
                Status::Refused(_) | Status::Suspended | Status::TooOld
            )
        {
            return None;
        }
        let thread = match self.at {
            At::Thread(_) if self.is_side_alone(window) => return None,
            At::Thread(thread) => thread,
            _ => return None,
        };
        let look = look(cx);
        let hub = self.hub.read(cx);
        let title = hub
            .index
            .threads
            .get(&thread)
            .map(|listed| listed.summary.title.trim().to_owned())
            .filter(|title| !title.is_empty());
        let is_space_main = spaces::is_main_thread(&hub.index, thread);
        let space_transcript = hub.prefs.space_transcript;
        let place = self
            .render_place(thread, cx)
            .map(IntoElement::into_any_element);
        if title.is_none() && place.is_none() && !is_space_main {
            return None;
        }
        let room = f32::from(self.room.get());
        let compact_toggle = room > 0. && room < 540.;
        let toggle = is_space_main
            .then(|| self.render_conversation_view_toggle(space_transcript, compact_toggle, cx));
        Some(
            div()
                .id("pane-info")
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(20.))
                .pt(px(11.))
                .pb(px(9.))
                .border_b_1()
                .border_color(look.line)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .children(title.map(|title| {
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(15.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(look.text)
                                .child(title)
                        }))
                        .children(place.map(|line| div().min_w_0().child(line))),
                )
                .children(toggle)
                .into_any_element(),
        )
    }

    fn render_conversation_view_toggle(
        &self,
        is_transcript: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let shortcut = keys::that(&ToggleConversationView);
        let segment = |id: &'static str,
                       icon_name: &'static str,
                       label: &'static str,
                       active: bool,
                       next_transcript: bool,
                       cx: &mut Context<Self>| {
            let tip_text = if shortcut.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({shortcut})")
            };
            div()
                .id(id)
                .role(gpui_kit::Role::Button)
                .named(label)
                .aria_selected(active)
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .h(px(24.))
                .when(compact, |el| el.w(px(26.)))
                .when(!compact, |el| el.px(px(8.)))
                .rounded(px(4.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(active, |el| el.bg(look.raise_2).text_color(look.text))
                .when(!active, |el| {
                    el.text_color(look.quiet)
                        .hover(|style| style.text_color(look.text))
                })
                .active(|style| style.opacity(ui::PRESSED))
                .ring(look.focus)
                .tooltip(ui::tip(tip_text, &self.holes))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.set_space_transcript(next_transcript, cx);
                }))
                .child(ui::icon(icon_name).size(px(13.)).text_color(if active {
                    look.text
                } else {
                    look.quiet
                }))
                .when(!compact, |el| el.child(label))
        };
        div()
            .id("conversation-view-toggle")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(6.))
            .bg(look.raise)
            .child(segment(
                "conversation-view-summary",
                "view-summary",
                "Summary",
                !is_transcript,
                false,
                cx,
            ))
            .child(segment(
                "conversation-view-transcript",
                "view-transcript",
                "Transcript",
                is_transcript,
                true,
                cx,
            ))
            .into_any_element()
    }

    pub(crate) fn set_space_transcript(&mut self, space_transcript: bool, cx: &mut Context<Self>) {
        if self.hub.read(cx).prefs.space_transcript == space_transcript {
            return;
        }
        self.hub.update(cx, |hub, cx| {
            hub.remember(cx, |prefs| prefs.space_transcript = space_transcript);
        });
        self.page.update(cx, |page, cx| page.shows(cx));
        cx.notify();
    }

    fn toggle_conversation_view(&mut self, cx: &mut Context<Self>) {
        let At::Thread(thread) = self.at else { return };
        let hub = self.hub.read(cx);
        if !spaces::is_main_thread(&hub.index, thread) {
            return;
        }
        let next = !hub.prefs.space_transcript;
        self.set_space_transcript(next, cx);
    }

    fn render_note(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = look(cx);
        let hub = self.hub.read(cx);
        let note = stale_prompts::current(&hub.index)?;
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(38.))
            .px(px(16.))
            .bg(look.pick)
            .text_size(ui::CONTROL)
            .text_color(look.quiet)
            .child(div().min_w_0().truncate().child(note.text.clone()));
        for (at, (label, told)) in note.choices().into_iter().enumerate() {
            row = row.child(ui::button(("note", at), label, Weight::Quiet, cx).on_click(
                cx.listener(move |shell, _, window, cx| match &told {
                    ToThread::ArchiveThread(asked) => {
                        shell.archive_or_ask(asked.thread, window, cx);
                    }
                    told => shell.tell(told.clone(), cx),
                }),
            ));
        }
        Some(row)
    }

    fn is_page_shown(&self, cx: &App) -> bool {
        matches!(self.at, At::Thread(_)) && self.page.read(cx).is_shown()
    }

    fn render_thread(&self, thread: ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let hub = self.hub.read(cx);
        let page = self.page.read(cx);
        if page.is_shown() {
            let region = self.region.clone();
            return canvas(
                move |bounds, _, _| region.set(Some(bounds)),
                |_, (), _, _| {},
            )
            .size_full()
            .into_any_element();
        }
        let listed = hub.index.threads.get(&thread);
        let name = listed
            .map(|listed| hub.device_name(listed.worker))
            .unwrap_or_default();
        let words = match (&self.page_failed, page.waiting()) {
            (Some(why), _) => format!("The conversation can't be shown: {why}."),
            (_, Waiting::Offline) => {
                format!(
                    "{name} is offline, and this conversation lives there. It'll open once {name} is back."
                )
            }
            (_, Waiting::Gone) => "This thread was deleted.".into(),
            (_, Waiting::Crashed) => {
                "This conversation keeps crashing. Open another thread and come back to try again."
                    .into()
            }
            (_, Waiting::Loading) if matches!(hub.status, Status::Offline(_)) => {
                let gateway = hub.gateway_name();
                format!(
                    "This conversation isn't on this device yet. It'll open once {gateway} is back."
                )
            }
            _ => String::new(),
        };
        let is_away = page.waiting() == Waiting::Offline;
        let way_back = listed
            .filter(|_| is_away && self.page_failed.is_none())
            .map(|listed| self.way_back(listed.worker, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(748.))
                    .px(px(24.))
                    .pt(px(28.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_color(look.quiet)
                            .text_size(ui::CONTROL)
                            .child(words),
                    )
                    .children(way_back),
            )
            .into_any_element()
    }

    pub fn cant_reach(&self, why: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let hub = self.hub.read(cx);
        let own = own_name();
        let words = match &hub.start_failed {
            Some(error) => {
                format!(
                    "It didn't start on this {own}: {}.",
                    error.trim_end_matches('.')
                )
            }
            None if hub.hosted_here => {
                format!("It runs on this {own}, and it may have stopped.")
            }
            None => format!(
                "{} This app reconnects as soon as it's back.",
                sentence(why)
            ),
        };
        let waiting = match hub.waiting() {
            0 => None,
            1 => Some("A message is waiting to be sent.".to_owned()),
            many => Some(format!("{many} messages are waiting to be sent.")),
        };
        let start =
            hub.hosted_here.then(|| {
                ui::button("start-gateway", "Start it", Weight::Main, cx).on_click(cx.listener(
                    |shell, _, _, cx| shell.hub.update(cx, |hub, cx| hub.start_gateway(cx)),
                ))
            });
        let title = heading(format!("Can't reach {}", hub.gateway_name()));
        let can_have_moved = !hub.hosted_here && hub.link.is_some();
        let change = can_have_moved.then(|| {
            ui::button("change-address", "Change address", Weight::Plain, cx)
                .on_click(cx.listener(|shell, _, window, cx| shell.change_address(window, cx)))
        });
        let words = ui::quiet(words, cx).pt(px(6.)).line_height(relative(1.5));
        let another = self.another_gateway_button(cx);
        let waiting = waiting.map(|words| ui::quiet(words, cx).pt(px(6.)));
        vec![
            div()
                .child(title)
                .child(words)
                .children(waiting)
                .into_any_element(),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(start)
                .children(change)
                .child(another)
                .into_any_element(),
        ]
    }

    fn connect_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.hub.read(cx).gateway_here();
        self.setup = Some(match here {
            Some(_) => Setup::another_gateway(&self.hub, window, cx),
            None => Setup::again(&self.hub, window, cx),
        });
        self.setup_shown(window, cx);
        if let Some(here) = here {
            self.set_up_here(here, cx);
        }
    }

    fn change_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let title = format!("What's {}'s address now?", hub.gateway_name());
        let last = hub.link.as_ref().and_then(Link::address);
        self.ask_for(
            title,
            &last.unwrap_or_default(),
            "Connect",
            |shell, typed, _, cx| {
                let Some(link) = shell.link(cx) else {
                    return Answer::Done;
                };
                let found = link.find_at(typed);
                Answer::Does(Box::new(move |shell, opened, window, cx| {
                    shell.ask_either(found, window, cx, move |shell, answer, window, cx| {
                        let why = answer.err();
                        let is_open = shell.closes(opened, why.as_deref(), window, cx);
                        match why {
                            None => shell.hub.update(cx, |hub, cx| hub.keep_addresses(cx)),
                            Some(why) if !is_open => shell.failed("Couldn't connect", &why, cx),
                            Some(_) => {}
                        }
                    });
                }))
            },
            window,
            cx,
        );
    }

    fn another_gateway_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        ui::button("another-gateway", "Use another gateway", Weight::Plain, cx)
            .on_click(cx.listener(|shell, _, window, cx| shell.use_another_gateway(window, cx)))
    }

    fn render_unreachable(&self, why: &str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.))
            .child(
                div()
                    .w_full()
                    .max_w(px(400.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .children(self.cant_reach(why, cx)),
            )
            .into_any_element()
    }

    fn render_blocked(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let step = |number: &'static str, words: Div| {
            div()
                .flex()
                .items_baseline()
                .gap(px(14.))
                .py(px(10.))
                .text_size(px(15.))
                .line_height(relative(1.35))
                .child(
                    div()
                        .w(px(10.))
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(look.quiet)
                        .child(number),
                )
                .child(words.flex_1().min_w_0().text_color(look.thread))
        };
        let bold = |word: &'static str| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.text)
                .child(word)
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(look.ink)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(32.))
            .child(
                ui::icon(meh_client::icons::MEH_ASLEEP)
                    .size(px(56.))
                    .text_color(look.text),
            )
            .child(
                div()
                    .mt(px(22.))
                    .text_size(px(20.))
                    .line_height(relative(1.25))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.text)
                    .child("This computer is blocked"),
            )
            .child(
                div()
                    .mt(px(22.))
                    .w_full()
                    .max_w(px(340.))
                    .bg(look.raise)
                    .rounded(px(14.))
                    .px(px(16.))
                    .py(px(6.))
                    .flex()
                    .flex_col()
                    .child(step("1", div().child("Open meh on another computer")))
                    .child(step(
                        "2",
                        div()
                            .flex()
                            .flex_wrap()
                            .child("Go to ")
                            .child(bold("Settings"))
                            .child(", then ")
                            .child(bold("Devices")),
                    ))
                    .child(step(
                        "3",
                        div()
                            .flex()
                            .flex_wrap()
                            .child("Choose this computer, then ")
                            .child(bold("Unblock")),
                    )),
            )
            .child(
                div().mt(px(24.)).child(
                    ui::button(
                        "another-gateway",
                        "Pair with another gateway",
                        Weight::Plain,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.pairing_from_shut_out = true;
                        shell.use_another_gateway(window, cx);
                    })),
                ),
            )
            .into_any_element()
    }

    fn render_nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let hub = self.hub.read(cx);
        let words = match &hub.status {
            Status::Connecting if hub.starting => "Starting meh on this device.".into(),
            Status::Connecting => format!("Connecting to {}.", hub.gateway_name()),
            Status::Offline(why) => return self.render_unreachable(&why.clone(), cx),
            Status::Refused(why) => format!("{} won't let this app in: {why}.", hub.gateway_name()),
            Status::Suspended => {
                let back = how_to_resume(&hub.gateway_name());
                format!("This computer is blocked. {back}")
            }
            Status::TooOld => format!("{} needs a newer version of this app.", hub.gateway_name()),
            Status::Online => "Add a project to start a thread in it.".into(),
        };
        let refused = matches!(hub.status, Status::Refused(_) | Status::Suspended);
        let online = hub.status == Status::Online;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .text_color(look.quiet)
            .child(div().max_w(px(460.)).text_center().child(words))
            .when(online, |here| {
                here.child(
                    ui::button("add-first", "Add a project", Weight::Main, cx).on_click(
                        cx.listener(|shell, _, window, cx| shell.add_project(window, cx)),
                    ),
                )
            })
            .when(hub.status == Status::TooOld, |here| {
                here.child(self.render_app_update(cx))
                    .child(self.another_gateway_button(cx))
            })
            .when(refused, |here| {
                here.child(
                    ui::button("set-up-again", "Connect again", Weight::Main, cx).on_click(
                        cx.listener(|shell, _, window, cx| shell.connect_again(window, cx)),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let refused = matches!(
            self.hub.read(cx).status,
            Status::Refused(_) | Status::Suspended | Status::TooOld
        );
        let on_tab = self.is_side_alone(window);
        let on_main_tab = self.is_on_main_tab();
        let (content, composer) = match self.at {
            _ if refused || self.shows_trouble => (self.render_nothing(cx), false),
            At::Thread(_) if on_tab => (self.render_main_tab(window, cx), true),
            At::Thread(thread) => (self.render_thread(thread, cx), true),
            At::New(_) => (div().into_any_element(), true),
            At::Licenses => (self.render_licenses(), false),
            At::Notifications => (self.render_notifications(cx), false),
            At::Automations => (self.automations.clone().into_any_element(), false),
            At::Activity => (self.activity.clone().into_any_element(), false),
            At::Extension(project, id, page) => {
                (self.render_in_project(project, id, page, window, cx), false)
            }
            At::PageOfAccount(id, page) => {
                (self.render_page_of_account(id, page, window, cx), false)
            }
            At::Artifact(id) => (self.render_standalone_artifact(id, window, cx), false),
            _ if self.at.page().is_some() => (self.render_settings(window, cx), false),
            _ => (self.render_nothing(cx), false),
        };
        let room = self.room.clone();
        let is_centred = composer && matches!(self.at, At::New(_));
        let strip_height = (on_main_tab && self.is_page_shown(cx) && self.expired(cx).is_none())
            .then(|| {
                let max_strip = (f32::from(window.viewport_size().height) * 0.45).max(160.);
                self.page.read(cx).strip_height().min(max_strip)
            })
            .filter(|height| *height > 1.);
        let pane_info = self.render_pane_info(window, cx);
        let note = self.render_note(cx);
        let unavailable = self.why_unavailable(cx).map(|why| render_banner(why, cx));
        let web_below_top_corners = pane_info.is_none()
            && note.is_none()
            && unavailable.is_none()
            && ((!on_tab && self.is_page_shown(cx))
                || (matches!(self.at, At::Extension(..) | At::PageOfAccount(..))
                    && self.html.read(cx).is_visible(cx)));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, _, _| room.set(bounds.size.width),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .overflow_hidden()
            .children(pane_info)
            .children(unavailable)
            .children(note)
            .when(web_below_top_corners, |main| main.pt(px(10.)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().w_full().child(content))
                    .when_some(strip_height, |main, height| {
                        let region = self.region.clone();
                        main.child(
                            canvas(
                                move |bounds, _, _| region.set(Some(bounds)),
                                |_, (), _, _| {},
                            )
                            .flex_none()
                            .w_full()
                            .h(px(height)),
                        )
                    })
                    .when(composer, |main| {
                        let floats = !on_tab && self.is_page_shown(cx);
                        let composer = self.render_composer(window, cx);
                        let under = self.under.clone();
                        main.child(
                            div()
                                .flex()
                                .flex_col()
                                .min_h_0()
                                .when(!is_centred, |bottom| bottom.flex_none())
                                .w_full()
                                .when(floats, |over| over.absolute().left_0().bottom_0())
                                .child(
                                    canvas(
                                        move |bounds, _, _| {
                                            if floats {
                                                under.set(bounds.size.height);
                                            } else if !on_tab {
                                                under.set(px(0.));
                                            }
                                        },
                                        |_, (), _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .child(composer),
                        )
                    })
                    .when(is_centred, |main| {
                        main.child(
                            div()
                                .flex_grow(SPACE_BELOW_TO_ABOVE)
                                .flex_basis(px(0.))
                                .min_h_0()
                                .child(only_if_it_fits(self.render_tip())),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn render_banner(words: String, cx: &App) -> Div {
    let look = look(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .min_h(px(38.))
        .px(px(16.))
        .py(px(8.))
        .bg(look.pick)
        .text_size(ui::CONTROL)
        .text_color(look.text)
        .child(div().min_w_0().child(words))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx);
        self.holes.0.borrow_mut().clear();
        ui_inspector::forget();
        self.holes.1.set(self.over.is_some() || self.away.get());
        self.region.set(None);
        self.sync_tab_drag(window, cx);
        self.tab_drag_row.set(None);
        self.split_drag_row.set(None);
        self.tab_drag_rects.borrow_mut().clear();
        self.composer_bounds.set(None);
        self.sidebar_pin_bounds.set(None);
        self.places.next();
        self.sync_visible_cards(window, cx);
        self.sync_html_page(window, cx);
        self.cover_pages(cx);
        for (_, bounds) in self
            .card_webs(cx)
            .into_iter()
            .chain(self.html.read(cx).webs(cx))
        {
            bounds.set(None);
        }
        self.hide_sidebar_when_narrow_again(window);
        let hidden = self.is_sidebar_hidden(window);
        let alone = self.is_side_alone(window);
        if std::mem::replace(&mut self.side.covers_main, alone) != alone {
            self.see_if_its_front(window, cx);
            if !alone {
                self.read_open(window, cx);
            }
        }
        let is_first_run = self.page_of_setup().is_some_and(Setup::is_first_run);
        let is_in_a_dialog = self.setup.as_ref().is_some_and(Setup::is_dialog);
        let sky = self.sky_in_the_corner(window, cx);
        let shut_out = self.hub.read(cx).shut_out();
        if let Some(shut_out) = shut_out {
            let show_pairing = self.pairing_from_shut_out || shut_out == AccessRevoked::Removed;
            let bg = if show_pairing { look.rail } else { look.ink };
            let place = {
                let (region, holes) = (self.region.clone(), self.holes.clone());
                let (page, under) = (self.page.clone(), self.under.clone());
                let can_join = self.can_join;
                let webs = self
                    .card_webs(cx)
                    .into_iter()
                    .chain(self.html.read(cx).webs(cx));
                let webs: Vec<_> = webs.collect();
                move |_: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                    window.defer(cx, move |window, cx| {
                        let holes = holes.0.borrow();
                        let (scale, zoom) = (window.scale_factor(), zoom::zoom(cx));
                        page.update(cx, |page, _| {
                            page.set_inset(under.get().into(), can_join);
                        });
                        let web = page.read(cx).web();
                        web.place(region.get(), &holes, scale, zoom);
                        for (web, bounds) in webs {
                            web.place(bounds.get(), &holes, scale, zoom);
                        }
                    });
                }
            };
            let cover = if show_pairing {
                self.render_setup(window, cx)
            } else {
                self.render_blocked(cx)
            };
            return div()
                .id("shell")
                .key_context("Shell")
                .track_focus(&self.focus)
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .bg(bg)
                .text_color(look.text)
                .font_family(crate::theme::SANS)
                .text_size(ui::CONTROL)
                .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                    let enter =
                        event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
                    if enter
                        && shell.pairing_from_shut_out
                        && shell.goes_on_with_enter()
                        && shell.focus.is_focused(window)
                    {
                        shell.setup_next(window, cx);
                    }
                }))
                .on_action(cx.listener(|_, _: &CloseTabOrWindow, window, _| window.remove_window()))
                .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
                .on_action(cx.listener(|shell, _: &Minimize, window, cx| {
                    shell.is_minimized = true;
                    shell.pause_all_cards(window, cx);
                    window.minimize_window();
                }))
                .on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
                .on_action(cx.listener(|_, _: &FullScreen, window, _| window.toggle_fullscreen()))
                .children(titlebar::drag_strip(&self.grip, window))
                .when(show_pairing && !is_first_run, |shell| {
                    shell.child(self.render_setup_top(window, cx))
                })
                .child(cover)
                .children(titlebar::render_buttons(
                    show_pairing.then_some(sky).flatten(),
                    window,
                    cx,
                ))
                .child(
                    deferred(
                        canvas(place, |_, (), window, cx| {
                            ui_inspector::tell(window, vec![], cx)
                        })
                        .absolute()
                        .size_0(),
                    )
                    .with_priority(100),
                )
                .into_any_element();
        }
        let square_tl = self.has_joined_tab_at_pane_edge(window, cx);
        let body = if self.is_covered(cx) {
            self.render_setup(window, cx)
        } else {
            let right_pane = self.render_right_pane(window, cx);
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .pb(px(GAP))
                .pr(px(GAP))
                .on_drag_move(
                    cx.listener(|shell, event, window, cx| shell.drag_edge(event, window, cx)),
                )
                .when(hidden, |row| row.pl(px(GAP)))
                .when(!hidden, |row| row.child(self.render_sidebar(window, cx)))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .bg(look.ink)
                        .rounded_tr(px(10.))
                        .rounded_bl(px(10.))
                        .rounded_br(px(10.))
                        .when(!square_tl, |pane| pane.rounded_tl(px(10.)))
                        .overflow_hidden()
                        .child(self.render_main(window, cx))
                        .children(right_pane)
                        .children(self.render_split_drop_preview(window, cx)),
                )
                .into_any_element()
        };
        let side_beside_main = !alone && self.is_right_pane_visible(window);
        let place = {
            let (region, holes) = (self.region.clone(), self.holes.clone());
            let (page, under) = (self.page.clone(), self.under.clone());
            let shell_weak = cx.weak_entity();
            let can_join = self.can_join;
            let strip_on = self.is_on_main_tab();
            let webs = self
                .card_webs(cx)
                .into_iter()
                .chain(self.html.read(cx).webs(cx));
            let webs: Vec<_> = webs.collect();
            move |_: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                window.defer(cx, move |window, cx| {
                    let _ = shell_weak.update(cx, |shell, cx| shell.keep_dialog_focus(window, cx));
                    let holes = holes.0.borrow();
                    let (scale, zoom) = (window.scale_factor(), zoom::zoom(cx));
                    page.update(cx, |page, _| {
                        page.set_inset(under.get().into(), can_join);
                        page.set_bottom_corners(true, !side_beside_main);
                        if strip_on {
                            page.set_strip(true);
                        }
                    });
                    let web = page.read(cx).web();
                    web.place(region.get(), &holes, scale, zoom);
                    if !strip_on {
                        page.update(cx, |page, _| {
                            page.set_strip(false);
                        });
                    }
                    for (web, bounds) in webs {
                        web.place(bounds.get(), &holes, scale, zoom);
                    }
                });
            }
        };
        let watch = {
            let (away, shell, shell_weak) = (self.away.clone(), cx.entity_id(), cx.weak_entity());
            let mut pages = vec![(self.page.read(cx).names(), self.region.clone(), None)];
            pages.extend(self.card_names(cx));
            pages.extend(self.html.read(cx).names(cx));
            move |_: Bounds<Pixels>, (): (), window: &mut Window, cx: &mut App| {
                let pages = pages.into_iter().map(|(names, region, tab)| {
                    let bounds = region.get();
                    PageAt { names, bounds, tab }
                });
                ui_inspector::tell(window, pages.collect(), cx);
                let shell_up = shell_weak.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let handled = shell_up
                            .update(cx, |shell, cx| shell.finish_tab_drag(window, cx))
                            .unwrap_or(false);
                        if handled {
                            cx.stop_propagation();
                        }
                    }
                });
                window.on_mouse_event({
                    let away = away.clone();
                    move |_: &MouseExitEvent, _, _, cx| {
                        if !away.replace(true) {
                            cx.notify(shell);
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseMoveEvent, _, _, cx| {
                    if away.replace(false) {
                        cx.notify(shell);
                    }
                });
            }
        };
        div()
            .id("shell")
            .key_context("Shell")
            .when(!is_in_a_dialog, |shell| shell.track_focus(&self.focus))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.rail)
            .text_color(look.text)
            .font_family(crate::theme::SANS)
            .text_size(ui::CONTROL)
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                let enter = event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
                if enter
                    && shell.over.is_none()
                    && shell.goes_on_with_enter()
                    && shell.focus.is_focused(window)
                {
                    shell.setup_next(window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &NewThread, window, cx| {
                if shell.setup.is_none() {
                    shell.new_thread(window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &Jump, window, cx| shell.show_jump(window, cx)))
            .on_action(cx.listener(|shell, _: &FindFile, window, cx| shell.find_file(window, cx)))
            .on_action(cx.listener(|shell, _: &OpenSettings, window, cx| {
                if shell.setup.is_none() {
                    shell.go(At::Settings(Page::General), window, cx);
                }
            }))
            .on_action(
                cx.listener(|shell, _: &ToggleSidebar, window, cx| shell.turn_sidebar(window, cx)),
            )
            .on_action(cx.listener(|shell, _: &ToggleSidePanel, window, cx| {
                shell.toggle_side_panel(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleConversationView, _, cx| {
                shell.toggle_conversation_view(cx)
            }))
            .on_action(cx.listener(|shell, _: &MoveTab, window, cx| shell.move_tab(window, cx)))
            .on_action(
                cx.listener(|shell, _: &NextWaiting, window, cx| shell.next_waiting(window, cx)),
            )
            .on_action(cx.listener(|shell, _: &NextThread, window, cx| {
                shell.next_thread(Direction::Down, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &PreviousThread, window, cx| {
                shell.next_thread(Direction::Up, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ThreadAbove, window, cx| {
                shell.next_thread(Direction::Up, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ThreadBelow, window, cx| {
                shell.next_thread(Direction::Down, window, cx)
            }))
            .on_action(
                cx.listener(|shell, _: &PreviousTab, window, cx| shell.step_tab(false, window, cx)),
            )
            .on_action(
                cx.listener(|shell, _: &NextTab, window, cx| shell.step_tab(true, window, cx)),
            )
            .on_action(cx.listener(|shell, OpenNth(nth): &OpenNth, window, cx| {
                shell.open_nth(*nth, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleTerminal, window, cx| {
                shell.toggle_terminal(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ShowKeys, window, cx| shell.show_keys(window, cx)))
            .on_action(cx.listener(|shell, _: &CloseTabOrWindow, window, cx| {
                if !shell.close_active_tab(window, cx) {
                    let recently_closed = shell
                        .last_tab_closed_at
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(1));
                    if !recently_closed {
                        window.remove_window();
                    }
                }
            }))
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .on_action(cx.listener(|shell, _: &Minimize, window, cx| {
                shell.is_minimized = true;
                shell.pause_all_cards(window, cx);
                window.minimize_window();
            }))
            .on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
            .on_action(cx.listener(|_, _: &FullScreen, window, _| window.toggle_fullscreen()))
            .on_action(
                cx.listener(|shell, _: &Dismiss, window, cx| shell.escape("window", window, cx)),
            )
            .on_action(
                cx.listener(|shell, _: &TalkAction, window, cx| shell.talk_key_pressed(window, cx)),
            )
            .capture_key_up(cx.listener(|shell, event: &KeyUpEvent, _, cx| {
                shell.a_key_was_released(&event.keystroke.key, cx);
            }))
            .on_modifiers_changed(cx.listener(|shell, event: &ModifiersChangedEvent, _, cx| {
                shell.modifiers_were_released(event.modifiers, cx);
            }))
            .capture_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                shell.is_used(cx);
                if event.keystroke.key == "escape"
                    && !event.keystroke.modifiers.modified()
                    && shell.cancel_drag(window, cx)
                {
                    cx.stop_propagation();
                    return;
                }
                let blocks_enter =
                    if is_plain_enter(&event.keystroke) || is_submit_enter(&event.keystroke) {
                        if event.is_held {
                            shell.prompt_enter_guard.mark_held(Instant::now());
                            true
                        } else {
                            false
                        }
                    } else {
                        shell.prompt_enter_guard.on_non_enter();
                        false
                    };
                if shell.takes_while_talking(&event.keystroke, window, cx) || blocks_enter {
                    cx.stop_propagation();
                    return;
                }
                if shell.handle_native_page_shortcut(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|shell, _: &Up, window, cx| shell.move_choice(-1, window, cx)))
            .on_action(cx.listener(|shell, _: &Down, window, cx| shell.move_choice(1, window, cx)))
            .on_action(cx.listener(|shell, _: &GoIn, _, cx| shell.go_in(cx)))
            .on_action(cx.listener(|shell, _: &GoOut, _, cx| shell.go_out(cx)))
            .on_action(cx.listener(|shell, Pick(key): &Pick, window, cx| {
                shell.pick_by_key(*key, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &Confirm, window, cx| shell.take_choice(window, cx)))
            .on_action(cx.listener(|shell, _: &Complete, window, cx| shell.complete(window, cx)))
            .capture_any_mouse_down(cx.listener(|shell, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left && shell.over.is_none() {
                    crate::panel::reply_menu::clear_active_code_selection(cx);
                }
                shell.is_used(cx);
                shell.prompt_enter_guard.on_mouse_down();
                shell.let_go_of_page(cx);
            }))
            .on_drag_move(
                cx.listener(|shell, event, window, cx| shell.drag_tab_move(event, window, cx)),
            )
            .on_mouse_move(cx.listener(|shell, _, _, cx| shell.hub.update(cx, AppState::is_used)))
            .on_scroll(cx.listener(|shell, _, _, cx| shell.hub.update(cx, AppState::is_used)))
            .when(!self.is_covered(cx), |shell| {
                let sidebar_w = if hidden {
                    0.
                } else {
                    self.widths(window).sidebar()
                };
                shell.child(crate::sidebar::sky::render_stars(
                    sidebar_w,
                    titlebar::HEADER,
                    look,
                ))
            })
            .children(titlebar::drag_strip(&self.grip, window))
            .when(self.is_covered(cx) && !is_first_run, |shell| {
                shell.child(self.render_setup_top(window, cx))
            })
            .when(!self.is_covered(cx), |shell| {
                shell.child(self.render_top_row(window, cx))
            })
            .child(body)
            .children(self.render_setup_dialog(window, cx))
            .children(self.render_extension_dialog(window, cx))
            .children(self.render_artifact_extension_dialog(window, cx))
            .children(self.render_over(window, cx))
            .children(self.render_toasts(window, cx))
            .children(titlebar::render_buttons(sky, window, cx))
            .child(deferred(canvas(place, watch).absolute().size_0()).with_priority(100))
            .into_any_element()
    }
}

fn only_if_it_fits(what: Div) -> Div {
    let first_column = div().w_full().h(px(0.));
    div()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .flex_wrap()
        .content_start()
        .child(first_column)
        .child(what.w_full().flex_none())
}

pub fn wordmark() -> Div {
    div()
        .flex_none()
        .font_family(SLAB)
        .text_size(px(18.))
        .font_weight(FontWeight::EXTRA_BOLD)
        .child("meh")
}

pub fn logo(cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(
            ui::icon(meh_client::icons::MEH)
                .size(px(18.))
                .text_color(look(cx).text),
        )
        .child(wordmark())
}

impl Shell {
    fn keep_dialog_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.over.is_some() {
            return;
        }
        if let Some(focus) = self.extension_dialog_focus() {
            if focus.is_rendered(window) && !focus.contains_focused(window, cx) {
                focus.focus(window, cx);
            }
            return;
        }
        if let Some(focus) = self.artifact_extension_dialog_focus() {
            if focus.is_rendered(window) && !focus.contains_focused(window, cx) {
                focus.focus(window, cx);
            }
            return;
        }
        if self.setup.as_ref().is_some_and(Setup::is_dialog)
            && self.focus.is_rendered(window)
            && !self.focus.contains_focused(window, cx)
        {
            self.focus.focus(window, cx);
        }
    }

    pub fn show_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_none() {
            self.show_list(Kind::Jump, window, cx);
        }
    }

    pub fn show_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_none() {
            self.show_list(Kind::Keys, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meh_proto::extension::InstalledExtension;
    use std::prelude::v1::test;

    #[test]
    fn the_pages_of_an_extension_are_there_until_its_removed() {
        let mut index = Index::default();
        for name in ["files", "sentry"] {
            let kept = InstalledExtension::without_files(&meh_bundle::package(name));
            index.state.extensions.insert(name.to_owned(), kept);
        }
        let id = |id: &str| id.parse::<ExtensionId>().unwrap();
        let sentry_tools = At::ConnectorTools(id("sentry").into());
        for (at, name) in [
            (At::ExtensionSettings(id("files")), "files"),
            (At::ExtensionSettings(id("sentry")), "sentry"),
            (sentry_tools, "sentry"),
        ] {
            assert!(at.is_in(&index), "{at:?}");
            index.state.extensions_off.insert(name.to_owned());
            assert!(!at.is_in(&index), "{at:?}");
            index.state.extensions_off.remove(name);
            assert!(at.is_in(&index), "it was added back: {at:?}");
        }
        assert!(!At::ExtensionSettings(id("own:toy")).is_in(&index));
    }
}
