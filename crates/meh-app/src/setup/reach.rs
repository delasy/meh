use crate::{
    look::look,
    names,
    setup::{
        Setup, Step, Whose,
        add_device::{Failed, LATE_WORDS, Next, View, steps},
        online,
    },
    shell::{At, Shell},
    ui::{self, Weight, mono, sentence, text, trouble_line},
};
use gpui_kit::{component::input::InputState, *};
use meh_desktop::{
    brings::Brings,
    setup::{self, Joining},
    ssh::{self, Doing, Goal, Kind, News, Question, Reached, SshError},
};
use meh_link::api::members::MakeCode;
use meh_link::{
    client,
    listen::is_itself,
    pairing::{Code, DeviceKind},
};

pub struct Reaching {
    host: String,
    sent: Option<String>,
    past: Vec<String>,
    words: &'static str,
    asks: Option<Question>,
    last_asked: Option<String>,
    was_wrong: bool,
    answer: Entity<InputState>,
    _task: Task<()>,
}

pub struct SwitchTo {
    name: String,
    addresses: Vec<String>,
    code: Option<Code>,
}

impl Shell {
    pub fn add_typed(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        if setup::is_only_a_code(&typed) {
            self.show_view(View::Computer, window, cx);
            if let Some(setup) = &self.setup {
                let field = setup.field.clone();
                field.update(cx, |field, cx| field.set_value(typed, window, cx));
            }
            return self.typed_new_code(window, cx);
        }
        if setup::is_a_command(&typed) {
            let words =
                "That's a command. Run it on the other device, or type that device's name here.";
            return self.setup_failed(words.into(), cx);
        }
        if setup::is_an_address(&typed) {
            let Some((addresses, code)) = client::read_invitation(&typed) else {
                return self.setup_failed("That isn't a device or a link.".into(), cx);
            };
            let name = addresses[0].trim_end_matches(":7433").to_owned();
            return self.ask_to_switch(name, addresses, code, cx);
        }
        if !ssh::is_host(&typed) {
            return self.setup_failed("That isn't a device or a link.".into(), cx);
        }
        self.reach(typed, window, cx);
    }

    fn own_addresses(&self, cx: &App) -> Vec<String> {
        let hub = self.hub.read(cx);
        let gateway = hub.link.as_ref().map(|link| link.paired().gateway);
        let device = gateway.and_then(|gateway| hub.index.state.devices.get(&gateway));
        let its = device.and_then(|device| device.gateway.as_ref());
        its.map_or_else(Vec::new, |its| its.addresses.clone())
    }

    fn ask_to_switch(
        &mut self,
        name: String,
        addresses: Vec<String>,
        code: Option<Code>,
        cx: &mut Context<Self>,
    ) {
        let own = self.own_addresses(cx);
        let gateway = self.hub.read(cx).gateway_name();
        if addresses
            .iter()
            .any(|it| own.contains(it) && !is_itself(it))
        {
            let words = format!("That's {gateway}, the gateway this app uses.");
            return self.setup_failed(words, cx);
        }
        if let Some(code) = &code
            && self.is_connected(cx)
        {
            return self.pair_in(None, addresses, code.clone(), cx);
        }
        if let Some(setup) = &mut self.setup {
            setup.waiting = false;
            setup.switch_to = Some(SwitchTo {
                name,
                addresses,
                code,
            });
        }
        cx.notify();
    }

    fn switch_gateway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.setup.as_mut().and_then(|setup| setup.switch_to.take());
        let Some(SwitchTo {
            addresses, code, ..
        }) = to
        else {
            return;
        };
        let mut setup = Setup::another_gateway(&self.hub, window, cx);
        setup.step = Step::another(Whose::Either);
        setup.start_typing("atlas", window, cx);
        let link = match &code {
            Some(code) => client::invitation(&addresses, code.reveal()),
            None => addresses[0].clone(),
        };
        setup
            .field
            .update(cx, |field, cx| field.set_value(link, window, cx));
        self.setup = Some(setup);
        self.setup_shown(window, cx);
        if let Some(code) = code {
            self.pair_in(None, addresses, code, cx);
        }
    }

    pub fn reach(&mut self, host: String, window: &mut Window, cx: &mut Context<Self>) {
        self.reach_again(host, false, window, cx);
    }

    pub fn reach_again(
        &mut self,
        host: String,
        leaves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_shut_in = self.hub.read(cx).is_shut_in();
        let Some(setup) = &mut self.setup else { return };
        (setup.trouble, setup.waiting) = (None, true);
        let is_first = matches!(setup.step, Step::Another { .. });
        setup.is_a_device = !is_first && !is_shut_in;
        if is_first || is_shut_in {
            let goal = Goal::Gateway {
                code: Code::generate(),
                leaves: setup.leaving.is_some(),
            };
            return self.reach_for(host, goal, window, cx);
        }
        let id = setup.id;
        let Some(link) = self.link(cx) else {
            return self.setup_failed("This app isn't connected to your gateway.".into(), cx);
        };
        let gateway = link.paired().gateway;
        let kind = Some(DeviceKind::Computer);
        self.does_then(
            MakeCode { kind },
            window,
            cx,
            move |shell, new, window, cx| {
                if shell.new_device(id).is_none() {
                    return Ok(());
                }
                match new {
                    None => shell.setup_waits_no_more(),
                    Some(Ok(new)) => {
                        let goal = Goal::Join {
                            to: Joining {
                                gateway,
                                code: new.code.0.clone(),
                                addresses: new.addresses.clone(),
                            },
                            were_online: online(shell.hub.read(cx)).into_iter().collect(),
                            leaves,
                        };
                        shell.reach_for(host, goal, window, cx);
                    }
                    Some(Err(why)) => shell.setup_failed(why.words(), cx),
                }
                Ok(())
            },
        );
    }

    fn reach_for(&mut self, host: String, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let brings = match goal {
            Goal::Join { .. } => hub.brings_to_join(),
            Goal::Gateway { .. } => Brings::for_a_gateway(hub.updates.carried.clone()),
        };
        let mut following = ssh::set_up(&hub.runtime(), host.clone(), goal, brings);
        let task = cx.spawn_in(window, async move |shell, cx| {
            while let Some(news) = following.news.recv().await {
                let told =
                    shell.update_in(cx, |shell, window, cx| shell.ssh_told(news, window, cx));
                if told.is_err() {
                    return;
                }
            }
        });
        let Some(setup) = &mut self.setup else { return };
        setup.waiting = true;
        setup.reaching = Some(Reaching {
            host,
            sent: None,
            past: vec![],
            words: "Signing in",
            asks: None,
            last_asked: None,
            was_wrong: false,
            answer: setup.second.clone(),
            _task: task,
        });
        cx.notify();
    }

    fn reaching(&mut self) -> Option<&mut Reaching> {
        self.setup.as_mut()?.reaching.as_mut()
    }

    fn ssh_told(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Doing(doing) => {
                if let Some(reaching) = self.reaching() {
                    reaching.now_does(doing);
                }
            }
            News::Asks(question) => self.ssh_asks(question, window, cx),
            News::Answered => {
                if let Some(reaching) = self.reaching() {
                    reaching.asks = None;
                }
            }
            News::Done(done) => self.ssh_done(done, window, cx),
        }
        cx.notify();
    }

    fn ssh_asks(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.subscribe_in(&answer, window, |shell, _, event, _, cx| {
            if let gpui_kit::component::input::InputEvent::PressEnter { .. } = event {
                shell.answer_ssh_typed(cx);
            }
        })
        .detach();
        if question.kind == Kind::Secret {
            answer.update(cx, |field, cx| field.focus(window, cx));
        }
        if let Some(reaching) = self.reaching() {
            reaching.was_wrong = reaching.last_asked.as_ref() == Some(&question.words);
            reaching.last_asked = Some(question.words.clone());
            reaching.answer = answer;
            reaching.asks = Some(question);
        }
    }

    fn answer_ssh_typed(&mut self, cx: &mut Context<Self>) {
        let typed = self.reaching().map(|reaching| reaching.answer.clone());
        if let Some(typed) = typed {
            let typed = typed.read(cx).value().to_string();
            self.answer_ssh(typed, cx);
        }
    }

    fn answer_ssh(&mut self, answer: String, cx: &mut Context<Self>) {
        if let Some(question) = self.reaching().and_then(|reaching| reaching.asks.take()) {
            let _ = question.answer.send(Some(answer));
        }
        cx.notify();
    }

    fn ssh_done(
        &mut self,
        done: Result<Reached, SshError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = self.setup.as_ref().map(|setup| &setup.step);
        let is_first = matches!(step, Some(Step::Another { .. }));
        match done {
            Ok(Reached::Joined(device)) => {
                if let Some(reaching) = self.reaching() {
                    reaching.past.push("Set it up".into());
                    reaching.words = "Waiting for it to connect";
                    self.wait_for(device, cx);
                    self.hub.update(cx, |_, cx| cx.notify());
                }
            }
            Ok(Reached::Gateway { addresses, code }) => {
                let Some(reaching) = self.setup.as_mut().and_then(|it| it.reaching.take()) else {
                    return;
                };
                match code {
                    Some(code) if is_first || self.is_connected(cx) => {
                        self.pair_in(None, addresses, code, cx)
                    }
                    code => self.ask_to_switch(reaching.host, addresses, code, cx),
                }
            }
            Err(error) => {
                let Some(setup) = &mut self.setup else { return };
                let Some(reaching) = setup.reaching.take() else {
                    return;
                };
                setup.waiting = false;
                self.didnt_reach(reaching.host, error, is_first, window, cx);
            }
        }
    }

    fn didnt_reach(
        &mut self,
        host: String,
        error: SshError,
        is_first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_shut_in = self.hub.read(cx).is_shut_in();
        if is_first || (is_shut_in && error != SshError::Windows) {
            let words = match error {
                SshError::Windows => WINDOWS.to_owned(),
                error => format!("Couldn't set up {host}: {error}."),
            };
            self.focus_setup(window, cx);
            return self.setup_failed(words, cx);
        }
        let gateway = self.hub.read(cx).gateway_name();
        let (title, why, next) = match error {
            SshError::AlreadyYours(device) => {
                self.close_setup(window, cx);
                self.go(At::Device(device), window, cx);
                let name = self.hub.read(cx).device_name(device);
                let words = match name == host {
                    true => format!("{name} is one of your devices already"),
                    false => format!("{host} is {name}, one of your devices already"),
                };
                return self.cant(words, cx);
            }
            SshError::Windows => (
                format!("{host} is a Windows PC"),
                WINDOWS.to_owned(),
                Next::Command,
            ),
            SshError::CantReach(why) => (
                format!("{host} can't reach {gateway}"),
                from_afar(&why, &host),
                Next::TryAgain,
            ),
            SshError::Elsewhere {
                gateway: other,
                answers,
            } => (
                format!("{host} has another gateway"),
                format!(
                    "It belongs to {other}{}. It can leave that one and join {gateway}. Its threads stay on {host}, but {other} can't reach them any more. A thread running there stops.",
                    if answers {
                        ""
                    } else {
                        ", which doesn't answer"
                    },
                ),
                Next::Leave,
            ),
            error => {
                let next = match error.is_about_getting_in() {
                    true => Next::Command,
                    false => Next::TryAgain,
                };
                let title = match next {
                    Next::Command => format!("Couldn't get into {host}"),
                    _ => format!("Couldn't set up {host}"),
                };
                let said = error.to_string().replace("ssh ", "SSH ");
                let why = match error {
                    SshError::NotLetIn(_) => format!("{said}."),
                    _ => sentence(&said),
                };
                (title, why, next)
            }
        };
        let failed = Failed {
            host,
            title,
            why,
            next,
        };
        self.show_view(View::Failed(failed), window, cx);
    }

    pub fn focus_setup(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(setup) = &self.setup {
            setup.field.update(cx, |field, cx| field.focus(window, cx));
        }
    }

    pub fn stop_reaching(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup
            && setup.reaching.take().is_some()
        {
            setup.waiting = false;
        }
        self.focus_setup(window, cx);
        cx.notify();
    }

    pub fn render_reaching(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(String, Vec<AnyElement>, Vec<AnyElement>)> {
        let reaching = self.setup.as_ref()?.reaching.as_ref()?;
        let host = &reaching.host;
        let Some(question) = &reaching.asks else {
            let past = reaching.past.iter().map(|words| (words.clone(), true));
            let mut content = vec![steps(past.collect(), Some(reaching.words), cx)];
            if self.is_late() {
                content.push(text(LATE_WORDS, cx).into_any_element());
            }
            return Some((format!("Setting up {host}"), content, vec![]));
        };
        let answers = |id: &'static str, words: &'static str, answer: &'static str, weight| {
            ui::button(id, words, weight, cx)
                .on_click(cx.listener(move |shell, _, _, cx| shell.answer_ssh(answer.into(), cx)))
                .into_any_element()
        };
        Some(match &question.kind {
            Kind::Secret => {
                let trouble = reaching
                    .was_wrong
                    .then(|| trouble_line("That wasn't right. Try again.", cx));
                let label = question.label();
                let input = ui::input(&reaching.answer).aria_label(label.clone());
                let more = ui::button("answer", "Continue", Weight::Main, cx)
                    .on_click(cx.listener(|shell, _, _, cx| shell.answer_ssh_typed(cx)));
                let column = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(ui::label(label, cx))
                    .child(names::field("Password", input))
                    .children(trouble);
                let words = "meh doesn't save it. After this, it's only needed if you set this one up again.";
                let content = vec![
                    column.into_any_element(),
                    text(words, cx).into_any_element(),
                ];
                (
                    format!("Sign in to {host}"),
                    content,
                    vec![more.into_any_element()],
                )
            }
            Kind::Trust { key } => {
                let words = "This computer hasn't connected to it before. If you know its fingerprint, compare it.";
                let key = mono(key.clone())
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(look(cx).raise_2);
                let content = vec![text(words, cx).into_any_element(), key.into_any_element()];
                let yes = answers("trust", "Yes, connect", "yes", Weight::Main);
                (format!("Is this {host}?"), content, vec![yes])
            }
            Kind::YesOrNo => {
                let buttons = vec![
                    answers("no", "No", "no", Weight::Plain),
                    answers("yes", "Yes", "yes", Weight::Main),
                ];
                let content = vec![text(question.words.clone(), cx).into_any_element()];
                (format!("Sign in to {host}"), content, buttons)
            }
            Kind::Notice => {
                let content = vec![text(question.words.clone(), cx).into_any_element()];
                (format!("Sign in to {host}"), content, vec![])
            }
        })
    }

    pub fn render_switch(&self, cx: &mut Context<Self>) -> Option<(String, Vec<AnyElement>)> {
        let to = self.setup.as_ref()?.switch_to.as_ref()?;
        let gateway = self.hub.read(cx).gateway_name();
        let words = format!("This app can use it instead of {gateway}. You need a code from it.");
        let switch = ui::button("switch", format!("Use {}", to.name), Weight::Main, cx)
            .on_click(cx.listener(|shell, _, window, cx| shell.switch_gateway(window, cx)));
        let foot = self.foot(None, vec![switch.into_any_element()], cx);
        let title = format!("{} is a gateway of its own", to.name);
        Some((title, vec![text(words, cx).into_any_element(), foot]))
    }
}

impl Reaching {
    fn now_does(&mut self, doing: Doing) {
        let (past, now) = match doing {
            Doing::Connecting => (None, "Signing in"),
            Doing::Sending(_) => (Some("Signed in".to_owned()), "Copying meh over"),
            Doing::SettingUp { was_sent } => (
                Some(
                    if was_sent {
                        "Copied meh over"
                    } else {
                        "Signed in"
                    }
                    .to_owned(),
                ),
                "Setting it up",
            ),
        };
        if let Doing::Sending(what) = &doing {
            self.sent = Some(what.clone());
        }
        self.past
            .extend(past.map(|past| match (&self.sent, past.as_str()) {
                (Some(what), "Copied meh over") => format!("Copied meh over, for {what}"),
                _ => past,
            }));
        self.words = now;
    }
}

fn from_afar(why: &str, host: &str) -> String {
    why.replace("this device", host).replace(" here", " there")
}

const WINDOWS: &str = "Threads run in WSL there. Open a terminal in WSL on it and use a command, or install the meh app on it.";

#[cfg(test)]
mod tests {
    use super::from_afar;
    use std::prelude::v1::test;

    #[test]
    fn what_a_device_says_about_itself_makes_sense_from_here() {
        for (said, from_here) in [
            (
                "Check that it's on, and on the same network or VPN as this device. If your gateway is on a VPN, connect this device too.",
                "Check that it's on, and on the same network or VPN as lab-box. If your gateway is on a VPN, connect lab-box too.",
            ),
            (
                "Your gateway is on Tailscale and this device isn't. Install Tailscale here, then try again.",
                "Your gateway is on Tailscale and lab-box isn't. Install Tailscale there, then try again.",
            ),
        ] {
            assert_eq!(from_afar(said, "lab-box"), from_here);
        }
    }
}
