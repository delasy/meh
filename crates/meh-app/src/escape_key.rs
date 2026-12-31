use crate::shell::Shell;
use gpui_kit::*;
use meh_proto::id::ThreadId;
use std::time::{Duration, Instant};

const AGAIN_WITHIN: Duration = Duration::from_secs(3);
const FIRST_REPEAT_WITHIN: Duration = Duration::from_millis(1200);
const REPEAT_FOLLOWS_RELEASE_WITHIN: Duration = Duration::from_millis(20);

#[derive(Default)]
pub struct EscapeKey {
    pressed: Option<Instant>,
    released: Option<Instant>,
    asked: Option<Asked>,
}

struct Asked {
    thread: ThreadId,
    _forgets: Task<()>,
}

impl EscapeKey {
    fn is_a_new_press(&mut self, now: Instant) -> bool {
        let within = |since: Option<Instant>, most| {
            since.is_some_and(|since| now.duration_since(since) < most)
        };
        let is_down = within(self.pressed, FIRST_REPEAT_WITHIN);
        let is_repeat = within(self.released, REPEAT_FOLLOWS_RELEASE_WITHIN);
        self.pressed = Some(now);
        !is_down && !is_repeat
    }

    pub fn release(&mut self, now: Instant) {
        self.pressed = None;
        self.released = Some(now);
    }

    pub fn asks_to_stop(&self, thread: ThreadId) -> bool {
        self.asked
            .as_ref()
            .is_some_and(|asked| asked.thread == thread)
    }

    pub fn forget_to_ask(&mut self) {
        self.asked = None;
    }
}

impl Shell {
    pub fn escape(&mut self, from: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.escape.is_a_new_press(Instant::now()) {
            return;
        }
        tracing::info!(from, "Esc was pressed");
        if self.close_whats_open(window, cx) {
            return self.escape.forget_to_ask();
        }
        let Some(thread) = self.stoppable_by_key(window, cx) else {
            return;
        };
        if self.escape.asks_to_stop(thread) {
            self.escape.forget_to_ask();
            self.stop(thread, cx);
        } else {
            let forgets = cx.spawn(async move |shell, cx| {
                cx.background_executor().timer(AGAIN_WITHIN).await;
                let _ = shell.update(cx, |shell, cx| {
                    shell.escape.forget_to_ask();
                    cx.notify();
                });
            });
            self.escape.asked = Some(Asked {
                thread,
                _forgets: forgets,
            });
        }
        cx.notify();
    }

    pub(crate) fn cancel_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.cancel_tab_drag(window, cx) || self.cancel_row_drag(window, cx)
    }

    fn close_whats_open(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.cancel_drag(window, cx) {
            return true;
        }
        if self.over.is_none() && self.close_extension_dialog(window, cx) {
            return true;
        }
        if self.over.is_none() && self.close_artifact_extension_dialog(window, cx) {
            return true;
        }
        if self.over.is_some() || self.setup.is_some() {
            self.dismiss(window, cx);
            return true;
        }
        if self.is_on_native_page(cx) {
            if self.clear_page_search(window, cx) {
                return true;
            }
            if self.go_back_in_page(window, cx) {
                return true;
            }
        }
        if self.fields.stops_typing() {
            self.focus_main(window, cx);
            cx.notify();
            return true;
        }
        if self.talk.is_some() {
            self.take_back_what_you_said(window, cx);
            return true;
        }
        let page = self.page.read(cx);
        if page.has_something_open() && !self.is_side_alone(window) {
            page.dismiss();
            return true;
        }
        self.clear_reply_to(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    struct Keyboard {
        escape: EscapeKey,
        now: Instant,
    }

    impl Keyboard {
        fn new() -> Self {
            Self {
                escape: EscapeKey::default(),
                now: Instant::now(),
            }
        }

        fn press(&mut self, after_ms: u64) -> bool {
            self.now += Duration::from_millis(after_ms);
            self.escape.is_a_new_press(self.now)
        }

        fn release(&mut self, after_ms: u64) {
            self.now += Duration::from_millis(after_ms);
            self.escape.release(self.now);
        }
    }

    #[test]
    fn pressing_twice_counts_twice_however_quickly() {
        let mut keys = Keyboard::new();
        assert!(keys.press(0));
        keys.release(50);
        assert!(keys.press(60));
        keys.release(50);
        assert!(keys.press(2000));
    }

    #[test]
    fn holding_it_down_counts_once() {
        let mut keys = Keyboard::new();
        assert!(keys.press(0));
        assert!(!keys.press(1000), "the slowest first repeat");
        assert!((0..50).all(|_| !keys.press(30)));
        keys.release(30);
        assert!(keys.press(100));
    }

    #[test]
    fn holding_it_down_counts_once_where_every_repeat_is_a_release_and_a_press() {
        let mut keys = Keyboard::new();
        assert!(keys.press(0));
        for after in [500, 30, 30, 30] {
            keys.release(after);
            assert!(!keys.press(1));
        }
        keys.release(30);
        assert!(keys.press(100));
    }

    #[test]
    fn a_release_that_went_elsewhere_doesnt_block_it_for_long() {
        let mut keys = Keyboard::new();
        assert!(keys.press(0));
        assert!(keys.press(1300));
    }
}
