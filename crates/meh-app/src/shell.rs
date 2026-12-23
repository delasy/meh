mod bounds;
mod coming;
mod place;

use crate::{
    CloseWindow, Complete, Confirm, Dismiss, Down, FullScreen, GoIn, GoOut, Jump, Minimize,
    NewThread, NextThread, NextWaiting, OpenNth, OpenSettings, Pick, PreviousThread, ShowKeys,
    Talk as TalkAction, ThreadAbove, ThreadBelow, ToggleSidebar, ToggleTerminal, Up, ZoomWindow,
    activity::View,
    composer::Composer,
    door::LettingIn,
    edge::Held,
    escape::Escape,
    hub::{Hub, HubEvent, Status, hub},
    launching::Launching,
    look::{SLAB, look},
    motion::{News, pace},
    names::{self, PageAt},
    over::{Answer, Kind, Over, Wait, then},
    page::{self, PageEvent},
    panel::{Graphs, InProjects, Region, Side, WIDEST_TEXT},
    peek::Peek,
    places::Places,
    saving::Saving,
    settings::Fields,
    setup::{Settling, Setup, Step, add_device::Added, first_run::own_name},
    speech::{Talk, TalkKey},
    tips::Tips,
    titlebar,
    toasts::Toasts,
    ui::{self, Holes, Spots, Weight, heading, sentence},
    zoom,
};
use coming::{By, Coming};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::acts::{Act, Ended, NotDone};
use meh_client::live::Live;
use meh_client::{
    agents::turning_on,
    asks::how_to_resume,
    blocks::{self, Clip},
    board::Problem,
    compose, connectors,
    conversation::{Around, Waiting, Wants},
    extensions,
    link::Link,
    notes,
    pleasantries::{Moment, say},
    said::{self, BlockRef},
    sidebar::{self, Page, Showing, Way},
    skills,
    tabs::local_port,
    to_thread::ToThread,
};
use meh_desktop::prefs;
use meh_link::{
    api::{Index, threads::MarkUnread},
    recent,
    shared::Whose,
};
use meh_proto::{
    content::Block,
    extension::ExtensionId,
    id::{ConnectorId, DeviceId, KeyId, ProfileId, ProjectId, ThreadId},
    thread::State,
};
use std::{cell::Cell, collections::BTreeSet, rc::Rc, time::Duration};

const SPACE_BELOW_TO_ABOVE: f32 = 1.4;
const PAUSE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Nothing,
    Thread(ThreadId),
    New(Option<ProjectId>),
    Settings(Page),
    Profile(ProfileId),
    KeyModels(KeyId),
    Connector(ConnectorId),
    ConnectorTools(Whose),
    FoundConnectors,
    AddConnector(ProjectId),
    Skills(skills::Origin),
    Device(DeviceId),
    Project(ProjectId),
    Extension(ProjectId, extensions::Id),
    ExtensionSettings(ExtensionId),
    PageOfAccount(ExtensionId),
    Notifications,
    Activity,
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

    pub fn of(whose: Whose) -> Self {
        match whose {
            Whose::Connector(id) => Self::Connector(id),
            Whose::Extension(id) => Self::ExtensionSettings(id),
        }
    }

    pub fn whose(self) -> Option<Whose> {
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
            Self::ExtensionSettings(_) | Self::Settings(Page::General) | Self::PageOfAccount(_)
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
            Self::ExtensionSettings(_) | Self::ConnectorTools(Whose::Extension(_)) => {
                Some(Page::Extensions)
            }
            Self::Connector(_) | Self::ConnectorTools(_) | Self::FoundConnectors => {
                Some(Page::Connectors)
            }
            Self::Skills(_) => Some(Page::Skills),
            Self::Device(_) => Some(Page::Devices),
            Self::Credits | Self::Licenses => Some(Page::General),
            _ => None,
        }
    }

    fn is_in(self, index: &Index) -> bool {
        let state = &index.state;
        match self {
            Self::Thread(thread) => index.threads.contains_key(&thread),
            Self::New(Some(id))
            | Self::Project(id)
            | Self::AddConnector(id)
            | Self::Extension(id, _) => state.projects.contains_key(&id),
            Self::Profile(id) => state.profiles.contains_key(&id),
            Self::KeyModels(key) => state.paid_with(key).next().is_some(),
            Self::ExtensionSettings(id) => {
                state.extensions.contains_key(id.as_str()) && state.shows(id.as_str())
            }
            Self::Connector(_) | Self::ConnectorTools(_) => self
                .whose()
                .is_some_and(|its| connectors::row_of(index, its).is_some()),
            Self::PageOfAccount(id) => state.has_on(id.as_str()),
            Self::Skills(origin) => skills::source(index, origin).is_some(),
            Self::Device(id) => state.devices.contains_key(&id),
            _ => true,
        }
    }
}

pub const GAP: f32 = 8.;

pub struct Shell {
    pub hub: Entity<Hub>,
    pub page: Entity<page::Page>,
    page_failed: Option<String>,
    pub holes: Holes,
    pub spots: Spots,
    pub room: Rc<Cell<Pixels>>,
    away: Rc<Cell<bool>>,
    pub grip: titlebar::Grip,
    pub at: At,
    was_there: bool,
    back: Vec<At>,
    pub composer: Composer,
    pub peek: Option<Entity<Peek>>,
    pub tips: Entity<Tips>,
    pub over: Option<Over>,
    pub opened: usize,
    pub news: News,
    pub places: Places,
    pub toasts: Toasts,
    pub savings: Vec<Saving>,
    pub letting_in: Option<LettingIn>,
    pub side: Side,
    pub in_projects: InProjects,
    pub graphs: Graphs,
    pub held: Option<WeakEntity<Held>>,
    pub setup: Option<Setup>,
    pub adding: Vec<Added>,
    pub settling: Option<Settling>,
    pub fields: Fields,
    pub showing: Showing,
    pub kept: prefs::Window,
    pub focus: FocusHandle,
    pub list_focus: FocusHandle,
    region: Region,
    under: Rc<Cell<Pixels>>,
    pub can_join: bool,
    pub chips: Rc<Cell<Bounds<Pixels>>>,
    wanted: Option<(At, By)>,
    coming: Option<Coming>,
    pub shows_trouble: bool,
    left_unread: Option<ThreadId>,
    _watching: Vec<Subscription>,
    _ticking: Task<()>,
    taking_keys: Task<()>,
    pub escape: Escape,
    pub talk: Option<Talk>,
    pub talk_key: TalkKey,
    launching: Option<Launching>,
}

struct Opening;
impl Global for Opening {}

pub struct Launch(pub Option<Launching>);
impl Global for Launch {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    Beside,
}

pub fn come_back(to: Option<At>, cx: &mut App) {
    if cx.windows().is_empty() {
        if !cx.has_global::<Opening>() {
            Shell::open(to, cx);
        }
        return cx.activate(true);
    }
    let in_front = cx.window_stack().and_then(|all| all.first().copied());
    let Some(window) = in_front.or_else(|| cx.windows().first().copied()) else {
        return;
    };
    if let Some(at) = to {
        let opens = HubEvent::Open(at, window.window_id());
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
        Self::open_as(Role::Main, at, cx);
    }

    pub fn open_beside(at: At, cx: &mut App) {
        Self::open_as(Role::Beside, Some(at), cx);
    }

    fn open_as(role: Role, at: Option<At>, cx: &mut App) {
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
            cx.new(|cx| Self::new(role, at, kept, window, cx))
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
                |shell, _, event: &HubEvent, window, cx| match event {
                    HubEvent::Problem(problem) => {
                        if shell.is_the_last_used(window, cx) {
                            shell.show_problem(problem, cx);
                        }
                    }
                    HubEvent::Moved(name) => {
                        shell.reopen(cx);
                        if shell.is_the_last_used(window, cx) {
                            shell.done_unseen(format!("{name} is your gateway now"), cx);
                        }
                    }
                    HubEvent::Unsent(thread, problem) => {
                        if shell.is_the_last_used(window, cx) {
                            shell.say_it_wasnt_sent(*thread, problem, cx);
                        }
                    }
                    HubEvent::NotAnswered(answer, problem) => {
                        shell.answer_failed(answer, problem, window, cx);
                    }
                    HubEvent::Open(at, by) => {
                        if *by == window.window_handle().window_id() {
                            window.activate_window();
                            shell.go(*at, window, cx);
                        }
                    }
                },
            ),
            cx.on_focus_lost(window, |shell, window, cx| {
                let next = window
                    .focus_lost_restore_target(cx)
                    .unwrap_or_else(|| shell.focus.clone());
                next.focus(window, cx);
            }),
            cx.observe(&hub.read(cx).speech.clone(), |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |shell, window, cx| {
                if !window.is_window_active() {
                    shell.talk_key_lifted(cx);
                } else if let Some(link) = &shell.hub.read(cx).link {
                    link.look_again();
                }
                shell.see_if_its_front(window, cx);
                shell.read_open(window, cx);
            }),
            cx.observe_window_appearance(window, |shell, _, cx| {
                crate::look::apply(shell.hub.read(cx).theme(), cx);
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
        let page = page::Page::new(hub.clone(), hub.read(cx).copies.clone(), window, cx);
        watching.push(cx.observe(&page, |_, _, cx| cx.notify()));
        watching.push(
            cx.subscribe_in(&page, window, |shell, _, event, window, cx| match event {
                PageEvent::Wants(thread, wants) => {
                    shell.page_wants(*thread, wants, window, cx);
                }
                PageEvent::Failed(why) => {
                    shell.page_failed = Some(why.clone());
                    cx.notify();
                }
            }),
        );
        let paired = hub.read(cx).link.is_some();
        let last = hub.read(cx).prefs.thread.map(At::Thread);
        let wanted = at.map(|at| (at, By::Someone));
        let wanted = wanted.or(last.map(|at| (at, By::Itself)));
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
        let composer = Composer::new(window, cx);
        let mut shell = Self {
            hub,
            page,
            page_failed: None,
            holes: Holes::default(),
            spots: Spots::default(),
            room: Rc::default(),
            away: Rc::default(),
            at: At::Nothing,
            was_there: false,
            back: vec![],
            composer,
            peek: None,
            tips: cx.new(|_| Tips::new()),
            over: None,
            opened: 0,
            news: News::default(),
            places: Places::default(),
            toasts: Toasts::default(),
            savings: vec![],
            letting_in: None,
            side: Side::default(),
            in_projects: InProjects::default(),
            graphs: Graphs::default(),
            held: None,
            setup: None,
            adding: vec![],
            settling: None,
            fields: Fields::default(),
            showing: Showing {
                folded: kept.folded.clone(),
                folded_threads: kept.folded_threads.clone(),
                ..Showing::default()
            },
            kept,
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            region: Rc::default(),
            under: Rc::default(),
            can_join: false,
            chips: Rc::default(),
            wanted,
            coming: None,
            shows_trouble: false,
            left_unread: None,
            _watching: watching,
            _ticking: ticking,
            taking_keys: Task::ready(()),
            grip: titlebar::Grip::default(),
            escape: Escape::default(),
            talk: None,
            talk_key: TalkKey::default(),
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
                shell.launching = shell.launching.take().and_then(Launching::drawn);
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

    fn see_if_its_front(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.toasts.is_front = window.is_window_active();
        if self.toasts.is_front {
            let id = window.window_handle().window_id();
            let on_screen = self.thread_on_screen();
            self.hub.update(cx, |hub, _| {
                (hub.last_used, hub.on_screen) = (Some(id), on_screen);
            });
        }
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

    pub fn live(&self, cx: &App) -> Option<Live> {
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
        let index = &self.hub.read(cx).index;
        let left = match self.at {
            At::Thread(open) => sidebar::project_left(index, open, told.thread()),
            _ => None,
        };
        self.tell(told, cx);
        if let Some(project) = left {
            self.go(At::New(Some(project)), window, cx);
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
        let hub = self.hub.read(cx);
        if hub.status == Status::Online {
            self.shows_trouble = false;
        }
        let known = match hub.status {
            Status::Refused(_) | Status::Suspended | Status::TooOld => false,
            Status::Online => true,
            Status::Connecting | Status::Offline(_) => !hub.index.state.devices.is_empty(),
        };
        self.see_if_it_came(window, cx);
        let is_nowhere = self.at == At::Nothing && self.coming.is_none();
        if known && self.setup.is_none() && is_nowhere {
            match self.wanted.take() {
                Some((At::Thread(thread), by)) => self.waits_for(thread, by, window, cx),
                Some((at, _)) => self.go(at, window, cx),
                None => {}
            }
            if self.at == At::Nothing && self.coming.is_none() {
                self.new_thread(window, cx);
            }
        }
        if let At::Thread(thread) = self.at
            && self.hub.read(cx).status == Status::Online
            && !self.hub.read(cx).index.threads.contains_key(&thread)
        {
            self.at = At::Nothing;
            self.new_thread(window, cx);
        }
        self.leave_if_removed_elsewhere(window, cx);
        if let Some(setup) = &mut self.setup {
            let step = setup.hub_changed(&self.hub, cx);
            self.setup_moved(step, window, cx);
            self.close_servers_nobody_asks_for(cx);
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
        cx.notify();
    }

    fn read_open(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            self.read_shown(cx);
        }
    }

    fn thread_on_screen(&self) -> Option<ThreadId> {
        let is_hidden = self.shows_trouble || self.is_covered();
        self.at.thread().filter(|_| !is_hidden)
    }

    fn read_shown(&mut self, cx: &mut Context<Self>) {
        let shown = self.thread_on_screen();
        if let Some(thread) = shown.filter(|thread| self.left_unread != Some(*thread)) {
            self.read(thread, cx);
        }
    }

    pub fn read(&self, thread: ThreadId, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.read(thread, cx));
    }

    fn is_used(&self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, _| hub.is_used());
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
        for page in std::iter::once(&self.page).chain(self.side.blocks()) {
            page.update(cx, |page, cx| page.set_up(around.clone(), cx));
        }
        self.page.update(cx, |page, cx| page.shows(cx));
    }

    pub fn go(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.shows_trouble) {
            cx.notify();
        }
        self.coming = None;
        if self.at == at {
            return self.focus_main(window, cx);
        }
        if let (At::New(_), At::New(Some(project))) = (self.at, at) {
            return self.change_project(project, window, cx);
        }
        if self.hub.read(cx).link.is_none() {
            return;
        }
        if let At::Thread(thread) = at
            && !self.is_there(at, cx)
        {
            return self.waits_for(thread, By::Someone, window, cx);
        }
        if self.at != At::Nothing {
            self.back.push(self.at);
        }
        self.arrive(at, window, cx);
    }

    pub fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pages = self.pages(cx);
        let hub = self.hub.read(cx);
        let exists = |project| hub.index.state.projects.contains_key(&project);
        let there = self.back.iter().rev().copied().find(|at| match at {
            At::Thread(thread) => hub.index.threads.contains_key(thread),
            At::New(project) => project.is_none_or(exists),
            At::Extension(project, id) => exists(*project) && pages.get(*id).is_some(),
            At::PageOfAccount(id) => pages.of_account(*id).is_some(),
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

    pub fn leave_everything(&mut self, cx: &mut Context<Self>) {
        self.at = At::Nothing;
        self.back.clear();
        (self.wanted, self.coming, self.shows_trouble) = (None, None, false);
        self.fields.activity = View::default();
        self.page.update(cx, |page, _| page.close());
    }

    pub fn is_covered(&self) -> bool {
        self.page_of_setup().is_some()
    }

    pub fn reopen(&mut self, cx: &mut Context<Self>) {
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
        self.arrive(at, window, cx);
    }

    fn arrive(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_talking(cx);
        self.setup
            .take_if(|setup| matches!(setup.step, Step::Extensions { .. }));
        self.at = at;
        self.coming = None;
        self.tell_whats_open(window, cx);
        self.was_there = self.is_there(at, cx);
        self.left_unread = None;
        let is_new = matches!(at, At::New(_));
        self.peek = is_new.then(|| cx.new(Peek::new));
        self.tips.update(cx, |tips, cx| match is_new {
            true => tips.show(cx),
            false => tips.hide(),
        });
        self.shows_trouble = false;
        self.leave_over(window, cx);
        self.see_if_its_front(window, cx);
        self.hub.update(cx, |hub, cx| {
            hub.remember(cx, |prefs| match at {
                At::Thread(thread) => prefs.thread = Some(thread),
                At::New(Some(project)) => prefs.last_project = Some(project),
                _ => {}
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
        self.arrive_at_settings(window, cx);
        self.read_shown(cx);
        self.side_opened(window, cx);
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
            At::Extension(..) | At::PageOfAccount(_) => self.name_of_page(cx),
            _ => None,
        };
        window.set_window_title(&title.unwrap_or_else(|| "meh".into()));
        cx.notify();
    }

    pub fn new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.at, At::New(_)) {
            return self.go(self.at, window, cx);
        }
        let hub = self.hub.read(cx);
        let projects = &hub.index.state.projects;
        if projects.is_empty() {
            self.arrive(At::Nothing, window, cx);
            return self.focus.focus(window, cx);
        }
        let project = compose::likely_project(
            &hub.index.state,
            projects.keys().copied(),
            hub.prefs.last_project,
        );
        self.go(At::New(project), window, cx);
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.composer.start();
        let picked = start.profile.filter(|_| start.picked.profile);
        let picked = picked.filter(|_| matches!(self.at, At::New(_)));
        let chats = recent::chats(&self.hub.read(cx).index, picked);
        if chats.is_some() {
            self.go(At::New(chats), window, cx);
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
            Some(Over::List(list)) if matches!(list.kind, Kind::Skills) => {
                return self.point_main(window, cx);
            }
            Some(Over::List(list)) if matches!(list.kind, Kind::Servers) => {
                return self.focus_setup(window, cx);
            }
            Some(Over::List(list)) => list.field.clone(),
            Some(Over::Dialog(dialog)) => dialog.field.clone(),
            Some(Over::Skill(_) | Over::Notifications(_)) => None,
        };
        match field {
            Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
            None => self.list_focus.focus(window, cx),
        }
    }

    pub fn let_go_of_page(&self, cx: &App) {
        self.page.read(cx).web().let_go();
        self.side.let_go(cx);
    }

    fn next_thread(
        &mut self,
        way: Way,
        stops_at: impl Fn(&sidebar::Row) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = sidebar::next(&self.listed(cx), self.at.thread(), way, stops_at);
        self.open_listed(next, window, cx);
    }

    fn open_nth(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        let thread = sidebar::top_threads(&self.listed(cx)).nth(nth - 1);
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
        let index = &self.hub.read(cx).index;
        let mut waiting = sidebar::waiting(index);
        waiting.extend(sidebar::unread(index));
        let here = waiting
            .iter()
            .position(|thread| self.at == At::Thread(*thread));
        let next = waiting.get(here.map_or(0, |at| (at + 1) % waiting.len()));
        match next {
            Some(thread) => self.open_listed(Some(*thread), window, cx),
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
        thread: ThreadId,
        wants: &Wants,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            wants,
            Wants::Pressed | Wants::Entered | Wants::Place(_) | Wants::Key { .. }
        ) {
            self.is_used(cx);
        }
        match wants {
            Wants::Unsent(changed) => self.unsent_changed(thread, changed, window, cx),
            Wants::Answers { question, .. } => {
                let from = window.window_handle().window_id();
                self.hub
                    .update(cx, |hub, _| hub.answered_in.insert(*question, from));
                self.follow_draft(window, cx);
            }
            Wants::Queues { .. } => cx.notify(),
            Wants::Thread(thread) => self.go(At::Thread(*thread), window, cx),
            Wants::Link(url) => self.open_link(url, window, cx),
            Wants::Panel(name, detail) => self.open_from_page(*name, detail, window, cx),
            Wants::Screen(screen) => self.open_screen(screen, window, cx),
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
            Wants::CopyBlock(block) => self.with_block(*block, window, cx, Self::copy_block),
            Wants::SaveBlock(block) => self.with_block(*block, window, cx, Self::save_block),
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
                if self.leave_over(window, cx) {
                    cx.notify();
                }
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
        }
    }

    fn key_from_page(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.point_top(window, cx);
        if !matches!(key, "F4" | "F11") {
            self.taking_keys = cx.spawn_in(window, async move |shell, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = shell.update(cx, |shell, cx| shell.let_go_of_page(cx));
            });
        }
        if key == "Escape" && !modifiers.modified() {
            return self.escape("page", window, cx);
        }
        let name = match key {
            " " => "space".into(),
            key => key.trim_start_matches("Arrow").to_lowercase(),
        };
        let typed = (key.chars().count() == 1 && !modifiers.control && !modifiers.platform)
            .then(|| key.to_owned());
        let keystroke = Keystroke {
            modifiers,
            key: name,
            key_char: typed,
        };
        window.on_next_frame(move |window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        });
        cx.notify();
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
        if said::opens_outside(url) {
            cx.open_url(url);
        }
    }

    fn with_block(
        &mut self,
        at: BlockRef,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: fn(&mut Self, Block, Vec<u8>, &mut Window, &mut Context<Self>),
    ) {
        let Some((block, asked)) = self.page.read(cx).bytes(at) else {
            return;
        };
        self.ask_either(
            asked,
            window,
            cx,
            move |shell, bytes, window, cx| match bytes {
                Ok(bytes) => then(shell, block, bytes, window, cx),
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
        let hub = self.hub.read(cx);
        let name = hub.gateway_name();
        matches!(hub.status, Status::Offline(_)).then(|| match hub.is_gateway_updating() {
            true => format!("Updating {name}"),
            false => format!("Can't reach {name}"),
        })
    }

    pub fn show_trouble(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_trouble = true;
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn render_sidebar_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = if self.kept.sidebar_hidden {
            "Show the sidebar"
        } else {
            "Hide the sidebar"
        };
        ui::icon_button("sidebar", "panel-left", name, &self.holes, cx)
            .occlude()
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.keep(cx, |kept| kept.sidebar_hidden = !kept.sidebar_hidden);
            }))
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
            .mt(titlebar::above_setup(window))
            .mr(px(GAP))
            .pl(zoom::room_for_lights(window, px(16.), cx))
            .pr(titlebar::room_for_buttons(window, px(8.)))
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

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx);
        let hidden = self.kept.sidebar_hidden;
        let thread = match self.at {
            At::Thread(thread) if !self.shows_trouble => Some(thread),
            _ => None,
        };
        let page = self.name_of_page(cx).filter(|_| !self.shows_trouble);
        let picks = match page {
            Some(_) => self.render_picks_on_top(self.at, cx),
            None => vec![],
        };
        if thread.is_none() && page.is_none() && !hidden && !titlebar::is_ours(window) {
            return None;
        }
        let index = &self.hub.read(cx).index;
        let title = thread.and_then(|thread| index.threads.get(&thread));
        let title = title.map(|listed| listed.summary.title.clone());
        let whose_page = page.is_some().then_some(self.at);
        let title = title.or(page);
        let unread = || {
            let unread = sidebar::unread(index);
            let others = unread.iter().filter(|it| Some(**it) != thread).count();
            (others > 0).then(|| (State::Unread, format!("{others} unread")))
        };
        let waits = sidebar::need_you(index, thread).map(|words| (State::NeedsYou, words));
        let waits = waits.or_else(unread).filter(|_| hidden);
        let waits = waits.map(|(state, words)| {
            ui::button("waiting", words, Weight::Quiet, cx)
                .occlude()
                .flex_row_reverse()
                .child(ui::mark(state, false, &look, cx))
                .on_click(cx.listener(|shell, _, window, cx| shell.next_waiting(window, cx)))
        });
        let more = thread.map(|thread| {
            ui::more("open-thread", &self.spots, &self.holes, cx)
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let at = shell.spots.menu("open-thread");
                    shell.show_thread_menu(thread, at, window, cx);
                }))
        });
        let left = if hidden { px(10.) } else { px(20.) };
        let right = if self.is_side_open() {
            px(10.)
        } else {
            titlebar::room_for_buttons(window, px(10.))
        };
        Some(
            div()
                .id("thread-header")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .h(px(titlebar::HEADER))
                .pl(if hidden {
                    zoom::room_for_lights(window, left, cx)
                } else {
                    left
                })
                .pr(right)
                .children(hidden.then(|| self.render_sidebar_toggle(cx)))
                .children(self.at.page().filter(|_| hidden).map(|_| {
                    ui::button("threads-again", "Back to threads", Weight::Quiet, cx)
                        .occlude()
                        .text_color(look.quiet)
                        .on_click(
                            cx.listener(|shell, _, window, cx| shell.leave_settings(window, cx)),
                        )
                }))
                .child(
                    div().flex_1().min_w_0().child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when(!picks.is_empty(), |line| line.max_w(WIDEST_TEXT))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(15.))
                                            .line_height(px(20.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .children(title),
                                    )
                                    .children(
                                        thread.and_then(|thread| self.render_place(thread, cx)),
                                    )
                                    .children(
                                        whose_page.and_then(|at| self.render_whose_page(at, cx)),
                                    ),
                            )
                            .children(picks),
                    ),
                )
                .children(self.trouble(cx).filter(|_| hidden).map(|words| {
                    ui::button("trouble", words, Weight::Quiet, cx)
                        .occlude()
                        .text_color(look.quiet)
                        .on_click(
                            cx.listener(|shell, _, window, cx| shell.show_trouble(window, cx)),
                        )
                }))
                .children(waits)
                .children(self.render_side_news(cx))
                .children(more)
                .children(self.render_side_toggle(cx))
                .into_any_element(),
        )
    }

    fn render_note(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = look(cx);
        let hub = self.hub.read(cx);
        let note = notes::current(&hub.index)?;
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
            .child(div().min_w_0().truncate().child(note.text().to_owned()));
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
                let Some(link) = shell.link(cx).filter(|_| !typed.trim().is_empty()) else {
                    return Answer::Done;
                };
                Answer::Waits(Wait {
                    on: Box::pin(link.find_at(typed)),
                    to: "connect".into(),
                    then: then(|shell, _, cx| {
                        shell.hub.update(cx, |hub, cx| hub.keep_addresses(cx));
                    }),
                })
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

    fn render_nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let hub = self.hub.read(cx);
        if let Status::Offline(why) = &hub.status {
            return self.render_unreachable(&why.clone(), cx);
        }
        let words = match &hub.status {
            Status::Connecting if hub.starting => "Starting meh on this device.".into(),
            Status::Connecting => format!("Connecting to {}.", hub.gateway_name()),
            Status::Offline(_) => String::new(),
            Status::Refused(why) => format!("{} won't let this app in: {why}.", hub.gateway_name()),
            Status::Suspended => {
                let back = how_to_resume(&hub.gateway_name());
                format!("This app is suspended. {back}")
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
        let (content, composer) = match self.at {
            _ if refused || self.shows_trouble => (self.render_nothing(cx), false),
            At::Thread(thread) => (self.render_thread(thread, cx), true),
            At::New(_) => (div().into_any_element(), true),
            At::Licenses => (self.render_licenses(), false),
            At::Notifications => (self.render_notifications(cx), false),
            At::Activity => (self.render_activity(cx), false),
            At::Extension(project, id) => (self.render_in_project(project, id, window, cx), false),
            At::PageOfAccount(id) => (self.render_page_of_account(id, window, cx), false),
            _ if self.at.page().is_some() => (self.render_settings(window, cx), false),
            _ => (self.render_nothing(cx), false),
        };
        let room = self.room.clone();
        let is_centred = composer && matches!(self.at, At::New(_));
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
            .bg(look(cx).ink)
            .rounded(px(10.))
            .overflow_hidden()
            .children(self.render_header(window, cx))
            .children(self.render_note(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().w_full().child(content))
                    .when(composer, |main| {
                        let floats = self.is_page_shown(cx);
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
                                            under.set(if floats {
                                                bounds.size.height
                                            } else {
                                                px(0.)
                                            })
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

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx);
        self.holes.0.borrow_mut().clear();
        names::forget();
        self.holes.1.set(self.over.is_some() || self.away.get());
        self.region.set(None);
        self.places.next();
        for (_, bounds) in self.side.webs(cx) {
            bounds.set(None);
        }
        let alone = self.is_side_alone(window);
        let is_first_run = self.page_of_setup().is_some_and(Setup::is_first_run);
        let sky = self.sky_in_the_corner(window, cx);
        let body = if self.is_covered() {
            self.render_setup(window, cx)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .py(px(GAP))
                .pr(px(GAP))
                .on_drag_move(
                    cx.listener(|shell, event, window, cx| shell.drag_edge(event, window, cx)),
                )
                .when(self.kept.sidebar_hidden, |row| row.pl(px(GAP)))
                .when(!self.kept.sidebar_hidden, |row| {
                    row.child(self.render_sidebar(window, cx))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .gap(px(GAP))
                        .when(!alone, |area| area.child(self.render_main(window, cx)))
                        .children(self.render_side(window, cx)),
                )
                .into_any_element()
        };
        let place = {
            let (region, holes) = (self.region.clone(), self.holes.clone());
            let (page, under) = (self.page.clone(), self.under.clone());
            let can_join = self.can_join;
            let side = self.side.webs(cx);
            move |_: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                window.defer(cx, move |window, cx| {
                    let holes = holes.0.borrow();
                    let (scale, zoom) = (window.scale_factor(), zoom::zoom(cx));
                    page.update(cx, |page, _| {
                        page.set_inset(under.get().into(), can_join);
                    });
                    let web = page.read(cx).web();
                    web.place(region.get(), &holes, scale, zoom);
                    for (web, bounds) in side {
                        web.place(bounds.get(), &holes, scale, zoom);
                    }
                });
            }
        };
        let watch = {
            let (away, shell) = (self.away.clone(), cx.entity_id());
            let mut pages = vec![(self.page.read(cx).names(), self.region.clone(), None)];
            pages.extend(self.side.names(cx));
            move |_: Bounds<Pixels>, (): (), window: &mut Window, cx: &mut App| {
                let pages = pages.into_iter().map(|(names, region, tab)| {
                    let bounds = region.get();
                    PageAt { names, bounds, tab }
                });
                names::tell(window, pages.collect(), cx);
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
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.rail)
            .text_color(look.text)
            .font_family(crate::look::SANS)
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
            .on_action(cx.listener(|shell, _: &OpenSettings, window, cx| {
                if shell.setup.is_none() {
                    shell.go(At::Settings(Page::General), window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &ToggleSidebar, _, cx| {
                shell.keep(cx, |kept| kept.sidebar_hidden = !kept.sidebar_hidden);
            }))
            .on_action(
                cx.listener(|shell, _: &NextWaiting, window, cx| shell.next_waiting(window, cx)),
            )
            .on_action(cx.listener(|shell, _: &NextThread, window, cx| {
                shell.next_thread(Way::Down, |_| true, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &PreviousThread, window, cx| {
                shell.next_thread(Way::Up, |_| true, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ThreadAbove, window, cx| {
                shell.next_thread(Way::Up, sidebar::Row::is_top, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ThreadBelow, window, cx| {
                shell.next_thread(Way::Down, sidebar::Row::is_top, window, cx)
            }))
            .on_action(cx.listener(|shell, OpenNth(nth): &OpenNth, window, cx| {
                shell.open_nth(*nth, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleTerminal, window, cx| {
                shell.toggle_terminal(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ShowKeys, window, cx| shell.show_keys(window, cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .on_action(cx.listener(|_, _: &Minimize, window, _| window.minimize_window()))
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
                if shell.takes_while_talking(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|shell, _: &Up, _, cx| shell.move_choice(-1, cx)))
            .on_action(cx.listener(|shell, _: &Down, _, cx| shell.move_choice(1, cx)))
            .on_action(cx.listener(|shell, _: &GoIn, _, cx| shell.go_in(cx)))
            .on_action(cx.listener(|shell, _: &GoOut, _, cx| shell.go_out(cx)))
            .on_action(cx.listener(|shell, Pick(key): &Pick, window, cx| {
                shell.pick_by_key(*key, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &Confirm, window, cx| shell.take_choice(window, cx)))
            .on_action(cx.listener(|shell, _: &Complete, window, cx| shell.complete(window, cx)))
            .capture_any_mouse_down(cx.listener(|shell, _, _, cx| {
                shell.is_used(cx);
                shell.let_go_of_page(cx);
            }))
            .on_mouse_move(cx.listener(|shell, _, _, cx| shell.is_used(cx)))
            .on_scroll(cx.listener(|shell, _, _, cx| shell.is_used(cx)))
            .children(titlebar::drag_strip(&self.grip, window))
            .when(self.is_covered() && !is_first_run, |shell| {
                shell.child(self.render_setup_top(window, cx))
            })
            .child(body)
            .children(self.render_setup_dialog(window, cx))
            .children(self.render_extension_dialog(window, cx))
            .children(self.render_over(window, cx))
            .children(self.render_toasts(window, cx))
            .children(titlebar::render_buttons(sky, window, cx))
            .child(deferred(canvas(place, watch).absolute().size_0()).with_priority(100))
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
        .child(ui::icon("meh-face").size(px(18.)).text_color(look(cx).text))
        .child(wordmark())
}

impl Shell {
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
    use meh_proto::extension::Kept;
    use std::prelude::v1::test;

    #[test]
    fn the_pages_of_an_extension_are_there_until_its_removed() {
        let mut index = Index::default();
        for name in ["files", "sentry"] {
            let kept = Kept::without_files(&meh_bundle::package(name));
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
