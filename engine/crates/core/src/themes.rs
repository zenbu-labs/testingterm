use crate::config::{Rgb, Theme};

static GHOSTTY: &str = include_str!("../../../themes/ghostty.tsv");
static REX: &str = include_str!("../../../themes/rex.tsv");

fn tables(name: &str) -> (Vec<&'static str>, &str) {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("rex:") {
        (vec![REX], &name[4..])
    } else if lower.starts_with("ghostty:") {
        (vec![GHOSTTY], &name[8..])
    } else {
        (vec![GHOSTTY, REX], name)
    }
}

fn lines<'a>(tables: &'a [&'static str]) -> impl Iterator<Item = &'static str> + 'a {
    tables.iter().flat_map(|t| t.lines())
}

fn normalize(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || *c == '+').flat_map(char::to_lowercase).collect()
}

fn parse(line: &str) -> Option<(&str, Theme)> {
    let mut fields = line.split('\t');
    let name = fields.next()?;
    let background = Rgb::parse(fields.next()?)?;
    let foreground = Rgb::parse(fields.next()?)?;
    let cursor = fields.next().and_then(Rgb::parse).unwrap_or(foreground);
    let cursor_text = fields.next().and_then(Rgb::parse);
    let fallback = Theme::dark().palette;
    let palette = fields
        .next()
        .unwrap_or("")
        .split(',')
        .enumerate()
        .map(|(i, hex)| Rgb::parse(hex).unwrap_or(fallback.get(i).copied().unwrap_or_default()))
        .collect();
    Some((name, Theme { background, foreground, cursor, cursor_text, palette }))
}

pub fn names() -> impl Iterator<Item = &'static str> {
    GHOSTTY.lines().chain(REX.lines()).filter_map(|line| line.split('\t').next())
}

pub fn find(name: &str) -> Result<Theme, String> {
    match name.to_ascii_lowercase().as_str() {
        "dark" => return Ok(Theme::dark()),
        "light" => return Ok(Theme::light()),
        _ => {}
    }
    let (tables, name) = tables(name);
    let wanted = normalize(name);
    let id_of = |line: &str| line.split('\t').nth(6).map(normalize);
    let exact = lines(&tables).filter_map(parse).find(|(n, _)| *n == name);
    let loose = || lines(&tables).find(|line| line.split('\t').next().map(normalize).as_deref() == Some(wanted.as_str()) || id_of(line).as_deref() == Some(wanted.as_str())).and_then(parse);
    if let Some((_, theme)) = exact.or_else(loose) {
        return Ok(theme);
    }
    let close: Vec<&str> = names().filter(|n| normalize(n).contains(&wanted) || wanted.contains(&normalize(n))).take(5).collect();
    // fixme: placeholder copy
    Err(if close.is_empty() {
        format!("unknown theme \"{name}\" (testingterm themes lists all {} of them)", names().count())
    } else {
        format!("unknown theme \"{name}\"; did you mean {}?", close.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", "))
    })
}
