mod gauges;

use crate::{
    icon_tiles, logos,
    overlays::{Kind, Line, Overlay},
    shell::{At, Shell},
    theme::look,
    ui::{self, Ring as _},
    ui_inspector::Named as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    compose::{self, Fit},
    formatting,
    project_icon::{self, ProjectIcon},
    usage::EachDayKept,
};
use meh_link::{
    api::{profiles::Room, usage::UsageKept},
    placement::needs_a_model,
};
use meh_proto::{event::ModelChoice, id::ProfileId, profile::Harness};
use std::sync::Arc;

const GAP: f32 = 4.;
const SQUARE: f32 = 28.;
const PADDING: f32 = 8.;
pub const NO_AGENTS: &str = "No agents";
const GETTING_READY: &str = "Getting your agents ready";

#[derive(Clone)]
enum Lead {
    None,
    Icon(&'static str),
    Project(ProjectIcon),
    Agent(Harness),
}

struct Chip {
    id: &'static str,
    lead: Lead,
    words: String,
    aside: Option<String>,
    name: String,
    opens: Option<Kind>,
    open_ended: bool,
    signs_in: bool,
}

impl Chip {
    fn new(id: &'static str, lead: Lead, words: String) -> Self {
        Self {
            id,
            lead,
            name: words.clone(),
            words,
            aside: None,
            opens: None,
            open_ended: false,
            signs_in: false,
        }
    }

    fn opens(self, kind: Kind) -> Self {
        Self {
            opens: Some(kind),
            open_ended: true,
            ..self
        }
    }

    fn only_icon(id: &'static str, lead: Lead, name: String, kind: Kind) -> Self {
        Self {
            name,
            opens: Some(kind),
            ..Self::new(id, lead, String::new())
        }
    }

    fn is_only_an_icon(&self) -> bool {
        self.words.is_empty() && !self.open_ended
    }

    fn width(&self, window: &Window) -> f32 {
        if self.is_only_an_icon() {
            return SQUARE;
        }
        let gap = 7.;
        let mut parts = vec![];
        match &self.lead {
            Lead::None => {}
            Lead::Icon(_) => parts.push(13.),
            Lead::Project(_) => parts.push(15.),
            Lead::Agent(_) => parts.push(f32::from(ui::AGENT)),
        }
        if !self.words.is_empty() {
            parts.push(text_width(&self.words, window));
        }
        if let Some(aside) = &self.aside {
            parts.push(text_width(aside, window));
        }
        if self.open_ended {
            parts.push(12.);
        }
        let edges = 2. * PADDING + 2.;
        parts.iter().sum::<f32>() + gap * parts.len().saturating_sub(1) as f32 + edges
    }
}

fn text_width(words: &str, window: &Window) -> f32 {
    ui::width_of(words, ui::CONTROL, FontWeight::NORMAL, window)
}

impl Shell {
    pub fn room_left(&self, cx: &App) -> Option<(String, Room)> {
        let index = &self.hub.read(cx).index;
        let id = self.profile(cx)?;
        let model = self
            .choice(cx)
            .map_or_else(String::new, |choice| choice.model);
        let its = index.profile(id, meh_client::now_ms());
        let name = index.state.profiles.get(&id)?.name.clone();
        Some((name, its.room_with(&model).clone()))
    }

    fn chips_at(&self, fit: Fit, cx: &App) -> Vec<Chip> {
        let hub = self.hub.read(cx);
        let started = matches!(self.at, At::Thread(_)) && self.space_to_start(cx).is_none();
        let shorter = |than: Fit| fit as u8 >= than as u8;
        let profile = self
            .profile(cx)
            .and_then(|id| hub.index.state.profiles.get(&id));
        let choice = self.choice(cx).zip(self.profile(cx));
        let of = |(choice, profile): &(ModelChoice, ProfileId)| {
            if needs_a_model(&hub.index, *profile).is_some() {
                let words = "Choose models".to_owned();
                return (words.clone(), words);
            }
            let model = formatting::model(&hub.index, *profile, &choice.model);
            (model, formatting::choice(&hub.index, *profile, choice))
        };
        let (short, model) = choice.as_ref().map(of).unzip();
        let project = match self.at {
            At::New(None) => {
                let ask = Chip::new(
                    "project",
                    Lead::Icon(meh_client::icons::PROJECT),
                    "Choose a project".into(),
                );
                return vec![ask.opens(Kind::Projects)];
            }
            At::New(Some(target)) => {
                let icon = project_icon::of_target(&hub.index.state.projects, target);
                let lead = icon.map_or_else(
                    || Lead::Icon(meh_client::target_icon(target)),
                    Lead::Project,
                );
                Some((lead, compose::starts_in(&hub.index, target)))
            }
            _ => None,
        };

        if fit == Fit::One {
            let lead = profile.map_or(Lead::None, |profile| Lead::Agent(profile.harness));
            let words = short.unwrap_or_else(|| {
                if self.is_getting_agents_ready(cx) {
                    GETTING_READY.into()
                } else {
                    "Sign in to an agent".into()
                }
            });
            let project = project.map(|(_, name)| name);
            let words = [project.clone(), Some(words)];
            let words = words.into_iter().flatten().collect::<Vec<_>>().join(", ");
            let mut chip = Chip::new("choices", lead, words).opens(Kind::Choices);
            let known = [project, profile.map(|profile| profile.name.clone()), model];
            chip.name = known.into_iter().flatten().collect::<Vec<_>>().join(", ");
            return vec![chip];
        }

        let mut chips = vec![];
        if let Some((lead, name)) = project {
            chips.push(Chip::new("project", lead, name).opens(Kind::Projects));
        }
        let place = match (self.at, &self.composer.start().on) {
            (At::New(_), Some(on)) => Some(compose::where_name(&hub.index, on)),
            (At::New(_), None) => Some("Choose a device".to_owned()),
            _ => None,
        };
        if let Some(name) = place {
            let icon = match &self.composer.start().on {
                Some(on) => logos::place(hub, on),
                None => "monitor",
            };
            let mut chip = Chip::new("where", Lead::Icon(icon), name);
            if self.composer.start().on.is_some() {
                chip.name = format!("Runs on {}", chip.words);
            }
            if shorter(Fit::IconForPlace) {
                chip.words.clear();
            }
            chips.push(chip.opens(Kind::Computers));
        }
        if let Some(device) = self.device(cx) {
            let lead = Lead::Icon(logos::device(hub, device));
            let name = compose::name(&hub.index, device);
            chips.push(Chip::only_icon("where", lead, name, Kind::Device));
        }
        match profile {
            Some(profile) if started => {
                let lead = Lead::Agent(profile.harness);
                let name = profile.name.clone();
                chips.push(Chip::only_icon("profile", lead, name, Kind::Profiles));
            }
            Some(profile) => {
                let lead = Lead::Agent(profile.harness);
                let mut chip = Chip::new("profile", lead, profile.name.clone());
                if shorter(Fit::LogoForProfile) {
                    chip.words.clear();
                }
                chips.push(chip.opens(Kind::Profiles));
            }
            None if started => {}
            None if self.is_getting_agents_ready(cx) => {
                chips.push(Chip::new("profile", Lead::None, GETTING_READY.into()));
            }
            None if hub.index.state.agents_on().next().is_none() => {
                let words = NO_AGENTS.to_owned();
                chips.push(Chip::new("profile", Lead::None, words).opens(Kind::Profiles));
            }
            None => {
                let words = "Sign in to an agent".to_owned();
                let mut chip = Chip::new("profile", Lead::None, words).opens(Kind::Profiles);
                chip.signs_in = hub.index.state.profiles_on().next().is_none();
                chip.open_ended &= !chip.signs_in;
                chips.push(chip);
            }
        }
        if let Some(full) = model {
            let words = short.unwrap_or_default();
            let mut chip = Chip::new("model", Lead::None, words).opens(Kind::Models);
            let effort = choice.and_then(|(choice, _)| choice.effort);
            chip.aside = effort
                .filter(|_| !shorter(Fit::ModelAlone))
                .map(|effort| formatting::effort_name(&effort));
            chip.name = full;
            chips.push(chip);
        }
        chips
    }

    pub fn render_chips(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let width = |fit| {
            let chips = self.chips_at(fit, cx);
            let gaps = GAP * chips.len().saturating_sub(1) as f32;
            chips.iter().map(|chip| chip.width(window)).sum::<f32>() + gaps
        };
        let room = f32::from(self.chips.get().size.width);
        let fit = if room > 0. {
            Fit::into(room, width)
        } else {
            Fit::Full
        };
        let chips = self.chips_at(fit, cx);
        let gone: Vec<_> = ["project", "where", "profile", "model", "choices"]
            .into_iter()
            .filter(|id| chips.iter().all(|chip| chip.id != *id))
            .collect();
        self.spots.forget(&gone);
        chips
            .into_iter()
            .map(|chip| self.render_chip(chip, cx).into_any_element())
            .collect()
    }

    fn render_chip(&self, chip: Chip, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx);
        let is_only_an_icon = chip.is_only_an_icon();
        let lead = match chip.lead {
            Lead::None => None,
            Lead::Icon(name) if is_only_an_icon => {
                let icon = ui::icon(name).size(ui::AGENT).text_color(look.code);
                Some(icon.into_any_element())
            }
            Lead::Icon(name) => Some(
                ui::icon(name)
                    .size(px(13.))
                    .text_color(look.quiet)
                    .into_any_element(),
            ),
            Lead::Project(icon) => {
                let size = if is_only_an_icon { ui::AGENT } else { px(15.) };
                Some(
                    icon_tiles::project_tile_sized(&icon, size, self.hub.read(cx), cx)
                        .into_any_element(),
                )
            }
            Lead::Agent(harness) => Some(ui::agent(harness, &look).into_any_element()),
        };
        let shortened = chip.name != chip.words;
        let tip = ui::tip(chip.name.clone(), &self.holes);
        let (open_ended, signs_in) = (chip.open_ended, chip.signs_in);
        let has_ground = chip.opens.is_some() && !signs_in;
        let row = div()
            .id(chip.id)
            .relative()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(7.))
            .h(px(SQUARE))
            .map(|row| match is_only_an_icon {
                true => row.flex_none().w(px(SQUARE)).justify_center(),
                false => row.px(px(PADDING)),
            })
            .rounded(px(6.))
            .text_size(ui::CONTROL)
            .ring(look.focus)
            .when(has_ground, |row| row.bg(look.raise_2))
            .when(!has_ground && !signs_in, |row| row.text_color(look.quiet))
            .when(signs_in, |row| {
                row.bg(look.text)
                    .text_color(look.ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .children(lead)
            .when(!chip.words.is_empty(), |row| {
                row.child(div().min_w_0().truncate().child(chip.words))
            })
            .children(
                chip.aside
                    .map(|aside| div().flex_none().text_color(look.quiet).child(aside)),
            )
            .when(open_ended, |row| {
                row.child(
                    ui::icon("chevron-down")
                        .size(px(12.))
                        .text_color(look.quiet),
                )
            })
            .child(self.spots.record(chip.id.into()))
            .when(shortened, |row| row.tooltip(tip));
        match chip.opens {
            None => row,
            Some(kind) => row
                .role(Role::Button)
                .named(chip.name)
                .tab_index(0)
                .cursor_pointer()
                .when(!signs_in, |row| row.hover(|style| style.bg(look.raise_3)))
                .when(signs_in, |row| row.hover(|style| style.opacity(0.88)))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    if signs_in {
                        shell.add_profile(window, cx)
                    } else {
                        shell.open_picker(kind.clone(), window, cx)
                    }
                })),
        }
    }

    pub fn open_picker(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let picks_a_profile = matches!(kind, Kind::Profiles);
        let usage = picks_a_profile.then(|| self.hub.read(cx).board.shows(EachDayKept));
        self.show_list(kind, window, cx);
        if let Some(Overlay::List(list)) = &mut self.over {
            list.usage = usage;
        }
    }

    pub fn usage_to_pick_by(&self) -> Option<Arc<UsageKept>> {
        let Some(Overlay::List(list)) = &self.over else {
            return None;
        };
        list.usage.as_ref()?.now().here().cloned()
    }

    pub fn choice_lines(&self, cx: &App) -> Vec<Line> {
        let chips = self.chips_at(Fit::Full, cx);
        chips
            .into_iter()
            .map(|chip| {
                let about = match chip.id {
                    "project" => "Project",
                    "where" => "Runs on",
                    "profile" => "Profile",
                    _ => "Model",
                };
                let (icon, project_icon, harness) = match chip.lead {
                    Lead::Icon(name) => (Some(name), None, None),
                    Lead::Project(icon) => (None, Some(icon), None),
                    Lead::Agent(harness) => (None, None, Some(harness)),
                    Lead::None => (Some("cpu"), None, None),
                };
                let words = if chip.words.is_empty() {
                    chip.name
                } else {
                    chip.words
                };
                let words = [Some(words), chip.aside];
                let line = Line {
                    icon,
                    project_icon,
                    harness,
                    title: about.into(),
                    right: words.into_iter().flatten().collect::<Vec<_>>().join(", "),
                    ..Line::default()
                };
                match chip.opens {
                    None => line.disabled(),
                    Some(kind) => Line {
                        then: Some(crate::overlays::then(move |shell, window, cx| {
                            shell.open_picker(kind.clone(), window, cx)
                        })),
                        ..line
                    },
                }
            })
            .collect()
    }
}
