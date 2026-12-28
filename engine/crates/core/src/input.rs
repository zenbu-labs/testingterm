use ghostty_vt::ffi;
use ghostty_vt::{KeyEncoder, KeyEvent, Terminal};

#[derive(Clone)]
pub struct Key {
    pub key: ffi::GhosttyKey,
    pub mods: u16,
    pub text: Option<String>,
    pub unshifted: u32,
}

// The order a chord's modifiers go down; they come up in reverse.
const MODIFIERS: [(&str, u16, ffi::GhosttyKey); 4] = [
    ("ctrl", ffi::GHOSTTY_MODS_CTRL as u16, ffi::GhosttyKey_GHOSTTY_KEY_CONTROL_LEFT),
    ("alt", ffi::GHOSTTY_MODS_ALT as u16, ffi::GhosttyKey_GHOSTTY_KEY_ALT_LEFT),
    ("shift", ffi::GHOSTTY_MODS_SHIFT as u16, ffi::GhosttyKey_GHOSTTY_KEY_SHIFT_LEFT),
    ("cmd", ffi::GHOSTTY_MODS_SUPER as u16, ffi::GhosttyKey_GHOSTTY_KEY_META_LEFT),
];

fn modifier(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" | "c" => ffi::GHOSTTY_MODS_CTRL,
        "shift" | "s" => ffi::GHOSTTY_MODS_SHIFT,
        "alt" | "option" | "opt" | "meta" | "m" | "a" => ffi::GHOSTTY_MODS_ALT,
        "super" | "cmd" | "command" | "win" => ffi::GHOSTTY_MODS_SUPER,
        _ => return None,
    } as u16)
}

impl Key {
    // The modifier this key itself is, 0 for any other key.
    fn own_mod(&self) -> u16 {
        MODIFIERS.iter().find(|(_, _, key)| *key == self.key).map_or(0, |(_, bit, _)| *bit)
    }

    fn is(&self, other: &Key) -> bool {
        self.key == other.key && (self.key != ffi::GhosttyKey_GHOSTTY_KEY_UNIDENTIFIED || self.unshifted == other.unshifted)
    }

    pub fn with_mods(mut self, mods: u16) -> Key {
        self.mods |= mods;
        if mods & ffi::GHOSTTY_MODS_SHIFT as u16 != 0 {
            self.text = self.text.map(|text| text.chars().map(shifted_of).collect());
        }
        self
    }
}

// Keys held down. A key's mods are the modifiers it needs down: a chord's own, a modifier held by itself its own bit, and none for a modifier a chord brought down.
#[derive(Default)]
pub struct Held(Vec<Key>);

impl Held {
    pub fn mods(&self) -> u16 {
        self.0.iter().fold(0, |mods, key| mods | key.own_mod())
    }

    pub fn check_free(&self, key: &Key, spec: &str) -> Result<(), String> {
        if self.0.iter().any(|held| held.is(key)) {
            // fixme: placeholder copy
            return Err(format!("\"{spec}\" is already held down (release it first)"));
        }
        Ok(())
    }

    // The key events of a chord going down: its modifiers not held yet, then the key.
    pub fn down(&mut self, key: &Key, spec: &str) -> Result<Vec<Key>, String> {
        self.check_free(key, spec)?;
        let needed = key.mods & !key.own_mod() & !self.mods();
        let mut events = Vec::new();
        for (_, bit, code) in MODIFIERS.iter().filter(|(_, bit, _)| needed & bit != 0) {
            self.0.push(Key { key: *code, mods: 0, text: None, unshifted: 0 });
            events.push(Key { key: *code, mods: self.mods() | bit, text: None, unshifted: 0 });
        }
        self.0.push(key.clone());
        events.push(key.clone().with_mods(self.mods()));
        Ok(events)
    }

    fn release(&mut self, key: &Key) {
        self.0.retain(|held| !held.is(key));
        for held in &mut self.0 {
            held.mods &= !key.own_mod();
        }
    }

    // The key events of a chord coming up: the key, then its modifiers no other held key needs (all of them when the chord is only modifiers). Each carries the modifiers still held after it.
    pub fn up(&mut self, key: &Key, spec: &str) -> Result<Vec<Key>, String> {
        let chord = key.mods & !key.own_mod();
        let missing = MODIFIERS.iter().find(|(_, bit, _)| chord & !self.mods() & bit != 0).map(|(name, _, _)| *name);
        if let Some(name) = missing.or((!self.0.iter().any(|held| held.is(key))).then_some(spec)) {
            // fixme: placeholder copy
            return Err(format!("\"{name}\" is not held down"));
        }
        self.release(key);
        let mut events = vec![Key { mods: 0, ..key.clone() }.with_mods(self.mods())];
        for (_, bit, code) in MODIFIERS.iter().rev().filter(|(_, bit, _)| chord & bit != 0) {
            if key.own_mod() == 0 && self.0.iter().any(|held| held.mods & bit != 0) {
                continue;
            }
            let modifier = Key { key: *code, mods: 0, text: None, unshifted: 0 };
            self.release(&modifier);
            events.push(modifier.with_mods(self.mods()));
        }
        Ok(events)
    }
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

const SHIFTED: [(char, char); 21] = [
    ('~', '`'), ('|', '\\'), ('{', '['), ('}', ']'), ('<', ','), ('+', '='), ('_', '-'), ('>', '.'), ('"', '\''),
    (':', ';'), ('?', '/'), ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'),
    ('*', '8'), ('(', '9'), (')', '0'),
];

fn shifted_of(c: char) -> char {
    SHIFTED.iter().find(|(_, u)| *u == c).map(|(s, _)| *s).unwrap_or(c.to_ascii_uppercase())
}

fn unshifted_of(c: char) -> char {
    SHIFTED.iter().find(|(s, _)| *s == c).map(|(_, u)| *u).unwrap_or(c.to_ascii_lowercase())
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
        // fixme: placeholder copy
        mods |= self::modifier(&modifier.to_ascii_lowercase()).ok_or_else(|| format!("unknown modifier \"{}\" in \"{spec}\" (use ctrl, shift, alt, cmd)", modifier.to_ascii_lowercase()))?;
    }
    if let Some(key) = named(&name.to_ascii_lowercase()) {
        let text = (key == ffi::GhosttyKey_GHOSTTY_KEY_SPACE).then(|| " ".to_string());
        let unshifted = if text.is_some() { ' ' as u32 } else { 0 };
        return Ok(Key { key, mods, text, unshifted });
    }
    if let Some(own) = modifier(&name.to_ascii_lowercase()).filter(|_| name.len() > 1) {
        let (_, _, key) = MODIFIERS.into_iter().find(|(_, bit, _)| *bit == own).ok_or("unknown modifier")?;
        return Ok(Key { key, mods: mods | own, text: None, unshifted: 0 });
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(char_key(c).with_mods(mods)),
        // fixme: placeholder copy
        _ => Err(format!("unknown key \"{name}\" (try Enter, Tab, Escape, Up, F5, ctrl+c, a)")),
    }
}

// While an input method is composing, keys belong to it: Ghostty's encoder sends nothing then except plain modifiers.
fn encode_event(terminal: &Terminal, encoder: &mut KeyEncoder, key: &Key, composing: bool, action: ffi::GhosttyKeyAction) -> Result<Vec<u8>, String> {
    encoder.set_from_terminal(terminal);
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
    encoder.encode(&event).map_err(|e| e.to_string())
}

// A key pressed and released at once.
pub fn encode(terminal: &Terminal, encoder: &mut KeyEncoder, key: &Key, composing: bool) -> Result<Vec<u8>, String> {
    let mut bytes = encode_down(terminal, encoder, key, composing)?;
    let released = Key { mods: key.mods & !key.own_mod(), ..key.clone() };
    bytes.extend(encode_up(terminal, encoder, &released, composing)?);
    Ok(bytes)
}

pub fn encode_up(terminal: &Terminal, encoder: &mut KeyEncoder, key: &Key, composing: bool) -> Result<Vec<u8>, String> {
    encode_event(terminal, encoder, key, composing, ffi::GhosttyKeyAction_GHOSTTY_KEY_ACTION_RELEASE)
}

pub fn encode_down(terminal: &Terminal, encoder: &mut KeyEncoder, key: &Key, composing: bool) -> Result<Vec<u8>, String> {
    let mut bytes = encode_event(terminal, encoder, key, composing, ffi::GhosttyKeyAction_GHOSTTY_KEY_ACTION_PRESS)?;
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
