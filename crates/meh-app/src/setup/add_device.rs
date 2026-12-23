use crate::{
    code_boxes,
    door::WRONG,
    groups::Grouped,
    look::look,
    names::{self, Named as _},
    rows::{self, Row, group},
    setup::{Agents, Pick, Setup, Step, first_run::own_name, online},
    shell::{At, Shell},
    ui::{self, Hangs as _, Weight, busy, done, failed, field, sentence, text},
};
use gpui_kit::{component::scroll::ScrollableElement as _, prelude::FluentBuilder as _, *};
use meh_client::{
    devices,
    reach::{self, Reach},
    words,
};
use meh_desktop::{
    installer::Installer,
    setup::{self, Joining},
    ssh,
    standing::Standing,
    wsl,
};
use meh_link::api::Hidden;
use meh_link::api::members::{MakeCode, TypeCode};
use meh_link::{
    api::{
        Index,
        members::{NewCode, ReplaceDevice},
    },
    client,
    pairing::{Code, DeviceKind},
    shared::{Device, Where},
};
use meh_proto::{id::DeviceId, system::System};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

const SSH_NAME: &str = "SSH name";
const MANY: usize = 4;
const LATE: Duration = Duration::from_secs(45);

pub struct NewDevice {
    known: BTreeSet<DeviceId>,
    were_online: BTreeSet<DeviceId>,
    again: Option<DeviceId>,
    pub joined: Option<DeviceId>,
    pub view: View,
    code: Option<NewCode>,
    own_code: Code,
    typed: Option<Typed>,
    systems: Option<Vec<wsl::System>>,
    ticked: BTreeSet<String>,
    is_late: bool,
}

#[derive(Clone, Copy)]
struct Typed {
    waiting: Option<(DeviceId, u32)>,
}

pub enum View {
    Start,
    Computer,
    Link,
    Phone,
    Server,
    Command,
    NothingYet,
    Failed(Failed),
    Systems,
    Adding,
}

impl View {
    fn needs_others_to_connect(&self) -> bool {
        match self {
            Self::Start
            | Self::Computer
            | Self::Link
            | Self::Phone
            | Self::Server
            | Self::Command
            | Self::NothingYet => true,
            Self::Failed(_) | Self::Systems | Self::Adding => false,
        }
    }

    fn lets_in(&self) -> Option<DeviceKind> {
        match self {
            Self::Phone => Some(DeviceKind::Phone),
            Self::Start | Self::Computer | Self::Link => None,
            Self::Server
            | Self::Command
            | Self::NothingYet
            | Self::Failed(_)
            | Self::Systems
            | Self::Adding => Some(DeviceKind::Computer),
        }
    }
}

pub struct Failed {
    pub host: String,
    pub title: String,
    pub why: String,
    pub next: Next,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Command,
    TryAgain,
    Leave,
}

pub struct Added {
    what: Pick,
    was: Option<DeviceId>,
    stands: Stands,
}

enum Stands {
    Waits,
    Works,
    Joined(DeviceId),
    Failed(String),
}

impl NewDevice {
    fn new(known: BTreeSet<DeviceId>, were_online: BTreeSet<DeviceId>, view: View) -> Self {
        Self {
            known,
            were_online,
            again: None,
            joined: None,
            view,
            code: None,
            own_code: Code::generate(),
            typed: None,
            systems: (!wsl::is_here()).then(Vec::new),
            ticked: BTreeSet::new(),
            is_late: false,
        }
    }

    pub fn has_joined(&self, index: &Index, is_reaching: bool) -> Option<DeviceId> {
        let is_online = |id: &DeviceId| index.device(*id).is_online();
        if self.joined.is_some() || matches!(self.view, View::Adding) {
            return self.joined.filter(is_online);
        }
        let has_a_command = match &self.view {
            View::Command | View::NothingYet => true,
            View::Failed(failed) => failed.next == Next::Command,
            View::Start
            | View::Computer
            | View::Link
            | View::Phone
            | View::Server
            | View::Systems
            | View::Adding => false,
        };
        let may_be_back = |id: &DeviceId| match self.again {
            Some(again) => again == *id,
            None => has_a_command && !self.were_online.contains(id),
        };
        let is_it = |id: &&DeviceId| {
            is_online(id) && (!self.known.contains(id) || (!is_reaching && may_be_back(id)))
        };
        index.workers.keys().find(is_it).copied()
    }

    pub fn asks_for_a_code(&self) -> bool {
        matches!(self.view, View::Computer)
    }

    pub fn knew(&self, device: DeviceId) -> bool {
        self.known.contains(&device)
    }

    pub fn has_paired(&self, devices: &BTreeMap<DeviceId, Device>) -> Option<Vec<DeviceId>> {
        let is_waiting = matches!(self.view, View::Computer | View::Link | View::Phone);
        let is_an_app =
            |device: &Device| matches!(device.kind, DeviceKind::App | DeviceKind::Phone);
        let new = devices.iter().filter(|(id, _)| !self.known.contains(id));
        let apps = new.filter(|(_, device)| is_an_app(device));
        let apps: Vec<_> = apps.map(|(id, _)| *id).collect();
        (is_waiting && !apps.is_empty()).then_some(apps)
    }
}

fn name_of(what: &Pick) -> String {
    match what {
        Pick::Here => format!("This {}", own_name()),
        Pick::Wsl(system) => system.clone(),
    }
}

impl Shell {
    pub fn add_computer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let known = hub
            .index
            .workers
            .keys()
            .chain(hub.index.state.devices.keys());
        let known = known.copied().collect();
        let online = online(hub).into_iter().collect();
        let view = match self.is_adding() {
            true => View::Adding,
            false => View::Start,
        };
        let step = Step::Computer(Box::new(NewDevice::new(known, online, view)));
        self.setup = Some(Setup::new(step, "forge, or you@192.168.1.30", window, cx));
        self.setup_shown(window, cx);
        self.look_for_systems(cx);
        self.look_for_servers(window, cx);
    }

    pub fn bring_back(&mut self, device: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (here, host) = (
            hub.place_here(device),
            devices::host_of(&hub.index, device).filter(|host| ssh::is_host(host)),
        );
        self.add_computer(window, cx);
        if let Some(here) = here {
            return self.add_from_here(vec![here], window, cx);
        }
        let Some(setup) = &mut self.setup else { return };
        if let Step::Computer(new) = &mut setup.step {
            (new.again, new.view) = (Some(device), View::Server);
        }
        if let Some(host) = host {
            let field = setup.field.clone();
            field.update(cx, |field, cx| field.set_value(host, window, cx));
        }
        self.look_for_servers(window, cx);
        cx.notify();
    }

    pub fn way_back(&self, device: DeviceId, cx: &Context<Self>) -> Stateful<Div> {
        let is_here = self.hub.read(cx).place_here(device).is_some();
        let words = match is_here {
            true => "Start",
            false => "Set up again…",
        };
        ui::button("way-back", words, Weight::Plain, cx)
            .on_click(cx.listener(move |shell, _, window, cx| shell.bring_back(device, window, cx)))
    }

    fn look_for_systems(&self, cx: &mut Context<Self>) {
        let Some(setup) = self.setup.as_ref().filter(|_| wsl::is_here()) else {
            return;
        };
        let id = setup.id;
        let systems = cx.background_spawn(async { wsl::systems() });
        cx.spawn(async move |shell, cx| {
            let systems = systems.await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(new) = shell.new_device(id) {
                    new.systems = Some(systems);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn new_device(&mut self, id: u64) -> Option<&mut NewDevice> {
        let setup = self.setup.as_mut().filter(|setup| setup.id == id)?;
        match &mut setup.step {
            Step::Computer(new) => Some(new),
            _ => None,
        }
    }

    fn adds_a_device(&self) -> Option<(&Setup, &NewDevice)> {
        let setup = self.setup.as_ref()?;
        match &setup.step {
            Step::Computer(new) => Some((setup, new)),
            _ => None,
        }
    }

    pub fn show_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let is_shut_in = self.hub.read(cx).is_shut_in();
        let Some(setup) = &mut self.setup else { return };
        (setup.trouble, setup.switch_to, setup.waiting) = (None, None, false);
        let id = setup.id;
        let like = match &view {
            View::Command if is_shut_in => "https://…",
            View::Systems => "Find a system",
            _ => "forge, or you@192.168.1.30",
        };
        let needs_a_code = match &view {
            View::Phone | View::Link => true,
            View::Command => !is_shut_in,
            View::Failed(failed) => failed.next == Next::Command,
            _ => false,
        };
        let shows_a_command = matches!(view, View::Command);
        setup.start_typing(like, window, cx);
        if let Some(new) = self.new_device(id) {
            (new.view, new.typed) = (view, None);
        }
        if needs_a_code || shows_a_command {
            self.open_installer(true, cx);
        }
        if needs_a_code {
            self.fresh_code(window, cx);
        }
        self.look_for_servers(window, cx);
        cx.notify();
    }

    pub fn fresh_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &self.setup else {
            return;
        };
        let id = setup.id;
        let Some(new) = self.new_device(id) else {
            return;
        };
        new.code = None;
        let only = new.view.lets_in();
        self.does_then(
            MakeCode { kind: only },
            window,
            cx,
            move |shell, code, window, cx| {
                let new = shell.new_device(id);
                let Some(new) = new.filter(|new| new.view.lets_in() == only) else {
                    return Ok(());
                };
                match code {
                    Some(Ok(code)) => new.code = Some((*code).clone()),
                    Some(Err(why)) => shell.setup_failed(why.words(), cx),
                    None => shell.close_setup(window, cx),
                }
                Ok(())
            },
        );
    }

    pub fn new_device_next(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_shut_in = self.hub.read(cx).is_shut_in();
        if let Some(setup) = &mut self.setup {
            setup.picked = None;
        }
        let Some((_, new)) = self.adds_a_device() else {
            return;
        };
        let own_code = new.own_code.clone();
        match new.view {
            View::Start | View::Server if !typed.is_empty() => self.add_typed(typed, window, cx),
            View::Command if is_shut_in && !typed.is_empty() => {
                if setup::is_a_command(&typed) {
                    let words = "That's the command. Run it on the other device, then paste the link it prints.";
                    return self.setup_failed(words.into(), cx);
                }
                match client::read_invitation(&typed) {
                    Some((addresses, code)) => {
                        self.pair_in(None, addresses, code.unwrap_or(own_code), cx)
                    }
                    None => self.setup_failed("That isn't a link from meh.".into(), cx),
                }
            }
            _ => {}
        }
    }

    pub fn typed_new_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &self.setup else { return };
        let (id, field) = (setup.id, setup.field.clone());
        let typed = code_boxes::typed(&field, window, cx);
        if let Some(new) = self.new_device(id) {
            new.typed = None;
        }
        let Some(typed) = typed else { return };
        let Ok(code) = typed else {
            return self.that_code_was_wrong(WRONG.into(), window, cx);
        };
        let waiting = match self.waiting_at_the_door(cx) {
            [only] => Some((only.device, only.typed_wrong)),
            _ => None,
        };
        let device = waiting.map(|(device, _)| device);
        if let Some(new) = self.new_device(id) {
            new.typed = Some(Typed { waiting });
        }
        let code = Hidden(code.reveal().to_owned());
        self.does_then(
            TypeCode { code, device },
            window,
            cx,
            move |shell, accepted, window, cx| {
                if accepted.is_none()
                    && let Some(new) = shell.new_device(id)
                {
                    new.typed = None;
                }
                let Some(Err(why)) = accepted else {
                    return Ok(());
                };
                if shell.new_device(id).is_none_or(|new| new.typed.is_none()) {
                    return Err(why);
                }
                shell.that_code_was_wrong(why.words(), window, cx);
                Ok(())
            },
        );
    }

    fn that_code_was_wrong(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.setup else { return };
        setup.trouble = Some(why);
        let (id, field) = (setup.id, setup.field.clone());
        code_boxes::clear(&field, window, cx);
        if let Some(new) = self.new_device(id) {
            new.typed = None;
        }
        cx.notify();
    }

    pub fn follow_the_new_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.adds_a_device().and_then(|(_, new)| new.typed);
        let Some((device, before)) = typed.and_then(|typed| typed.waiting) else {
            return;
        };
        let mut waiting = self.waiting_at_the_door(cx).iter();
        if waiting.any(|it| it.device == device && it.typed_wrong > before) {
            self.that_code_was_wrong(WRONG.into(), window, cx);
        }
    }

    pub fn wait_for(&mut self, joined: Option<DeviceId>, cx: &mut Context<Self>) {
        let Some(id) = self.setup.as_ref().map(|setup| setup.id) else {
            return;
        };
        if let Some(new) = self.new_device(id) {
            new.joined = joined;
        }
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(LATE).await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(new) = shell.new_device(id) {
                    new.is_late = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn is_late(&self) -> bool {
        self.adds_a_device().is_some_and(|(_, new)| new.is_late)
    }

    pub fn is_adding_a_device(&self) -> bool {
        self.is_adding() || self.adds_a_device().is_some()
    }

    fn is_adding(&self) -> bool {
        let is_going = |added: &Added| matches!(added.stands, Stands::Waits | Stands::Works);
        self.adding.iter().any(is_going)
    }

    fn add_from_here(&mut self, all: Vec<Pick>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_adding() || all.is_empty() {
            return;
        }
        let adding = all.into_iter().map(|what| Added {
            was: self.device_there(&what, cx),
            what,
            stands: Stands::Waits,
        });
        self.adding = adding.collect();
        self.show_view(View::Adding, window, cx);
        self.add_the_next(window, cx);
    }

    pub fn add_unseen(&mut self, what: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let stands = Stands::Waits;
        self.adding = vec![Added {
            what,
            was: None,
            stands,
        }];
        self.add_the_next(window, cx);
    }

    fn add_the_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waits = |added: &Added| matches!(added.stands, Stands::Waits);
        let Some(at) = self.adding.iter().position(waits) else {
            return self.added_them(cx);
        };
        let (what, is_back) = (self.adding[at].what.clone(), self.adding[at].was.is_some());
        self.adding[at].stands = Stands::Works;
        let Some(link) = self.link(cx) else {
            return self.added(
                at,
                Err("This app isn't connected to your gateway.".into()),
                window,
                cx,
            );
        };
        let gateway = link.paired().gateway;
        let kind = Some(DeviceKind::Computer);
        self.does_then(
            MakeCode { kind },
            window,
            cx,
            move |shell, code, window, cx| {
                let to = match code {
                    None => {
                        let why = "this app left its gateway";
                        shell.added(at, Err(why.into()), window, cx);
                        return Ok(());
                    }
                    Some(Ok(code)) => Joining {
                        gateway,
                        code: code.code.0.clone(),
                        addresses: code.addresses.clone(),
                    },
                    Some(Err(why)) => {
                        shell.added(at, Err(why.words()), window, cx);
                        return Ok(());
                    }
                };
                let hub = shell.hub.read(cx);
                let (network, brings) = (hub.runtime(), hub.brings_to_join());
                let file = match what {
                    Pick::Here => System::OF_THE_MEHD_HERE.mehd(),
                    Pick::Wsl(_) => wsl::mehd(),
                };
                let brings = network.spawn(async move { brings.get(file).await });
                let joining = cx.background_spawn(async move {
                    let brings = brings.await.map_err(|error| error.to_string())?;
                    let brings = brings.map_err(|error| error.to_string())?;
                    let joined = match what {
                        Pick::Here => {
                            setup::join_here(&to, brings.as_ref()).map(|device| (device, None))
                        }
                        Pick::Wsl(system) => wsl::join(&system, &to, is_back, brings.as_ref())
                            .map(|new| (new.device, Some(new))),
                    };
                    joined.map_err(|error| error.to_string())
                });
                cx.spawn_in(window, async move |shell, cx| {
                    let joined = joining.await;
                    let _ = shell.update_in(cx, |shell, window, cx| {
                        if let Ok((_, Some(new))) = &joined {
                            let new = new.clone();
                            shell
                                .hub
                                .update(cx, |hub, cx| hub.keep_new_one_awake(new, cx));
                        }
                        shell.added(at, joined.map(|(device, _)| device), window, cx);
                    });
                })
                .detach();
                Ok(())
            },
        );
        cx.notify();
    }

    fn added(
        &mut self,
        at: usize,
        joined: Result<DeviceId, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adding[at].stands = match joined {
            Ok(device) => Stands::Joined(device),
            Err(why) => Stands::Failed(sentence(&why)),
        };
        self.add_the_next(window, cx);
        cx.notify();
    }

    fn added_them(&mut self, cx: &mut Context<Self>) {
        let is_shown = self
            .adds_a_device()
            .is_some_and(|(_, new)| matches!(new.view, View::Adding));
        if let ([only], true) = (&self.adding[..], is_shown) {
            if let Stands::Joined(device) = only.stands {
                self.wait_for(Some(device), cx);
                self.hub.update(cx, |_, cx| cx.notify());
            }
            return;
        }
        if is_shown {
            return;
        }
        for added in &self.adding {
            let Stands::Failed(why) = &added.stands else {
                continue;
            };
            let (name, why) = (self.name_of_added(added, cx), why.clone());
            let did = if added.was.is_some() { "start" } else { "add" };
            let name = match added.was {
                None if matches!(added.what, Pick::Here) => format!("this {}", own_name()),
                _ => name,
            };
            return self.failed(format!("Couldn't {did} {name}"), &why, cx);
        }
        let is_new = |added: &&Added| added.was.is_none();
        let new = self.adding.iter().filter(is_new);
        let names: Vec<_> = new.map(|it| self.name_of_added(it, cx)).collect();
        if !names.is_empty() {
            self.done_unseen(format!("{} added", words::all(&names)), cx);
        }
    }

    fn use_own_gateway(&mut self, what: Pick, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup {
            if setup.waiting {
                return;
            }
            (setup.trouble, setup.is_a_device) = (None, true);
            setup.picked = Some(what.clone());
        }
        self.set_up_here(what, cx);
        cx.notify();
    }

    fn name_of_added(&self, added: &Added, cx: &App) -> String {
        match added.was {
            Some(device) => self.hub.read(cx).device_name(device),
            None => name_of(&added.what),
        }
    }

    fn device_there(&self, what: &Pick, cx: &App) -> Option<DeviceId> {
        let hub = self.hub.read(cx);
        let is_ours = |id: &DeviceId| hub.index.state.devices.contains_key(id);
        let systems = self
            .adds_a_device()
            .and_then(|(_, new)| new.systems.as_ref());
        let is_it = |system: &&wsl::System| *what == Pick::Wsl(system.name.clone());
        let system = systems.into_iter().flatten().find(is_it);
        let said = system.and_then(|system| system.device).filter(is_ours);
        said.or_else(|| hub.device_in(what))
    }

    fn systems_to_add(&self, cx: &App) -> Vec<(Pick, bool, bool)> {
        let Some((_, new)) = self.adds_a_device() else {
            return vec![];
        };
        let mut all = vec![];
        if !wsl::is_here() {
            let is_a_gateway = setup::standing_here() == Some(Standing::Gateway);
            all.push((Pick::Here, is_a_gateway, true));
        }
        let systems = new.systems.iter().flatten();
        all.extend(systems.map(|it| (Pick::Wsl(it.name.clone()), it.is_gateway(), it.is_running)));
        let index = &self.hub.read(cx).index;
        all.retain(|(what, ..)| {
            let device = self.device_there(what, cx);
            !device.is_some_and(|device| index.device(device).is_online())
        });
        all
    }

    fn render_here(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, new) = self.adds_a_device()?;
        let title = match wsl::is_here() {
            true => "WSL on this PC".to_owned(),
            false => format!("This {}", own_name()),
        };
        let all = self.systems_to_add(cx);
        let rows: Vec<_> = if new.systems.is_none() {
            vec![Row::new("Looking for WSL").render(cx)]
        } else if all.len() >= MANY {
            let how_many = format!("{} systems", all.len());
            let choose = ui::button("choose-systems", "Choose…", Weight::Plain, cx).on_click(
                cx.listener(|shell, _, window, cx| shell.show_view(View::Systems, window, cx)),
            );
            let is_back = |(what, ..): &(Pick, bool, bool)| self.device_there(what, cx).is_some();
            let row = Row::new(how_many).detail(match all.iter().any(is_back) {
                true => "Not added yet, or offline",
                false => "Not added yet",
            });
            vec![row.icon("laptop", cx).control(choose).render(cx)]
        } else {
            all.into_iter()
                .map(|(what, gateway, is_running)| {
                    self.row_from_here(what, gateway, is_running, cx)
                })
                .collect()
        };
        if rows.is_empty() {
            return None;
        }
        let part = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(ui::label(title, cx))
            .child(group(rows));
        Some(part.into_any_element())
    }

    fn row_from_here(
        &self,
        what: Pick,
        gateway: bool,
        is_running: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = match &what {
            Pick::Here => setup::own_name(),
            Pick::Wsl(system) => system.clone(),
        };
        let is_back = self.device_there(&what, cx).is_some();
        let detail = match (&what, gateway, is_running) {
            _ if is_back => "Already added, but offline",
            (_, true, _) => "A gateway of its own",
            (Pick::Here, ..) => "Threads stop when it sleeps",
            (_, _, false) => "Stopped. Adding it starts it",
            _ => "",
        };
        let key = SharedString::from(format!("add-{name}"));
        let label = match gateway {
            _ if is_back => "Start",
            true => "Use it…",
            false => "Add",
        };
        let setup = self.setup.as_ref();
        let waiting = setup.is_some_and(|setup| setup.waiting);
        let is_picked = setup.is_some_and(|setup| setup.picked.as_ref() == Some(&what));
        if waiting && is_picked {
            let row = Row::new(name).detail(detail).icon("laptop", cx);
            return row.show(busy("Connecting", cx)).render(cx);
        }
        let button = ui::button(key, label, Weight::Plain, cx)
            .named(format!("{} {name}", label.trim_end_matches('…')))
            .when(waiting, |button| button.opacity(0.5))
            .children(names::off(waiting))
            .on_click(cx.listener(move |shell, _, window, cx| match gateway {
                _ if waiting => {}
                true if !is_back => shell.use_own_gateway(what.clone(), cx),
                _ => shell.add_from_here(vec![what.clone()], window, cx),
            }));
        let row = Row::new(name).detail(detail).icon("laptop", cx);
        row.control(button).render(cx)
    }

    pub fn render_add_device(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (String, Vec<AnyElement>) {
        let again = self.adds_a_device().and_then(|(_, new)| new.again);
        let title = match again {
            Some(device) => format!("Set up {} again", self.hub.read(cx).device_name(device)),
            None => "Add a device".to_owned(),
        };
        if let Some((title, mut content, buttons)) = self.render_reaching(cx) {
            content.push(self.foot(None, buttons, cx));
            return (title, content);
        }
        if let Some(asks) = self.render_switch(cx) {
            return asks;
        }
        let Some((_, new)) = self.adds_a_device() else {
            return (title, vec![]);
        };
        if self.hub.read(cx).reach() == Reach::OnlyItself && new.view.needs_others_to_connect() {
            return (title, self.render_only_itself(cx));
        }
        match &new.view {
            View::Start => (title, self.render_start(cx)),
            View::Phone => ("Add a phone or iPad".into(), self.render_phone(new, cx)),
            View::Computer => (
                "Open meh on it".into(),
                self.render_new_code(new, window, cx),
            ),
            View::Link => (
                "Paste this into meh there".into(),
                self.render_link(new, cx),
            ),
            View::Server => (title, self.render_server(cx)),
            View::Command if self.hub.read(cx).is_shut_in() => {
                let title = "Set up your new gateway".to_owned();
                (title, self.render_gateway_command(new, cx))
            }
            View::Command => {
                let title = match again {
                    Some(_) => title,
                    None => "Add a device with a command".to_owned(),
                };
                let words = "Run this on it. It works on Linux, on a Mac and in WSL.";
                let mut content = vec![text(words, cx).into_any_element()];
                content.extend(self.render_command(new, cx));
                let stuck = ui::button("stuck", "Nothing happening?", Weight::Quiet, cx)
                    .hangs_left()
                    .text_color(look(cx).quiet)
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.show_view(View::NothingYet, window, cx)
                    }));
                let back = self.view_button("by-name", "Back", || View::Server, cx);
                content.push(self.foot(Some(stuck.into_any_element()), vec![back], cx));
                (title, content)
            }
            View::NothingYet => (
                "What does it say there?".into(),
                self.render_nothing_yet(cx),
            ),
            View::Failed(failed) => (failed.title.clone(), self.render_failed(new, failed, cx)),
            View::Systems => ("WSL on this PC".into(), self.render_systems(new, cx)),
            View::Adding => self.render_adding(cx),
        }
    }

    fn view_button(
        &self,
        id: &'static str,
        words: &'static str,
        view: impl Fn() -> View + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ui::button(id, words, Weight::Plain, cx)
            .on_click(cx.listener(move |shell, _, window, cx| shell.show_view(view(), window, cx)))
            .into_any_element()
    }

    fn render_only_itself(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let title = format!(
            "Other devices can't connect to {}",
            self.hub.read(cx).gateway_name()
        );
        let mut content = vec![notice(title, reach::ISNT_ON_A_NETWORK, cx)];
        content.extend(self.render_here(cx));
        content.push(self.foot(None, vec![ui::get_tailscale(cx).into_any_element()], cx));
        content
    }

    pub fn why_tailscale(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hub = self.hub.read(cx);
        let words = hub.reach().why_tailscale(&hub.gateway_name())?;
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .child(text(words, cx))
            .child(ui::get_tailscale(cx));
        Some(line.into_any_element())
    }

    fn ways_in(&self, code: &NewCode, cx: &App) -> Vec<String> {
        let hub = self.hub.read(cx);
        let gateway = hub.link.as_ref().map(|link| link.paired().gateway);
        let now = gateway.map_or(&[][..], |id| reach::addresses(&hub.index, id));
        match now {
            [] => code.addresses.clone(),
            now => now.to_vec(),
        }
    }

    fn render_start(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.hub.read(cx).is_shut_in() {
            return self.render_server(cx);
        }
        let choice = |icon: &'static str, words: &'static str, view: fn() -> View| {
            Row::new(words)
                .icon(icon, cx)
                .opens(
                    words,
                    cx.listener(move |shell, _, window, cx| shell.show_view(view(), window, cx)),
                )
                .render(cx)
        };
        let choices = [
            choice("laptop", "Computer", || View::Computer),
            choice("smartphone", "Phone", || View::Phone),
            choice("server", "Server", || View::Server),
        ];
        let mut content = vec![group(choices)];
        content.extend(self.render_here(cx));
        content.push(self.foot(None, vec![], cx));
        content
    }

    fn render_new_code(
        &self,
        new: &NewDevice,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(setup) = &self.setup else {
            return vec![];
        };
        let boxes = code_boxes::render(&setup.field, &look(cx), false, window, cx);
        let state = match new.typed {
            Some(_) => busy("Waiting for it to connect", cx),
            None => text("Type the code it shows", cx).into_any_element(),
        };
        let mut content = vec![boxes.into_any_element(), state];
        content.extend(self.why_tailscale(cx));
        let link = ui::button("link", "Copy a link instead", Weight::Quiet, cx)
            .hangs_left()
            .text_color(look(cx).quiet)
            .on_click(cx.listener(|shell, _, window, cx| shell.show_view(View::Link, window, cx)));
        let back = self.view_button("by-name", "Back", || View::Start, cx);
        content.push(self.foot(Some(link.into_any_element()), vec![back], cx));
        content
    }

    fn render_server(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(setup) = &self.setup else {
            return vec![];
        };
        let hub = self.hub.read(cx);
        let is_shut_in = hub.is_shut_in();
        let mut content = vec![];
        if is_shut_in {
            let title = format!("Another computer can't reach {}", hub.gateway_name());
            let words = "It's in WSL, which only this PC can connect to. So the other computer becomes your gateway. Your settings can move there, and this PC keeps running threads.";
            content.push(notice(title, words, cx));
        }
        content.push(ui::gets(
            "Agents can do anything this user can, and don't ask first.",
            cx,
        ));
        let ready = !setup.field.read(cx).value().trim().is_empty() && !setup.waiting;
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.server_field(SSH_NAME, setup, cx)),
            )
            .child(self.next_button("Add", ready, cx));
        let name = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(ui::label(SSH_NAME, cx))
            .child(line);
        content.push(name.into_any_element());
        content.extend(is_shut_in.then(|| self.render_here(cx)).flatten());
        let command = ui::button("command", "Use a command instead", Weight::Quiet, cx)
            .hangs_left()
            .text_color(look(cx).quiet)
            .on_click(
                cx.listener(|shell, _, window, cx| shell.show_view(View::Command, window, cx)),
            );
        let is_again = self
            .adds_a_device()
            .is_some_and(|(_, new)| new.again.is_some());
        let back = (!is_shut_in && !is_again)
            .then(|| self.view_button("by-name", "Back", || View::Start, cx));
        content.push(self.foot(
            Some(command.into_any_element()),
            back.into_iter().collect(),
            cx,
        ));
        content
    }

    fn render_no_code(&self, new: &NewDevice, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(code) = &new.code else {
            return Some(busy("Getting a code", cx));
        };
        (code.expires_ms <= meh_client::now_ms()).then(|| {
            let fresh = ui::button("fresh", "Get a new one", Weight::Plain, cx)
                .on_click(cx.listener(|shell, _, window, cx| shell.fresh_code(window, cx)));
            let line = div().flex().items_center().gap(px(10.));
            let line = line.child(text("That code expired.", cx)).child(fresh);
            line.into_any_element()
        })
    }

    fn render_phone(&self, new: &NewDevice, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let back = self.view_button("by-name", "Back", || View::Start, cx);
        if let Some(no_code) = self.render_no_code(new, cx) {
            return vec![no_code, self.foot(None, vec![back], cx)];
        }
        let Some(code) = &new.code else { return vec![] };
        let link = client::phone_invitation(&self.ways_in(code, cx), &code.code.0);
        let words = "Point the phone's camera at this, or open meh on it.";
        let copied = link.clone();
        let copy = self
            .copy_button("copy-phone-link", "Copy link", cx)
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.copy("copy-phone-link", copied.clone(), cx);
            }));
        let mut content = vec![
            text(words, cx).into_any_element(),
            div()
                .flex()
                .justify_center()
                .child(scannable(&link))
                .into_any_element(),
            ui::gets(
                "Whoever opens meh on it can run things on your devices.",
                cx,
            ),
            waits_to_pair(cx),
        ];
        content.extend(self.why_tailscale(cx));
        content.push(self.foot(Some(copy.into_any_element()), vec![back], cx));
        content
    }

    fn render_link(&self, new: &NewDevice, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let back = self.view_button("by-name", "Back", || View::Computer, cx);
        if let Some(no_code) = self.render_no_code(new, cx) {
            return vec![no_code, self.foot(None, vec![back], cx)];
        }
        let Some(code) = &new.code else { return vec![] };
        let link = client::invitation(&self.ways_in(code, cx), &code.code.0);
        let mut content = vec![self.command_box(link, cx), waits_to_pair(cx)];
        content.extend(self.why_tailscale(cx));
        content.push(self.foot(None, vec![back], cx));
        content
    }

    fn render_command(&self, new: &NewDevice, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(code) = &new.code else {
            return vec![busy("Getting a code", cx)];
        };
        if code.expires_ms <= meh_client::now_ms() {
            let fresh = ui::button("fresh", "Get a new one", Weight::Plain, cx)
                .on_click(cx.listener(|shell, _, window, cx| shell.fresh_code(window, cx)));
            let line = div().flex().items_center().gap(px(10.));
            let line = line.child(text("That command expired.", cx)).child(fresh);
            return vec![line.into_any_element()];
        }
        let ways = self.ways_in(code, cx);
        let join = |installer: &Installer| installer.join_command(&ways, &code.code.0);
        let command = self.install_command(join, cx);
        if !self.has_an_installer() {
            return vec![command];
        }
        let waits = div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap(px(8.))
            .child(busy("Waiting for it to join", cx))
            .child(ui::quiet("Works once, for 10 minutes", cx));
        vec![command, waits.into_any_element()]
    }

    fn render_gateway_command(&self, new: &NewDevice, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(setup) = &self.setup else {
            return vec![];
        };
        let words = "Run this on the other computer. It works on Linux and on a Mac.";
        let is_empty = setup.field.read(cx).value().trim().is_empty();
        let back = self.view_button("by-name", "Back", || View::Start, cx);
        let next = self.next_button("Continue", !is_empty, cx);
        vec![
            text(words, cx).into_any_element(),
            self.install_command(|it| it.gateway_command(&new.own_code), cx),
            field("Then paste the link it prints", &setup.field, cx),
            self.foot(None, vec![back, next], cx),
        ]
    }

    fn render_nothing_yet(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let gateway = self.hub.read(cx).gateway_name();
        let type_it = self.view_button("type-it", "Type it", || View::Computer, cx);
        let command = self.view_button("new-command", "New command", || View::Command, cx);
        let rows = [
            Row::new(format!("It can't reach {gateway}"))
                .detail("Put both on one network. Tailscale does that from anywhere."),
            Row::new("curl can't connect")
                .detail("Put both on one network, and let meh through this computer's firewall."),
            Row::new("The code has expired")
                .detail("Codes work once, for 10 minutes. Run a new command.")
                .control(command),
            Row::new("It belongs to another gateway")
                .detail("Run meh setup reset there, then the command again."),
            Row::new("It shows a code").control(type_it),
        ];
        let back = self.view_button("back-to-command", "Back", || View::Command, cx);
        vec![
            group(rows.map(|row| row.render(cx))),
            self.foot(None, vec![back], cx),
        ]
    }

    fn render_failed(
        &self,
        new: &NewDevice,
        failed: &Failed,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut content = vec![text(failed.why.clone(), cx).into_any_element()];
        if failed.next == Next::Command {
            content.push(
                text(
                    "If you can open a terminal on it some other way, run this there:",
                    cx,
                )
                .into_any_element(),
            );
            content.extend(self.render_command(new, cx));
        }
        let (host, leaves) = (failed.host.clone(), failed.next == Next::Leave);
        let words = match leaves {
            true => "Leave it and join",
            false => "Try again",
        };
        let again = ui::button("again", words, Weight::Main, cx).on_click(cx.listener(
            move |shell, _, window, cx| shell.reach_again(host.clone(), leaves, window, cx),
        ));
        let back = self.view_button("by-name", "Back", || View::Server, cx);
        content.push(self.foot(None, vec![back, again.into_any_element()], cx));
        content
    }

    fn render_systems(&self, new: &NewDevice, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(setup) = &self.setup else {
            return vec![];
        };
        let typed = setup.field.read(cx).value().trim().to_lowercase();
        let find = ui::input(&setup.field).aria_label("Find a system");
        let to_add = self.systems_to_add(cx);
        let there = new.systems.iter().flatten().filter(|system| {
            let is_it = |(what, ..): &(Pick, bool, bool)| *what == Pick::Wsl(system.name.clone());
            !to_add.iter().any(is_it)
        });
        let look = look(cx);
        let line = |id: usize| {
            div()
                .id(("system", id))
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(36.))
                .px(px(14.))
                .bg(look.panel)
        };
        let is_wanted = |name: &str| name.to_lowercase().contains(&typed);
        let mut rows = vec![];
        for system in there.filter(|it| is_wanted(&it.name)) {
            let tick = ui::icon("check").size(px(14.)).text_color(look.quiet);
            rows.push(
                line(rows.len())
                    .child(div().w(px(16.)).child(tick))
                    .child(
                        div()
                            .flex_1()
                            .text_color(look.quiet)
                            .child(system.name.clone()),
                    )
                    .child(ui::quiet("Added", cx)),
            );
        }
        for (what, gateway, is_running) in to_add {
            let name = name_of(&what);
            if !is_wanted(&name) {
                continue;
            }
            let on = new.ticked.contains(&name);
            let state = match (gateway, is_running) {
                _ if self.device_there(&what, cx).is_some() => "Offline",
                (true, _) => "A gateway of its own",
                (_, true) => "Running",
                (_, false) => "Stopped",
            };
            let row = line(rows.len());
            let row = match gateway {
                true => row
                    .child(div().w(px(16.)))
                    .child(div().flex_1().text_color(look.quiet).child(name)),
                false => row
                    .role(Role::CheckBox)
                    .named(name.clone())
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(|style| style.bg(look.raise_2))
                    .child(ui::tick_box(("tick", rows.len()), on, cx))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| shell.tick(name.clone(), cx))),
            };
            rows.push(row.child(ui::quiet(state, cx)));
        }
        let mut content = vec![names::field("Find a system", find).into_any_element()];
        content.push(match rows.is_empty() {
            true => text("No matches.", cx).into_any_element(),
            false => div()
                .id("systems")
                .max_h(px(300.))
                .overflow_y_scrollbar()
                .child(group(rows))
                .into_any_element(),
        });
        let words =
            "meh keeps the ones you add running while this app is open, which takes memory.";
        content.push(text(words, cx).into_any_element());
        let ticked = new.ticked.clone();
        let label = match ticked.len() {
            0 => "Add".to_owned(),
            n => format!("Add {n}"),
        };
        let add = ui::button("add-systems", label, Weight::Main, cx)
            .when(ticked.is_empty(), |button| button.opacity(0.5))
            .children(names::off(ticked.is_empty()))
            .on_click(cx.listener(move |shell, _, window, cx| {
                let all = ticked.iter().cloned().map(Pick::Wsl).collect();
                shell.add_from_here(all, window, cx);
            }));
        let back = self.view_button("by-name", "Back", || View::Start, cx);
        content.push(self.foot(None, vec![back, add.into_any_element()], cx));
        content
    }

    fn tick(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(id) = self.setup.as_ref().map(|setup| setup.id) else {
            return;
        };
        if let Some(new) = self.new_device(id)
            && !new.ticked.remove(&name)
        {
            new.ticked.insert(name);
        }
        cx.notify();
    }

    fn render_adding(&self, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let is_going = self.is_adding();
        let title = match (&self.adding[..], is_going) {
            ([only], _) => {
                let name = self.name_of_added(only, cx);
                let has_failed = matches!(only.stands, Stands::Failed(_));
                match (has_failed, only.was) {
                    (true, Some(_)) => format!("Couldn't start {name}"),
                    (true, None) => format!("Couldn't add {name}"),
                    (false, Some(_)) => format!("Starting {name}"),
                    (false, None) => format!("Adding {name}"),
                }
            }
            (all, true) => format!("Adding {} systems", all.len()),
            (all, false) => {
                let joined = |it: &&Added| matches!(it.stands, Stands::Joined(_));
                let added = all.iter().filter(joined).count();
                match added == all.len() {
                    true => format!("Added {added} systems"),
                    false => format!("Added {added} of {} systems", all.len()),
                }
            }
        };
        let hub = self.hub.read(cx);
        let rows = self.adding.iter().map(|added| {
            let row = Row::new(self.name_of_added(added, cx));
            let row = match &added.stands {
                Stands::Waits => row.state("Waiting", cx),
                Stands::Works => row.show(busy(
                    match added.was {
                        Some(_) => "Starting it",
                        None => "Setting it up",
                    },
                    cx,
                )),
                Stands::Failed(why) => row.detail(why.clone()).refused(true),
                Stands::Joined(id) => {
                    let is_online = hub.index.device(*id).is_online();
                    let words = match (is_online, added.was) {
                        (true, Some(_)) => "Online",
                        (true, None) => "Joined",
                        (false, _) => "Connecting",
                    };
                    row.state(words, cx)
                }
            };
            row.render(cx)
        });
        let mut content = vec![group(rows.collect::<Vec<_>>())];
        if is_going {
            let words = "You can close this. It'll keep going while the app is open.";
            content.push(text(words, cx).into_any_element());
        } else if self.is_late() {
            content.push(text(LATE_WORDS, cx).into_any_element());
        }
        let close = ui::button("close-adding", "Close", Weight::Plain, cx)
            .on_click(cx.listener(|shell, _, window, cx| shell.close_setup(window, cx)));
        let mut buttons = div().flex().justify_end().gap(px(8.));
        if !is_going
            && !self
                .adding
                .iter()
                .any(|it| matches!(it.stands, Stands::Joined(_)))
        {
            buttons = buttons.child(self.view_button("by-name", "Back", || View::Start, cx));
        }
        content.push(buttons.child(close).into_any_element());
        (title, content)
    }

    pub fn render_joined(
        &self,
        worker: DeviceId,
        agents: &Agents,
        cx: &mut Context<Self>,
    ) -> (String, Vec<AnyElement>) {
        let hub = self.hub.read(cx);
        let name = hub.device_name(worker);
        let was = hub.index.workers.get(&worker).and_then(|info| info.was);
        if let Some(before) = was
            && self.setup.as_ref().is_some_and(|setup| !setup.is_a_copy)
        {
            return self.render_again(worker, before, cx);
        }
        let info = hub.index.workers.get(&worker).cloned().unwrap_or_default();
        let lines = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(self.agent_lines(worker, agents, cx))
            .into_any_element();
        let mut rows = vec![self.group_row(Grouped::Device(worker), cx)];
        rows.extend(self.clones_row(worker, &info, cx));
        let mut content = vec![lines, rows::group(rows)];
        content.extend(
            info.to_stay_on
                .map(|words| notice(format!("Keep {name} on"), &words, cx)),
        );
        let is_back = self.setup.as_ref().is_some_and(|setup| setup.is_back);
        let another = ui::button("another", "Add another", Weight::Quiet, cx)
            .hangs_left()
            .text_color(look(cx).quiet)
            .on_click(cx.listener(|shell, _, window, cx| shell.add_computer(window, cx)));
        let another = (!is_back).then(|| another.into_any_element());
        let done = self.next_button("Done", true, cx);
        content.push(self.foot(another, vec![done], cx));
        let title = match is_back {
            true => format!("{name} is back"),
            false => format!("{name} joined"),
        };
        (title, content)
    }

    fn render_again(
        &self,
        worker: DeviceId,
        before: DeviceId,
        cx: &mut Context<Self>,
    ) -> (String, Vec<AnyElement>) {
        let hub = self.hub.read(cx);
        let name = hub.device_name(before);
        let its = hub.device_name(worker);
        let replaces = ReplaceDevice {
            device: worker,
            old: before,
        };
        let replace = ui::button("replace-device", "Replace it", Weight::Main, cx)
            .on_click(cx.listener(move |shell, _, _, cx| shell.change(replaces, cx)));
        let keep = ui::button("keep-both", "Keep both", Weight::Plain, cx).on_click(cx.listener(
            |shell, _, _, cx| {
                if let Some(setup) = &mut shell.setup {
                    setup.is_a_copy = true;
                }
                cx.notify();
            },
        ));
        let rows = [
            Row::new(format!("Yes, it's {name}"))
                .detail("It was set up again. It takes the old one's place, with its name, group and tags. Threads it no longer has disappear from your list.")
                .control(replace),
            Row::new("No, it's a copy")
                .detail(format!("A cloned disk, for example. Both stay, and this one is {its}."))
                .control(keep),
        ];
        let words = format!("It's the same computer as {name}, which is offline.");
        let content = vec![
            text(words, cx).into_any_element(),
            group(rows.map(|row| row.render(cx))),
        ];
        (format!("Is this {name}?"), content)
    }

    pub fn show_joined(&mut self, device: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        let mut new = NewDevice::new(BTreeSet::new(), BTreeSet::new(), View::Start);
        new.joined = Some(device);
        let step = Step::Computer(Box::new(new));
        self.setup = Some(Setup::new(step, "", window, cx));
        self.setup_shown(window, cx);
        self.wait_for(Some(device), cx);
    }

    pub fn leave_joined(&mut self, worker: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        let is_back = self.setup.as_ref().is_some_and(|setup| setup.is_back);
        self.close_setup(window, cx);
        if self.at.page().is_some() {
            return self.go(At::Device(worker), window, cx);
        }
        if is_back {
            return;
        }
        if matches!(self.at, At::New(_)) {
            self.start_on_if_it_can(Where::Computer { id: worker }, window, cx);
        }
    }
}

pub const LATE_WORDS: &str =
    "It joined, but it hasn't connected yet. To see why, run this there: meh status";

fn waits_to_pair(cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .justify_between()
        .gap(px(8.))
        .child(busy("Waiting for it to pair", cx))
        .child(ui::quiet("Works once, for 10 minutes", cx))
        .into_any_element()
}

pub fn notice(title: impl Into<SharedString>, words: &str, cx: &App) -> AnyElement {
    let look = look(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .px(px(14.))
        .py(px(11.))
        .rounded(px(8.))
        .bg(look.raise_2)
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(text(words.to_owned(), cx))
        .into_any_element()
}

pub fn steps(all: Vec<(String, bool)>, now: Option<&'static str>, cx: &App) -> AnyElement {
    let past = all.into_iter().map(|(words, is_fine)| match is_fine {
        true => done(words, cx),
        false => failed(words, cx),
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(past)
        .children(now.map(|now| busy(now, cx)))
        .into_any_element()
}

const QUIET_CELLS: usize = 4;

fn scannable(link: &str) -> AnyElement {
    let Ok(code) = qrcode::QrCode::new(link.as_bytes()) else {
        return div().child(link.to_owned()).into_any_element();
    };
    let width = code.width();
    let dark: Vec<bool> = code
        .to_colors()
        .into_iter()
        .map(|colour| colour == qrcode::Color::Dark)
        .collect();
    let cells = (width + 2 * QUIET_CELLS) as f32;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            window.paint_quad(fill(bounds, rgb(0xffffff)).corner_radii(px(8.)));
            let cell = bounds.size.width / cells;
            for (at, _) in dark.iter().enumerate().filter(|(_, is_dark)| **is_dark) {
                let (x, y) = (
                    (at % width + QUIET_CELLS) as f32,
                    (at / width + QUIET_CELLS) as f32,
                );
                let origin = point(bounds.origin.x + cell * x, bounds.origin.y + cell * y);
                let square = Bounds::new(
                    origin,
                    Size {
                        width: cell,
                        height: cell,
                    },
                );
                window.paint_quad(fill(square, rgb(0x111214)));
            }
        },
    )
    .size(px(232.))
    .into_any_element()
}
