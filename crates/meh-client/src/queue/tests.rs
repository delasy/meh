use super::*;
use meh_link::api::{
    settings,
    thread_order::ReorderThread,
    threads::{ArchiveThread, ChooseModel, PinThread, ReadThread, RenameThread, StopThread},
    views::NoteOpened,
};
use meh_proto::event::ModelChoice;

const NOW: u64 = 1_000_000;

fn thread(number: u64) -> ThreadId {
    format!("{number:026}").parse().unwrap()
}

fn updates(on: bool) -> Change {
    Change::Settings(settings::Change::AutomaticUpdates { on }.into())
}

fn pin(number: u64) -> Change {
    let thread = thread(number);
    let pinned = true;
    Change::Thread(PinThread { thread, pinned }.into())
}

fn rename(number: u64, title: &str) -> Change {
    let asked = RenameThread {
        thread: thread(number),
        title: title.into(),
        was: Some("Before".into()),
    };
    Change::Thread(asked.into())
}

fn stop(number: u64) -> Change {
    let thread = thread(number);
    Change::Thread(StopThread { thread }.into())
}

fn archive(number: u64) -> Change {
    let thread = thread(number);
    Change::Thread(ArchiveThread { thread }.into())
}

fn opens(panel: &str) -> Change {
    let panel = panel.to_owned();
    Change::NoteOpened(NoteOpened { panel })
}

fn waiting(change: Change) -> Waiting {
    Waiting::new(change, By::Someone, "Couldn't change that".into(), NOW)
}

fn refused(code: ErrorCode) -> Result<(), ClientError> {
    let message = "no".into();
    Err(ClientError::Refused { code, message })
}

fn unreachable() -> Result<(), ClientError> {
    let address = "atlas".into();
    Err(ClientError::Unreachable { address })
}

impl Queue {
    fn holding(all: impl IntoIterator<Item = Change>) -> Self {
        let mut queue = Self::memory();
        all.into_iter().for_each(|it| queue.add(waiting(it)));
        queue
    }

    fn sends(&mut self) -> Vec<(u64, Change)> {
        self.next(true, true, |_, _| false)
    }

    fn sends_one(&mut self) -> (u64, Change) {
        let mut going = self.sends();
        assert_eq!(going.len(), 1, "{going:?}");
        going.remove(0)
    }
}

#[test]
fn the_next_one_goes_when_the_last_is_answered() {
    let mut queue = Queue::holding([updates(true), updates(false)]);
    let (first, change) = queue.sends_one();
    assert_eq!(change, updates(true));
    assert_eq!(queue.sends(), [], "one at a time");
    assert!(matches!(queue.went(first, Ok(())), Went::Done(_)));
    let (second, change) = queue.sends_one();
    assert_eq!(change, updates(false));
    let went = queue.went(second, refused(ErrorCode::Gone));
    assert!(matches!(went, Went::Refused(..)));
    assert_eq!(queue.sends(), []);
    assert!(!queue.is_waiting());
}

#[test]
fn a_thread_never_waits_for_another() {
    let mut queue = Queue::holding([pin(1), rename(1, "Mine"), pin(2), updates(true)]);
    let going = queue.sends().into_iter().map(|(_, change)| change);
    assert_eq!(going.collect::<Vec<_>>(), [pin(1), pin(2), updates(true)]);
}

#[test]
fn what_got_no_answer_stays_first_and_goes_again_after_a_moment() {
    let mut queue = Queue::holding([updates(true), updates(false)]);
    let offline = refused(ErrorCode::Offline);
    let (moving, busy) = (refused(ErrorCode::Moving), refused(ErrorCode::Busy));
    for lost in [Err(ClientError::Lost), moving, busy, offline] {
        let (number, change) = queue.sends_one();
        assert_eq!(change, updates(true));
        assert!(matches!(queue.went(number, lost), Went::Waits));
        assert_eq!(queue.sends(), [], "it rests");
        assert!(queue.is_waiting());
        queue.goes_on();
    }
    let (number, _) = queue.sends_one();
    queue.went(number, Err(ClientError::Lost));
    queue.is_back();
    queue.sends_one();
}

#[test]
fn an_answer_for_another_gateway_settles_nothing() {
    let mut queue = Queue::holding([updates(true)]);
    let (before, _) = queue.sends_one();
    queue.forget_all();
    queue.add(waiting(updates(false)));
    let (number, _) = queue.sends_one();
    assert!(matches!(queue.went(before, Ok(())), Went::Waits));
    assert!(matches!(queue.went(number, Ok(())), Went::Done(_)));
}

#[test]
fn an_older_gateway_is_only_asked_when_someone_asks() {
    let mut queue = Queue::holding([updates(true)]);
    assert!(queue.takes(By::Itself));
    let (number, _) = queue.sends_one();
    queue.went(number, refused(ErrorCode::UnknownRequest));
    assert!(!queue.takes(By::Itself));
    assert!(queue.takes(By::Someone));
    queue.is_back();
    assert!(queue.takes(By::Itself), "it may be a newer one now");
}

#[test]
fn what_only_makes_sense_now_doesnt_wait_for_the_gateway() {
    let mut queue = Queue::holding([stop(1), pin(1)]);
    let going = queue.next(false, false, |_, _| false);
    let [(number, change)] = &going[..] else {
        panic!("{going:?}");
    };
    assert_eq!(*change, stop(1));
    let went = queue.went(*number, unreachable());
    assert!(matches!(went, Went::Refused(..)));
    assert_eq!(queue.sends_one().1, pin(1));
}

#[test]
fn what_waits_is_there_after_a_quit_and_what_only_made_sense_then_isnt() {
    let home = meh_testing::TestDir::new();
    let mut queue = Queue::open(file(&home));
    let read = ReadThread {
        thread: thread(2),
        upto: 4,
    };
    let read = Change::Thread(read.into());
    let all = [rename(1, "Mine"), stop(1), read.clone(), updates(false)];
    all.into_iter().for_each(|it| queue.add(waiting(it)));
    drop(queue);
    let mut queue = Queue::open(file(&home));
    let going = queue.sends();
    let numbers: Vec<_> = going.iter().map(|(number, _)| *number).collect();
    let changes: Vec<_> = going.into_iter().map(|(_, change)| change).collect();
    assert_eq!(changes, [rename(1, "Mine"), read, updates(false)]);
    for number in numbers {
        queue.went(number, Ok(()));
    }
    queue.flush();
    assert!(!file(&home).exists());
}

#[test]
fn panels_opened_offline_are_told_in_order_later_also_after_a_quit() {
    let home = meh_testing::TestDir::new();
    let mut queue = Queue::open(file(&home));
    queue.add(waiting(opens("files")));
    queue.add(waiting(opens("terminal")));
    assert_eq!(queue.next(false, false, |_, _| false), []);
    drop(queue);
    let mut queue = Queue::open(file(&home));
    for panel in ["files", "terminal"] {
        let (number, change) = queue.sends_one();
        assert_eq!(change, opens(panel));
        queue.went(number, Ok(()));
    }
}

#[test]
fn a_move_waits_for_earlier_ones_and_for_what_changes_either_thread() {
    let home = meh_testing::TestDir::new();
    let moves = |moved: u64, before: Option<u64>| {
        let (thread, before, pin) = (thread(moved), before.map(thread), moved == 2);
        Change::ReorderThread(ReorderThread {
            thread,
            before,
            pin,
        })
    };
    let mut queue = Queue::open(file(&home));
    let all = [
        pin(1),
        moves(3, Some(1)),
        rename(3, "Mine"),
        moves(2, None),
        rename(4, "Other"),
    ];
    all.into_iter().for_each(|it| queue.add(waiting(it)));
    assert_eq!(queue.next(false, false, |_, _| false), []);
    drop(queue);
    let mut queue = Queue::open(file(&home));
    let threads: BTreeSet<_> = queue.threads().collect();
    assert_eq!(threads, [1, 2, 3, 4].map(thread).into());
    for going in [
        vec![pin(1), rename(4, "Other")],
        vec![moves(3, Some(1))],
        vec![rename(3, "Mine"), moves(2, None)],
    ] {
        let sent = queue.sends();
        let changes: Vec<_> = sent.iter().map(|(_, change)| change.clone()).collect();
        assert_eq!(changes, going);
        for (number, _) in sent {
            queue.went(number, Ok(()));
        }
    }
}

#[test]
fn one_that_cant_be_read_loses_no_others() {
    let home = meh_testing::TestDir::new();
    let mut queue = Queue::open(file(&home));
    queue.add(waiting(pin(1)));
    queue.add(waiting(pin(2)));
    drop(queue);
    let kept = std::fs::read_to_string(file(&home)).unwrap();
    let kept = kept.replacen("pin_thread", "from_a_newer_app", 1);
    std::fs::write(file(&home), kept).unwrap();
    assert_eq!(Queue::open(file(&home)).sends_one().1, pin(2));
}

#[test]
fn it_says_what_it_was_based_on_only_if_it_waited_and_that_wasnt_its_own() {
    let mut queue = Queue::holding([rename(1, "One"), rename(1, "Two")]);
    assert_eq!(queue.next(false, false, |_, _| false), []);
    let first = queue.sends_one();
    assert_eq!(first.1, rename(1, "One"));
    queue.went(first.0, Ok(()));
    let second = queue.sends_one();
    assert_eq!(second.1, rename(1, "Two").whatever_it_was());
    let mut queue = Queue::holding([rename(1, "One")]);
    assert_eq!(queue.sends_one().1, rename(1, "One").whatever_it_was());
}

#[test]
fn a_thread_is_put_away_after_what_was_written_and_messages_follow_a_choice() {
    let mut queue = Queue::holding([archive(1)]);
    assert_eq!(queue.next(true, true, |_, _| true), []);
    assert_eq!(queue.sends_one().1, archive(1));

    let choice = ModelChoice {
        model: "other".into(),
        effort: None,
    };
    let asked = ChooseModel {
        thread: thread(1),
        choice,
        was: None,
    };
    let mut queue = Queue::holding([Change::Thread(asked.into())]);
    assert!(queue.holds_up(thread(1), NOW + 1));
    assert!(!queue.holds_up(thread(1), NOW - 1), "written before it");
    assert!(!queue.holds_up(thread(2), NOW + 1));
    let (number, _) = queue.sends_one();
    queue.went(number, Ok(()));
    assert!(!queue.holds_up(thread(1), NOW + 1));
}
