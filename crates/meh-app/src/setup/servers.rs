use crate::{
    names,
    over::{Kind, Line, NOTHING, Over},
    setup::{Setup, Step, Whose, add_device::View, online},
    shell::Shell,
    ui,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use meh_client::reach::Reach;
use meh_desktop::ssh::hosts;

pub const SERVER: &str = "server";

fn offers(servers: &[String], typed: &str) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    let has_it = |name: &&String| name.to_lowercase().contains(&typed);
    let all: Vec<_> = servers.iter().filter(has_it).cloned().collect();
    match &all[..] {
        [only] if only.to_lowercase() == typed => vec![],
        _ => all,
    }
}

impl Shell {
    pub fn is_offering_servers(&self) -> bool {
        matches!(&self.over, Some(Over::List(list)) if matches!(list.kind, Kind::Servers))
    }

    fn asking_for_a_server(&self, cx: &App) -> Option<&Setup> {
        let hub = self.hub.read(cx);
        let setup = self.setup.as_ref()?;
        let is_there = match &setup.step {
            Step::Another { whose, by_hand, .. } => *whose == Whose::New && !by_hand,
            Step::Computer(_) if hub.reach() == Reach::OnlyItself => false,
            Step::Computer(new) => match new.view {
                View::Server => true,
                View::Start => hub.is_shut_in(),
                _ => false,
            },
            _ => false,
        };
        let is_busy = setup.waiting || setup.reaching.is_some() || setup.switch_to.is_some();
        (is_there && !is_busy).then_some(setup)
    }

    fn servers_to_offer(&self, cx: &App) -> Vec<String> {
        let Some(setup) = self.asking_for_a_server(cx) else {
            return vec![];
        };
        offers(&setup.servers, &setup.field.read(cx).value())
    }

    pub fn server_lines(&self, cx: &App) -> Vec<Line> {
        let line = |host: String| {
            Line::new(host.clone(), move |shell, window, cx| {
                shell.reach_server(host.clone(), window, cx)
            })
        };
        self.servers_to_offer(cx).into_iter().map(line).collect()
    }

    fn reach_server(&mut self, host: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.setup else { return };
        setup.picked = None;
        setup.field.update(cx, |field, cx| {
            field.set_value(host.clone(), window, cx);
        });
        self.reach(host, window, cx);
    }

    pub fn look_for_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_servers(cx);
        let Some(id) = self.asking_for_a_server(cx).map(|setup| setup.id) else {
            return;
        };
        self.spots.forget(&[SERVER]);
        let found = cx.background_spawn(async { hosts::known() });
        cx.spawn_in(window, async move |shell, cx| {
            let found = found.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                let hub = shell.hub.read(cx);
                let there = online(hub)
                    .into_iter()
                    .map(|id| hub.device_name(id).to_lowercase());
                let there: Vec<_> = there.collect();
                let Some(setup) = shell.setup.as_mut().filter(|setup| setup.id == id) else {
                    return;
                };
                setup.servers = found;
                setup
                    .servers
                    .retain(|name| !there.contains(&name.to_lowercase()));
                if setup.field.read(cx).value().is_empty() {
                    shell.offer_servers(window, cx);
                }
            });
        })
        .detach();
    }

    pub fn offer_servers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_typing = self
            .setup
            .as_ref()
            .is_some_and(|setup| setup.field.focus_handle(cx).is_focused(window));
        if self.servers_to_offer(cx).is_empty() || !is_typing {
            return self.close_servers(cx);
        }
        if self.over.is_none() {
            self.put_over(Kind::Servers, None);
        }
        if self.is_offering_servers() {
            self.choose(NOTHING);
        }
        cx.notify();
    }

    pub fn close_servers(&mut self, cx: &mut Context<Self>) {
        if self.is_offering_servers() {
            self.over = None;
            cx.notify();
        }
    }

    pub fn close_servers_nobody_asks_for(&mut self, cx: &mut Context<Self>) {
        if self.asking_for_a_server(cx).is_none() {
            self.close_servers(cx);
        }
    }

    pub fn left_the_server(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active() && !self.list_focus.is_focused(window) {
            self.close_servers(cx);
        }
    }

    pub fn server_field(&self, name: &'static str, setup: &Setup, cx: &Context<Self>) -> Div {
        let input = ui::input(&setup.field).aria_label(name);
        names::field(name, input)
            .relative()
            .when(self.is_offering_servers(), |field| {
                field.key_context("List")
            })
            .child(self.spots.record_borderless(SERVER.into()))
            .capture_any_mouse_down(cx.listener(|_, _, window, cx| {
                cx.defer_in(window, |shell, window, cx| shell.offer_servers(window, cx));
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::offers;

    #[test]
    fn typing_leaves_the_servers_that_have_it() {
        let all = ["atlas", "Atlas-2", "forge"].map(str::to_owned);
        assert_eq!(offers(&all, ""), all);
        assert_eq!(offers(&all, " atl"), ["atlas", "Atlas-2"]);
        assert_eq!(offers(&all, "atlas"), ["atlas", "Atlas-2"]);
        assert!(offers(&all, "forge").is_empty());
        assert!(offers(&all, "you@forge").is_empty());
    }
}
