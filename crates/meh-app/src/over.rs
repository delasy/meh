use crate::{
    jump::{self, Search},
    keys,
    look::look,
    names::{self, Named as _},
    notifications,
    panel::Permissions,
    picker::{self, Picking},
    rows::needs_you,
    settings::{habitat::HabitatOf, themes},
    setup::{Setup, servers::SERVER},
    shell::{At, Shell},
    skill_dialog::SkillDialog,
    ui::{self, Weight, sentence},
};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{component::input::InputState, *};
use meh_client::acts::{Act, NotDone};
use meh_client::find::is_many;
use meh_client::look::Theme;
use meh_client::pleasantries::{Moment, say};
use meh_client::query::LiveQuery;
use meh_client::usage::EachDayKept;
use meh_client::{pull_request::Tone, search::Quoted, sidebar::Place};
use meh_link::{client::ClientError, find::score};
use meh_proto::{id::ThreadId, profile::Harness, thread::State};
use std::{
    cmp::Reverse,
    pin::Pin,
    rc::Rc,
    time::{Duration, Instant},
};

pub type Then = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;
pub type Submit = Rc<dyn Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) -> Answer>;

pub type Asks = Pin<Box<dyn Future<Output = Result<(), ClientError>>>>;

pub type Starts = Box<dyn FnOnce(&mut Shell, usize, &mut Window, &mut Context<Shell>)>;

pub enum Answer {
    Done,
    Not(String),
    Waits(Wait),
    Does(Starts),
}

pub struct Wait {
    pub on: Asks,
    pub to: String,
    pub then: Then,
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
    HasChanged,
}

impl Tail {
    fn says(self) -> Option<&'static str> {
        match self {
            Self::Room => None,
            Self::TurnsOn => Some("Not turned on yet"),
            Self::HasChanged => Some("Off, since it changed"),
        }
    }

    fn draw(self, cx: &App) -> AnyElement {
        match self {
            Self::Room => Empty.into_any_element(),
            Self::TurnsOn => {
                let icon = ui::icon("plus").size(px(14.));
                icon.text_color(look(cx).quiet).into_any_element()
            }
            Self::HasChanged => needs_you(cx).into_any_element(),
        }
    }
}

fn room_for_marks(lines: &[Line]) -> Pixels {
    match lines.iter().any(|line| line.is_experimental) {
        true => px(84.),
        false => px(0.),
    }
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
    pub harness: Option<Harness>,
    pub mark: Option<(State, bool)>,
    pub pr: Option<(&'static str, Tone)>,
    pub theme: Option<Theme>,
    pub title: String,
    pub quiet_start: usize,
    pub detail: String,
    pub said: Option<Quoted>,
    pub right: String,
    pub age: String,
    pub is_over: bool,
    pub place: Option<Place>,
    pub meters: Vec<(String, f64, bool)>,
    pub off: bool,
    pub danger: bool,
    pub on: bool,
    pub ticks: Option<bool>,
    pub is_experimental: bool,
    pub note: bool,
    pub about: String,
    pub also: String,
    pub key: Option<char>,
    pub tail: Option<Tail>,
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
        self.then.is_some() || !self.inside.is_empty()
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
    Profiles,
    Models,
    Choices,
    Listeners,
    Habitats(HabitatOf),
    Channels,
    Themes,
    Skills,
    Servers,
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
const FEW_ROWS: Pixels = px(165.);
const AROUND_ROWS: Pixels = px(20.);
const FEWEST_ROWS: Pixels = px(45.);
const BESIDE_ROWS: Pixels = px(5.);
const AROUND_SEARCH: Pixels = px(147.);
const FEW_TALL_ROWS: Pixels = px(286.);
const TOO_SOON_TO_HAVE_READ: Duration = Duration::from_millis(600);
const OPENS_AFTER: Duration = Duration::from_millis(80);
const WAITS_ON_THE_WAY_IN: Duration = Duration::from_millis(250);

pub struct Dialog {
    opened: usize,
    pub title: String,
    pub text: String,
    is_experimental: bool,
    permissions: Vec<Permissions>,
    pub commands: Vec<(String, String)>,
    scroll: ScrollHandle,
    pub field: Option<Entity<InputState>>,
    other: Other,
    removes: bool,
    read_first: Option<Instant>,
    pub button: String,
    pub then: Submit,
    trouble: Option<String>,
    waits: bool,
}

impl Dialog {
    fn is_ready(&self) -> bool {
        !self.waits
    }

    fn just_opened(&self) -> bool {
        let opened = self.read_first;
        opened.is_some_and(|opened| opened.elapsed() < TOO_SOON_TO_HAVE_READ)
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

pub enum Over {
    List(Box<List>),
    Dialog(Dialog),
    Skill(SkillDialog),
    Notifications(notifications::Popover),
}

impl Over {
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
        self.leave_over(window, cx);
        self.let_go_of_page(cx);
        let search = kind.search(&self.all_lines(&kind, "", cx));
        let field = search.map(|placeholder| self.new_field(placeholder, "", window, cx));
        match &field {
            Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
            None => self.list_focus.focus(window, cx),
        }
        self.put_over(kind, field);
        self.follow_models(cx);
        let lines = self.lines(cx);
        let start = first_on(&lines);
        self.choose(start.or_else(|| next(&lines, None, 1)).unwrap_or(0));
        cx.notify();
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
        self.over = Some(Over::List(Box::new(List {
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
        if let Some(Over::List(list)) = &mut self.over {
            list.thread = Some(thread);
        }
    }

    pub fn has_menu_of(&self, thread: ThreadId) -> bool {
        matches!(&self.over, Some(Over::List(list)) if list.thread == Some(thread))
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
            Some(Over::List(_)) => {
                self.search_typed(cx);
                let first = next(&self.lines(cx), None, 1).unwrap_or(0);
                self.choose(first);
            }
            Some(Over::Dialog(dialog)) => dialog.trouble = None,
            Some(Over::Skill(_) | Over::Notifications(_)) | None => {}
        }
        cx.notify();
    }

    pub fn choose(&mut self, at: usize) {
        if let Some(Over::List(list)) = &mut self.over {
            list.chosen = at;
            list.inside = None;
            list.pointed = None;
            let is_first = at <= 1 || at == NOTHING;
            list.scroll.scroll_to_item(if is_first { 0 } else { at });
        }
    }

    pub fn follow_models(&mut self, cx: &App) {
        let is_picking =
            matches!(&self.over, Some(Over::List(list)) if matches!(list.kind, Kind::Models));
        let after = match is_picking {
            true => self.model_lines(cx),
            false => return,
        };
        let Some(Over::List(list)) = &mut self.over else {
            return;
        };
        let before = std::mem::replace(&mut list.models, after.clone());
        if !are_same(&before, &after) {
            self.follow_choice(&before, &after);
        }
    }

    fn follow_choice(&mut self, before: &[Line], after: &[Line]) {
        let Some(Over::List(list)) = &mut self.over else {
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
        let Some(Over::List(list)) = &mut self.over else {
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
        let Some(Over::List(list)) = &mut self.over else {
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
        let Some(Over::List(list)) = &mut self.over else {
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
                if let Some(Over::List(list)) = &mut shell.over {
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
        if let Some(Over::List(list)) = &mut self.over {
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
        let Some(Over::List(list)) = &self.over else {
            return None;
        };
        let typed = list.field.as_ref().map(|field| field.read(cx).value());
        typed.is_none_or(|typed| typed.is_empty()).then_some(list)
    }

    pub fn go_out(&mut self, cx: &mut Context<Self>) {
        if self.list_by_arrows(cx).is_none() {
            return cx.propagate();
        }
        if let Some(Over::List(list)) = &mut self.over
            && list.inside.take().is_some()
        {
            cx.notify();
        }
    }

    pub fn pick_by_key(&mut self, key: char, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let line = lines.into_iter().find(|line| line.key == Some(key));
        if let Some(run) = line.and_then(|line| line.then) {
            self.take(&run, window, cx);
        }
    }

    fn take(&mut self, run: &Then, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Over::List(list)) = &self.over
            && matches!(list.kind, Kind::Picker(_))
        {
            if let Some(field) = list.field.clone() {
                field.update(cx, |field, cx| field.focus(window, cx));
            }
            return run(self, window, cx);
        }
        self.over = None;
        self.focus_main(window, cx);
        run(self, window, cx);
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
        self.leave_over(window, cx);
        self.let_go_of_page(cx);
        self.list_focus.focus(window, cx);
        self.over = Some(Over::Dialog(Dialog {
            opened: self.next_opened(),
            title: title.into(),
            text: text.into(),
            is_experimental: false,
            permissions: vec![],
            commands,
            scroll: ScrollHandle::new(),
            field: None,
            other: Other::Cancel,
            removes: false,
            read_first: None,
            button: button.into(),
            then: Rc::new(move |shell, _, window, cx| {
                run(shell, window, cx);
                Answer::Done
            }),
            trouble: None,
            waits: false,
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
        if let Some(Over::Dialog(dialog)) = &mut self.over {
            dialog.removes = true;
        }
    }

    pub fn has_to_be_read_first(&mut self) {
        if let Some(Over::Dialog(dialog)) = &mut self.over {
            dialog.read_first = Some(Instant::now());
        }
    }

    pub fn shows_permissions(&mut self, permissions: Vec<Permissions>) {
        if let Some(Over::Dialog(dialog)) = &mut self.over {
            dialog.permissions = permissions;
        }
    }

    pub fn marks_as_experimental(&mut self, is_experimental: bool) {
        if let Some(Over::Dialog(dialog)) = &mut self.over {
            dialog.is_experimental = is_experimental;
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
        if let Some(Over::Dialog(dialog)) = &mut self.over {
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
        if let Some(Over::Dialog(Dialog { field, .. })) = &self.over
            && let Some(field) = field
        {
            field.update(cx, |field, cx| field.set_masked(true, window, cx));
        }
    }

    pub fn names_the_dialog(&mut self, text: &str, button: &str) {
        if let Some(Over::Dialog(dialog)) = &mut self.over {
            (dialog.text, dialog.button) = (text.into(), button.into());
        }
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
        self.leave_over(window, cx);
        self.let_go_of_page(cx);
        let field = self.new_field("", value, window, cx);
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.over = Some(Over::Dialog(Dialog {
            opened: self.next_opened(),
            title: title.into(),
            text: String::new(),
            is_experimental: false,
            permissions: vec![],
            commands: vec![],
            scroll: ScrollHandle::new(),
            field: Some(field),
            other: Other::Cancel,
            removes: false,
            read_first: None,
            button: button.into(),
            then: Rc::new(move |shell, typed, window, cx| run(shell, typed, window, cx).into()),
            trouble: None,
            waits: false,
        }));
        cx.notify();
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_offering_servers() {
            if self.list_focus.is_focused(window) {
                self.focus_setup(window, cx);
            }
            return self.close_servers(cx);
        }
        self.leave_skills(cx);
        if self.over.is_some() {
            self.focus_main(window, cx);
            self.leave_over(window, cx);
            cx.notify();
        } else if self.is_side_wide() {
            self.side.wide = false;
            cx.notify();
        } else if self.setup.as_ref().is_some_and(Setup::closable) {
            self.close_setup(window, cx);
        }
    }

    pub fn lines(&self, cx: &App) -> Vec<Line> {
        let Some(Over::List(list)) = &self.over else {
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
            "" if matches!(list.kind, Kind::Picker(_)) => lines,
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
            Kind::Profiles => self.profile_lines(cx),
            Kind::Models => self.model_lines(cx),
            Kind::Choices => self.choice_lines(cx),
            Kind::Listeners => self.listener_lines(cx),
            Kind::Habitats(of) => self.habitat_lines(*of, cx),
            Kind::Channels => self.channel_lines(cx),
            Kind::Themes => self.theme_lines(cx),
            Kind::Skills => self.skill_lines(cx),
            Kind::Servers => self.server_lines(cx),
        }
    }

    pub fn move_choice(&mut self, by: isize, cx: &mut Context<Self>) {
        if matches!(self.over, Some(Over::Notifications(_))) {
            return self.step_notification(by, cx);
        }
        let lines = self.lines(cx);
        let Some(Over::List(list)) = &mut self.over else {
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
            self.choose(to);
            cx.notify();
        }
    }

    pub fn take_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_enter_for_sending(cx) {
            self.over = None;
            return self.send(window, cx);
        }
        if self.is_offering_servers()
            && matches!(&self.over, Some(Over::List(list)) if list.chosen == NOTHING)
        {
            self.close_servers(cx);
            return self.setup_next(window, cx);
        }
        self.take_chosen(window, cx);
    }

    pub fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&self.over, Some(Over::List(list)) if list.chosen == NOTHING) {
            self.choose(0);
        }
        self.take_chosen(window, cx);
    }

    fn take_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.over {
            Some(Over::List(list)) => {
                let lines = self.lines(cx);
                let inside = list.inside.as_ref();
                let inside = inside.and_then(|i| lines.get(i.of)?.inside.get(i.chosen?));
                let line = inside.or_else(|| lines.get(list.chosen));
                match line.and_then(|line| line.then.clone()) {
                    Some(run) => self.take(&run, window, cx),
                    None => self.go_in(cx),
                }
            }
            Some(Over::Dialog(dialog)) => {
                let typing = dialog
                    .field
                    .as_ref()
                    .is_some_and(|field| field.focus_handle(cx).is_focused(window));
                let on_a_button = !typing && !self.list_focus.is_focused(window);
                if on_a_button || dialog.removes {
                    cx.propagate();
                } else {
                    self.agree(window, cx);
                }
            }
            Some(Over::Skill(_))
                if self.list_focus.is_focused(window) && self.open_skill_asks() =>
            {
                self.turn_open_skill_on(window, cx);
            }
            Some(Over::Skill(_)) => cx.propagate(),
            Some(Over::Notifications(_)) => self.take_notification(window, cx),
            None => {}
        }
    }

    fn agree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Over::Dialog(dialog)) = &self.over else {
            return;
        };
        let typed = dialog
            .field
            .as_ref()
            .map(|field| field.read(cx).value().trim().to_owned());
        if !dialog.is_ready()
            || dialog.just_opened()
            || typed.as_ref().is_some_and(String::is_empty)
        {
            return;
        }
        let Some(Over::Dialog(mut dialog)) = self.over.take() else {
            return;
        };
        self.focus_main(window, cx);
        let run = dialog.then.clone();
        match run(self, typed.unwrap_or_default(), window, cx) {
            Answer::Done => {}
            Answer::Not(why) => {
                dialog.trouble = Some(why);
                self.ask_again(dialog, window, cx);
            }
            Answer::Waits(Wait { on, to, then }) => {
                let opened = self.waits(dialog, window, cx);
                self.ask_either(on, window, cx, move |shell, answer, window, cx| {
                    let why = answer.err();
                    let is_open = shell.closes(opened, why.as_deref(), window, cx);
                    match why {
                        None => then(shell, window, cx),
                        Some(why) if !is_open => {
                            shell.failed(format!("Couldn't {to}"), &why, cx);
                        }
                        Some(_) => {}
                    }
                });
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
        self.over = Some(Over::Dialog(dialog));
        self.point_top(window, cx);
    }

    fn waits(&mut self, mut dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) -> usize {
        dialog.waits = true;
        let opened = dialog.opened;
        self.ask_again(dialog, window, cx);
        opened
    }

    fn closes(
        &mut self,
        opened: usize,
        why_not: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dialog = match &mut self.over {
            Some(Over::Dialog(dialog)) if dialog.opened == opened => dialog,
            _ => return false,
        };
        match why_not {
            Some(why) => (dialog.trouble, dialog.waits) = (Some(sentence(why)), false),
            None => self.dismiss(window, cx),
        }
        true
    }

    pub fn render_over(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let element = match self.over.as_ref()? {
            Over::List(list) => {
                let lines = self.lines(cx);
                if matches!(list.kind, Kind::Servers) {
                    if lines.is_empty() {
                        return None;
                    }
                    if self.spots.width_of(SERVER) == px(0.) {
                        window.request_animation_frame();
                        return None;
                    }
                }
                let inside = self.render_inside(list, &lines, window, cx);
                let list = self.render_list(list, &lines, window, cx);
                div()
                    .absolute()
                    .inset_0()
                    .child(list)
                    .children(inside)
                    .into_any_element()
            }
            Over::Dialog(dialog) => self.render_dialog(dialog, window, cx),
            Over::Skill(dialog) => self.render_skill_dialog(dialog, window, cx),
            Over::Notifications(popover) => self.render_unread(popover, window, cx),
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
            self.render_line(Level::Inside, at, line, chosen, Shape::Short, cx)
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
        let has_preview = matches!(list.kind, Kind::Jump) && jump::has_room_beside(size.width);
        let (width, most) = match list.kind {
            Kind::Menu { .. } => (ui::MENU + room_for_marks(lines), px(420.)),
            Kind::Picker(_) => (picker::WIDTH, px(420.)),
            Kind::Jump if has_preview => (px(760.), jump::ALL_BEFORE_YOU_TYPE),
            Kind::Jump => (px(560.), jump::ALL_BEFORE_YOU_TYPE),
            Kind::Keys => (px(400.), px(560.)),
            Kind::Profiles if !lines.is_empty() => (px(400.), px(420.)),
            Kind::Profiles | Kind::Device => (px(320.), px(420.)),
            Kind::Projects | Kind::Computers => (px(340.), px(420.)),
            Kind::Choices => (px(300.), px(420.)),
            Kind::Listeners => (px(380.), px(420.)),
            Kind::Habitats(_) | Kind::Channels => (px(310.), px(420.)),
            Kind::Themes => (themes::WIDTH, px(420.)),
            Kind::Skills => {
                let room = self.spots.over_first(&["composer"]).y - AROUND_ROWS;
                let widest = self.spots.width_of("composer");
                (px(520.).min(widest), px(292.).min(room).max(FEWEST_ROWS))
            }
            Kind::Servers => {
                let below = size.height - self.spots.menu_from_the_left(SERVER).y - AROUND_ROWS;
                let most = if is_many(lines.len()) {
                    FEW_ROWS
                } else {
                    px(420.)
                };
                (
                    self.spots.width_of(SERVER),
                    most.min(below).max(FEWEST_ROWS),
                )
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
            _ => size.height * 0.65,
        };
        let glance = match list.kind {
            Kind::Device => self.render_device_glance(cx),
            Kind::Profiles => self.render_profile_glance(!lines.is_empty(), cx),
            _ => None,
        };
        let only_a_glance = glance.is_some() && lines.is_empty() && list.field.is_none();
        let mut rows: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let chosen = at == list.chosen;
                self.render_line(Level::List, at, line, chosen, shape, cx)
            })
            .collect();
        let above = lines
            .iter()
            .take_while(|line| matches!(line.sits, Sits::First | Sits::InTheList));
        let below = rows.split_off(above.count());
        let nothing_found = rows.is_empty() && list.field.is_some();
        let most = most.min(room);
        let rows = match list.kind {
            Kind::Jump => without_a_bar("lines", rows, &list.scroll, most, BESIDE_ROWS),
            _ => scrolling("lines", rows, &list.scroll, most, BESIDE_ROWS),
        };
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
            .track_focus(&self.list_focus)
            .w(width.min(size.width - px(24.)))
            .when(matches!(list.kind, Kind::Servers), |popup| {
                popup.bg(look(cx).raise_2)
            })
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
                    false => jump::render_field(field, cx),
                }))
            })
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
            .children(below)
            .when(matches!(list.kind, Kind::Models), |popup| {
                popup.children(self.render_model_notes(cx))
            })
            .child(self.spots.record_borderless("list".into()))
            .on_mouse_down_out(cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                let inside = match &shell.over {
                    Some(Over::List(list)) => list.inside.is_some(),
                    _ => false,
                };
                let is_typing =
                    shell.is_offering_servers() && shell.spots.is_on(SERVER, event.position);
                if !is_typing && (!inside || !shell.spots.is_on("inside", event.position)) {
                    shell.dismiss(window, cx);
                }
            }));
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
            Kind::Servers => anchored()
                .position(self.spots.menu_from_the_left(SERVER))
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
            Kind::Projects if matches!(self.at, At::Extension(..)) => anchored()
                .position(self.spots.menu_from_the_left("project"))
                .snap_to_window_with_margin(px(8.))
                .child(box_)
                .into_any_element(),
            kind => {
                let chip = match kind {
                    Kind::Projects => "project",
                    Kind::Computers | Kind::Device => "where",
                    Kind::Profiles => "profile",
                    Kind::Models => "model",
                    Kind::Skills => "composer",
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
        level: Level,
        at: usize,
        line: &Line,
        chosen: bool,
        shape: Shape,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tall = shape == Shape::Tall;
        let said = line.said.as_ref();
        let said = said.filter(|_| shape != Shape::BesidePreview);
        let look = look(cx);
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
        let lead = line
            .icon
            .map(|name| {
                ui::icon(name)
                    .size(px(15.))
                    .text_color(look.quiet)
                    .into_any_element()
            })
            .or_else(|| {
                line.harness
                    .map(|harness| ui::agent(harness, &look).into_any_element())
            })
            .or_else(|| {
                line.mark
                    .map(|(state, is_working)| ui::mark(state, is_working, &look, cx))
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
                .child(jump::render_said_in_a_row(said, &look))
        } else if line.detail.is_empty() && !tall {
            div()
                .flex_1()
                .min_w_0()
                .child(titled(line, cx).text_color(title))
        } else if tall {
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
                let shown = key.to_ascii_uppercase().to_string();
                hint.child(shown).into_any_element()
            })
        };
        let has_room = shape != Shape::BesidePreview || line.age.is_empty();
        let has_right = has_room && !line.right.is_empty();
        let run = line.then.clone();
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
            .when(!line.meters.is_empty(), |row| {
                let each = line.meters.iter().map(|(window, left, old)| {
                    let number = if *old { look.faint } else { look.quiet };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .h(px(18.))
                        .text_size(px(12.))
                        .text_color(look.beside(chosen))
                        .child(div().flex_1().text_right().child(window.clone()))
                        .child(ui::meter(*left, 36., *old, &look))
                        .child(
                            div()
                                .w(px(30.))
                                .text_right()
                                .text_color(number)
                                .child(format!("{left:.0}%")),
                        )
                });
                row.child(div().flex_none().flex().flex_col().children(each))
            })
            .when(has_right, |row| {
                row.child(
                    div()
                        .flex_none()
                        .max_w(px(190.))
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
                    .w(px(14.))
                    .when(two, |tail| tail.h(px(18.)))
                    .child(tail)
            }))
            .on_mouse_move(cx.listener(move |shell, event: &MouseMoveEvent, _, cx| {
                shell.point_at(level, at, event.position.x, cx)
            }))
            .on_hover(cx.listener(move |shell, on: &bool, _, _| {
                if !on && level == Level::List {
                    shell.point_away(at);
                }
            }))
            .on_click(cx.listener(move |shell, _, window, cx| match &run {
                Some(run) => shell.take(run, window, cx),
                None => shell.open_inside(at, None, cx),
            }))
            .into_any_element()
    }

    fn render_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let (width, around) = match dialog.permissions.is_empty() {
            true => (px(400.), px(400.)),
            false => (px(480.), px(364.)),
        };
        let details_height = (window.viewport_size().height - around).clamp(px(140.), px(460.));
        let box_ = ui::popup(cx)
            .id("over")
            .key_context("List")
            .track_focus(&self.list_focus)
            .role(Role::Dialog)
            .w(width)
            .p(px(18.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().min_w_0().child(dialog.title.clone()))
                    .children(dialog.is_experimental.then(|| {
                        let mark = ui::experimental(cx);
                        mark.font_weight(FontWeight::NORMAL)
                    })),
            )
            .when(!dialog.text.is_empty(), |popup| {
                popup.child(
                    div()
                        .text_color(look.quiet)
                        .line_height(relative(1.5))
                        .child(dialog.text.clone()),
                )
            })
            .when(
                !dialog.commands.is_empty() || !dialog.permissions.is_empty(),
                |popup| {
                    let permissions = dialog.permissions.iter().map(|it| it.render(cx));
                    let permissions: Vec<_> = permissions.collect();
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
                    let (scroll, most) = (&dialog.scroll, details_height);
                    popup.child(scrolling(
                        "details",
                        permissions.into_iter().chain(commands),
                        scroll,
                        most,
                        px(14.),
                    ))
                },
            )
            .when_some(dialog.field.as_ref(), |popup, field| {
                let input = ui::input(field).disabled(dialog.waits);
                popup.child(names::field(dialog.title.clone(), input).py(px(4.)))
            })
            .children(dialog.trouble.as_ref().map(|why| ui::trouble_line(why, cx)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .pt(px(8.))
                    .children(match dialog.other.clone() {
                        Other::Cancel => {
                            let leave = if dialog.waits { "Close" } else { "Cancel" };
                            Some(ui::button("cancel", leave, Weight::Plain, cx).on_click(
                                cx.listener(|shell, _, window, cx| shell.dismiss(window, cx)),
                            ))
                        }
                        Other::Page { name, url } => Some(
                            ui::button("page", name, Weight::Plain, cx).on_click(cx.listener(
                                move |shell, _, window, cx| {
                                    cx.open_url(url);
                                    shell.dismiss(window, cx);
                                },
                            )),
                        ),
                    })
                    .child(
                        ui::button("agree", dialog.button.clone(), Weight::Main, cx)
                            .when(!dialog.is_ready(), |button| button.opacity(0.5))
                            .children(names::off(!dialog.is_ready()))
                            .children(ui::working(dialog.waits, Weight::Main, cx))
                            .on_click(cx.listener(|shell, _, window, cx| shell.agree(window, cx))),
                    ),
            )
            .on_mouse_down_out(cx.listener(|shell, _, window, cx| {
                let just_opened =
                    matches!(&shell.over, Some(Over::Dialog(dialog)) if dialog.just_opened());
                if !just_opened {
                    shell.dismiss(window, cx);
                }
            }));
        let box_ = ui::float(box_, ("dialog", dialog.opened), &self.holes, cx);
        centred(px(160.), box_).into_any_element()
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
            Self::Computers => "devices",
            Self::Profiles => "profiles",
            Self::Themes => "themes",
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
