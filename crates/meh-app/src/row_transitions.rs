use crate::motion;
use gpui_kit::*;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

const MOVE: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct RowTransitions(Rc<RefCell<Kept>>);

struct Kept {
    now: Instant,
    before: Vec<Name>,
    order: Vec<Name>,
    compared: bool,
    rows: HashMap<SharedString, Place>,
    mover: Option<Mover>,
}

struct Mover {
    key: SharedString,
    pointer: Option<f32>,
    at: Instant,
}

#[derive(Clone, PartialEq)]
struct Name {
    key: SharedString,
    label: bool,
}

#[derive(Default)]
struct Place {
    y: Option<f32>,
    from: f32,
    moved: Option<Instant>,
    lifted: Option<Instant>,
    came: Option<Instant>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            now: Instant::now(),
            before: vec![],
            order: vec![],
            compared: false,
            rows: HashMap::new(),
            mover: None,
        }
    }
}

impl RowTransitions {
    pub fn next(&self) {
        self.0.borrow_mut().next(Instant::now());
    }

    pub fn row(&self, key: impl Into<SharedString>, row: Div, behind: Rgba, cx: &App) -> Moving {
        let key = key.into();
        let row = self.join(&key, false, row, cx);
        let lifted = Rc::new(Cell::new(false));
        let plate = {
            let lifted = lifted.clone();
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    if lifted.get() {
                        window.paint_quad(fill(bounds, behind).corner_radii(px(6.)));
                    }
                },
            )
        };
        let row = div()
            .relative()
            .child(plate.absolute().size_full())
            .child(row);
        self.moving(key, row.into_any_element(), lifted)
    }

    pub fn label(&self, key: impl Into<SharedString>, label: Div, cx: &App) -> Moving {
        let key = key.into();
        let label = self.join(&key, true, label, cx);
        self.moving(key, label, Rc::default())
    }

    pub fn dropped(&self, key: impl Into<SharedString>, pointer: Point<Pixels>) {
        self.moves(key.into(), Some(pointer.y.into()));
    }

    pub fn moved(&self, key: impl Into<SharedString>) {
        self.moves(key.into(), None);
    }

    fn moves(&self, key: SharedString, pointer: Option<f32>) {
        let at = Instant::now();
        self.0.borrow_mut().mover = Some(Mover { key, pointer, at });
    }

    fn join(&self, key: &SharedString, label: bool, element: Div, cx: &App) -> AnyElement {
        let length = motion::paced(motion::USUAL, cx);
        if self.0.borrow_mut().join(key, label, length) {
            let id = SharedString::from(format!("came-{key}"));
            motion::arrive(element, id, motion::USUAL, cx)
        } else {
            element.into_any_element()
        }
    }

    fn moving(&self, key: SharedString, child: AnyElement, lifted: Rc<Cell<bool>>) -> Moving {
        Moving {
            key,
            child: Some(child),
            lifted,
            places: self.clone(),
        }
    }
}

impl Kept {
    fn next(&mut self, now: Instant) {
        self.now = now;
        self.before = std::mem::take(&mut self.order);
        self.compared = false;
        let there: HashSet<_> = self.before.iter().map(|name| &name.key).collect();
        self.rows.retain(|key, _| there.contains(key));
    }

    fn join(&mut self, key: &SharedString, label: bool, length: Duration) -> bool {
        self.order.push(Name {
            key: key.clone(),
            label,
        });
        let came = (!self.before.is_empty()).then_some(self.now);
        let place = self.rows.entry(key.clone()).or_insert(Place {
            came,
            ..Place::default()
        });
        is_going(place.came, self.now, length)
    }

    fn place(
        &mut self,
        key: &SharedString,
        y: f32,
        middle: f32,
        length: Duration,
    ) -> Option<(f32, bool)> {
        self.compare();
        let now = self.now;
        let place = self.rows.get_mut(key)?;
        let left = place.left(now, length);
        if let Some(was) = place.y.replace(y)
            && (was - y).abs() > 0.5
        {
            (place.from, place.moved) = (was + left - y, Some(now));
        }
        if place.lifted == Some(now)
            && let Some(mover) = self.mover.take_if(|mover| mover.key == *key)
            && let Some(pointer) = mover.pointer
        {
            (place.from, place.moved) = (pointer - middle - y, Some(now));
        }
        let lifted = is_going(place.lifted, now, length);
        let moves = is_going(place.moved, now, length);
        (lifted || moves).then(|| (place.left(now, length), lifted))
    }

    fn compare(&mut self) {
        if std::mem::replace(&mut self.compared, true) || self.before == self.order {
            return;
        }
        let before: HashMap<_, _> = self.before.iter().map(|name| &name.key).zip(0..).collect();
        let stayed: Vec<(usize, &Name)> = self
            .order
            .iter()
            .filter_map(|name| Some((*before.get(&name.key)?, name)))
            .collect();
        let now = self.now;
        self.mover
            .take_if(|mover| now.duration_since(mover.at) >= MOVE);
        let mover = self.mover.as_ref().map(|mover| &mover.key);
        for at in moved(&stayed, mover) {
            if let Some(place) = self.rows.get_mut(&stayed[at].1.key) {
                place.lifted = Some(self.now);
            }
        }
    }
}

impl Place {
    fn left(&self, now: Instant, length: Duration) -> f32 {
        let Some(moved) = self.moved else { return 0. };
        let at = now.duration_since(moved).as_secs_f32() / length.as_secs_f32();
        self.from * (1. - motion::curve()(at.min(1.)))
    }
}

fn is_going(since: Option<Instant>, now: Instant, length: Duration) -> bool {
    since.is_some_and(|since| now.duration_since(since) < length)
}

fn moved(order: &[(usize, &Name)], mover: Option<&SharedString>) -> Vec<usize> {
    if order.is_sorted_by_key(|(before, _)| *before) {
        return vec![];
    }
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(order.len());
    for (at, (before, name)) in order.iter().enumerate() {
        let last = (0..at)
            .filter(|&other| order[other].0 < *before)
            .max_by_key(|&other| best[other].0);
        let worth = match name {
            its if its.label => 2 * order.len(),
            its if Some(&its.key) == mover => 1,
            _ => 2,
        };
        best.push((worth + last.map_or(0, |last| best[last].0), last));
    }
    let mut stays = HashSet::new();
    let mut at = (0..order.len()).max_by_key(|&at| best[at].0);
    while let Some(this) = at {
        stays.insert(this);
        at = best[this].1;
    }
    (0..order.len()).filter(|at| !stays.contains(at)).collect()
}

pub struct Moving {
    key: SharedString,
    child: Option<AnyElement>,
    lifted: Rc<Cell<bool>>,
    places: RowTransitions,
}

impl Element for Moving {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = self.child.as_mut().expect("it's drawn once");
        (child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let scrolled = window.element_offset();
        let y = bounds.top() - scrolled.y;
        let middle = scrolled.y + bounds.size.height / 2.;
        let place = self.places.0.borrow_mut().place(
            &self.key,
            y.into(),
            middle.into(),
            motion::paced(motion::USUAL, cx),
        );
        let place = place.filter(|_| !cx.reduce_motion());
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let Some((away, lifted)) = place else {
            child.prepaint(window, cx);
            return;
        };
        window.request_animation_frame();
        let away = point(px(0.), px(away));
        if !lifted {
            window.with_element_offset(away, |window| child.prepaint(window, cx));
        } else if let Some(child) = self.child.take() {
            self.lifted.set(true);
            let inside = window.content_mask();
            window.defer_draw(child, scrolled + away, 0, Some(inside));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    const LENGTH: Duration = Duration::from_millis(200);

    struct List {
        kept: Kept,
        start: Instant,
    }

    type Drawn = Option<(f32, bool)>;

    impl List {
        fn new() -> Self {
            Self {
                kept: Kept::default(),
                start: Instant::now(),
            }
        }

        fn moves(&mut self, key: &'static str, pointer: Option<f32>) {
            let (key, at) = (key.into(), self.start);
            self.kept.mover = Some(Mover { key, pointer, at });
        }

        fn draw<const N: usize>(&mut self, ms: u64, rows: [&'static str; N]) -> [Drawn; N] {
            self.kept.next(self.start + Duration::from_millis(ms));
            for row in rows {
                let label = row.starts_with(char::is_uppercase);
                self.kept.join(&row.into(), label, LENGTH);
            }
            let mut y = -10.;
            rows.map(|row| {
                y += 10.;
                self.kept.place(&row.into(), y, 5., LENGTH)
            })
        }
    }

    #[test]
    fn the_one_that_moved_goes_over_the_rest() {
        let mut list = List::new();
        assert_eq!(list.draw(0, ["a", "b", "c"]), [None; 3], "the first look");
        assert_eq!(
            list.draw(10, ["c", "a", "b"]),
            [Some((20., true)), Some((-10., false)), Some((-10., false))]
        );
        let [halfway, ..] = list.draw(60, ["c", "a", "b"]);
        assert!(matches!(halfway, Some((away, true)) if 0. < away && away < 20.));
        assert_eq!(list.draw(211, ["c", "a", "b"]), [None; 3], "it's there");
    }

    #[test]
    fn a_label_is_never_the_one_that_moved() {
        let mut list = List::new();
        list.draw(0, ["Toy", "a", "b"]);
        assert_eq!(
            list.draw(10, ["Pinned", "a", "Toy", "b"]),
            [
                None,
                Some((0., true)),
                Some((-20., false)),
                Some((-10., false))
            ]
        );
    }

    #[test]
    fn turning_round_halfway_starts_from_there() {
        let mut list = List::new();
        list.draw(0, ["a", "b"]);
        list.draw(10, ["b", "a"]);
        let [Some((b, _)), Some((a, _))] = list.draw(50, ["b", "a"]) else {
            panic!("they're on their way");
        };
        let [Some((a_back, _)), Some((b_back, _))] = list.draw(50, ["a", "b"]) else {
            panic!("they turned round");
        };
        assert!((a_back - (10. + a)).abs() < 0.01);
        assert!((b_back - (b - 10.)).abs() < 0.01);
    }

    #[test]
    fn coming_back_to_a_list_moves_nothing() {
        let mut list = List::new();
        list.draw(0, ["a", "b"]);
        list.draw(10, []);
        assert_eq!(list.draw(20, ["b", "a"]), [None; 2]);
    }

    #[test]
    fn only_what_joins_the_others_arrives() {
        let mut kept = Kept::default();
        let start = kept.now;
        assert!(!kept.join(&"a".into(), false, LENGTH), "the first look");
        kept.next(start + Duration::from_millis(10));
        assert!(!kept.join(&"a".into(), false, LENGTH));
        assert!(kept.join(&"b".into(), false, LENGTH));
        kept.next(start + Duration::from_millis(300));
        assert!(!kept.join(&"b".into(), false, LENGTH), "not for long");
    }

    #[test]
    fn of_two_that_swap_the_one_someone_moved_goes_over_the_other() {
        for (mover, a_is_over) in [("a", true), ("b", false)] {
            let mut list = List::new();
            list.draw(0, ["a", "b"]);
            list.moves(mover, None);
            let swapped = list.draw(10, ["b", "a"]);
            let its = [Some((10., !a_is_over)), Some((-10., a_is_over))];
            assert_eq!(swapped, its, "{mover}");
        }
    }

    #[test]
    fn a_dropped_row_comes_from_where_it_was_let_go() {
        let mut list = List::new();
        list.draw(0, ["a", "b", "c"]);
        list.moves("c", Some(9.));
        let [c, ..] = list.draw(100, ["c", "a", "b"]);
        assert_eq!(c, Some((4., true)), "its middle was under the pointer");

        list.draw(400, ["c", "a", "b"]);
        list.moves("b", Some(9.));
        let [b, ..] = list.draw(9000, ["b", "c", "a"]);
        assert_eq!(b, Some((20., true)), "that was long ago");
    }
}
