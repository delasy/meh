use super::row_drag::{row_id, section_id};
use crate::{
    linux::mock_shell::{draws, runs_in_a_window, until},
    overlays::Overlay,
    shell::Shell,
};
use gpui_kit::*;
use meh_client::sidebar::{Group, rows_in};
use meh_client_mock::Scenario;
use meh_link::api::{Index, News, OrderedSection};
use meh_proto::id::{DeviceId, ThreadId};
use std::prelude::v1::test;

#[derive(Clone, Copy, Debug)]
enum Spot {
    Top(ThreadId),
    Middle(ThreadId),
    Bottom(ThreadId),
    Heading(Group),
}

struct Its<'a> {
    shell: Entity<Shell>,
    window: AnyWindowHandle,
    cx: &'a mut AsyncApp,
}

impl Its<'_> {
    fn does<T>(
        &mut self,
        does: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> T,
    ) -> T {
        let shell = self.shell.clone();
        let done = self.window.update(self.cx, |_, window, cx| {
            shell.update(cx, |shell, cx| does(shell, window, cx))
        });
        done.unwrap()
    }

    async fn gets(&mut self, input: PlatformInput) {
        self.window
            .update(self.cx, |_, window, cx| window.dispatch_event(input, cx))
            .unwrap();
        draws(2, self.window, self.cx).await;
    }

    async fn presses(&mut self, key: &'static str) {
        self.gets(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }))
        .await;
    }

    fn rows(&mut self, group: Group) -> Vec<ThreadId> {
        self.does(|shell, _, cx| {
            let sections = shell.listed(cx);
            let section = sections.into_iter().find(|its| its.group == group);
            let rows = section.map(|section| section.rows).unwrap_or_default();
            rows.into_iter().map(|row| row.thread).collect()
        })
    }

    fn can_make_first_pin(&mut self) -> bool {
        self.does(|shell, _, cx| {
            let sections = shell.listed(cx);
            let drag = shell.active_row_drag(&sections, cx);
            drag.is_some_and(|drag| drag.can_make_first_pin())
        })
    }

    async fn folds(&mut self, group: Group) {
        self.does(|shell, _, cx| shell.toggle_section(group, cx));
        draws(2, self.window, self.cx).await;
    }

    fn at(&mut self, spot: Spot) -> Point<Pixels> {
        self.does(|shell, _, _| {
            let position = match spot {
                Spot::Top(thread) | Spot::Middle(thread) | Spot::Bottom(thread) => {
                    let row = shell.spots.of(row_id(thread));
                    let down = match spot {
                        Spot::Top(_) => 0.1,
                        Spot::Bottom(_) => 0.9,
                        _ => 0.5,
                    };
                    point(row.center().x, row.top() + row.size.height * down)
                }
                Spot::Heading(group) => {
                    let section = shell.spots.of(section_id(group));
                    point(section.center().x, section.top() + px(10.))
                }
            };
            let list = shell.spots.of("threads");
            assert!(
                list.contains(&position),
                "{spot:?} at {position:?} in {list:?}"
            );
            position
        })
    }

    async fn moves_to(&mut self, position: Point<Pixels>) {
        self.gets(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }))
        .await;
    }

    async fn picks_up(&mut self, thread: ThreadId) {
        let position = self.at(Spot::Middle(thread));
        self.gets(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseDownEvent::default()
        }))
        .await;
        self.moves_to(position + point(px(8.), px(0.))).await;
    }

    async fn drags(&mut self, thread: ThreadId, over: Spot) {
        self.picks_up(thread).await;
        let to = self.at(over);
        self.moves_to(to).await;
    }

    async fn lets_go(&mut self) {
        let position = self.does(|_, window, _| window.mouse_position());
        self.gets(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        }))
        .await;
    }

    async fn drops(&mut self, thread: ThreadId, over: Spot) {
        self.drags(thread, over).await;
        self.lets_go().await;
    }

    async fn focuses(&mut self, thread: ThreadId) {
        let position = self.at(Spot::Middle(thread));
        self.gets(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseDownEvent::default()
        }))
        .await;
        self.gets(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(position.x, px(0.)),
            click_count: 1,
            ..MouseUpEvent::default()
        }))
        .await;
    }

    async fn pins(&mut self, threads: &[ThreadId]) {
        for &thread in threads {
            self.does(|shell, _, cx| shell.pin(thread, true, cx));
        }
        self.is_settled().await;
    }

    async fn is_settled(&mut self) {
        let shell = self.shell.clone();
        until(self.cx, "what the gateway has", |cx| {
            shell.update(cx, |shell, cx| {
                shell.hub.update(cx, |hub, _| {
                    let order = |index: &Index| {
                        let sections = [OrderedSection::Spaces, OrderedSection::Pinned];
                        sections.map(|section| index.threads_in(section))
                    };
                    let shown = order(&hub.board.index);
                    let is_there = hub.board.index.beneath(|index| order(index) == shown);
                    is_there.then_some(())
                })
            })
        })
        .await;
        draws(2, self.window, self.cx).await;
    }

    async fn gateway_says(&mut self, change: impl FnOnce(&mut Index, DeviceId)) {
        self.does(|shell, _, cx| {
            shell.hub.update(cx, |hub, cx| {
                let own = hub.board.this_app().unwrap();
                let mut index = hub.board.index.beneath(|index| index.clone());
                change(&mut index, own);
                let index = Box::new(index);
                hub.board.hears(News::All { index });
                cx.notify();
            })
        });
        draws(2, self.window, self.cx).await;
    }

    async fn menu(&mut self, thread: ThreadId) -> Vec<(String, bool)> {
        self.does(|shell, window, cx| {
            shell.show_thread_menu(thread, point(px(20.), px(20.)), window, cx)
        });
        draws(2, self.window, self.cx).await;
        let lines = self.does(|shell, _, cx| {
            let Some(Overlay::List(list)) = &shell.over else {
                panic!("its menu is open");
            };
            assert_eq!(list.scroll.max_offset().y, px(0.), "all of it is shown");
            let moves = |title: &str| title.starts_with("Move ");
            let lines = shell.lines(cx).into_iter();
            let lines = lines.filter(|line| moves(&line.title));
            lines.map(|line| (line.title, line.off)).collect()
        });
        self.does(|shell, window, cx| shell.dismiss(window, cx));
        draws(2, self.window, self.cx).await;
        lines
    }
}

fn runs(name: &str, test: impl AsyncFnOnce(&mut Its) + 'static) {
    runs_in_a_window(name, Scenario::Spaces, async |shell, window, cx| {
        cx.update(|cx| cx.set_reduce_motion(true));
        let mut its = Its { shell, window, cx };
        for thread in its.rows(Group::Pinned) {
            its.does(|shell, _, cx| shell.pin(thread, false, cx));
        }
        its.is_settled().await;
        test(&mut its).await;
    });
}

const DRAGS: &str = "sidebar::reorder_tests::a_row_is_dragged_to_its_place";

#[test]
fn a_row_is_dragged_to_its_place() {
    runs(DRAGS, async |its| {
        its.folds(Group::Spaces).await;
        let recent = its.rows(Group::Recent);
        let [first, middle, last, other] = recent[..4] else {
            panic!("it has more threads");
        };
        its.drags(first, Spot::Heading(Group::Recent)).await;
        assert!(its.can_make_first_pin());
        its.lets_go().await;
        assert!(!its.can_make_first_pin());
        assert_eq!(its.rows(Group::Pinned), []);

        its.pins(&[last, middle, first]).await;
        assert_eq!(its.rows(Group::Pinned), [first, middle, last]);
        its.drops(last, Spot::Top(first)).await;
        assert_eq!(its.rows(Group::Pinned), [last, first, middle]);
        its.drops(last, Spot::Bottom(middle)).await;
        assert_eq!(its.rows(Group::Pinned), [first, middle, last]);
        its.drops(other, Spot::Top(middle)).await;
        let pinned = [first, other, middle, last];
        assert_eq!(its.rows(Group::Pinned), pinned, "and it's pinned");
        its.is_settled().await;
        assert_eq!(its.rows(Group::Pinned), pinned, "the gateway agrees");

        its.drags(other, Spot::Top(first)).await;
        its.presses("escape").await;
        its.lets_go().await;
        assert_eq!(its.rows(Group::Pinned), pinned, "it was canceled");
        its.drops(other, Spot::Heading(Group::Recent)).await;
        assert_eq!(its.rows(Group::Pinned), [first, middle, last]);
        assert!(its.rows(Group::Recent).contains(&other));
        its.is_settled().await;

        its.folds(Group::Pinned).await;
        its.drops(other, Spot::Heading(Group::Pinned)).await;
        let order = its.does(|shell, _, cx| {
            let index = &shell.hub.read(cx).index;
            rows_in(index, &shell.showing, OrderedSection::Pinned)
        });
        assert_eq!(order, [other, first, middle, last], "on top");
    });
}

const SPACES: &str = "sidebar::reorder_tests::a_space_only_moves_among_spaces";

#[test]
fn a_space_only_moves_among_spaces() {
    runs(SPACES, async |its| {
        let pinned = its.rows(Group::Recent)[0];
        let spaces = its.rows(Group::Spaces);
        let (first, second) = (spaces[0], spaces[1]);
        its.picks_up(second).await;
        assert!(!its.can_make_first_pin());
        its.lets_go().await;

        its.pins(&[pinned]).await;
        for elsewhere in [Group::Pinned, Group::Recent] {
            its.drops(second, Spot::Heading(elsewhere)).await;
            assert_eq!(its.rows(Group::Spaces), spaces);
            assert_eq!(its.rows(Group::Pinned), [pinned]);
        }
        its.drops(pinned, Spot::Top(first)).await;
        assert_eq!(its.rows(Group::Spaces), spaces);
        its.drops(second, Spot::Top(first)).await;
        its.is_settled().await;
        assert_eq!(its.rows(Group::Spaces)[..2], [second, first]);
        let ends = [("Move up".into(), true), ("Move down".into(), false)];
        assert_eq!(its.menu(second).await, ends);
    });
}

const KEYS: &str = "sidebar::reorder_tests::a_row_moves_by_its_keys_and_its_menu";

#[test]
fn a_row_moves_by_its_keys_and_its_menu() {
    runs(KEYS, async |its| {
        its.folds(Group::Spaces).await;
        let recent = its.rows(Group::Recent);
        let [first, middle, last] = recent[..3] else {
            panic!("it has more threads");
        };
        its.pins(&[first]).await;
        assert_eq!(its.menu(first).await, [], "it has nowhere to go");
        its.does(|shell, _, cx| shell.pin(first, false, cx));
        its.is_settled().await;
        its.pins(&[last, middle, first]).await;
        let lines = |up, down| [("Move up".into(), up), ("Move down".into(), down)];
        assert_eq!(its.menu(first).await, lines(true, false));
        assert_eq!(its.menu(middle).await, lines(false, false));
        assert_eq!(its.menu(last).await, lines(false, true));
        for unpinned in its.rows(Group::Recent) {
            assert_eq!(its.menu(unpinned).await, []);
        }

        its.focuses(first).await;
        for order in [[middle, first, last], [middle, last, first]] {
            its.presses("alt-down").await;
            assert_eq!(its.rows(Group::Pinned), order, "and it keeps the keyboard");
        }
        its.presses("alt-down").await;
        assert_eq!(its.rows(Group::Pinned), [middle, last, first]);
        its.presses("alt-up").await;
        its.is_settled().await;
        assert_eq!(its.rows(Group::Pinned), [middle, first, last]);

        its.presses("shift-f10").await;
        its.presses("alt-up").await;
        assert_eq!(its.rows(Group::Pinned), [first, middle, last]);
        assert!(its.does(|shell, _, _| shell.over.is_none()));
        its.presses("alt-down").await;
        assert_eq!(its.rows(Group::Pinned), [middle, first, last]);
    });
}

const DISABLED: &str = "sidebar::reorder_tests::a_move_that_cant_be_made_leaves_the_menu_open";

#[test]
fn a_move_that_cant_be_made_leaves_the_menu_open() {
    runs(DISABLED, async |its| {
        its.folds(Group::Spaces).await;
        let recent = its.rows(Group::Recent);
        let [first, last] = recent[..2] else {
            panic!("it has more threads");
        };
        its.pins(&[last, first]).await;
        its.focuses(first).await;
        its.presses("shift-f10").await;
        for key in ["alt-up", "down", "enter"] {
            its.presses(key).await;
            assert!(its.does(|shell, _, _| shell.over.is_some()), "{key}");
            assert_eq!(its.rows(Group::Pinned), [first, last]);
        }
        its.presses("down").await;
        its.presses("enter").await;
        assert!(its.does(|shell, _, _| shell.over.is_none()));
        assert_eq!(its.rows(Group::Pinned), [last, first]);
    });
}

const SCROLLS: &str = "sidebar::reorder_tests::a_row_moved_by_its_keys_stays_in_view";

#[test]
fn a_row_moved_by_its_keys_stays_in_view() {
    runs(SCROLLS, async |its| {
        let recent = its.rows(Group::Recent);
        its.pins(&recent).await;
        let first = its.rows(Group::Pinned)[0];
        its.focuses(first).await;
        for (key, last) in [("alt-down", recent.len() - 1), ("alt-up", 0)] {
            for _ in 1..recent.len() {
                its.presses(key).await;
                its.at(Spot::Top(first));
                its.at(Spot::Bottom(first));
            }
            assert_eq!(its.rows(Group::Pinned)[last], first);
        }
        let most = its.does(|shell, _, _| shell.sidebar_scroll.max_offset().y);
        assert!(most > px(0.), "they don't all fit");
    });
}

const OLDER: &str = "sidebar::reorder_tests::an_older_gateway_only_pins_and_unpins";

#[test]
fn an_older_gateway_only_pins_and_unpins() {
    runs(OLDER, async |its| {
        let recent = its.rows(Group::Recent);
        let [first, last, other] = recent[..3] else {
            panic!("it has more threads");
        };
        let spaces = its.rows(Group::Spaces);
        its.pins(&[last, first]).await;
        its.gateway_says(|index, _| index.thread_order = None).await;
        assert_eq!(its.menu(first).await, []);
        assert_eq!(its.menu(spaces[0]).await, []);
        its.drops(spaces[1], Spot::Top(spaces[0])).await;
        assert_eq!(its.rows(Group::Spaces), spaces);

        its.folds(Group::Spaces).await;
        its.focuses(first).await;
        its.presses("alt-down").await;
        its.drops(last, Spot::Top(first)).await;
        assert_eq!(its.rows(Group::Pinned), [first, last]);
        its.drops(other, Spot::Top(last)).await;
        assert!(its.rows(Group::Pinned).contains(&other));
    });
}

const READS: &str = "sidebar::reorder_tests::an_app_that_may_only_read_offers_no_move";

#[test]
fn an_app_that_may_only_read_offers_no_move() {
    runs(READS, async |its| {
        let recent = its.rows(Group::Recent);
        let [first, last, other] = recent[..3] else {
            panic!("it has more threads");
        };
        let spaces = its.rows(Group::Spaces);
        its.pins(&[last, first]).await;
        its.gateway_says(|index, own| {
            let app = index.state.devices.get_mut(&own).unwrap();
            app.may = Some(["read".to_owned()].into());
        })
        .await;
        for thread in [first, spaces[0]] {
            assert_eq!(its.menu(thread).await, []);
        }
        let is_dragging = |its: &mut Its| its.does(|_, _, cx| cx.has_active_drag());
        for (thread, over) in [(spaces[1], spaces[0]), (last, first)] {
            its.drags(thread, Spot::Top(over)).await;
            assert!(!is_dragging(its));
            its.lets_go().await;
        }
        its.folds(Group::Spaces).await;
        its.drags(other, Spot::Top(first)).await;
        assert!(!is_dragging(its));
        its.lets_go().await;
        its.focuses(first).await;
        its.presses("alt-down").await;
        assert_eq!(its.rows(Group::Pinned), [first, last]);
        its.folds(Group::Spaces).await;
        assert_eq!(its.rows(Group::Spaces), spaces);
    });
}
