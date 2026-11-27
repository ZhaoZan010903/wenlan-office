use iced::keyboard::{Key, Modifiers, key::Named};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Save,
    SaveAs,
    Print,
    Close,
    Search,
    SwitchMode,
    Focus,
    Typewriter,
    Find,
    Goto,
    Undo,
    Redo,
    Ribbon,
    Collapse,
    Open,
    New,
    Copy,
    Cut,
    Paste,
}
pub fn shortcut(key: &Key, mods: Modifiers) -> Option<Command> {
    use Command::*;
    if !mods.control() {
        return match key {
            Key::Named(Named::F8) => Some(Focus),
            Key::Named(Named::F9) => Some(Typewriter),
            Key::Named(Named::F10) => Some(Ribbon),
            _ => None,
        };
    }
    match key.as_ref() {
        Key::Named(Named::F1) => Some(Collapse),
        Key::Character(s) => match s.to_ascii_lowercase().as_str() {
            "s" => Some(if mods.shift() { SaveAs } else { Save }),
            "p" => Some(Print),
            "w" => Some(Close),
            "k" => Some(Search),
            "/" => Some(SwitchMode),
            "f" => Some(Find),
            "g" => Some(Goto),
            "z" => Some(if mods.shift() { Redo } else { Undo }),
            "y" => Some(Redo),
            "o" => Some(Open),
            "n" => Some(New),
            "c" => Some(Copy),
            "x" => Some(Cut),
            "v" => Some(Paste),
            _ => None,
        },
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_global_keys() {
        for (key, cmd) in [
            ("s", Command::Save),
            ("/", Command::SwitchMode),
            ("k", Command::Search),
            ("w", Command::Close),
            ("g", Command::Goto),
        ] {
            let k = Key::Character(key.into());
            assert_eq!(shortcut(&k, Modifiers::CTRL), Some(cmd));
            assert_eq!(shortcut(&k, Modifiers::empty()), None)
        }
        assert_eq!(
            shortcut(
                &Key::Character("S".into()),
                Modifiers::CTRL | Modifiers::SHIFT
            ),
            Some(Command::SaveAs)
        );
    }
}
