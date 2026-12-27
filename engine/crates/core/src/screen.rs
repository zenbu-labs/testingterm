use ghostty_vt::{CellWide, CursorVisualStyle, RenderState, RowCells, RowIterator, Terminal};
use serde_json::{json, Value};

use crate::config::Rgb;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cell {
    pub text: String,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub underline: u8,
    pub strike: bool,
    pub overline: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub wide: bool,
    pub spacer: bool,
    pub link: bool,
}

impl Default for Cell {
    fn default() -> Cell {
        Cell {
            text: String::new(),
            fg: None,
            bg: None,
            bold: false,
            italic: false,
            faint: false,
            underline: 0,
            strike: false,
            overline: false,
            inverse: false,
            invisible: false,
            wide: false,
            spacer: false,
            link: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
    Hollow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub visible: bool,
    pub shape: CursorShape,
}

// Uncommitted input-method text, drawn at the cursor like Ghostty's preedit but never part of the cells.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Composition {
    pub text: String,
    pub col: u16,
    pub row: u16,
    pub width: u16,
    pub cells: Vec<(char, bool)>,
}

impl Composition {
    // Ghostty's Preedit.range: text running past the right edge shifts left, and text wider than the row keeps its end.
    pub fn place(text: &str, codepoints: &[(char, bool)], cursor: Cursor, cols: u16) -> Composition {
        let max = cols.saturating_sub(1);
        let start = cursor.col.min(max);
        let room = max - start + 1;
        let mut width = 0u16;
        let mut offset = 0;
        for (i, (_, wide)) in codepoints.iter().enumerate().rev() {
            width += if *wide { 2 } else { 1 };
            if width > room {
                offset = i;
                break;
            }
        }
        let end = if width > 0 { start + width - 1 } else { start };
        let shift = end.saturating_sub(max);
        let (col, end) = (start.saturating_sub(shift), end.saturating_sub(shift));
        let mut cells = Vec::new();
        let mut x = col;
        for &(c, wide) in &codepoints[offset..] {
            if x > max {
                break;
            }
            cells.push((c, wide));
            x += if wide { 2 } else { 1 };
        }
        let width = if cells.is_empty() { 0 } else { end.min(max) - col + 1 };
        let text = if cells.len() == codepoints.len() { text.to_string() } else { cells.iter().map(|(c, _)| c).collect() };
        Composition { text, col, row: cursor.row, width, cells }
    }

    pub fn covers(&self, col: u16, row: u16) -> bool {
        row == self.row && col >= self.col && col < self.col + self.width
    }
}

// Ghostty's preeditCallback: each codepoint takes its own width, and zero-width ones are dropped.
pub fn composition_cells(text: &str) -> Vec<(char, bool)> {
    text.chars()
        .filter_map(|c| match ghostty_vt::unicode_codepoint_width(c as u32) {
            0 => None,
            width => Some((c, width >= 2)),
        })
        .collect()
}

#[derive(Debug, Clone, Hash)]
pub struct Screen {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
    pub cursor: Option<Cursor>,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor_color: Rgb,
    pub cursor_text: Option<Rgb>,
    pub composition: Option<Composition>,
}

impl Screen {
    pub fn cell(&self, col: u16, row: u16) -> &Cell {
        &self.cells[row as usize * self.cols as usize + col as usize]
    }

    pub fn line(&self, row: u16) -> String {
        let mut line = String::new();
        for col in 0..self.cols {
            let cell = self.cell(col, row);
            if cell.spacer {
                continue;
            }
            if cell.text.is_empty() {
                line.push(' ');
            } else {
                line.push_str(&cell.text);
            }
        }
        line.trim_end().to_string()
    }

    pub fn lines(&self) -> Vec<String> {
        (0..self.rows).map(|row| self.line(row)).collect()
    }

    pub fn text(&self) -> String {
        let mut lines = self.lines();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn styled(&self) -> Value {
        let rows: Vec<Value> = (0..self.rows)
            .map(|row| {
                let mut spans: Vec<Value> = Vec::new();
                let mut current: Option<(Value, String, u16)> = None;
                for col in 0..self.cols {
                    let cell = self.cell(col, row);
                    if cell.spacer {
                        continue;
                    }
                    let style = json!({
                        "fg": cell.fg.map(Rgb::hex),
                        "bg": cell.bg.map(Rgb::hex),
                        "bold": cell.bold,
                        "italic": cell.italic,
                        "faint": cell.faint,
                        "underline": match cell.underline { 0 => Value::Bool(false), 1 => Value::Bool(true), 2 => json!("double"), 3 => json!("curly"), 4 => json!("dotted"), _ => json!("dashed") },
                        "overline": cell.overline,
                        "strikethrough": cell.strike,
                        "inverse": cell.inverse,
                    });
                    let text = if cell.text.is_empty() { " " } else { cell.text.as_str() };
                    match &mut current {
                        Some((s, t, _)) if *s == style => t.push_str(text),
                        _ => {
                            if let Some((s, t, c)) = current.take() {
                                spans.push(span(s, t, c));
                            }
                            current = Some((style, text.to_string(), col));
                        }
                    }
                }
                if let Some((s, t, c)) = current.take() {
                    spans.push(span(s, t, c));
                }
                Value::Array(spans)
            })
            .collect();
        Value::Array(rows)
    }
}

fn span(mut style: Value, text: String, col: u16) -> Value {
    style["text"] = Value::String(text);
    style["col"] = json!(col);
    if let Value::Object(map) = &mut style {
        map.retain(|_, v| !matches!(v, Value::Null | Value::Bool(false)));
    }
    style
}

pub struct Reader {
    state: RenderState,
    rows: RowIterator,
    cells: RowCells,
    bytes: Vec<u8>,
    text: String,
}

impl Reader {
    pub fn new() -> Result<Reader, String> {
        Ok(Reader {
            state: RenderState::new().map_err(|e| e.to_string())?,
            rows: RowIterator::new().map_err(|e| e.to_string())?,
            cells: RowCells::new().map_err(|e| e.to_string())?,
            bytes: Vec::new(),
            text: String::new(),
        })
    }

    // Copies the terminal's changed rows into the reader's own state, which `read` builds screens from.
    pub fn update(&mut self, terminal: &Terminal) -> Result<(), String> {
        self.state.update(terminal).map_err(|e| e.to_string())
    }

    pub fn read(&mut self, cursor_color: Option<Rgb>) -> Result<Screen, String> {
        let err = |e: ghostty_vt::Error| e.to_string();
        let cols = self.state.cols().map_err(err)?;
        let rows = self.state.rows().map_err(err)?;
        let colors = self.state.colors().map_err(err)?;
        let mut cells = Vec::with_capacity(cols as usize * rows as usize);
        let mut iter = self.state.populate_row_iterator(&mut self.rows).map_err(err)?;
        let mut row = 0u16;
        while iter.next() && row < rows {
            let mut cell_iter = iter.populate_cells(&mut self.cells).map_err(err)?;
            let mut col = 0u16;
            while cell_iter.next() && col < cols {
                if cell_iter.is_default_blank().unwrap_or(false) {
                    cells.push(Cell::default());
                    col += 1;
                    continue;
                }
                let data = cell_iter.basic_data().map_err(err)?;
                cell_iter.grapheme_text_into(&mut self.bytes, &mut self.text).map_err(err)?;
                let style = data.style;
                let rgb = |c: ghostty_vt::RgbColor| Rgb::new(c.r, c.g, c.b);
                cells.push(Cell {
                    text: self.text.clone(),
                    fg: cell_iter.fg_color().ok().flatten().map(rgb),
                    bg: cell_iter.bg_color().ok().flatten().map(rgb),
                    bold: style.bold,
                    italic: style.italic,
                    faint: style.faint,
                    underline: if style.underlined { style.underline.max(1) } else { 0 },
                    strike: style.strikethrough,
                    overline: style.overline,
                    inverse: style.inverse,
                    invisible: style.invisible,
                    wide: data.wide == CellWide::Wide,
                    spacer: matches!(data.wide, CellWide::SpacerTail | CellWide::SpacerHead),
                    link: data.has_hyperlink,
                });
                col += 1;
            }
            while col < cols {
                cells.push(Cell::default());
                col += 1;
            }
            row += 1;
        }
        cells.resize(cols as usize * rows as usize, Cell::default());
        let cursor = self.state.cursor().map_err(err)?;
        let cursor = cursor.viewport.map(|v| Cursor {
            col: v.x,
            row: v.y,
            visible: cursor.visible,
            shape: match cursor.visual_style {
                CursorVisualStyle::Block => CursorShape::Block,
                CursorVisualStyle::Bar => CursorShape::Bar,
                CursorVisualStyle::Underline => CursorShape::Underline,
                CursorVisualStyle::BlockHollow => CursorShape::Hollow,
            },
        });
        let foreground = Rgb::new(colors.foreground.r, colors.foreground.g, colors.foreground.b);
        Ok(Screen {
            cols,
            rows,
            cells,
            cursor,
            background: Rgb::new(colors.background.r, colors.background.g, colors.background.b),
            foreground,
            cursor_color: cursor_color.unwrap_or(foreground),
            cursor_text: None,
            composition: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(text: &str, col: u16, cols: u16) -> (u16, u16, String) {
        let cursor = Cursor { col, row: 0, visible: true, shape: CursorShape::Block };
        let c = Composition::place(text, &composition_cells(text), cursor, cols);
        (c.col, c.width, c.text)
    }

    // Ghostty's "preedit range covers exact cell width" and "preedit range shifts left at right edge" tests.
    #[test]
    fn placement_matches_ghosttys_preedit_range() {
        assert_eq!(place("a", 2, 10), (2, 1, "a".into()));
        assert_eq!(place("가", 2, 10), (2, 2, "가".into()));
        assert_eq!(place("가", 9, 10), (8, 2, "가".into()));
        assert_eq!(place("abcdefghijk", 0, 10), (0, 10, "abcdefghij".into()), "the codepoint that falls off the grid is not reported");
        assert_eq!(place("e\u{301}", 0, 10), (0, 1, "e\u{301}".into()), "a zero-width codepoint is not drawn but stays in the text");
    }
}
