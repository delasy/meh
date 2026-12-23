use crate::{
    logos,
    look::{Look, MONO, button_ground, button_pointed_at, look, mix},
    middle_click::MiddleClick as _,
    motion::{self, News},
    names::{self, Named as _},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        Sizable as _, Size,
        input::{Input, InputState},
        text::{TextView, TextViewStyle},
    },
    *,
};
pub use meh_client::words::sentence;
use meh_client::{
    harness::agent_icon,
    look::Colours,
    pleasantries::{Moment, say},
    pull_request::Tone,
};
use meh_proto::{profile::Harness, thread::State};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub struct Holes(pub Rc<RefCell<Vec<Bounds<Pixels>>>>, pub Rc<Cell<bool>>);

impl Holes {
    pub fn record(&self) -> impl IntoElement + use<> {
        let holes = self.0.clone();
        canvas(
            move |bounds, _, _| holes.borrow_mut().push(bounds),
            |_, (), _, _| {},
        )
        .absolute()
        .inset(px(-1.))
    }
}

#[derive(Clone, Default)]
pub struct Spots(Rc<RefCell<HashMap<ElementId, Bounds<Pixels>>>>);

pub const MENU: Pixels = px(236.);
pub const CONTROL: Pixels = px(14.);
pub const MARK: Pixels = px(11.);

impl Spots {
    pub fn record(&self, id: ElementId) -> impl IntoElement + use<> {
        self.record_past(px(1.), id)
    }

    pub fn record_borderless(&self, id: ElementId) -> impl IntoElement + use<> {
        self.record_past(px(0.), id)
    }

    fn record_past(&self, border: Pixels, id: ElementId) -> impl IntoElement + use<> {
        let spots = self.0.clone();
        canvas(
            move |bounds, _, _| {
                spots.borrow_mut().insert(id, bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset(-border)
    }

    fn of(&self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        self.0.borrow().get(&id.into()).copied().unwrap_or_default()
    }

    pub fn has(&self, id: impl Into<ElementId>, at: Point<Pixels>) -> bool {
        self.of(id).contains(&at)
    }

    pub fn menu(&self, id: impl Into<ElementId>) -> Point<Pixels> {
        let bounds = self.of(id);
        point(bounds.right() - MENU, bounds.bottom() + px(4.))
    }

    pub fn menu_from_the_left(&self, id: impl Into<ElementId>) -> Point<Pixels> {
        let bounds = self.of(id);
        point(bounds.left(), bounds.bottom() + px(4.))
    }

    pub fn over_first(&self, ids: &[&'static str]) -> Point<Pixels> {
        let spots = self.0.borrow();
        let bounds = ids.iter().find_map(|id| spots.get(&ElementId::from(*id)));
        let bounds = bounds.copied().unwrap_or_default();
        point(bounds.left(), bounds.top() - px(8.))
    }

    pub fn width_of(&self, id: &'static str) -> Pixels {
        self.of(id).size.width
    }

    pub fn beside(
        &self,
        row: impl Into<ElementId>,
        list: &'static str,
        width: Pixels,
        room: Pixels,
    ) -> (Anchor, Point<Pixels>) {
        let (row, list) = (self.of(row), self.of(list));
        let (gap, edge) = (px(4.), px(8.));
        let top = row.top() - px(6.);
        if list.right() + gap + width + edge <= room {
            (Anchor::TopLeft, point(list.right() + gap, top))
        } else {
            (Anchor::TopRight, point(list.left() - gap, top))
        }
    }

    pub fn is_on(&self, id: &'static str, at: Point<Pixels>) -> bool {
        self.of(id).contains(&at)
    }

    pub fn is_right_of(&self, id: &'static str, other: &'static str) -> bool {
        self.of(id).left() > self.of(other).left()
    }

    pub fn forget(&self, ids: &[&'static str]) {
        let mut spots = self.0.borrow_mut();
        for id in ids {
            spots.remove(&ElementId::from(*id));
        }
    }
}

pub fn even_digits() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

pub fn has_icon(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_name = !name.is_empty() && name.chars().all(is_plain);
    let is_in_the_app = || {
        let asset = logos::Assets.load(&format!("icons/{name}.svg"));
        matches!(asset, Ok(Some(_)))
    };
    is_name && (logos::brought(name).is_some() || is_in_the_app())
}

pub fn known_icon(name: &str) -> &'static str {
    static KNOWN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    if !has_icon(name) {
        return "puzzle";
    }
    let mut known = KNOWN.lock().unwrap();
    if let Some(icon) = known.get(name) {
        return icon;
    }
    let icon: &'static str = Box::leak(name.into());
    known.insert(icon);
    icon
}

pub fn icon(name: &str) -> Svg {
    let drawing = match logos::brought(name) {
        Some(brought) => svg().data(&brought),
        None => svg().path(SharedString::from(format!("icons/{name}.svg"))),
    };
    drawing.size(px(16.)).flex_none()
}

pub fn pr(name: &'static str, tone: Tone, look: &Look) -> Svg {
    icon(name).text_color(look.tone(tone))
}

pub fn mark(state: State, is_working: bool, look: &Look, cx: &App) -> AnyElement {
    let dot = |colour| icon("dot").size(px(8.)).text_color(colour);
    let outline = |name| icon(name).size(MARK).text_color(look.ring);
    let mark = match state {
        State::NeedsYou => dot(look.needs_you),
        State::Failed => dot(look.failed),
        State::Unread => dot(look.news),
        State::Working => outline("ring"),
        State::Later => outline("ring-later"),
        State::Quiet => return div().into_any_element(),
    };
    if is_working {
        motion::flash(mark, cx).into_any_element()
    } else {
        mark.into_any_element()
    }
}

pub fn dot(colour: Rgba) -> Div {
    div().size(px(8.)).rounded_full().bg(colour)
}

pub fn live_mark(
    state: State,
    is_working: bool,
    id: impl Into<SharedString>,
    news: &News,
    look: &Look,
    cx: &App,
) -> AnyElement {
    let mark = mark(state, is_working, look, cx);
    match news.of(id, state, motion::SLOW, cx) {
        Some(news) if state == State::NeedsYou => motion::ripple(mark, look.needs_you, news, cx),
        _ => mark,
    }
}

pub fn spinner(look: &Look) -> AnyElement {
    turning(icon("loader-circle").size(px(13.)), look.quiet)
}

pub fn turning(icon: Svg, colour: Rgba) -> AnyElement {
    motion::turn(icon.text_color(colour)).into_any_element()
}

const BUTTON_SIDES: f32 = 11.;
const BUTTON_EDGE: f32 = 1.;
const TAG_SIDES: f32 = 7.;

pub const AGENT: Pixels = px(15.);

pub fn agent(harness: Harness, look: &Look) -> Svg {
    icon(&agent_icon(harness)).size(AGENT).text_color(look.code)
}

pub const OLD: f32 = 0.6;

pub fn meter(left: f64, width: f32, old: bool, look: &Look) -> Div {
    let share = (left / 100.).clamp(0., 1.) as f32;
    let level = div().h_full().w(relative(share)).rounded_full();
    let level = level.bg(look.quiet).when(old, |level| level.opacity(OLD));
    let track = div().flex_none().w(px(width)).h(px(4.)).rounded_full();
    track.bg(look.raise_3).child(level)
}

pub trait Ring: StatefulInteractiveElement + Styled + Sized {
    fn ring(self, color: impl Into<Hsla>) -> Self {
        let color = color.into();
        self.border_1()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(color))
    }

    fn ring_outside(self, look: &Colours<Rgba>) -> Self {
        let edge = |color: Rgba, spread: f32| {
            BoxShadow::new(px(0.), px(0.), color.into()).spread_radius(px(spread))
        };
        let ring = vec![edge(look.focus, 3.), edge(look.ink, 1.5)];
        self.focus_visible(move |style| style.shadow(ring))
    }
}

impl Ring for Stateful<Div> {}

pub trait Lit: InteractiveElement + Styled + Sized {
    fn lit(self, chosen: Option<Rgba>, pointed: Rgba) -> Self {
        match chosen {
            Some(chosen) => self.bg(chosen),
            None => self.hover(|style| style.bg(pointed)),
        }
    }
}

impl Lit for Stateful<Div> {}

pub fn steady(label: SharedString, on: bool) -> Div {
    let widest = div().invisible().font_weight(FontWeight::SEMIBOLD);
    div()
        .relative()
        .flex_none()
        .child(widest.child(label.clone()))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .when(on, |label| label.font_weight(FontWeight::SEMIBOLD))
                .child(label),
        )
}

const PRESSED: f32 = 0.7;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Main,
    Plain,
    Quiet,
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    weight: Weight,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    button_named(id, label.clone(), label, weight, cx)
}

pub fn button_named(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    label: impl Into<SharedString>,
    weight: Weight,
    cx: &App,
) -> Stateful<Div> {
    button_on(&look(cx), id, name, label, weight)
}

pub fn button_on(
    look: &Colours<Rgba>,
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    label: impl Into<SharedString>,
    weight: Weight,
) -> Stateful<Div> {
    let label = label.into();
    let (ground, pointed_at) = (button_ground(look), button_pointed_at(look));
    let words = look.text;
    let base = div()
        .id(id.into())
        .role(Role::Button)
        .named(name.into())
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .rounded(px(6.))
        .text_size(CONTROL)
        .cursor_pointer()
        .active(|style| style.opacity(PRESSED))
        .child(div().min_w_0().truncate().child(label));
    match weight {
        Weight::Main => base
            .ring_outside(look)
            .px(px(BUTTON_SIDES + BUTTON_EDGE))
            .bg(look.text)
            .text_color(look.ink)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|style| style.opacity(0.9)),
        Weight::Plain => base
            .ring(look.focus)
            .px(px(BUTTON_SIDES))
            .bg(ground)
            .text_color(words)
            .hover(|style| style.bg(pointed_at)),
        Weight::Quiet => base
            .ring(look.focus)
            .px(px(BUTTON_SIDES))
            .text_color(words)
            .hover(|style| style.bg(ground)),
    }
}

pub trait Hangs: Styled + Sized {
    fn hangs_left(self) -> Self {
        self.ml(px(-BUTTON_SIDES - BUTTON_EDGE))
    }

    fn hangs_right(self) -> Self {
        self.mr(px(-BUTTON_SIDES - BUTTON_EDGE))
    }
}

impl Hangs for Stateful<Div> {}

pub fn select(
    id: impl Into<ElementId>,
    lead: Option<AnyElement>,
    words: impl Into<SharedString>,
    spots: &Spots,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let (id, words) = (id.into(), words.into());
    div()
        .id(id.clone())
        .role(Role::Button)
        .named(words.clone())
        .tab_index(0)
        .relative()
        .flex()
        .flex_none()
        .max_w_full()
        .items_center()
        .gap(px(7.))
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .bg(button_ground(&look))
        .text_size(CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(button_pointed_at(&look)))
        .active(|style| style.opacity(PRESSED))
        .ring(look.focus)
        .children(lead)
        .when(!words.is_empty(), |select| {
            select.child(div().min_w_0().truncate().child(words))
        })
        .child(icon("chevron-down").size(px(12.)).text_color(look.quiet))
        .child(spots.record(id))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    Some,
    On,
}

impl From<bool> for Tick {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    checkbox_of(id, label, on.into(), cx)
}

pub fn checkbox_of(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tick: Tick,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    ticked(id, tick, cx)
        .role(Role::CheckBox)
        .named(label.into())
        .tab_index(0)
        .cursor_pointer()
        .hover(|style| style.border_color(look.text))
        .focus_visible(|style| style.border_color(look.focus))
}

pub fn tick_box(id: impl Into<ElementId>, on: bool, cx: &App) -> Stateful<Div> {
    ticked(id, on.into(), cx)
}

fn ticked(id: impl Into<ElementId>, tick: Tick, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let id = id.into();
    let share = if tick == Tick::Off { 0. } else { 1. };
    let sign = if tick == Tick::Some { "minus" } else { "check" };
    let tick = icon(sign).size(px(12.)).text_color(look.text);
    div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(px(4.))
        .border_1()
        .border_color(look.faint)
        .child(motion::follow(
            tick,
            (id, "tick"),
            share,
            |tick, on| {
                let scale = 0.5 + 0.5 * on;
                tick.opacity(on)
                    .with_transformation(Transformation::scale(size(scale, scale)))
            },
            cx,
        ))
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    holes: &Holes,
    cx: &App,
) -> Stateful<Div> {
    icon_button_with(icon(name).text_color(look(cx).quiet), id, label, holes, cx)
}

pub fn icon_toggle(
    id: impl Into<ElementId>,
    name: &str,
    label: impl Into<SharedString>,
    on: bool,
    holes: &Holes,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let tone = if on { look.text } else { look.quiet };
    icon_button_with(icon(name).text_color(tone), id, label, holes, cx)
        .aria_selected(on)
        .when(on, |button| button.bg(look.raise_3))
}

pub fn icon_button_with(
    icon: impl IntoElement,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    holes: &Holes,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let label = label.into();
    div()
        .id(id.into())
        .role(Role::Button)
        .named(label.clone())
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .text_color(look.quiet)
        .cursor_pointer()
        .hover(|style| style.bg(button_ground(&look)).text_color(look.text))
        .active(|style| style.opacity(PRESSED))
        .ring(look.focus)
        .tooltip(tip(label, holes))
        .child(icon)
}

pub fn more(id: impl Into<ElementId>, spots: &Spots, holes: &Holes, cx: &App) -> Stateful<Div> {
    let id = id.into();
    icon_button(id.clone(), "ellipsis", "More", holes, cx)
        .relative()
        .child(spots.record(id))
}

pub fn tip(
    text: impl Into<SharedString>,
    holes: &Holes,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip_with(text.into(), holes.clone())
}

pub fn tip_in_list(
    text: impl Into<SharedString>,
    holes: &Holes,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip_with(text.into(), Holes(holes.0.clone(), Rc::default()))
}

fn tip_with(
    text: SharedString,
    holes: Holes,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        cx.new(|_| Tip {
            text: text.clone(),
            holes: holes.clone(),
        })
        .into()
    }
}

struct Tip {
    text: SharedString,
    holes: Holes,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx);
        if self.holes.1.get() {
            return div();
        }
        div()
            .relative()
            .max_w(px(360.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(look.raise_3)
            .text_color(look.text)
            .font_family(crate::look::SANS)
            .text_size(px(12.))
            .child(self.text.clone())
            .child(self.holes.record())
    }
}

pub fn float(
    popup: impl Styled + IntoElement + 'static,
    opened: impl Into<ElementId>,
    holes: &Holes,
    cx: &App,
) -> Div {
    let popup = motion::arrive(popup, opened, motion::QUICK, cx);
    div().relative().child(holes.record()).child(popup)
}

pub fn popup(cx: &App) -> Div {
    let look = look(cx);
    div()
        .relative()
        .occlude()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .bg(look.pop)
        .text_color(look.text)
        .text_size(CONTROL)
        .p(px(6.))
}

pub fn item(id: impl Into<ElementId>, chosen: bool, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    div()
        .id(id.into())
        .role(Role::MenuItem)
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(30.))
        .px(px(9.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(chosen, |row| row.bg(look.raise_3))
}

pub fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(MONO)
        .text_size(px(12.))
        .child(text.into())
}

pub fn quiet(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(look(cx).quiet)
        .text_size(CONTROL)
        .child(text.into())
}

pub fn nothing_found(cx: &App) -> AnyElement {
    quiet(say(Moment::NothingFound, meh_client::now_ms()), cx).into_any_element()
}

pub fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(look(cx).quiet)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub fn shade(cx: &App) -> Div {
    let look = look(cx);
    let colour = match look.dark {
        true => Hsla::from(look.rail).opacity(0.6),
        false => Hsla::from(look.text).opacity(0.25),
    };
    div().absolute().inset_0().occlude().bg(colour)
}

pub fn markdown(
    id: SharedString,
    text: impl Into<SharedString>,
    heading: fn(u8) -> Pixels,
    under_code: Option<Rgba>,
    cx: &App,
    follow: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
) -> AnyElement {
    let look = look(cx);
    let code = StyleRefinement::default().border_0();
    let code = match under_code {
        Some(ground) => code.bg(ground),
        None => code.bg(transparent_black()).p_0(),
    };
    let style = TextViewStyle::default()
        .heading_font_size(move |level, _| heading(level))
        .code_block(code)
        .inline_code(HighlightStyle {
            background_color: under_code.map(Hsla::from),
            ..Default::default()
        })
        .table_head(StyleRefinement::default().text_color(look.quiet));
    TextView::markdown(id, text.into())
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        .style(style)
        .on_link_click(move |url, _, window, cx| follow(url, window, cx))
        .selectable(true)
        .text_size(CONTROL)
        .line_height(relative(1.5))
        .text_color(look.text)
        .into_any_element()
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(22.))
        .line_height(relative(1.2))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub fn trouble_line(trouble: &str, cx: &App) -> AnyElement {
    div()
        .id("trouble")
        .flex()
        .gap(px(8.))
        .items_start()
        .text_size(CONTROL)
        .role(Role::Alert)
        .child(
            div()
                .pt(px(2.))
                .child(icon("x").text_color(look(cx).failed)),
        )
        .child(
            div()
                .min_w_0()
                .line_height(relative(1.5))
                .child(sentence(trouble)),
        )
        .into_any_element()
}

pub fn text(words: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(look(cx).quiet)
        .text_size(CONTROL)
        .line_height(relative(1.5))
        .child(words.into())
}

pub fn gets(words: &'static str, cx: &App) -> AnyElement {
    div()
        .flex()
        .gap(px(8.))
        .items_start()
        .text_size(CONTROL)
        .line_height(relative(1.5))
        .child(
            div()
                .pt(px(2.))
                .child(icon("lock").text_color(look(cx).quiet)),
        )
        .child(div().min_w_0().child(words))
        .into_any_element()
}

pub fn get_tailscale(cx: &App) -> Stateful<Div> {
    button("tailscale", "Get Tailscale", Weight::Plain, cx)
        .on_click(|_, _, cx| cx.open_url(meh_client::reach::TAILSCALE))
}

#[derive(IntoElement)]
pub struct Field {
    state: Entity<InputState>,
    input: Input,
    is_raised: bool,
}

pub fn input(state: &Entity<InputState>) -> Field {
    let input = Input::new(state).bordered(false).text_size(CONTROL);
    let state = state.clone();
    Field {
        state,
        input,
        is_raised: false,
    }
}

impl Field {
    pub fn aria_label(self, label: impl Into<SharedString>) -> Self {
        let input = self.input.aria_label(label);
        Self { input, ..self }
    }

    pub fn raised(self) -> Self {
        Self {
            is_raised: true,
            ..self
        }
    }

    pub fn ends_with(self, its: impl IntoElement) -> Self {
        let input = self.input.suffix(its);
        Self { input, ..self }
    }

    pub fn cleanable(self) -> Self {
        let input = self.input.cleanable(true);
        Self { input, ..self }
    }

    pub fn disabled(self, is: bool) -> Self {
        let input = self.input.disabled(is);
        Self { input, ..self }
    }

    pub fn large(self) -> Self {
        let input = self.input.with_size(Size::Large).text_size(px(15.));
        Self { input, ..self }
    }

    pub fn code(self) -> Self {
        let input = self.input.font_family(MONO);
        Self { input, ..self }
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = look(cx);
        let is_typed_in = self.state.focus_handle(cx).is_focused(window);
        let input = self
            .input
            .bg(match self.is_raised || (is_typed_in && look.dark) {
                true => look.raise_3,
                false => look.raise_2,
            });
        div().w_full().pastes_into(&self.state).child(input)
    }
}

pub fn field(name: &'static str, state: &Entity<InputState>, cx: &App) -> AnyElement {
    let field = names::field(name, input(state).aria_label(name));
    labelled(name, field, cx)
}

pub fn labelled(name: &'static str, field: Div, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(label(name, cx))
        .child(field)
        .into_any_element()
}

pub fn sign(icon: AnyElement, words: impl Into<SharedString>) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().pt(px(3.)).child(icon))
        .child(
            div()
                .min_w_0()
                .line_height(relative(1.5))
                .child(words.into()),
        )
        .into_any_element()
}

pub fn done(words: impl Into<SharedString>, cx: &App) -> AnyElement {
    let words = words.into();
    let tick = icon("check").size(px(14.)).text_color(look(cx).quiet);
    sign(motion::pop(tick, words.clone(), cx), words)
}

pub fn failed(words: impl Into<SharedString>, cx: &App) -> AnyElement {
    sign(
        icon("x")
            .size(px(14.))
            .text_color(look(cx).failed)
            .into_any_element(),
        words,
    )
}

pub fn stop_mark(colour: Rgba) -> Div {
    div().size(px(10.)).rounded(px(2.)).bg(colour)
}

pub fn working(is: bool, on: Weight, cx: &App) -> Option<AnyElement> {
    let look = look(cx);
    let colour = match on {
        Weight::Main => look.ink,
        Weight::Plain | Weight::Quiet => look.text,
    };
    let ring = icon("loader-circle").size(px(13.));
    is.then(|| turning(ring, colour))
}

pub fn busy(words: impl Into<SharedString>, cx: &App) -> AnyElement {
    let words = words.into();
    let ring = spinner(&look(cx));
    sign(ring, words)
}

pub fn width_of(words: &str, size: Pixels, weight: FontWeight, window: &Window) -> f32 {
    let run = TextRun {
        len: words.len(),
        font: Font {
            weight,
            ..font(crate::look::SANS)
        },
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let words = SharedString::from(words.to_owned());
    let text = window.text_system();
    let line = text.shape_line(words, size, &[run], None);
    f32::from(line.width).ceil()
}

pub fn button_width(label: &str, window: &Window) -> f32 {
    width_of(label, CONTROL, FontWeight::NORMAL, window) + BUTTON_SIDES * 2.
}

pub fn tag_width(word: &str, window: &Window) -> f32 {
    width_of(word, px(12.), FontWeight::NORMAL, window) + TAG_SIDES * 2.
}

pub fn tag(word: impl Into<SharedString>, own: bool, cx: &App) -> Div {
    let look = look(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(3.))
        .h(px(20.))
        .px(px(TAG_SIDES))
        .rounded(px(5.))
        .bg(if own { look.raise_3 } else { look.raise_2 })
        .text_color(if own { look.text } else { look.quiet })
        .text_size(px(12.))
        .child(div().min_w_0().truncate().child(word.into()))
}

pub fn experimental(cx: &App) -> Div {
    tag("Experimental", false, cx)
}

pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let id = id.into();
    let share = if on { 1. } else { 0. };
    div()
        .id(id.clone())
        .role(Role::Switch)
        .aria_toggled(on.into())
        .named(label.into())
        .tab_index(0)
        .flex_none()
        .w(px(34.))
        .h(px(20.))
        .rounded_full()
        .cursor_pointer()
        .ring_outside(&look)
        .child(motion::follow(
            div().size_full().rounded_full().p(px(2.)),
            (id, "knob"),
            share,
            move |track, on| {
                let knob = div()
                    .size(px(16.))
                    .ml(px(14. * on))
                    .rounded_full()
                    .bg(mix(look.quiet, look.ink, on));
                track.bg(mix(look.raise_3, look.text, on)).child(knob)
            },
            cx,
        ))
}

pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let label = label.into();
    div()
        .id(id.into())
        .role(Role::Button)
        .named(label.clone())
        .tab_index(0)
        .px(px(9.))
        .h(px(26.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .text_size(CONTROL)
        .cursor_pointer()
        .text_color(if on { look.text } else { look.quiet })
        .lit(on.then_some(look.raise_3), look.raise_2)
        .ring(look.focus)
        .child(steady(label, on))
}

pub fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}
