use ghostty_vt::ffi;
use ghostty_vt::{KeyEncoder, KeyEvent, Terminal};

pub struct Key {
    pub key: ffi::GhosttyKey,
    pub mods: u16,
    pub text: Option<String>,
    pub unshifted: u32,
}

fn named(name: &str) -> Option<ffi::GhosttyKey> {
    Some(match name {
        "enter" | "return" => ffi::GhosttyKey_GHOSTTY_KEY_ENTER,
        "tab" => ffi::GhosttyKey_GHOSTTY_KEY_TAB,
        "escape" | "esc" => ffi::GhosttyKey_GHOSTTY_KEY_ESCAPE,
        "backspace" => ffi::GhosttyKey_GHOSTTY_KEY_BACKSPACE,
        "delete" | "del" => ffi::GhosttyKey_GHOSTTY_KEY_DELETE,
        "insert" => ffi::GhosttyKey_GHOSTTY_KEY_INSERT,
        "up" | "arrowup" => ffi::GhosttyKey_GHOSTTY_KEY_ARROW_UP,
        "down" | "arrowdown" => ffi::GhosttyKey_GHOSTTY_KEY_ARROW_DOWN,
        "left" | "arrowleft" => ffi::GhosttyKey_GHOSTTY_KEY_ARROW_LEFT,
        "right" | "arrowright" => ffi::GhosttyKey_GHOSTTY_KEY_ARROW_RIGHT,
        "home" => ffi::GhosttyKey_GHOSTTY_KEY_HOME,
        "end" => ffi::GhosttyKey_GHOSTTY_KEY_END,
        "pageup" => ffi::GhosttyKey_GHOSTTY_KEY_PAGE_UP,
        "pagedown" => ffi::GhosttyKey_GHOSTTY_KEY_PAGE_DOWN,
        "space" => ffi::GhosttyKey_GHOSTTY_KEY_SPACE,
        _ => {
            let number = name.strip_prefix('f')?.parse::<u32>().ok()?;
            if !(1..=24).contains(&number) {
                return None;
            }
            ffi::GhosttyKey_GHOSTTY_KEY_F1 + (number - 1) as ffi::GhosttyKey
        }
    })
}

fn physical(c: char) -> (ffi::GhosttyKey, bool) {
    let lower = c.to_ascii_lowercase();
    let key = match lower {
        'a'..='z' => ffi::GhosttyKey_GHOSTTY_KEY_A + (lower as u32 - 'a' as u32) as ffi::GhosttyKey,
        '0'..='9' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_0 + (lower as u32 - '0' as u32) as ffi::GhosttyKey,
        ' ' => ffi::GhosttyKey_GHOSTTY_KEY_SPACE,
        '`' | '~' => ffi::GhosttyKey_GHOSTTY_KEY_BACKQUOTE,
        '\\' | '|' => ffi::GhosttyKey_GHOSTTY_KEY_BACKSLASH,
        '[' | '{' => ffi::GhosttyKey_GHOSTTY_KEY_BRACKET_LEFT,
        ']' | '}' => ffi::GhosttyKey_GHOSTTY_KEY_BRACKET_RIGHT,
        ',' | '<' => ffi::GhosttyKey_GHOSTTY_KEY_COMMA,
        '=' | '+' => ffi::GhosttyKey_GHOSTTY_KEY_EQUAL,
        '-' | '_' => ffi::GhosttyKey_GHOSTTY_KEY_MINUS,
        '.' | '>' => ffi::GhosttyKey_GHOSTTY_KEY_PERIOD,
        '\'' | '"' => ffi::GhosttyKey_GHOSTTY_KEY_QUOTE,
        ';' | ':' => ffi::GhosttyKey_GHOSTTY_KEY_SEMICOLON,
        '/' | '?' => ffi::GhosttyKey_GHOSTTY_KEY_SLASH,
        '!' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_1,
        '@' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_2,
        '#' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_3,
        '$' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_4,
        '%' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_5,
        '^' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_6,
        '&' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_7,
        '*' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_8,
        '(' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_9,
        ')' => ffi::GhosttyKey_GHOSTTY_KEY_DIGIT_0,
        _ => ffi::GhosttyKey_GHOSTTY_KEY_UNIDENTIFIED,
    };
    let shifted = c.is_ascii_uppercase() || "~|{}<+_>\":?!@#$%^&*()".contains(c);
    (key, shifted)
}

fn unshifted_of(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('~', '`'), ('|', '\\'), ('{', '['), ('}', ']'), ('<', ','), ('+', '='), ('_', '-'), ('>', '.'), ('"', '\''),
        (':', ';'), ('?', '/'), ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'),
        ('*', '8'), ('(', '9'), (')', '0'),
    ];
    PAIRS.iter().find(|(s, _)| *s == c).map(|(_, u)| *u).unwrap_or(c.to_ascii_lowercase())
}

pub fn char_key(c: char) -> Key {
    match c {
        '\n' | '\r' => Key { key: ffi::GhosttyKey_GHOSTTY_KEY_ENTER, mods: 0, text: None, unshifted: 0 },
        '\t' => Key { key: ffi::GhosttyKey_GHOSTTY_KEY_TAB, mods: 0, text: None, unshifted: 0 },
        '\x1b' => Key { key: ffi::GhosttyKey_GHOSTTY_KEY_ESCAPE, mods: 0, text: None, unshifted: 0 },
        '\x7f' | '\x08' => Key { key: ffi::GhosttyKey_GHOSTTY_KEY_BACKSPACE, mods: 0, text: None, unshifted: 0 },
        c => {
            let (key, shifted) = physical(c);
            Key {
                key,
                mods: if shifted { ffi::GHOSTTY_MODS_SHIFT as u16 } else { 0 },
                text: Some(c.to_string()),
                unshifted: unshifted_of(c) as u32,
            }
        }
    }
}

pub fn parse_key(spec: &str) -> Result<Key, String> {
    let spec = spec.trim();
    if spec == "+" {
        return Ok(char_key('+'));
    }
    let parts: Vec<&str> = if spec.ends_with("++") {
        let mut parts: Vec<&str> = spec[..spec.len() - 2].split('+').collect();
        parts.push("+");
        parts
    } else {
        spec.split('+').collect()
    };
    let (name, modifiers) = parts.split_last().ok_or("empty key")?;
    let mut mods = 0u16;
    for modifier in modifiers {
        mods |= match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "c" => ffi::GHOSTTY_MODS_CTRL,
            "shift" | "s" => ffi::GHOSTTY_MODS_SHIFT,
            "alt" | "option" | "opt" | "meta" | "m" | "a" => ffi::GHOSTTY_MODS_ALT,
            "super" | "cmd" | "command" | "win" => ffi::GHOSTTY_MODS_SUPER,
            // fixme: placeholder copy
            other => return Err(format!("unknown modifier \"{other}\" in \"{spec}\" (use ctrl, shift, alt, cmd)")),
        } as u16;
    }
    if let Some(key) = named(&name.to_ascii_lowercase()) {
        let text = (key == ffi::GhosttyKey_GHOSTTY_KEY_SPACE).then(|| " ".to_string());
        let unshifted = if text.is_some() { ' ' as u32 } else { 0 };
        return Ok(Key { key, mods, text, unshifted });
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let mut key = char_key(c);
            key.mods |= mods;
            if mods & ffi::GHOSTTY_MODS_SHIFT as u16 != 0 && c.is_ascii_lowercase() {
                key.text = Some(c.to_ascii_uppercase().to_string());
            }
            Ok(key)
        }
        // fixme: placeholder copy
        _ => Err(format!("unknown key \"{name}\" (try Enter, Tab, Escape, Up, F5, ctrl+c, a)")),
    }
}

// While an input method is composing, keys belong to it: Ghostty's encoder sends nothing then except plain modifiers.
pub fn encode(terminal: &Terminal, encoder: &mut KeyEncoder, key: &Key, composing: bool) -> Result<Vec<u8>, String> {
    encoder.set_from_terminal(terminal);
    let mut bytes = Vec::new();
    for action in [ffi::GhosttyKeyAction_GHOSTTY_KEY_ACTION_PRESS, ffi::GhosttyKeyAction_GHOSTTY_KEY_ACTION_RELEASE] {
        let mut event = KeyEvent::new().map_err(|e| e.to_string())?;
        event.set_action(action);
        event.set_key(key.key);
        event.set_mods(key.mods);
        event.set_composing(composing);
        let ctrl_or_super = key.mods & (ffi::GHOSTTY_MODS_CTRL | ffi::GHOSTTY_MODS_SUPER) as u16 != 0;
        if let Some(text) = &key.text {
            if !ctrl_or_super || key.key == ffi::GhosttyKey_GHOSTTY_KEY_UNIDENTIFIED {
                event.set_utf8(text);
            }
        }
        if key.unshifted != 0 {
            event.set_unshifted_codepoint(key.unshifted);
        }
        bytes.extend(encoder.encode(&event).map_err(|e| e.to_string())?);
    }
    if composing {
        return Ok(bytes);
    }
    let alt_only = key.mods & ffi::GHOSTTY_MODS_ALT as u16 != 0 && key.mods & (ffi::GHOSTTY_MODS_CTRL | ffi::GHOSTTY_MODS_SUPER) as u16 == 0;
    if let Some(text) = &key.text {
        if bytes.is_empty() {
            bytes.extend(text.as_bytes());
        }
        if alt_only && bytes == text.as_bytes() {
            bytes.insert(0, 0x1b);
        }
    }
    Ok(bytes)
}

// Text an input method commits, sent like Ghostty's committedTextAction: one key event with the text and no key, so even kitty's report-all mode gets the plain text.
pub fn commit(terminal: &Terminal, encoder: &mut KeyEncoder, text: &str) -> Result<Vec<u8>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    encoder.set_from_terminal(terminal);
    let mut event = KeyEvent::new().map_err(|e| e.to_string())?;
    event.set_action(ffi::GhosttyKeyAction_GHOSTTY_KEY_ACTION_PRESS);
    event.set_key(ffi::GhosttyKey_GHOSTTY_KEY_UNIDENTIFIED);
    event.set_utf8(text);
    let bytes = encoder.encode(&event).map_err(|e| e.to_string())?;
    Ok(if bytes.is_empty() { text.as_bytes().to_vec() } else { bytes })
}
