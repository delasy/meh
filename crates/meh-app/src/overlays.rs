pub mod artifact_extension;
pub mod confirmation;
pub mod devices;
mod permission;

use crate::{
    SubmitDialog,
    automations::form::AutomationForm,
    icon_tiles, keys, notifications,
    picker::{self, Picking},
    question::{BadgeTone, DrawnQuestion, dialog_badge},
    quick_open::{self, Search},
    rows::needs_you,
    settings::{habitat::HabitatOf, themes},
    setup::Setup,
    shell::{At, Shell},
    skill_dialog::SkillDialog,
    theme::look,
    ui::{self, Weight, sentence},
    ui_inspector::{self, Named as _},
};
use confirmation::Confirmation;
use gpui_kit::base::{A11yDisabledExt as _, ElementExt as _};
use gpui_kit::component::{
    FocusTrapElement as _,
    scroll::{Scrollbar, ScrollbarMode},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{component::input::InputState, *};
use meh_client::actions::{Act, NotDone};
use meh_client::empty_states::{Moment, say};
use meh_client::filter_threshold::is_many;
use meh_client::project_icon::ProjectIcon;
use meh_client::query::LiveQuery;
use meh_client::skills::Usage;
use meh_client::space_icon::SpaceIcon;
use meh_client::theme::Theme;
use meh_client::usage::EachDayKept;
use meh_client::{search::Quoted, sidebar::Place};
use meh_link::{
    api::{
        permissions::Question,
        threads::{SuggestTitle, SuggestedTitle},
    },
    thread_search::score,
};
use meh_proto::{
    extension::ExtensionId, id::ThreadId, pr::display::Tone, profile::Harness, thread::State,
};
use std::{cell::Cell, cmp::Reverse, rc::Rc, time::Duration};

pub type Then = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;
pub type Submit = Rc<dyn Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) -> Answer>;

pub type Starts = Box<dyn FnOnce(&mut Shell, usize, &mut Window, &mut Context<Shell>)>;

pub enum Answer {
    Done,
    Not(String),
    Does(Starts),
}

impl Answer {
    pub fn does(act: impl Act) -> Self {
        Self::Does(Box::new(move |shell, opened, window, cx| {
            shell.does_then(act, window, cx, move |shell, ended, window, cx| {
                let not_done = ended.and_then(Result::err);
                let why = not_done.as_ref().map(NotDone::words);
                let is_open = shell.closes(opened, why.as_deref(), window, cx);
                not_done.filter(|_| !is_open).map_or(Ok(()), Err)
            });
        }))
    }
}

impl From<()> for Answer {
    fn from((): ()) -> Self {
        Self::Done
    }
}

impl From<Result<(), String>> for Answer {
    fn from(result: Result<(), String>) -> Self {
        result.map_or_else(Self::Not, |()| Self::Done)
    }
}

pub fn then(run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Then {
    Rc::new(run)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sits {
    First,
    #[default]
    InTheList,
    BelowUntilYouSearch,
    Below,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tail {
    Room,
    TurnsOn,
    WasOn,
}

impl Tail {
    fn says(self) -> Option<&'static str> {
        match self {
            Self::Room => None,
            Self::TurnsOn => Some("Not turned on yet"),
            Self::WasOn => Some("Off, needs approval"),
        }
    }

    fn draw(self, cx: &App) -> AnyElement {
        match self {
            Self::Room => Empty.into_any_element(),
            Self::TurnsOn => {
                let icon = ui::icon("plus").size(px(14.));
                icon.text_color(look(cx).quiet).into_any_element()
            }
            Self::WasOn => needs_you(cx).into_any_element(),
        }
    }
}

fn room_for_marks(lines: &[Line]) -> Pixels {
    match lines.iter().any(|line| line.is_experimental) {
        true => px(84.),
        false => px(0.),
    }
}

fn as_wide_as(column: &[String]) -> impl Iterator<Item = Div> {
    column
        .iter()
        .map(|text| div().h_0().overflow_hidden().child(text.clone()))
}

fn render_usage(usage: Usage, column: &[String], cx: &App) -> Div {
    let look = look(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .min_h(px(30.))
        .px(px(9.))
        .text_color(look.quiet)
        .child(
            div()
                .flex_none()
                .max_w(px(330.))
                .truncate()
                .children(as_wide_as(column))
                .child(usage.text),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(look.beside(false))
                .text_size(px(12.))
                .child(usage.about),
        )
}

fn titled(line: &Line, cx: &App) -> Div {
    let mark = line.is_experimental.then(|| ui::experimental(cx));
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().min_w_0().truncate().child(line.title.clone()))
        .children(mark)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Short,
    Tall,
    BesidePreview,
}

#[derive(Clone, Default)]
pub struct Line {
    pub icon: Option<&'static str>,
    pub unread: Option<meh_proto::ui::PageUnread>,
    pub project_icon: Option<ProjectIcon>,
    pub space_icon: Option<SpaceIcon>,
    pub harness: Option<Harness>,
    pub mark: Option<State>,
    pub pr: Option<(&'static str, Tone)>,
    pub theme: Option<Theme>,
    pub device: Option<devices::DeviceRow>,
    pub title: String,
    pub quiet_start: usize,
    pub detail: String,
    pub column: Vec<String>,
    pub said: Option<Quoted>,
    pub right: String,
    pub age: String,
    pub is_over: bool,
    pub place: Option<Place>,
    pub button: Option<&'static str>,
    pub off: bool,
    pub is_disabled: bool,
    pub danger: bool,
    pub on: bool,
    pub ticks: Option<bool>,
    pub is_experimental: bool,
    pub note: bool,
    pub about: String,
    pub also: String,
    pub key: Option<char>,
    pub tail: Option<Tail>,
    pub pin: Option<(ExtensionId, Option<meh_proto::extension::PageId>, bool)>,
    pub sits: Sits,
    pub inside: Vec<Line>,
    pub then: Option<Then>,
}

impl Line {
    pub fn new(
        title: impl Into<String>,
        run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            then: Some(then(run)),
            ..Self::default()
        }
    }

    pub fn by_key(self, key: char) -> Self {
        Self {
            key: Some(key),
            ..self
        }
    }

    pub fn disabled(self) -> Self {
        Self {
            off: true,
            is_disabled: true,
            then: None,
            ..self
        }
    }

    pub fn refused(self, why: String) -> Self {
        let said = format!("{why}.");
        let about = said.clone();
        let tell = then(move |shell, _, cx| shell.cant(said.clone(), cx));
        let after = why
            .strip_prefix(&format!("{} is ", self.title))
            .map(str::to_owned);
        let detail = after.map_or(why, |rest| rest[..1].to_uppercase() + &rest[1..]);
        Self {
            detail,
            about,
            off: true,
            then: Some(tell),
            ..self
        }
    }

    pub fn heading(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn note(words: impl Into<String>) -> Self {
        Self {
            note: true,
            ..Self::heading(words)
        }
    }

    pub fn opens(title: impl Into<String>, inside: Vec<Self>) -> Self {
        let chosen = inside.iter().find(|line| line.on);
        Self {
            right: chosen.map(|line| line.title.clone()).unwrap_or_default(),
            on: chosen.is_some(),
            inside,
            ..Self::heading(title)
        }
    }

    pub fn submenu(
        title: impl Into<String>,
        icon: Option<&'static str>,
        inside: Vec<Self>,
    ) -> Self {
        Self {
            icon,
            inside,
            ..Self::heading(title)
        }
    }

    pub fn sits(self, sits: Sits) -> Self {
        Self { sits, ..self }
    }

    fn and_inside(mut self) -> Vec<Self> {
        if self.inside.is_empty() {
            return vec![self];
        }
        for line in &mut self.inside {
            line.also = format!("{} {}", line.also, self.title);
            if line.detail.is_empty() {
                line.detail.clone_from(&self.title);
            }
        }
        self.inside
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.title == other.title && self.detail == other.detail && self.place == other.place
    }

    fn can_be_chosen(&self) -> bool {
        self.then.is_some() || !self.inside.is_empty() || self.is_disabled
    }
}

#[derive(Clone)]
pub enum Kind {
    Menu {
        at: Point<Pixels>,
        of: Option<&'static str>,
        lines: Vec<Line>,
    },
    Picker(Box<Picking>),
    Jump,
    Keys,
    Projects,
    Computers,
    Device,
    Devices,
    Profiles,
    Models,
    Choices,
    Listeners,
    Habitats(HabitatOf),
    Channels,
    Themes,
    Skills,
    Mentions,
    Servers,
    Pages(Point<Pixels>),
    Panels(Point<Pixels>),
}

pub struct List {
    pub kind: Kind,
    opened: usize,
    pub field: Option<Entity<InputState>>,
    pub chosen: usize,
    pub scroll: ScrollHandle,
    pub search: Option<Search>,
    inside: Option<Inside>,
    pointer: Pixels,
    pointed: Option<(usize, Task<()>)>,
    thread: Option<ThreadId>,
    models: Vec<Line>,
    pub usage: Option<LiveQuery<EachDayKept>>,
}

struct Inside {
    of: usize,
    opened: usize,
    chosen: Option<usize>,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    List,
    Inside,
}

pub const NOTHING: usize = usize::MAX;
const LIKELY: usize = 5;
const AROUND_MENU: Pixels = px(30.);
const FEW_ROWS: Pixels = px(165.);
const AROUND_ROWS: Pixels = px(20.);
const FEWEST_ROWS: Pixels = px(45.);
const BESIDE_ROWS: Pixels = px(5.);
const AROUND_SEARCH: Pixels = px(147.);
const FEW_TALL_ROWS: Pixels = px(286.);
const AROUND_A_DIALOG: Pixels = px(16.);
const TALLEST_DIALOG: Pixels = px(640.);
const MOST_TROUBLE: Pixels = px(66.);
const OPENS_AFTER: Duration = Duration::from_millis(80);
const WAITS_ON_THE_WAY_IN: Duration = Duration::from_millis(250);

pub struct Suggest {
    pub thread: ThreadId,
    pub waits: bool,
    pub generation: u64,
}

pub struct Dialog {
    pub confirmation: Confirmation,
    pub title: String,
    pub text: String,
    question: Option<Box<Question>>,
    pub automation_form: Option<Entity<AutomationForm>>,
    pub automation_kicker: Option<String>,
    pub commands: Vec<(String, String)>,
    scroll: ScrollHandle,
    pub field: Option<Entity<InputState>>,
    pub suggest: Option<Suggest>,
    other: Other,
    extra_action: Option<(String, Then)>,
    removes: bool,
    pub option: Option<DialogOption>,
    pub button: String,
    pub then: Submit,
}

impl Dialog {
    fn new(confirmation: Confirmation, title: impl Into<String>) -> Self {
        Self {
            confirmation,
            title: title.into(),
            text: String::new(),
            question: None,
            automation_form: None,
            automation_kicker: None,
            commands: vec![],
            scroll: ScrollHandle::new(),
            field: None,
            suggest: None,
            other: Other::Cancel,
            extra_action: None,
            removes: false,
            option: None,
            button: String::new(),
            then: Rc::new(|_, _, _, _| Answer::Done),
        }
    }
}

#[derive(Clone)]
pub struct DialogOption {
    label: String,
    is_on: Rc<Cell<bool>>,
}

impl DialogOption {
    pub fn off(label: String) -> Self {
        let is_on = Rc::new(Cell::new(false));
        Self { label, is_on }
    }

    pub fn on(label: String) -> Self {
        let is_on = Rc::new(Cell::new(true));
        Self { label, is_on }
    }

    pub fn is_on(&self) -> bool {
        self.is_on.get()
    }

    fn render(&self, cx: &mut Context<Shell>) -> AnyElement {
        let toggles = self.is_on.clone();
        let flip = cx.listener(move |_, _: &ClickEvent, _, cx| {
            toggles.set(!toggles.get());
            cx.notify();
        });
        let flip = Rc::new(flip);
        let on_box = flip.clone();
        div()
            .id("dialog-option-line")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pt(px(4.))
            .cursor_pointer()
            .text_size(ui::CONTROL)
            .child(
                ui::checkbox("dialog-option", self.label.clone(), self.is_on(), cx).on_click(
                    move |event, window, cx| {
                        cx.stop_propagation();
                        on_box(event, window, cx);
                    },
                ),
            )
            .child(div().min_w_0().child(self.label.clone()))
            .on_click(move |event, window, cx| flip(event, window, cx))
            .into_any_element()
    }
}

#[derive(Clone)]
enum Other {
    Cancel,
    Page {
        name: &'static str,
        url: &'static str,
    },
}

pub enum Overlay {
    List(Box<List>),
    Dialog(Dialog),
    Skill(SkillDialog),
    Notifications(notifications::Popover),
}

impl Overlay {
    pub fn picking(&mut self) -> Option<&mut Picking> {
        match self {
            Self::List(list) => match &mut list.kind {
                Kind::Picker(its) => Some(its),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Shell {
    pub fn show_list(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.make_way(window, cx);
        let search = kind.search(&self.all_lines(&kind, "", cx));
        let field = search.map(|placeholder| self.new_field(placeholder, "", window, cx));
        self.focus_list(field.as_ref(), window, cx);
        self.put_over(kind, field);
        self.follow_models(cx);
        let lines = self.lines(cx);
        let start = first_on(&lines);
        self.choose(start.or_else(|| next(&lines, None, 1)).unwrap_or(0));
        cx.notify();
    }

    fn focus_list(
        &self,
        field: Option<&Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match field {
            Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
            None => self.list_focus.focus(window, cx),
        }
    }

    pub fn make_way(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.over.is_none() {
            let by_keyboard = window.last_input_was_keyboard();
            let focused = window.focused(cx).filter(|_| by_keyboard);
            self.opener = focused.filter(|it| *it != self.focus);
        }
        self.leave_over(window, cx);
        self.let_go_of_page(cx);
    }

    fn focus_opener(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_main(window, cx);
        if let Some(opener) = self.opener.as_ref().filter(|it| it.is_rendered(window)) {
            opener.focus(window, cx);
        }
    }

    pub fn leave_over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mut over) = self.over.take() else {
            return false;
        };
        if let Some(its) = over.picking().cloned() {
            cx.defer_in(window, |shell, window, cx| its.closes(shell, window, cx));
        }
        true
    }

    pub fn put_over(&mut self, kind: Kind, field: Option<Entity<InputState>>) {
        self.over = Some(Overlay::List(Box::new(List {
            opened: self.next_opened(),
            kind,
            field,
            chosen: 0,
            scroll: ScrollHandle::new(),
            search: None,
            inside: None,
            pointer: px(0.),
            pointed: None,
            thread: None,
            models: vec![],
            usage: None,
        })));
    }

    pub fn show_menu(
        &mut self,
        at: Point<Pixels>,
        lines: Vec<Line>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let of = None;
        self.show_list(Kind::Menu { at, of, lines }, window, cx);
    }

    pub fn show_menu_of(
        &mut self,
        of: &'static str,
        at: Point<Pixels>,
        lines: Vec<Line>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let of = Some(of);
        self.show_list(Kind::Menu { at, of, lines }, window, cx);
    }

    pub fn show_menu_without_a_default(
        &mut self,
        at: Point<Pixels>,
        asks: &str,
        choices: Vec<Line>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lines = [Line::heading(asks)].into_iter().chain(choices);
        self.show_menu(at, lines.collect(), window, cx);
        self.choose(0);
    }

    pub fn menu_is_of(&mut self, thread: ThreadId) {
        if let Some(Overlay::List(list)) = &mut self.over {
            list.thread = Some(thread);
        }
    }

    pub fn has_menu_of(&self, thread: ThreadId) -> bool {
        matches!(&self.over, Some(Overlay::List(list)) if list.thread == Some(thread))
    }

    pub fn new_field(
        &self,
        placeholder: impl Into<SharedString>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let value = value.to_owned();
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        });
        cx.subscribe_in(&field, window, |shell, _, event, _, cx| {
            if matches!(event, component::input::InputEvent::Change) {
                shell.typed(cx);
            }
        })
        .detach();
        field
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        match &mut self.over {
            Some(Overlay::List(_)) => {
                self.search_typed(cx);
                let first = next(&self.lines(cx), None, 1).unwrap_or(0);
                self.choose(first);
            }
            Some(Overlay::Dialog(dialog)) => dialog.confirmation.trouble = None,
            Some(Overlay::Skill(_) | Overlay::Notifications(_)) | None => {}
        }
        cx.notify();
    }

    pub fn choose(&mut self, at: usize) {
        if let Some(Overlay::List(list)) = &mut self.over {
            list.chosen = at;
            list.inside = None;
            list.pointed = None;
            let is_first = at <= 1 || at == NOTHING;
            list.scroll.scroll_to_item(if is_first { 0 } else { at });
        }
    }

    pub fn follow_models(&mut self, cx: &App) {
        let is_picking =
            matches!(&self.over, Some(Overlay::List(list)) if matches!(list.kind, Kind::Models));
        let after = match is_picking {
            true => self.model_lines(cx),
            false => return,
        };
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        let before = std::mem::replace(&mut list.models, after.clone());
        if !are_same(&before, &after) {
            self.follow_choice(&before, &after);
        }
    }

    fn follow_choice(&mut self, before: &[Line], after: &[Line]) {
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        list.pointed = None;
        if let Some(inside) = &mut list.inside {
            let lines = |all: &[Line], at: usize| all.get(at).map(|line| line.inside.clone());
            let was = lines(before, inside.of).unwrap_or_default();
            match moved_to(before, after, inside.of) {
                Some(of) => {
                    let now = lines(after, of).unwrap_or_default();
                    inside.of = of;
                    inside.chosen = inside.chosen.and_then(|at| moved_to(&was, &now, at));
                }
                None => list.inside = None,
            }
        }
        let first = || first_on(after).or_else(|| next(after, None, 1));
        list.chosen = moved_to(before, after, list.chosen)
            .or_else(first)
            .unwrap_or(0);
    }

    fn open_inside(&mut self, of: usize, chosen: Option<usize>, cx: &mut Context<Self>) {
        let opened = self.next_opened();
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        list.chosen = of;
        list.pointed = None;
        match &mut list.inside {
            Some(inside) if inside.of == of => inside.chosen = chosen,
            _ => {
                list.inside = Some(Inside {
                    of,
                    opened,
                    chosen,
                    scroll: ScrollHandle::new(),
                });
            }
        }
        if let (Some(inside), Some(at)) = (&list.inside, chosen) {
            inside.scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    fn point_at(&mut self, level: Level, at: usize, x: Pixels, cx: &mut Context<Self>) {
        let opens = match level {
            Level::List => self.lines(cx).get(at).is_some_and(|l| !l.inside.is_empty()),
            Level::Inside => false,
        };
        let opened_right = self.spots.is_right_of("inside", "list");
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        let moved = x - std::mem::replace(&mut list.pointer, x);
        if level == Level::Inside {
            list.pointed = None;
            if let Some(inside) = list.inside.as_mut().filter(|i| i.chosen != Some(at)) {
                inside.chosen = Some(at);
                cx.notify();
            }
            return;
        }
        let open = list.inside.as_ref().map(|inside| inside.of);
        let on_the_way_in = if opened_right {
            moved > px(0.)
        } else {
            moved < px(0.)
        };
        if open.is_some_and(|of| of != at) && on_the_way_in {
            return self.rest_on(at, WAITS_ON_THE_WAY_IN, cx);
        }
        if open == Some(at) {
            list.pointed = None;
            if let Some(inside) = list.inside.as_mut().filter(|i| i.chosen.is_some()) {
                inside.chosen = None;
                cx.notify();
            }
            return;
        }
        if list.chosen != at || open.is_some() {
            list.chosen = at;
            list.inside = None;
            list.pointed = None;
            cx.notify();
        }
        if opens {
            self.rest_on(at, OPENS_AFTER, cx);
        }
    }

    fn rest_on(&mut self, at: usize, after: Duration, cx: &mut Context<Self>) {
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        let waits = list.pointed.as_ref().is_some_and(|(row, _)| *row == at);
        if waits && after == OPENS_AFTER {
            return;
        }
        let rested = cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(after).await;
            let _ = shell.update(cx, |shell, cx| {
                let lines = shell.lines(cx);
                if lines.get(at).is_some_and(|line| !line.inside.is_empty()) {
                    return shell.open_inside(at, None, cx);
                }
                if let Some(Overlay::List(list)) = &mut shell.over {
                    list.chosen = at;
                    list.inside = None;
                    list.pointed = None;
                    cx.notify();
                }
            });
        });
        list.pointed = Some((at, rested));
    }

    fn point_away(&mut self, from: usize) {
        if let Some(Overlay::List(list)) = &mut self.over {
            list.pointed.take_if(|(row, _)| *row == from);
        }
    }

    pub fn go_in(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.list_by_arrows(cx) else {
            return cx.propagate();
        };
        let (chosen, lines) = (list.chosen, self.lines(cx));
        let is_in = list.inside.as_ref().is_some_and(|i| i.chosen.is_some());
        let Some(line) = lines.get(chosen).filter(|_| !is_in) else {
            return;
        };
        if let Some(first) = first_on(&line.inside).or_else(|| next(&line.inside, None, 1)) {
            self.open_inside(chosen, Some(first), cx);
        }
    }

    fn list_by_arrows(&self, cx: &App) -> Option<&List> {
        let Some(Overlay::List(list)) = &self.over else {
            return None;
        };
        let typed = list.field.as_ref().map(|field| field.read(cx).value());
        typed.is_none_or(|typed| typed.is_empty()).then_some(list)
    }

    pub fn go_out(&mut self, cx: &mut Context<Self>) {
        if self.list_by_arrows(cx).is_none() {
            return cx.propagate();
        }
        if let Some(Overlay::List(list)) = &mut self.over
            && list.inside.take().is_some()
        {
            cx.notify();
        }
    }

    pub fn pick_by_key(&mut self, key: char, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let line = lines
            .into_iter()
            .flat_map(|line| {
                let inside = line.inside.clone();
                std::iter::once(line).chain(inside)
            })
            .find(|line| line.key == Some(key));
        if let Some(run) = line.and_then(|line| line.then) {
            self.take(&run, window, cx);
        }
    }

    fn take(&mut self, run: &Then, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::List(list)) = &self.over
            && matches!(list.kind, Kind::Picker(_))
        {
            if let Some(field) = list.field.clone() {
                field.update(cx, |field, cx| field.focus(window, cx));
            }
            return run(self, window, cx);
        }
        let opener = self.opener.clone();
        self.over = None;
        self.focus_opener(window, cx);
        run(self, window, cx);
        if self.over.is_some() {
            self.opener = opener;
        }
        cx.notify();
    }

    pub fn next_opened(&mut self) -> usize {
        self.opened += 1;
        self.opened
    }

    pub fn confirm(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        button: &str,
        run: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_with(title, text, vec![], button, run, window, cx);
    }

    #[expect(clippy::too_many_arguments, reason = "a dialog needs all of them")]
    pub fn confirm_with(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        commands: Vec<(String, String)>,
        button: &str,
        run: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make_way(window, cx);
        self.list_focus.focus(window, cx);
        self.over = Some(Overlay::Dialog(Dialog {
            text: text.into(),
            commands,
            button: button.into(),
            then: Rc::new(move |shell, _, window, cx| {
                run(shell, window, cx);
                Answer::Done
            }),
            ..Dialog::new(Confirmation::new(self.next_opened()), title)
        }));
        cx.notify();
    }

    #[expect(clippy::too_many_arguments, reason = "a dialog needs all of them")]
    pub fn confirm_removal(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        commands: Vec<(String, String)>,
        button: &str,
        run: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_with(title, text, commands, button, run, window, cx);
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.removes = true;
        }
    }

    pub fn offer_option(&mut self, option: DialogOption) {
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.option = Some(option);
        }
    }

    pub fn offer_extra_action(&mut self, label: impl Into<String>, run: Then) {
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.extra_action = Some((label.into(), run));
        }
    }

    pub fn ask(
        &mut self,
        it: Question,
        removes: bool,
        run: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_with(
            it.title.clone(),
            it.text.clone(),
            vec![],
            &it.button,
            run,
            window,
            cx,
        );
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.question = Some(Box::new(it));
            dialog.removes = removes;
        }
    }

    pub fn explain(
        &mut self,
        title: &str,
        text: &str,
        (name, url): (&'static str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm(title, text, "Got it", then(|_, _, _| {}), window, cx);
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.other = Other::Page { name, url };
        }
    }

    pub fn ask_for_secret(
        &mut self,
        title: impl Into<String>,
        run: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) -> Answer + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_for(title, "", "Save it", run, window, cx);
        if let Some(Overlay::Dialog(Dialog { field, .. })) = &self.over
            && let Some(field) = field
        {
            field.update(cx, |field, cx| field.set_masked(true, window, cx));
        }
    }

    pub fn names_the_dialog(&mut self, text: &str, button: &str) {
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            (dialog.text, dialog.button) = (text.into(), button.into());
        }
    }

    pub fn can_suggest_title(&mut self, thread: ThreadId) {
        if let Some(Overlay::Dialog(dialog)) = &mut self.over {
            dialog.suggest = Some(Suggest {
                thread,
                waits: false,
                generation: 0,
            });
        }
    }

    pub(crate) fn suggest_thread_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Dialog(dialog)) = &mut self.over else {
            return;
        };
        let Some(suggest) = dialog.suggest.as_mut() else {
            return;
        };
        if suggest.waits || dialog.confirmation.waits {
            return;
        }
        let before = dialog
            .field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default();
        let current = (!before.trim().is_empty()).then(|| before.trim().to_owned());
        let opened = dialog.confirmation.opened;
        let thread = suggest.thread;
        let Some(link) = self.hub.read(cx).link.clone() else {
            dialog.confirmation.trouble = Some("Not connected to the gateway.".to_owned());
            cx.notify();
            return;
        };
        dialog.confirmation.trouble = None;
        suggest.waits = true;
        suggest.generation += 1;
        let generation = suggest.generation;
        cx.notify();
        let asked = link.tell(SuggestTitle { thread, current });
        self.ask_either(asked, window, cx, move |shell, answer, window, cx| {
            let Some(Overlay::Dialog(dialog)) = &mut shell.over else {
                return;
            };
            let is_same = dialog.confirmation.opened == opened
                && dialog
                    .suggest
                    .as_ref()
                    .is_some_and(|its| its.generation == generation);
            if !is_same {
                return;
            }
            if let Some(suggest) = dialog.suggest.as_mut() {
                suggest.waits = false;
            }
            match answer {
                Ok(SuggestedTitle { title }) => {
                    if let Some(field) = dialog.field.clone()
                        && field.read(cx).value().as_str() == before.as_str()
                    {
                        field.update(cx, |field, cx| {
                            field.set_value(title, window, cx);
                            field.focus(window, cx);
                            field.select_all(window, cx);
                        });
                    }
                }
                Err(why) => {
                    dialog.confirmation.trouble = Some(sentence(&why));
                }
            }
        });
    }

    pub fn ask_for<A: Into<Answer>>(
        &mut self,
        title: impl Into<String>,
        value: &str,
        button: &str,
        run: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) -> A + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make_way(window, cx);
        let field = self.new_field("", value, window, cx);
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.over = Some(Overlay::Dialog(Dialog {
            field: Some(field),
            button: button.into(),
            then: Rc::new(move |shell, typed, window, cx| run(shell, typed, window, cx).into()),
            ..Dialog::new(Confirmation::new(self.next_opened()), title)
        }));
        cx.notify();
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_server_list_open() {
            return self.close_servers(cx);
        }
        if self.returns_to_request(window, cx) {
            return;
        }
        self.leave_skills(cx);
        if self.over.is_some() {
            self.focus_opener(window, cx);
            self.leave_over(window, cx);
            cx.notify();
        } else if self.setup.as_ref().is_some_and(Setup::closable) {
            self.close_setup(window, cx);
        }
    }

    pub fn lines(&self, cx: &App) -> Vec<Line> {
        let Some(Overlay::List(list)) = &self.over else {
            return vec![];
        };
        let typed = list
            .field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default();
        let lines = self.all_lines(&list.kind, &typed, cx);
        if list.field.is_none() || matches!(list.kind, Kind::Jump) {
            return lines;
        }
        let mut lines = match typed.trim() {
            "" if matches!(
                list.kind,
                Kind::Picker(_) | Kind::Pages(_) | Kind::Panels(_)
            ) =>
            {
                lines
            }
            "" => only_likely(lines),
            typed => found(lines, typed),
        };
        lines.iter_mut().for_each(|line| line.key = None);
        lines
    }

    fn all_lines(&self, kind: &Kind, typed: &str, cx: &App) -> Vec<Line> {
        match kind {
            Kind::Menu { lines, .. } => lines.clone(),
            Kind::Picker(its) => self.picker_lines(its, !typed.trim().is_empty(), cx),
            Kind::Jump => self.jump_lines(typed, cx),
            Kind::Keys => key_lines(),
            Kind::Projects => self.project_lines(cx),
            Kind::Computers => self.computer_lines(cx),
            Kind::Device => vec![],
            Kind::Devices => self.device_lines(cx),
            Kind::Profiles => self.profile_lines(cx),
            Kind::Models => self.model_lines(cx),
            Kind::Choices => self.choice_lines(cx),
            Kind::Listeners => self.listener_lines(cx),
            Kind::Habitats(of) => self.habitat_lines(*of, cx),
            Kind::Channels => self.channel_lines(cx),
            Kind::Themes => self.theme_lines(cx),
            Kind::Skills => self.skill_lines(cx),
            Kind::Mentions => self.mention_lines(cx),
            Kind::Servers => self.server_lines(cx),
            Kind::Pages(_) => self.page_lines(cx),
            Kind::Panels(_) => self.panel_lines(cx),
        }
    }

    pub fn move_choice(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.over, Some(Overlay::Notifications(_))) {
            self.list_focus.focus(window, cx);
            return self.step_notification(by, cx);
        }
        let lines = self.lines(cx);
        let Some(Overlay::List(list)) = &mut self.over else {
            return;
        };
        if let Some(inside) = &mut list.inside
            && let Some(at) = inside.chosen
            && let Some(line) = lines.get(inside.of)
        {
            if let Some(to) = next(&line.inside, Some(at), by) {
                inside.chosen = Some(to);
                inside.scroll.scroll_to_item(to);
                cx.notify();
            }
        } else if let Some(to) = next(&lines, Some(list.chosen).filter(|at| *at != NOTHING), by) {
            let of_pages = matches!(list.kind, Kind::Pages(_));
            let field = list.field.clone();
            self.choose(to);
            if of_pages {
                self.focus_list(field.as_ref(), window, cx);
            }
            cx.notify();
        }
    }

    pub fn take_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_enter_for_sending(cx) {
            if self.blocks_prompt_enter() {
                return;
            }
            self.over = None;
            return self.send(window, cx);
        }
        if self.is_confirming() && self.blocks_prompt_enter() {
            return;
        }
        if self.is_server_list_open() {
            return self.confirm_server(window, cx);
        }
        self.take_chosen(window, cx);
    }

    pub fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&self.over, Some(Overlay::List(list)) if list.chosen == NOTHING) {
            self.choose(0);
        }
        self.take_chosen(window, cx);
    }

    fn take_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.over {
            Some(Overlay::List(list)) => {
                let lines = self.lines(cx);
                let inside = list.inside.as_ref();
                let inside = inside.and_then(|i| lines.get(i.of)?.inside.get(i.chosen?));
                let line = inside.or_else(|| lines.get(list.chosen));
                match line.and_then(|line| line.then.clone()) {
                    Some(run) => self.take(&run, window, cx),
                    None => self.go_in(cx),
                }
            }
            Some(Overlay::Dialog(dialog)) => {
                let typing = dialog
                    .field
                    .as_ref()
                    .is_some_and(|field| field.focus_handle(cx).is_focused(window))
                    || dialog
                        .confirmation
                        .review
                        .as_ref()
                        .is_some_and(|review| review.has_focused_field(window, cx));
                let on_a_button = !typing && !self.list_focus.is_focused(window);
                if on_a_button || dialog.removes {
                    cx.propagate();
                } else {
                    self.agree(window, cx);
                }
            }
            Some(Overlay::Skill(_))
                if self.list_focus.is_focused(window) && self.open_skill_asks() =>
            {
                self.turn_open_skill_on(window, cx);
            }
            Some(Overlay::Notifications(_)) if self.list_focus.is_focused(window) => {
                self.take_notification(window, cx);
            }
            Some(Overlay::Skill(_) | Overlay::Notifications(_)) => cx.propagate(),
            None => {}
        }
    }

    pub(crate) fn submit_overlay_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_confirming() && self.blocks_prompt_enter() {
            return;
        }
        match &self.over {
            Some(Overlay::Dialog(_)) => self.agree(window, cx),
            Some(Overlay::Skill(_)) if self.open_skill_asks() => {
                self.turn_open_skill_on(window, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn agree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Dialog(dialog)) = &self.over else {
            return;
        };
        let typed = dialog
            .field
            .as_ref()
            .map(|field| field.read(cx).value().trim().to_owned());
        let is_ready = dialog.confirmation.is_ready()
            && dialog
                .confirmation
                .review
                .as_ref()
                .is_none_or(|review| review.connect_is_ready(self, cx));
        if !is_ready
            || dialog.confirmation.just_opened()
            || typed.as_ref().is_some_and(String::is_empty)
        {
            return;
        }
        if dialog.confirmation.is_review() {
            return self.answer_review(window, cx);
        }
        let Some(Overlay::Dialog(mut dialog)) = self.over.take() else {
            return;
        };
        self.focus_opener(window, cx);
        let run = dialog.then.clone();
        match run(self, typed.unwrap_or_default(), window, cx) {
            Answer::Done => {}
            Answer::Not(why) => {
                dialog.confirmation.trouble = Some(why);
                self.ask_again(dialog, window, cx);
            }
            Answer::Does(starts) => {
                let opened = self.waits(dialog, window, cx);
                starts(self, opened, window, cx);
            }
        }
        cx.notify();
    }

    fn ask_again(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go_of_page(cx);
        self.over = Some(Overlay::Dialog(dialog));
        self.point_top(window, cx);
    }

    fn waits(&mut self, mut dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) -> usize {
        dialog.confirmation.waits = true;
        let opened = dialog.confirmation.opened;
        self.ask_again(dialog, window, cx);
        opened
    }

    pub fn closes(
        &mut self,
        opened: usize,
        why_not: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let its = match &mut self.over {
            Some(Overlay::Dialog(dialog)) if dialog.confirmation.opened == opened => {
                &mut dialog.confirmation
            }
            _ => return false,
        };
        match why_not {
            Some(why) => (its.trouble, its.waits) = (Some(sentence(why)), false),
            None => self.dismiss(window, cx),
        }
        true
    }

    pub fn render_over(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let element = match self.over.as_ref()? {
            Overlay::List(list) => {
                let lines = self.lines(cx);
                let inside = self.render_inside(list, &lines, window, cx);
                let list = self.render_list(list, &lines, window, cx);
                div()
                    .absolute()
                    .inset_0()
                    .child(list)
                    .children(inside)
                    .into_any_element()
            }
            Overlay::Dialog(dialog) => self.render_dialog(dialog, window, cx),
            Overlay::Skill(dialog) => self.render_skill_dialog(dialog, window, cx),
            Overlay::Notifications(popover) => self.render_unread(popover, window, cx),
        };
        Some(deferred(element).with_priority(10).into_any_element())
    }

    fn render_inside(
        &self,
        list: &List,
        lines: &[Line],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let inside = list.inside.as_ref()?;
        let line = lines
            .get(inside.of)
            .filter(|line| !line.inside.is_empty())?;
        let size = window.viewport_size();
        let rows = line.inside.iter().enumerate().map(|(at, line)| {
            let chosen = inside.chosen == Some(at);
            self.render_line((Level::Inside, at), line, chosen, Shape::Short, None, cx)
        });
        let rows = scrolling(
            "lines-inside",
            rows,
            &inside.scroll,
            size.height * 0.65,
            BESIDE_ROWS,
        );
        let popup = ui::popup(cx)
            .w(ui::MENU)
            .child(rows)
            .child(self.spots.record_borderless("inside".into()));
        let popup = ui::float(popup, ("inside", inside.opened), &self.holes, cx);
        let row = ("opens", inside.of);
        let (anchor, at) = self.spots.beside(row, "list", ui::MENU, size.width);
        let place = anchored()
            .anchor(anchor)
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(popup);
        Some(place.into_any_element())
    }

    fn render_list(
        &self,
        list: &List,
        lines: &[Line],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = window.viewport_size();
        let has_preview =
            matches!(list.kind, Kind::Jump) && quick_open::has_room_beside(size.width);
        let (width, most) = match list.kind {
            Kind::Menu { of, .. } => {
                let most = if of.is_some() { px(420.) } else { px(680.) };
                (ui::MENU + room_for_marks(lines), most)
            }
            Kind::Picker(_) => (picker::WIDTH, px(420.)),
            Kind::Jump if has_preview => (px(760.), quick_open::ALL_BEFORE_YOU_TYPE),
            Kind::Jump => (px(560.), quick_open::ALL_BEFORE_YOU_TYPE),
            Kind::Keys => (px(400.), px(560.)),
            Kind::Profiles if !lines.is_empty() => (px(400.), px(420.)),
            Kind::Profiles | Kind::Device => (px(320.), px(420.)),
            Kind::Devices => (devices::WIDTH, px(420.)),
            Kind::Projects | Kind::Computers => (px(340.), px(420.)),
            Kind::Choices | Kind::Pages(_) | Kind::Panels(_) => (px(300.), px(420.)),
            Kind::Listeners => (px(380.), px(420.)),
            Kind::Habitats(_) | Kind::Channels => (px(310.), px(420.)),
            Kind::Themes => (themes::WIDTH, px(420.)),
            Kind::Skills | Kind::Mentions => {
                let room = self.spots.over_first(&["composer"]).y - AROUND_ROWS;
                let widest = self.spots.width_of("composer");
                (px(520.).min(widest), px(292.).min(room).max(FEWEST_ROWS))
            }
            Kind::Servers => {
                let (width, at) = self.server_list_bounds();
                let most = match is_many(lines.len()) {
                    true => FEW_ROWS,
                    false => px(420.),
                };
                let room = size.height - at.y - AROUND_ROWS;
                (width, most.min(room).max(FEWEST_ROWS))
            }
            Kind::Models => {
                let says_whats_left = |line: &Line| line.then.is_some() && !line.right.is_empty();
                let roomy = lines.iter().any(says_whats_left);
                (if roomy { px(290.) } else { ui::MENU }, px(420.))
            }
        };
        let tall = matches!(
            list.kind,
            Kind::Profiles | Kind::Listeners | Kind::Habitats(_) | Kind::Channels
        );
        let shape = match tall {
            true => Shape::Tall,
            false if has_preview => Shape::BesidePreview,
            false => Shape::Short,
        };
        let typed = list.field.as_ref().map(|field| field.read(cx).value());
        let is_searching = typed.is_some_and(|typed| !typed.trim().is_empty());
        let most = match list.kind {
            Kind::Jump | Kind::Themes => most,
            _ if !is_searching => most,
            _ if tall => FEW_TALL_ROWS,
            _ => FEW_ROWS,
        };
        let boxed = !matches!(list.kind, Kind::Jump);
        let room = match list.kind {
            Kind::Keys => size.height * 0.8,
            Kind::Jump => size.height - AROUND_SEARCH,
            Kind::Menu { .. } => size.height - AROUND_MENU,
            _ => size.height * 0.65,
        };
        let glance = match list.kind {
            Kind::Device => self.render_device_glance(cx),
            Kind::Profiles => self.render_profile_glance(!lines.is_empty(), cx),
            _ => None,
        };
        let only_a_glance = glance.is_some() && lines.is_empty() && list.field.is_none();
        let connected = !self.is_disconnected(cx);
        let ring_items: Vec<ElementId> = if connected {
            lines
                .iter()
                .enumerate()
                .filter(|(_, line)| {
                    line.can_be_chosen()
                        && line.icon.is_none()
                        && line.harness.is_none()
                        && line.mark == Some(State::Working)
                })
                .map(|(at, _)| ElementId::from(("list-row", at)))
                .collect()
        } else {
            Vec::new()
        };
        let rings = (!ring_items.is_empty()).then(|| ui::RingGroup {
            items: Rc::new(ring_items),
            spots: self.spots.clone(),
            container: "list-lines",
        });
        let above_count = lines
            .iter()
            .take_while(|line| matches!(line.sits, Sits::First | Sits::InTheList))
            .count();
        let rows: Vec<_> = lines
            .iter()
            .enumerate()
            .take(above_count)
            .map(|(at, line)| {
                let chosen = at == list.chosen;
                self.render_line((Level::List, at), line, chosen, shape, rings.as_ref(), cx)
            })
            .collect();
        let below = if matches!(list.kind, Kind::Devices) {
            self.render_device_footer(lines, above_count, !rows.is_empty(), list.chosen, cx)
        } else {
            lines
                .iter()
                .enumerate()
                .skip(above_count)
                .map(|(at, line)| {
                    let chosen = at == list.chosen;
                    self.render_line((Level::List, at), line, chosen, shape, rings.as_ref(), cx)
                })
                .collect()
        };
        let device_heading = (matches!(list.kind, Kind::Devices) && !rows.is_empty())
            .then(|| self.render_device_heading(cx));
        let says_why_not = list.search.as_ref().is_some_and(Search::says_why_not);
        let nothing_found = rows.is_empty() && list.field.is_some() && !says_why_not;
        let is_skills = matches!(list.kind, Kind::Skills);
        let usage = is_skills.then(|| self.command_usage(cx)).flatten();
        let usage = usage.map(|(usage, column)| render_usage(usage, &column, cx));
        let is_empty = rows.is_empty() && usage.is_none() && is_skills;
        let why_no_skills = is_empty.then(|| self.why_no_skills(cx)).flatten();
        let why_no_skills = why_no_skills.map(|why| ui::quiet(why, cx).p(px(9.)));
        let most = most.min(room);
        let rows = match list.kind {
            Kind::Jump => without_a_bar("lines", rows, &list.scroll, most, BESIDE_ROWS),
            _ => scrolling("lines", rows, &list.scroll, most, BESIDE_ROWS),
        }
        .child(self.spots.record_borderless("list-lines".into()));
        let preview = lines.get(list.chosen).filter(|_| has_preview);
        let preview = preview.and_then(|line| line.place);
        let rows = match preview {
            Some(place) => self.render_beside_preview(rows, place, most, cx),
            None => rows,
        };
        let box_ = ui::popup(cx)
            .key_context(if list.field.is_some() {
                "List Searched"
            } else {
                "List Menu"
            })
            .focus_trap("list", &self.list_focus)
            .when(matches!(list.kind, Kind::Servers), |popup| {
                popup.bg(look(cx).raise_2)
            })
            .w(width.min(size.width - px(24.)))
            .children(glance.map(|glance| {
                div()
                    .when(!only_a_glance, |above| {
                        above.border_b_1().border_color(look(cx).line).mb(px(4.))
                    })
                    .child(glance)
            }))
            .when_some(list.field.as_ref(), |popup, field| {
                popup.child(div().px(px(5.)).py(px(3.)).child(match boxed {
                    true => ui::input(field).into_any_element(),
                    false => quick_open::render_field(field, cx),
                }))
            })
            .children(usage)
            .children(device_heading)
            .child(rows)
            .when(nothing_found, |popup| {
                let is_searching = list.search.as_ref().is_some_and(|its| !its.is_done());
                let words = match &list.search {
                    Some(_) if is_searching => "Searching…",
                    Some(_) => "No matches.",
                    None => say(Moment::NothingFound, meh_client::now_ms()),
                };
                let words = ui::quiet(words, cx).p(px(9.));
                popup.child(words.when(has_preview && is_searching, |words| words.h(most)))
            })
            .children(why_no_skills)
            .children(below)
            .when(matches!(list.kind, Kind::Models), |popup| {
                popup.children(self.render_model_notes(cx))
            })
            .child(self.spots.record_borderless("list".into()))
            .on_mouse_down_out(cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                let inside = match &shell.over {
                    Some(Overlay::List(list)) => list.inside.is_some(),
                    _ => false,
                };
                if shell.is_over_server_field(event.position) {
                    return;
                }
                if !inside || !shell.spots.has("inside", event.position) {
                    shell.dismiss(window, cx);
                }
            }))
            .when(matches!(list.kind, Kind::Menu { .. }), |popup| {
                popup.keep_text_selection("menu-sel")
            });
        let box_ = ui::float(box_, ("list", list.opened), &self.holes, cx);
        match &list.kind {
            Kind::Menu { at, .. } => anchored()
                .position(*at - point(room_for_marks(lines), px(0.)))
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            Kind::Picker(its) => anchored()
                .position(its.at - point(picker::WIDTH - ui::MENU, px(0.)))
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            Kind::Jump | Kind::Keys => centred(px(80.), box_).into_any_element(),
            Kind::Listeners | Kind::Habitats(_) | Kind::Channels | Kind::Themes => anchored()
                .anchor(Anchor::TopRight)
                .position(
                    self.spots.menu(match list.kind {
                        Kind::Themes => "theme",
                        Kind::Habitats(_) => "habitat",
                        Kind::Channels => "channel",
                        _ => "speech",
                    }) + point(ui::MENU, px(0.)),
                )
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            Kind::Pages(at) | Kind::Panels(at) => anchored()
                .position(*at)
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            Kind::Servers => anchored()
                .position(self.server_list_bounds().1)
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            Kind::Projects if matches!(self.at, At::Extension(..)) => anchored()
                .position(self.spots.menu_from_the_left("project"))
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            kind => {
                let chip = match kind {
                    Kind::Projects => "project",
                    Kind::Computers | Kind::Device => "where",
                    Kind::Devices => "devices",
                    Kind::Profiles => "profile",
                    Kind::Models => "model",
                    Kind::Skills | Kind::Mentions => "composer",
                    _ => "choices",
                };
                let at = self.spots.over_first(&[chip, "choices"]);
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(box_)
                    .into_any_element()
            }
        }
    }

    fn render_line(
        &self,
        (level, at): (Level, usize),
        line: &Line,
        chosen: bool,
        shape: Shape,
        rings: Option<&ui::RingGroup>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tall = shape == Shape::Tall;
        let said = line.said.as_ref();
        let said = said.filter(|_| shape != Shape::BesidePreview);
        let look = look(cx);
        if let Some(device) = &line.device {
            return self.render_device_row(at, line, device, chosen, cx);
        }
        if !line.can_be_chosen() {
            if line.note {
                return div()
                    .flex_none()
                    .px(px(9.))
                    .pt(px(6.))
                    .pb(px(5.))
                    .text_color(look.faint)
                    .text_size(px(12.))
                    .line_height(relative(1.4))
                    .child(line.title.clone())
                    .into_any_element();
            }
            if line.title.is_empty() {
                return div()
                    .flex_none()
                    .h(px(1.))
                    .mx(px(4.))
                    .my(px(5.))
                    .bg(look.line)
                    .into_any_element();
            }
            let heading = ui::label(line.title.clone(), cx)
                .px(px(9.))
                .pt(px(8.))
                .pb(px(4.));
            return match line.harness {
                Some(harness) => heading
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_row_reverse()
                    .justify_start()
                    .child(ui::agent(harness, &look))
                    .into_any_element(),
                None => heading.into_any_element(),
            };
        }
        let title = if line.danger {
            look.failed
        } else if line.off {
            look.faint
        } else if line.is_over && !chosen {
            look.quiet
        } else {
            look.text
        };
        let connected = !self.is_disconnected(cx);
        let ring_id = (level == Level::List
            && connected
            && rings.is_some()
            && line.icon.is_none()
            && line.project_icon.is_none()
            && line.space_icon.is_none()
            && line.harness.is_none()
            && line.mark == Some(State::Working))
        .then(|| ElementId::from(("list-row", at)));
        let lead = line
            .project_icon
            .as_ref()
            .map(|icon| {
                icon_tiles::project_tile_sized(icon, px(16.), self.hub.read(cx), cx)
                    .into_any_element()
            })
            .or_else(|| {
                let icon = line.space_icon.as_ref()?;
                let hub = self.hub.read(cx);
                let tile = icon_tiles::space_tile(icon, px(16.), hub, cx);
                let ground = if chosen { look.raise_3 } else { look.pop };
                Some(
                    ui::tile_with_corner_mark(
                        tile,
                        px(16.),
                        ui::CornerBadge {
                            state: line.mark.unwrap_or(State::Quiet),
                            is_live: connected,
                            id: SharedString::from(format!("list-mark-{at}")),
                            news: None,
                            ground,
                            hover: None,
                        },
                        &look,
                        cx,
                    )
                    .into_any_element(),
                )
            })
            .or_else(|| {
                line.icon.map(|name| {
                    let ground = if chosen { look.raise_3 } else { look.pop };
                    ui::icon_with_dot(
                        name,
                        px(15.),
                        look.quiet,
                        line.unread,
                        (ground, None),
                        &look,
                    )
                })
            })
            .or_else(|| {
                line.harness
                    .map(|harness| ui::agent(harness, &look).into_any_element())
            })
            .or_else(|| {
                line.mark.map(|state| {
                    let working = state == State::Working && connected;
                    match (rings, ring_id.as_ref()) {
                        (Some(group), Some(id)) if working => ui::mark_in_group(
                            state,
                            true,
                            Some((id.clone(), group.clone())),
                            &look,
                            cx,
                        ),
                        _ => ui::mark(state, connected, &look, cx),
                    }
                })
            })
            .or_else(|| {
                line.pr
                    .map(|(icon, tone)| ui::pr(icon, tone, &look).size(px(14.)).into_any_element())
            });
        let lead = lead.map(|lead| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(18.))
                .h(px(22.))
                .child(lead)
        });
        let two = said.is_some() || tall && !line.detail.is_empty();
        let words = if line.note {
            div()
                .flex_1()
                .min_w_0()
                .text_color(look.faint)
                .text_size(px(12.))
                .line_height(relative(1.45))
                .child(line.title.clone())
        } else if let Some(said) = said {
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_color(title).child(line.title.clone()))
                .child(quick_open::render_said_in_a_row(said, &look))
        } else if tall || line.detail.is_empty() {
            div()
                .flex_1()
                .min_w_0()
                .child(
                    titled(line, cx)
                        .text_color(title)
                        .when(two, |title| title.font_weight(FontWeight::MEDIUM)),
                )
                .when(two, |words| {
                    words.child(
                        div()
                            .text_color(if line.off { look.faint } else { look.quiet })
                            .text_size(px(12.))
                            .line_height(relative(1.4))
                            .child(line.detail.clone()),
                    )
                })
        } else {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(330.))
                        .truncate()
                        .text_color(title)
                        .children(as_wide_as(&line.column))
                        .child(StyledText::new(line.title.clone()).with_highlights(
                            (line.quiet_start > 0).then(|| {
                                (
                                    0..line.quiet_start,
                                    HighlightStyle::color(look.quiet.into()),
                                )
                            }),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.beside(chosen))
                        .text_size(px(12.))
                        .child(line.detail.clone()),
                )
        };
        let opens = !line.inside.is_empty();
        let tail = if opens {
            let icon = ui::icon("chevron-right").size(px(13.));
            Some(icon.text_color(look.quiet).into_any_element())
        } else if line.on || line.ticks == Some(true) {
            let icon = ui::icon("check").size(px(14.));
            Some(icon.text_color(look.quiet).into_any_element())
        } else if line.theme.is_some() || line.ticks.is_some() {
            Some(Empty.into_any_element())
        } else if let Some(tail) = line.tail {
            Some(tail.draw(cx))
        } else {
            line.key.map(|key| {
                let hint = div().text_size(px(12.)).text_color(look.beside(chosen));
                hint.child(keys::menu_key_label(key)).into_any_element()
            })
        };
        let has_room = shape != Shape::BesidePreview || line.age.is_empty();
        let has_right = has_room && !line.right.is_empty();
        let (run, opens) = (line.then.clone(), !line.inside.is_empty());
        let id = match level {
            Level::List => ("line", at),
            Level::Inside => ("line-inside", at),
        };
        ui::item(id, chosen, cx)
            .named(line.title.clone())
            .when_some(line.ticks, |row, on| {
                let row = row.role(Role::MenuItemCheckBox);
                row.aria_toggled(on.into())
            })
            .when_some(line.tail.and_then(Tail::says), |row, says| {
                row.aria_description(says)
            })
            .relative()
            .flex_none()
            .when(opens, |row| {
                row.child(self.spots.record_borderless(("opens", at).into()))
            })
            .when_some(ring_id, |row, ring_id| {
                row.child(self.spots.record_borderless(ring_id))
            })
            .when(!line.about.is_empty(), |row| {
                row.tooltip(ui::tip_in_list(line.about.clone(), &self.holes))
            })
            .when(two, |row| row.items_start().py(px(7.)))
            .when(tall && !two, |row| row.min_h(px(36.)))
            .when(line.note, |row| row.py(px(5.)))
            .children(lead)
            .when_some(line.theme, |row, theme| {
                row.min_h(px(48.))
                    .gap(px(12.))
                    .when(line.on, |row| row.font_weight(FontWeight::SEMIBOLD))
                    .child(themes::picture(theme, cx).w(px(58.)).h(px(36.)))
            })
            .child(words)
            .children(line.theme.map(|theme| {
                let ground = if chosen { look.raise_3 } else { look.pop };
                themes::dots(theme, ground, cx)
            }))
            .children(
                line.button
                    .map(|words| ui::button(("line-button", at), words, ui::Weight::Plain, cx)),
            )
            .when(has_right, |row| {
                row.child(
                    div()
                        .flex_none()
                        .max_w(px(if line.pin.is_some() { 96. } else { 190. }))
                        .truncate()
                        .text_color(if line.off { look.faint } else { look.quiet })
                        .text_size(px(12.))
                        .child(line.right.clone()),
                )
            })
            .when(!line.age.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .min_w(px(46.))
                        .text_right()
                        .text_color(look.quiet)
                        .text_size(px(12.))
                        .child(line.age.clone()),
                )
            })
            .children(tail.map(|tail| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .min_w(px(14.))
                    .when(two, |tail| tail.h(px(18.)))
                    .child(tail)
            }))
            .children(
                line.pin
                    .map(|pin| self.render_pin(at, &line.title, pin, chosen, cx)),
            )
            .on_mouse_move(cx.listener(move |shell, event: &MouseMoveEvent, _, cx| {
                shell.point_at(level, at, event.position.x, cx)
            }))
            .on_hover(cx.listener(move |shell, on: &bool, _, _| {
                if !on && level == Level::List {
                    shell.point_away(at);
                }
            }))
            .when_some(
                match line.place {
                    Some(Place::Artifact(artifact_id)) => Some(artifact_id),
                    _ => None,
                },
                |row, artifact_id| {
                    row.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            shell.show_artifact_menu(
                                artifact_id,
                                crate::panel::artifact_menu::ArtifactMenuPlace::SidebarPinned,
                                event.position,
                                window,
                                cx,
                            );
                        }),
                    )
                },
            )
            .on_click(cx.listener(move |shell, _, window, cx| match &run {
                Some(run) => shell.take(run, window, cx),
                None if opens => shell.open_inside(at, None, cx),
                None => {}
            }))
            .a11y_disabled(line.is_disabled)
            .into_any_element()
    }

    pub fn open_create_automation(
        &mut self,
        owner: Option<meh_proto::thread::ThreadTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = &self.hub.read(cx).index;
        if !meh_client::automations::is_enabled(index) {
            return;
        }
        let allow_owner_pick = owner.is_none();
        let owner = owner.or_else(|| {
            meh_client::automations::available_owners(index)
                .into_iter()
                .next()
                .map(|(t, _)| t)
        });
        let Some(owner) = owner else {
            self.cant("Add a space or project first.", cx);
            return;
        };
        self.make_way(window, cx);
        let hub = self.hub.clone();
        let form =
            cx.new(|cx| AutomationForm::for_create(owner, allow_owner_pick, hub, window, cx));
        let submit_form = form.clone();
        let opened = self.next_opened();
        let dialog = Dialog {
            automation_form: Some(form.clone()),
            button: "Create".to_owned(),
            then: Rc::new(
                move |_, _, _, cx| match submit_form.read(cx).to_create_input() {
                    Ok(input) => {
                        Answer::does(meh_link::api::automations::CreateAutomation { input })
                    }
                    Err(why) => Answer::Not(sentence(&why)),
                },
            ),
            ..Dialog::new(Confirmation::new(opened), "New automation")
        };
        self.over = Some(Overlay::Dialog(dialog));
        form.update(cx, |f, cx| f.focus_name(window, cx));
        cx.notify();
    }

    fn render_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let its = &dialog.confirmation;
        its.is_drawn();
        let look = look(cx);
        let connect_step = its.review.as_ref().and_then(|review| review.connect_step());
        let is_automation = dialog.automation_form.is_some();
        let max_width = (window.viewport_size().width - px(32.)).max(px(280.));
        let width = if is_automation || dialog.extra_action.is_some() {
            px(480.)
        } else if connect_step.is_some() || dialog.question.is_some() || its.is_review() {
            px(440.)
        } else {
            px(400.)
        }
        .min(max_width);
        let height = window.viewport_size().height;
        let top = if is_automation {
            px(120.).min((height - px(460.)).max(AROUND_A_DIALOG))
        } else {
            px(120.)
        };
        let signing_in_owner = connect_step.and_then(|step| match step {
            permission::ConnectStep::SignIn { whose, .. }
                if self.how_far_it_is(*whose, cx).is_some() =>
            {
                Some(*whose)
            }
            _ => None,
        });
        let (header, caution, body, agree) = if let Some(step) = connect_step {
            let title = step.title();
            let subtitle = step.subtitle();
            let head_text = div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(look.text)
                        .child(title),
                )
                .child(
                    ui::quiet(subtitle, cx)
                        .text_size(px(13.))
                        .line_height(px(19.)),
                );
            let header = div()
                .flex()
                .flex_none()
                .items_start()
                .gap(px(12.))
                .child(dialog_badge(
                    meh_client::icons::SIGN_IN,
                    BadgeTone::Plain,
                    cx,
                ))
                .child(head_text);
            let body = self.render_connect_step(its, step, cx);
            let agree = signing_in_owner.is_none().then(|| step.button().to_owned());
            (header, None, body, agree)
        } else if let Some(form) = &dialog.automation_form {
            let title_text = dialog.title.clone();
            let header = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(dialog.automation_kicker.as_ref().map(|kicker| {
                    div()
                        .text_size(px(12.))
                        .text_color(look.quiet)
                        .child(kicker.clone())
                }))
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(look.text)
                        .child(title_text),
                );
            let button = if its.is_review() {
                dialog
                    .question
                    .as_deref()
                    .map(|q| q.button.clone())
                    .filter(|b| !b.is_empty())
                    .unwrap_or_else(|| "Allow".to_owned())
            } else {
                dialog.button.clone()
            };
            (
                header,
                None,
                vec![form.clone().into_any_element()],
                its.agree(button),
            )
        } else {
            let DrawnQuestion {
                heading,
                text,
                provenance,
                caution,
                details,
                button,
                badge,
            } = match dialog.question.as_deref() {
                Some(question) => {
                    let skills = self.requested_skills(its, question, cx);
                    DrawnQuestion::of(question, skills, window, cx)
                }
                None => {
                    DrawnQuestion::plain(&dialog.title, &dialog.text, &dialog.button, window, cx)
                }
            };
            let badge = badge.or_else(|| dialog.removes.then_some(("trash", BadgeTone::Danger)));
            let head_text = div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(2.))
                .child(heading)
                .children(text);
            let head_row = div()
                .flex()
                .flex_none()
                .items_start()
                .gap(px(12.))
                .children(badge.map(|(icon, tone)| dialog_badge(icon, tone, cx)))
                .child(head_text);
            let header = div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(10.))
                .child(head_row)
                .children(provenance);
            let commands = dialog.commands.iter().map(|(label, command)| {
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(4.))
                    .pt(px(4.))
                    .pb(px(6.))
                    .child(ui::quiet(label.clone(), cx).text_size(px(12.)))
                    .child(self.command_box(command.clone(), cx))
                    .into_any_element()
            });
            let agree = its.agree(button);
            let details: Vec<_> = details.into_iter().chain(commands).collect();
            (header, caution, details, agree)
        };
        let is_ready = its.is_ready()
            && its
                .review
                .as_ref()
                .is_none_or(|review| review.connect_is_ready(self, cx));
        let is_automation_review = is_automation && its.is_review();
        let has_middle = !body.is_empty()
            || dialog.field.is_some()
            || dialog.option.is_some()
            || its.trouble.is_some()
            || its.review.as_ref().and_then(|it| it.says(cx)).is_some();
        let footer_bg = look.pop.blend(look.ink.opacity(0.45));
        let box_ = ui::popup(cx)
            .focus_trap("over", &self.list_focus)
            .key_context("List Dialog")
            .role(Role::Dialog)
            .aria_label(dialog.title.clone())
            .on_action(cx.listener(|shell, _: &SubmitDialog, window, cx| {
                shell.submit_overlay_dialog(window, cx);
            }))
            .w(width)
            .p_0()
            .overflow_hidden()
            .max_h(tallest_dialog(top, height))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .px(px(20.))
                    .pt(px(18.))
                    .pb(px(14.))
                    .child(header),
            )
            .when_some(caution, |popup, caution| {
                popup.child(div().flex_none().px(px(20.)).pb(px(12.)).child(caution))
            })
            .when(has_middle, |popup| {
                popup.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .flex_col()
                        .gap(px(10.))
                        .px(px(20.))
                        .pb(px(16.))
                        .when(!body.is_empty(), |section| {
                            section.child(dialog_body("details", body, &dialog.scroll, cx))
                        })
                        .when_some(dialog.field.as_ref(), |section, field| {
                            let input = ui::input(field).disabled(its.waits);
                            let field = ui_inspector::field(dialog.title.clone(), input);
                            section.child(field.flex_none())
                        })
                        .children(dialog.option.as_ref().map(|option| option.render(cx)))
                        .children(confirmation_says(its, cx)),
                )
            })
            .child({
                let suggest = dialog.suggest.as_ref().map(|suggest| {
                    let label = if suggest.waits {
                        "Suggesting"
                    } else {
                        "Suggest"
                    };
                    let off = suggest.waits || its.waits;
                    ui::button("suggest", label, Weight::Plain, cx)
                        .when(off, |button| button.opacity(0.5))
                        .children(ui_inspector::off(off))
                        .children(ui::working(suggest.waits, Weight::Plain, cx))
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.suggest_thread_title(window, cx);
                        }))
                });
                let cancel =
                    if let Some(owner) = signing_in_owner {
                        Some(ui::button("cancel", "Cancel", Weight::Plain, cx).on_click(
                            cx.listener(move |shell, _, _, cx| {
                                shell.stop_waiting_for(owner, cx);
                                cx.notify();
                            }),
                        ))
                    } else {
                        match dialog.other.clone() {
                            Other::Cancel if connect_step.is_some() => {
                                Some(ui::button("cancel", "Later", Weight::Plain, cx).on_click(
                                    cx.listener(|shell, _, window, cx| shell.dismiss(window, cx)),
                                ))
                            }
                            Other::Cancel if is_automation_review => {
                                let leave = if its.waits || its.is_over() {
                                    "Close"
                                } else {
                                    "Not now"
                                };
                                Some(ui::button("cancel", leave, Weight::Quiet, cx).on_click(
                                    cx.listener(move |shell, _, window, cx| {
                                        if leave == "Not now" {
                                            shell.decline_review(window, cx);
                                        } else {
                                            shell.dismiss(window, cx);
                                        }
                                    }),
                                ))
                            }
                            Other::Cancel => {
                                let leave = if its.waits || its.is_over() {
                                    "Close"
                                } else {
                                    "Cancel"
                                };
                                Some(ui::button("cancel", leave, Weight::Plain, cx).on_click(
                                    cx.listener(|shell, _, window, cx| shell.dismiss(window, cx)),
                                ))
                            }
                            Other::Page { name, url } => {
                                Some(ui::button("page", name, Weight::Plain, cx).on_click(
                                    cx.listener(move |shell, _, window, cx| {
                                        cx.open_url(url);
                                        shell.dismiss(window, cx);
                                    }),
                                ))
                            }
                        }
                    };
                let extra = dialog.extra_action.as_ref().map(|(label, run)| {
                    let run = run.clone();
                    ui::button("dialog-extra", label.clone(), Weight::Quiet, cx).on_click(
                        cx.listener(move |shell, _, window, cx| {
                            shell.dismiss(window, cx);
                            run(shell, window, cx);
                        }),
                    )
                });
                let confirm = agree.map(|button| {
                    let weight = if dialog.removes {
                        Weight::Danger
                    } else {
                        Weight::Main
                    };
                    ui::button("agree", button, weight, cx)
                        .when(!is_ready, |button| button.opacity(0.5))
                        .children(ui_inspector::off(!is_ready))
                        .children(ui::working(its.waits, weight, cx))
                        .on_click(cx.listener(|shell, _, window, cx| shell.agree(window, cx)))
                });
                let has_suggest = suggest.is_some();
                let row = div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .when(is_automation_review || has_suggest, |row| {
                        row.justify_between()
                    })
                    .when(!is_automation_review && !has_suggest, |row| {
                        row.justify_end()
                    })
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(look.line)
                    .bg(footer_bg);
                if has_suggest {
                    row.children(suggest).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .children(cancel)
                            .children(extra)
                            .children(confirm),
                    )
                } else {
                    row.children(cancel).children(extra).children(confirm)
                }
            })
            .on_mouse_down_out(cx.listener(|shell, _, window, cx| {
                shell.dismiss_once_read(window, cx);
            }));
        let box_ = ui::float(box_, ("dialog", its.opened), &self.holes, cx);
        centred(top, box_).into_any_element()
    }
}

fn key_lines() -> Vec<Line> {
    let line = |shortcut: keys::Shortcut| Line {
        right: keys::shown(shortcut.keys),
        ..Line::new(shortcut.name, move |_, window, cx| {
            window.dispatch_action(shortcut.action.boxed_clone(), cx)
        })
    };
    keys::shortcuts().into_iter().map(line).collect()
}

pub fn centred(top: Pixels, child: impl IntoElement) -> Div {
    div()
        .absolute()
        .top(top)
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(child)
}

pub fn tallest_dialog(top: Pixels, window: Pixels) -> Pixels {
    TALLEST_DIALOG.min(window - top - AROUND_A_DIALOG)
}

pub fn confirmation_says(its: &Confirmation, cx: &App) -> impl Iterator<Item = AnyElement> + use<> {
    let trouble = its.trouble.as_deref();
    let trouble = trouble.map(|why| dialog_trouble(why, cx).into_any_element());
    let says = its.review.as_ref().and_then(|it| it.says(cx));
    trouble
        .into_iter()
        .chain(says.map(IntoElement::into_any_element))
}

pub fn dialog_trouble(why: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("dialog-trouble")
        .flex_none()
        .max_h(MOST_TROUBLE)
        .overflow_y_scroll()
        .child(ui::trouble_line(why, cx))
}

fn more_below(cx: &App) -> Div {
    let ground = look(cx).pop;
    let fade = linear_gradient(
        180.,
        linear_color_stop(ground.opacity(0.), 0.),
        linear_color_stop(ground, 1.),
    );
    let words = div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .h(px(20.))
        .bg(ground)
        .text_size(px(12.))
        .text_color(look(cx).quiet)
        .child(
            ui::icon("chevron-down")
                .size(px(13.))
                .text_color(look(cx).quiet),
        )
        .child("More below");
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_end()
        .child(div().h(px(20.)).bg(fade))
        .child(words)
}

pub fn dialog_body(
    id: &'static str,
    body: Vec<AnyElement>,
    scroll: &ScrollHandle,
    cx: &App,
) -> Div {
    let gutter = px(14.);
    let body = div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(10.))
        .flex_grow(1.)
        .min_h_0()
        .mr(-gutter)
        .pr(gutter)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(body);
    let bar = div()
        .absolute()
        .top_0()
        .bottom_0()
        .right(-gutter)
        .w(BESIDE_ROWS)
        .child(scroll_bar(scroll));
    let (scroll, more) = (scroll.clone(), more_below(cx));
    let hint = canvas(
        move |bounds, window, cx| {
            let hidden = scroll.max_offset().y + scroll.offset().y;
            (hidden > px(1.)).then(|| {
                let mut more = more.into_any_element();
                more.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                more
            })
        },
        |_, more, window, cx| {
            if let Some(mut more) = more {
                more.paint(window, cx);
            }
        },
    );
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_grow(1.)
        .min_h_0()
        .child(body)
        .child(hint.absolute().inset_0())
        .child(bar)
}

fn without_a_bar(
    id: &'static str,
    rows: impl IntoIterator<Item = AnyElement>,
    scroll: &ScrollHandle,
    most: Pixels,
    gutter: Pixels,
) -> Div {
    let rows = div()
        .id(id)
        .flex()
        .flex_col()
        .mr(-gutter)
        .pr(gutter)
        .max_h(most)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(rows);
    div().relative().child(rows)
}

pub fn scroll_bar(scroll: &ScrollHandle) -> impl IntoElement + use<> {
    Scrollbar::vertical(scroll)
        .mode(ScrollbarMode::Always)
        .styles(|styles| {
            styles
                .track(|track| track.width(BESIDE_ROWS))
                .thumb(|thumb| thumb.width(px(3.)).inset(px(1.)))
        })
}

fn scrolling(
    id: &'static str,
    rows: impl IntoIterator<Item = AnyElement>,
    scroll: &ScrollHandle,
    most: Pixels,
    gutter: Pixels,
) -> Div {
    without_a_bar(id, rows, scroll, most, gutter).child(scroll_bar(scroll))
}

impl Kind {
    fn search(&self, lines: &[Line]) -> Option<String> {
        let what = match self {
            Self::Jump => return Some("Jump to anything, or search your threads".into()),
            Self::Projects => "projects",
            Self::Computers | Self::Devices => "devices",
            Self::Profiles => "profiles",
            Self::Themes => "themes",
            Self::Pages(_) => "pages",
            Self::Panels(_) => "panels",
            Self::Menu { of, .. } => (*of)?,
            Self::Picker(its) => return its.searches(),
            Self::Device
            | Self::Models
            | Self::Keys
            | Self::Choices
            | Self::Listeners
            | Self::Habitats(_)
            | Self::Channels
            | Self::Skills
            | Self::Mentions
            | Self::Servers => {
                return None;
            }
        };
        is_long(lines).then(|| format!("Search {what}").trim_end().to_owned())
    }
}

pub fn below(mut lines: Vec<Line>, below: impl IntoIterator<Item = Line>) -> Vec<Line> {
    if !lines.is_empty() {
        lines.push(Line::default().sits(Sits::Below));
    }
    lines.extend(below.into_iter().map(|line| line.sits(Sits::Below)));
    lines
}

fn is_long(lines: &[Line]) -> bool {
    let picks_by_key = lines.iter().any(|line| line.key.is_some());
    let choices = |lines: &[Line]| {
        let choices = lines.iter().filter(|line| line.can_be_chosen());
        choices.filter(|line| line.sits == Sits::InTheList).count()
    };
    let inside = lines.iter().map(|line| choices(&line.inside)).max();
    is_many(choices(lines)) || !picks_by_key && inside.is_some_and(is_many)
}

fn only_likely(mut lines: Vec<Line>) -> Vec<Line> {
    let is_choice = |line: &Line| line.can_be_chosen() && line.sits == Sits::InTheList;
    let before = lines.iter().take_while(|line| !is_choice(line)).count();
    let choices = &mut lines[before..];
    let count = choices.iter().take_while(|line| is_choice(line)).count();
    choices[..count].sort_by_key(|line| (!line.on, line.off));
    let usable = choices[..count].iter().filter(|line| line.on || !line.off);
    let likely = match usable.count() {
        0 => count,
        usable => usable,
    };
    lines.drain(before + likely.min(LIKELY)..before + count);
    lines
}

fn found(lines: Vec<Line>, typed: &str) -> Vec<Line> {
    let (below, lines): (Vec<_>, Vec<_>) =
        lines.into_iter().partition(|line| line.sits == Sits::Below);
    let lines = lines.into_iter().flat_map(Line::and_inside);
    let mut found: Vec<_> = lines
        .filter(Line::can_be_chosen)
        .filter_map(|line| Some((score(typed, &line.title, &line.also)?, line)))
        .collect();
    found.sort_by_key(|(score, _)| Reverse(*score));
    let found = found
        .into_iter()
        .map(|(_, line)| line.sits(Sits::InTheList));
    found.chain(below).collect()
}

fn first_on(lines: &[Line]) -> Option<usize> {
    lines
        .iter()
        .position(|line| line.on && line.can_be_chosen())
}

fn are_same(before: &[Line], after: &[Line]) -> bool {
    let is_same = |(was, is): (&Line, &Line)| was.is_same(is) && are_same(&was.inside, &is.inside);
    before.len() == after.len() && before.iter().zip(after).all(is_same)
}

fn moved_to(before: &[Line], after: &[Line], at: usize) -> Option<usize> {
    let was = before.get(at)?;
    after.iter().position(|line| line.is_same(was))
}

pub fn next(lines: &[Line], from: Option<usize>, by: isize) -> Option<usize> {
    let count = lines.len() as isize;
    let start = from.map_or(if by > 0 { -1 } else { count }, |at| at as isize);
    (1..=count)
        .map(|step| (start + by * step).rem_euclid(count) as usize)
        .find(|at| lines[*at].can_be_chosen())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn moving_skips_headings_and_goes_round() {
        let line = || Line::new("a", |_, _, _| {});
        let lines = [Line::heading("h"), line(), Line::heading("h"), line()];
        assert_eq!(next(&lines, None, 1), Some(1));
        assert_eq!(next(&lines, Some(1), 1), Some(3));
        assert_eq!(next(&lines, Some(3), 1), Some(1));
        assert_eq!(next(&lines, Some(1), -1), Some(3));
        assert_eq!(next(&[Line::heading("h")], None, 1), None);
        assert_eq!(next(&[], None, 1), None);
    }

    fn named(name: &str) -> Line {
        Line::new(name, |_, _, _| {})
    }

    fn titles(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.title.as_str()).collect()
    }

    #[test]
    fn a_choice_stays_on_its_line_when_others_come_and_go() {
        let before = ["Fable", "Opus", "Haiku"].map(named);
        let after = ["Fable", "Early", "Opus"].map(named);
        assert_eq!(moved_to(&before, &after, 0), Some(0));
        assert_eq!(moved_to(&before, &after, 1), Some(2));
        assert_eq!(moved_to(&before, &after, 2), None);
        assert_eq!(moved_to(&before, &after, 3), None);
        assert!(are_same(&before, &before) && !are_same(&before, &after));
        let opens = |inside: &[Line]| [Line::opens("More models", inside.to_vec())];
        assert!(!are_same(&opens(&before), &opens(&after)));
    }

    #[test]
    fn a_list_is_searched_only_once_its_long() {
        let devices = |count: usize| {
            let lines = (0..count).map(|at| named(&at.to_string())).collect();
            below(lines, [named("Add a device…")])
        };
        assert_eq!(Kind::Computers.search(&devices(8)), None);
        let words = Some("Search devices".to_owned());
        assert_eq!(Kind::Computers.search(&devices(9)), words);
        assert_eq!(Kind::Keys.search(&devices(9)), None);
        assert_eq!(Kind::Models.search(&devices(9)), None, "it'd hide some");

        let mut lines = vec![named("atlas"), Line::opens("With a tag", devices(9))];
        assert!(is_long(&lines), "what a line opens is searched too");
        lines[0].key = Some('1');
        assert!(!is_long(&lines), "but not where a key picks a line");
    }

    #[test]
    fn a_long_list_shows_only_whats_likely() {
        let off = Line {
            off: true,
            ..named("offline")
        };
        let on = Line {
            on: true,
            ..named("chosen")
        };
        let mut lines = vec![Line::heading("Runs on"), off];
        let few = below([lines.clone(), vec![on.clone()]].concat(), []);
        assert_eq!(titles(&only_likely(few)), ["Runs on", "chosen", ""]);
        assert_eq!(titles(&only_likely(lines.clone())), ["Runs on", "offline"]);

        lines.extend(["1", "2", "3", "4", "5"].map(named));
        lines.push(on);
        let likely = only_likely(below(lines, [named("Add")]));
        let expected = ["Runs on", "chosen", "1", "2", "3", "4", "", "Add"];
        assert_eq!(titles(&likely), expected);
    }

    #[test]
    fn what_sits_first_stays_there_whatever_is_chosen() {
        let on = Line {
            on: true,
            ..named("chosen")
        };
        let mut lines = vec![named("New").sits(Sits::First)];
        lines.extend(["1", "2", "3", "4", "5"].map(named));
        lines.push(on);
        let expected = ["New", "chosen", "1", "2", "3", "4"];
        assert_eq!(titles(&only_likely(lines.clone())), expected);
        assert_eq!(titles(&found(lines, "new")), ["New"]);
    }

    #[test]
    fn a_search_looks_inside_and_leaves_whats_always_below() {
        let tags = vec![named("Any gpu device"), named("Any mac device")];
        let mut lines = vec![Line::heading("Runs on"), named("big gpu"), named("gpu-1")];
        lines.push(Line::default().sits(Sits::BelowUntilYouSearch));
        let tags = Line::opens("With a tag", tags);
        lines.push(tags.sits(Sits::BelowUntilYouSearch));
        let lines = below(lines, [named("Add a device…")]);

        let gpu = found(lines.clone(), "gpu");
        let expected = ["gpu-1", "big gpu", "Any gpu device", "", "Add a device…"];
        assert_eq!(titles(&gpu), expected);
        assert_eq!(gpu[2].detail, "With a tag");
        let tagged = found(lines.clone(), "tag mac");
        assert_eq!(titles(&tagged), ["Any mac device", "", "Add a device…"]);
        let none = found(lines, "zzz");
        assert_eq!(titles(&none), ["", "Add a device…"]);
    }

    #[test]
    fn a_line_that_opens_says_whats_chosen_inside() {
        let line = |title: &str, on| Line {
            on,
            ..Line::new(title, |_, _, _| {})
        };
        let effort = Line::opens("Effort", vec![line("Low", false), line("High", true)]);
        assert_eq!((effort.right.as_str(), effort.on), ("High", true));
        let older = Line::opens("More models", vec![line("Opus 5", false)]);
        assert_eq!((older.right.as_str(), older.on), ("", false));
        let lines = [line("Fable", false), older, effort];
        assert_eq!(first_on(&lines), Some(2), "it can be chosen too");
        assert_eq!(next(&lines, Some(0), 1), Some(1));
    }
}
