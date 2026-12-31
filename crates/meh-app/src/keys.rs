#[cfg(not(target_os = "macos"))]
use crate::CloseWindow;
use crate::{
    ActualSize, ClearTerminal, CloseTabOrWindow, Complete, Confirm, Dismiss, Down, FindFile,
    FullScreen, GoIn, GoOut, Jump, MoveTab, NewThread, NextTab, NextThread, NextWaiting, OpenNth,
    OpenSettings, Pick, PreviousTab, PreviousThread, Quit, ShowKeys, SubmitDialog, Talk,
    ThreadAbove, ThreadBelow, ToggleConversationView, ToggleSidePanel, ToggleSidebar,
    ToggleTerminal, Up, ZoomIn, ZoomOut,
};
#[cfg(target_os = "macos")]
use crate::{CloseAll, Dictate, Hide, HideOthers, Minimize, MinimizeAll, ShowEmoji};
#[cfg(not(target_os = "macos"))]
use gpui_kit::component::input;
use gpui_kit::*;
use meh_client::sidebar::Direction;

pub struct Shortcut {
    pub name: &'static str,
    pub keys: &'static str,
    pub action: Box<dyn Action>,
}

const IS_MAC: bool = cfg!(target_os = "macos");
const FULL_SCREEN: &str = if IS_MAC { "ctrl-cmd-f" } else { "f11" };
pub const NEW_LINE: &str = if IS_MAC { "cmd-enter" } else { "ctrl-enter" };
const PICKS: &str = "123456789abcdefghijklmnopqrstuvwxyz";
const MOVE_ROW_KEYS: [(&str, Direction); 2] =
    [("alt-up", Direction::Up), ("alt-down", Direction::Down)];

macro_rules! pressed {
    (main $key:literal) => {
        if IS_MAC {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
    (anywhere $key:literal) => {
        pressed!(main $key)
    };
    (ctrl $key:literal) => {
        concat!("ctrl-", $key)
    };
    (alone $key:literal) => {
        $key
    };
    (own $key:ident) => {
        $key
    };
}

const ALSO_ZOOM_IN: [&str; 4] = [
    pressed!(main "="),
    pressed!(main "shift-="),
    pressed!(main "shift-+"),
    pressed!(main "add"),
];
const ALSO_ZOOM_OUT: &str = pressed!(main "subtract");
const ALSO_PREVIOUS_TAB: [&str; 2] = [pressed!(main "{"), pressed!(main "shift-{")];
const ALSO_NEXT_TAB: [&str; 2] = [pressed!(main "}"), pressed!(main "shift-}")];

const BELOW_THE_FIRST: [&str; 8] = [
    pressed!(main "2"),
    pressed!(main "3"),
    pressed!(main "4"),
    pressed!(main "5"),
    pressed!(main "6"),
    pressed!(main "7"),
    pressed!(main "8"),
    pressed!(main "9"),
];

fn those_below_the_first() -> Vec<KeyBinding> {
    let mut all = vec![];
    for (keys, nth) in BELOW_THE_FIRST.into_iter().zip(2..) {
        for context in ["Shell", "Shell > Input"] {
            all.push(KeyBinding::new(keys, OpenNth(nth), Some(context)));
        }
        if !IS_MAC {
            all.push(KeyBinding::new(keys, NoAction, Some("Terminal")));
        }
    }
    all
}

fn more_ways_to_zoom() -> Vec<KeyBinding> {
    let mut all = vec![];
    for context in ["Shell", "Shell > Input"] {
        all.extend(ALSO_ZOOM_IN.map(|keys| KeyBinding::new(keys, ZoomIn, Some(context))));
        all.push(KeyBinding::new(ALSO_ZOOM_OUT, ZoomOut, Some(context)));
    }
    all
}

fn more_ways_to_switch_tabs() -> Vec<KeyBinding> {
    let mut all = vec![];
    for context in ["Shell", "Shell > Input"] {
        all.extend(ALSO_PREVIOUS_TAB.map(|keys| KeyBinding::new(keys, PreviousTab, Some(context))));
        all.extend(ALSO_NEXT_TAB.map(|keys| KeyBinding::new(keys, NextTab, Some(context))));
    }
    all
}

#[cfg(target_os = "macos")]
fn what_the_system_has() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("alt-cmd-m", MinimizeAll, None),
        KeyBinding::new("alt-cmd-w", CloseAll, None),
        KeyBinding::new("fn-f", FullScreen, None),
        KeyBinding::new("fn-d", Dictate, None),
        KeyBinding::new("fn-e", ShowEmoji, None),
    ]
}

#[cfg(not(target_os = "macos"))]
fn what_the_system_has() -> Vec<KeyBinding> {
    let mut all = vec![
        KeyBinding::new("ctrl-insert", input::Copy, Some("Root")),
        KeyBinding::new("ctrl-insert", input::Copy, Some("Input")),
        KeyBinding::new("shift-insert", input::Paste, Some("Input")),
        KeyBinding::new("shift-delete", input::Cut, Some("Input")),
        KeyBinding::new("ctrl-shift-z", input::Redo, Some("Input")),
        KeyBinding::new("ctrl-insert", NoAction, Some("Terminal")),
    ];
    if cfg!(windows) {
        all.push(KeyBinding::new("alt-f4", CloseWindow, Some("Shell")));
    }
    all
}

macro_rules! shortcuts {
    ($($with:ident $key:tt => $action:expr, $name:literal;)*) => {
        pub fn shortcuts() -> Vec<Shortcut> {
            vec![$(Shortcut {
                name: $name,
                keys: pressed!($with $key),
                action: Box::new($action),
            }),*]
        }

        pub fn bindings() -> Vec<KeyBinding> {
            let mut all = vec![];
            $(
                let keys = pressed!($with $key);
                all.push(KeyBinding::new(keys, $action, Some("Shell")));
                if stringify!($with) != "alone" {
                    all.push(KeyBinding::new(keys, $action, Some("Shell > Input")));
                }
                if stringify!($with) == "alone" || stringify!($with) == "main" && !IS_MAC {
                    all.push(KeyBinding::new(keys, NoAction, Some("Terminal")));
                }
            )*
            all.extend(those_below_the_first());
            all.extend(more_ways_to_zoom());
            all.extend(more_ways_to_switch_tabs());
            all.extend(what_the_system_has());
            for keys in ["tab", "shift-tab", "ctrl-c"] {
                all.push(KeyBinding::new(keys, NoAction, Some("Terminal")));
            }
            if IS_MAC {
                all.push(KeyBinding::new("cmd-k", ClearTerminal, Some("Terminal")));
            }
            for context in ["List", "List > Input"] {
                all.push(KeyBinding::new("up", Up, Some(context)));
                all.push(KeyBinding::new("down", Down, Some(context)));
                all.push(KeyBinding::new("enter", Confirm, Some(context)));
            }
            for context in ["Dialog", "Dialog > Input"] {
                all.push(KeyBinding::new(pressed!(main "enter"), SubmitDialog, Some(context)));
            }
            all.push(KeyBinding::new(pressed!(main "enter"), NoAction, Some("Terminal")));
            all.push(KeyBinding::new("down", Down, Some("Servers > Input")));
            all.push(KeyBinding::new("tab", Complete, Some("Naming > Input")));
            for context in ["Menu", "Searched > Input"] {
                all.push(KeyBinding::new("right", GoIn, Some(context)));
                all.push(KeyBinding::new("left", GoOut, Some(context)));
            }
            for (at, key) in PICKS.char_indices() {
                all.push(KeyBinding::new(&PICKS[at..=at], Pick(key), Some("Menu")));
            }
            for (keys, direction) in MOVE_ROW_KEYS {
                all.push(KeyBinding::new(keys, Pick(menu_key_to_move(direction)), Some("Menu")));
            }
            all
        }
    };
}

shortcuts! {
    main "n" => NewThread, "New thread";
    main "k" => Jump, "Jump to anything";
    main "p" => FindFile, "Find a file";
    main "i" => Talk, "Talk. Hold, or press to start and stop";
    main "shift-n" => NextWaiting, "Next thread that needs you, or is unread";
    ctrl "tab" => NextThread, "Next thread";
    ctrl "shift-tab" => PreviousThread, "Previous thread";
    main "[" => ThreadAbove, "Thread above";
    main "]" => ThreadBelow, "Thread below";
    anywhere "shift-[" => PreviousTab, "Previous tab";
    anywhere "shift-]" => NextTab, "Next tab";
    main "1" => OpenNth(1), "First thread. 2 to 9 open those below it";
    alone "escape" => Dismiss, "Close whatever's open. Press twice to stop the agent";
    ctrl "`" => ToggleTerminal, "Show or hide the terminal";
    main "b" => ToggleSidebar, "Show or hide the sidebar";
    anywhere "shift-b" => ToggleSidePanel, "Show or hide overview";
    anywhere "shift-o" => ToggleConversationView, "Switch between summary and transcript";
    anywhere "shift-m" => MoveTab, "Move tab between right pane and top bar";
    anywhere "+" => ZoomIn, "Zoom in";
    anywhere "-" => ZoomOut, "Zoom out";
    anywhere "0" => ActualSize, "Actual size";
    main "," => OpenSettings, "Settings";
    main "/" => ShowKeys, "Keyboard shortcuts";
    own FULL_SCREEN => FullScreen, "Full screen";
    main "w" => CloseTabOrWindow, "Close tab or window";
    main "q" => Quit, "Quit";
}

pub fn shortcut(pressed: &Keystroke) -> Option<Box<dyn Action>> {
    let mut keymap = Keymap::default();
    keymap.add_bindings(bindings());
    let shell = KeyContext::parse("Shell").ok()?;
    let (found, _) = keymap.bindings_for_input(std::slice::from_ref(pressed), &[shell]);
    found.first().map(|binding| binding.action().boxed_clone())
}

pub fn is_allowed_from_extensions(action: &dyn Action) -> bool {
    let allowed: [&dyn Action; 20] = [
        &NewThread,
        &Jump,
        &FindFile,
        &NextWaiting,
        &NextThread,
        &PreviousThread,
        &ThreadAbove,
        &ThreadBelow,
        &PreviousTab,
        &NextTab,
        &ToggleSidebar,
        &ToggleSidePanel,
        &ToggleConversationView,
        &MoveTab,
        &ZoomIn,
        &ZoomOut,
        &ActualSize,
        &OpenSettings,
        &ShowKeys,
        &FullScreen,
    ];
    let is_for_the_window = action.partial_eq(&CloseTabOrWindow) || is_for_mac_windows(action);
    is_for_the_window
        || action.as_any().is::<OpenNth>()
        || allowed.iter().any(|its| its.partial_eq(action))
}

#[cfg(target_os = "macos")]
fn is_for_mac_windows(action: &dyn Action) -> bool {
    action.partial_eq(&Hide) || action.partial_eq(&Minimize)
}

#[cfg(not(target_os = "macos"))]
fn is_for_mac_windows(_: &dyn Action) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn pressed_outside(pressed: &Keystroke) -> Option<Box<dyn Action>> {
    shortcut(pressed).filter(|_| pressed.modifiers.control || pressed.key == FULL_SCREEN)
}

pub fn move_direction(pressed: &Keystroke) -> Option<Direction> {
    if pressed.modifiers != Modifiers::alt() {
        return None;
    }
    match pressed.key.as_str() {
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        _ => None,
    }
}

pub fn menu_key_to_move(direction: Direction) -> char {
    match direction {
        Direction::Up => '↑',
        Direction::Down => '↓',
    }
}

pub fn menu_key_label(key: char) -> String {
    let mut moves = MOVE_ROW_KEYS.into_iter();
    let moves = moves.find(|(_, direction)| menu_key_to_move(*direction) == key);
    moves.map_or_else(|| key.to_uppercase().to_string(), |(keys, _)| shown(keys))
}

pub fn shown(keys: &str) -> String {
    let last = keys[..keys.len() - 1].rfind('-').map_or(0, |at| at + 1);
    let (held, key) = keys.split_at(last);
    let names = held
        .split_terminator('-')
        .chain([key])
        .map(|key| match (key, IS_MAC) {
            ("cmd", _) => "⌘".to_owned(),
            ("ctrl", true) => "⌃".to_owned(),
            ("shift", true) => "⇧".to_owned(),
            ("alt", true) => "⌥".to_owned(),
            ("up", _) => "↑".to_owned(),
            ("down", _) => "↓".to_owned(),
            ("escape", _) => "Esc".to_owned(),
            (key, _) => key[..1].to_uppercase() + &key[1..],
        });
    names
        .collect::<Vec<_>>()
        .join(if IS_MAC { "" } else { "+" })
}

pub fn that(does: &dyn Action) -> String {
    let all = shortcuts();
    let mut all = all.iter();
    let found = all.find(|shortcut| shortcut.action.partial_eq(does));
    found.map_or_else(String::new, |shortcut| shown(shortcut.keys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn runs(key: &'static str, inside: &[&str]) -> Vec<String> {
        let mut keymap = Keymap::default();
        keymap.add_bindings([
            KeyBinding::new("tab", Down, Some("Root")),
            KeyBinding::new("ctrl-c", Down, Some("Root")),
        ]);
        keymap.add_bindings(bindings());
        let stack: Vec<_> = inside
            .iter()
            .map(|name| KeyContext::parse(name).unwrap())
            .collect();
        let (found, _) = keymap.bindings_for_input(&[Keystroke::parse(key).unwrap()], &stack);
        found
            .iter()
            .map(|binding| binding.action().name().to_owned())
            .collect()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_page_gives_back_only_shortcuts() {
        let runs = |key| {
            let action = pressed_outside(&Keystroke::parse(key).unwrap());
            action.map(|it| it.name().to_owned())
        };
        assert_eq!(runs("ctrl-k").unwrap(), Jump.name());
        assert_eq!(runs("ctrl-shift-tab").unwrap(), PreviousThread.name());
        assert_eq!(runs("f11").unwrap(), FullScreen.name());
        for its_own in ["escape", "ctrl-c", "ctrl-alt-k", "tab", "k"] {
            assert_eq!(runs(its_own), None, "{its_own}");
        }
    }

    #[test]
    fn no_shortcut_confirms_types_or_moves_a_choice() {
        for key in [
            "enter",
            "space",
            "tab",
            "shift-tab",
            "up",
            "down",
            "left",
            "right",
            "1",
            "a",
            "y",
            "delete",
        ] {
            assert!(shortcut(&Keystroke::parse(key).unwrap()).is_none(), "{key}");
        }
        for key in ["enter", "space", "v"] {
            for held in ["ctrl", "cmd", "alt", "shift"] {
                let mut pressed = Keystroke::parse(key).unwrap();
                pressed.modifiers = Keystroke::parse(held).unwrap().modifiers;
                assert!(shortcut(&pressed).is_none(), "{held}-{key}");
            }
        }
    }

    #[test]
    fn an_extension_cant_talk_quit_start_a_shell_or_reach_other_windows() {
        let refused: Vec<_> = shortcuts()
            .into_iter()
            .filter(|its| !is_allowed_from_extensions(&*its.action))
            .map(|its| its.action.name())
            .collect();
        let expected = [
            Talk.name(),
            Dismiss.name(),
            ToggleTerminal.name(),
            Quit.name(),
        ];
        assert_eq!(refused, expected);
        for binding in what_the_system_has() {
            let name = binding.action().name();
            if ["Close", "Dictate", "HideOthers", "All"]
                .iter()
                .any(|its| name.contains(its))
            {
                assert!(!is_allowed_from_extensions(binding.action()), "{name}");
            }
        }
    }

    #[test]
    fn a_terminal_gets_the_keys_a_shell_uses() {
        let terminal = ["Root", "Shell", "Terminal"];
        for key in [
            "ctrl-w", "ctrl-n", "ctrl-k", "ctrl-b", "ctrl-[", "ctrl-/", "escape", "tab", "ctrl-c",
        ] {
            assert_eq!(runs(key, &terminal), [""; 0], "{key}");
        }
    }

    #[test]
    fn numbers_letters_and_arrows_only_pick_where_nobody_types() {
        let menu = ["Root", "Shell", "List Menu"];
        let search = ["Root", "Shell", "List", "Input"];
        for (key, does) in [
            ("3", "meh::Pick"),
            ("a", "meh::Pick"),
            ("right", "meh::GoIn"),
        ] {
            assert_eq!(runs(key, &menu), [does]);
            assert_eq!(runs(key, &search), [""; 0]);
        }
        assert_eq!(runs("down", &menu), ["meh::Down"]);
        let searched = ["Root", "Shell", "List Searched", "Input"];
        assert_eq!(runs("right", &searched), ["meh::GoIn"]);
        assert_eq!(runs("3", &searched), [""; 0]);
    }

    #[test]
    fn a_list_takes_only_the_keys_it_needs_from_whoever_types() {
        let typing = ["Root", "Shell", "List Naming", "Input"];
        for (key, does) in [
            ("up", "meh::Up"),
            ("down", "meh::Down"),
            ("enter", "meh::Confirm"),
            ("tab", "meh::Complete"),
        ] {
            assert_eq!(runs(key, &typing)[0], does);
        }
        for key in ["left", "right", "3", "a"] {
            assert_eq!(runs(key, &typing), [""; 0], "{key}");
        }
    }

    #[test]
    fn a_field_with_servers_opens_them_and_keeps_its_other_keys() {
        let field = ["Root", "Shell", "Servers", "Input"];
        assert_eq!(runs("down", &field)[0], "meh::Down");
        for key in ["up", "enter", "tab"] {
            assert_eq!(runs(key, &field), runs(key, &["Root", "Shell", "Input"]));
        }
    }

    #[test]
    fn a_terminal_can_still_be_left_by_key() {
        let terminal = ["Root", "Shell", "Terminal"];
        assert_eq!(runs("ctrl-`", &terminal), ["meh::ToggleTerminal"]);
        assert_eq!(runs("ctrl-tab", &terminal), ["meh::NextThread"]);
        assert_eq!(runs("ctrl-shift-tab", &terminal), ["meh::PreviousThread"]);
    }

    #[test]
    fn the_side_panel_opens_and_moves_from_wherever_someone_types() {
        for inside in [
            &["Root", "Shell"][..],
            &["Root", "Shell", "Input"],
            &["Root", "Shell", "Terminal"],
        ] {
            let toggle = runs(pressed!(main "shift-b"), inside);
            assert_eq!(toggle[0], "meh::ToggleSidePanel", "{inside:?}");
            let moves = runs(pressed!(main "shift-m"), inside);
            assert_eq!(moves[0], "meh::MoveTab", "{inside:?}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_terminal_on_a_mac_is_cleared_and_not_left() {
        let terminal = ["Root", "Shell", "Terminal"];
        assert_eq!(runs("cmd-k", &terminal)[0], "meh::ClearTerminal");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_app_hides_and_minimizes_from_anywhere() {
        let places: [&[&str]; 4] = [
            &["Root"],
            &["Root", "Shell"],
            &["Root", "Shell", "Input"],
            &["Root", "Shell", "Terminal"],
        ];
        for inside in places {
            assert_eq!(runs("cmd-h", inside), ["meh::Hide"], "{inside:?}");
            assert_eq!(runs("alt-cmd-h", inside), ["meh::HideOthers"]);
            assert_eq!(runs("cmd-m", inside), ["meh::Minimize"]);
            assert_eq!(runs("alt-cmd-m", inside), ["meh::MinimizeAll"]);
            assert_eq!(runs("alt-cmd-w", inside), ["meh::CloseAll"]);
            assert_eq!(runs("fn-f", inside), ["meh::FullScreen"]);
            assert_eq!(runs("fn-d", inside), ["meh::Dictate"]);
            assert_eq!(runs("fn-e", inside), ["meh::ShowEmoji"]);
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn older_keys_to_copy_work_too() {
        let typing = ["Root", "Shell", "Input"];
        for (key, does) in [
            ("ctrl-insert", input::Copy.name()),
            ("shift-insert", input::Paste.name()),
            ("shift-delete", input::Cut.name()),
            ("ctrl-shift-z", input::Redo.name()),
        ] {
            assert_eq!(runs(key, &typing)[0], does, "{key}");
        }
        let terminal = ["Root", "Shell", "Terminal"];
        for key in ["ctrl-insert", "shift-insert"] {
            assert_eq!(runs(key, &terminal), [""; 0], "{key}");
        }
        assert_eq!(runs("alt-f4", &typing).len(), usize::from(cfg!(windows)));
    }

    #[test]
    fn a_number_opens_the_thread_there_also_from_where_you_type() {
        let mut keymap = Keymap::default();
        keymap.add_bindings(bindings());
        let numbers = [pressed!(main "1")].into_iter().chain(BELOW_THE_FIRST);
        for (keys, nth) in numbers.zip(1..) {
            let pressed = [Keystroke::parse(keys).unwrap()];
            for inside in [&["Shell"][..], &["Shell", "Input"], &["Shell", "Terminal"]] {
                let stack: Vec<_> = inside
                    .iter()
                    .map(|name| KeyContext::parse(name).unwrap())
                    .collect();
                let (found, _) = keymap.bindings_for_input(&pressed, &stack);
                let opens = found
                    .first()
                    .is_some_and(|it| it.action().partial_eq(&OpenNth(nth)));
                let is_the_shells = !IS_MAC && inside.contains(&"Terminal");
                assert_eq!(opens, !is_the_shells, "{keys} {inside:?}");
            }
        }
    }

    #[test]
    fn full_screen_works_from_anywhere() {
        for last in ["Shell", "Input", "Terminal"] {
            let runs = runs(FULL_SCREEN, &["Root", "Shell", last]);
            assert_eq!(runs[0], "meh::FullScreen", "{last}");
        }
    }

    #[test]
    fn a_menu_shows_the_keys_that_are_listed() {
        let mut keymap = Keymap::default();
        keymap.add_bindings(bindings());
        for listed in shortcuts() {
            let shown = keymap.bindings_for_action(listed.action.as_ref()).next();
            let shown = shown.unwrap().keystrokes()[0].inner().clone();
            assert_eq!(shown, Keystroke::parse(listed.keys).unwrap());
        }
    }

    #[test]
    fn it_zooms_from_anywhere_however_plus_is_typed() {
        let places: [&[&str]; 3] = [
            &["Root", "Shell"],
            &["Root", "Shell", "Input"],
            &["Root", "Shell", "Terminal"],
        ];
        for inside in places {
            for keys in ALSO_ZOOM_IN.into_iter().chain([pressed!(main "+")]) {
                assert_eq!(runs(keys, inside)[0], "meh::ZoomIn", "{keys} {inside:?}");
            }
            for keys in [pressed!(main "-"), ALSO_ZOOM_OUT] {
                assert_eq!(runs(keys, inside)[0], "meh::ZoomOut", "{keys} {inside:?}");
            }
            let usual = runs(pressed!(main "0"), inside);
            assert_eq!(usual[0], "meh::ActualSize", "{inside:?}");
        }
    }

    #[test]
    fn every_shortcut_does_what_the_list_says() {
        for shortcut in shortcuts() {
            let does = runs(shortcut.keys, &["Root", "Shell"]);
            assert_eq!(does, [shortcut.action.name()], "{}", shortcut.keys);
        }
    }

    #[test]
    fn tab_switching_works_from_shell_input_and_terminal() {
        let places: [&[&str]; 3] = [
            &["Root", "Shell"],
            &["Root", "Shell", "Input"],
            &["Root", "Shell", "Terminal"],
        ];
        for inside in places {
            assert_eq!(
                runs(pressed!(main "shift-["), inside)[0],
                "meh::PreviousTab",
                "{inside:?}"
            );
            assert_eq!(
                runs(pressed!(main "shift-]"), inside)[0],
                "meh::NextTab",
                "{inside:?}"
            );
            for keys in ALSO_PREVIOUS_TAB {
                assert_eq!(
                    runs(keys, inside)[0],
                    "meh::PreviousTab",
                    "{keys} {inside:?}"
                );
            }
            for keys in ALSO_NEXT_TAB {
                assert_eq!(runs(keys, inside)[0], "meh::NextTab", "{keys} {inside:?}");
            }
        }
    }

    #[test]
    fn a_dialog_submits_with_ctrl_or_cmd_enter_even_from_an_input() {
        let submit = pressed!(main "enter");
        for inside in [
            &["Root", "Shell", "Dialog"][..],
            &["Root", "Shell", "Dialog", "Input"],
            &["Root", "Shell", "List Dialog"],
            &["Root", "Shell", "List Dialog", "Input"],
        ] {
            assert_eq!(runs(submit, inside)[0], "meh::SubmitDialog", "{inside:?}");
        }
        assert_eq!(
            runs("enter", &["Root", "Shell", "List Dialog", "Input"])[0],
            "meh::Confirm"
        );
        assert_eq!(
            runs(submit, &["Root", "Shell", "Dialog", "Terminal"]),
            [""; 0]
        );
        for outside in [&["Root", "Shell"][..], &["Root", "Shell", "Input"]] {
            assert_eq!(runs(submit, outside), [""; 0], "{outside:?}");
        }
    }

    #[test]
    fn keys_are_written_as_this_system_does() {
        let written = if IS_MAC {
            "⌃⇧Tab"
        } else {
            "Ctrl+Shift+Tab"
        };
        assert_eq!(shown("ctrl-shift-tab"), written);
        assert_eq!(shown("escape"), "Esc");
        assert_eq!(shown("ctrl--"), if IS_MAC { "⌃-" } else { "Ctrl+-" });
        assert_eq!(shown("ctrl-+"), if IS_MAC { "⌃+" } else { "Ctrl++" });
        assert_eq!(menu_key_label('r'), "R");
        for (direction, arrow) in [(Direction::Up, "↑"), (Direction::Down, "↓")] {
            let held = if IS_MAC { "⌥" } else { "Alt+" };
            let written = format!("{held}{arrow}");
            assert_eq!(menu_key_label(menu_key_to_move(direction)), written);
        }
    }

    #[test]
    fn a_row_and_its_menu_move_it_by_the_same_keys() {
        let mut keymap = Keymap::default();
        keymap.add_bindings(bindings());
        let menu = ["Shell", "List Menu"].map(|name| KeyContext::parse(name).unwrap());
        for (keys, direction) in MOVE_ROW_KEYS {
            let pressed = Keystroke::parse(keys).unwrap();
            assert_eq!(move_direction(&pressed), Some(direction));
            let (found, _) = keymap.bindings_for_input(&[pressed], &menu);
            let picks = Pick(menu_key_to_move(direction));
            assert!(found[0].action().partial_eq(&picks), "{keys}");
        }
        for other in ["up", "down", "ctrl-up", "alt-shift-down", "alt-left"] {
            assert_eq!(
                move_direction(&Keystroke::parse(other).unwrap()),
                None,
                "{other}"
            );
        }
    }
}
