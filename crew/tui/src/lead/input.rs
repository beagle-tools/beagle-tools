//! Whether a Claude Code pane's input box (`❯ …`) is empty, so crew may
//! type a line into it.
//!
//! On an empty input line Claude Code draws ghost text: a suggested next
//! prompt or a placeholder, dim (SGR 2), its first character in inverse
//! video when it paints its own cursor there. A text capture drops the
//! styling, so the suggestion reads as typed text and every line crew
//! holds for an empty box waits. Crew reads the pane with its control
//! sequences instead ([`Rex::capture_vt`](crate::ports::Rex::capture_vt))
//! and ignores what is drawn dim; when that capture fails it falls back to
//! the text screen ([`prompt_is_empty`]).

use super::Crew;
use crate::state::LeadRecord;

impl Crew<'_> {
    /// Whether `rec`'s pane shows Claude Code's input line with nothing
    /// typed on it (ghost text doesn't count). No input line (a dialog, a
    /// menu) or no screen at all is not empty.
    pub(crate) fn input_empty(&self, rec: &LeadRecord) -> bool {
        let (s, b) = (&rec.rex.session_id, &rec.rex.block_id);
        match self.rex.capture_vt(s, b) {
            Ok(vt) => input_is_empty_vt(&vt),
            Err(_) => prompt_is_empty(&self.rex.capture(s, b).unwrap_or_default()),
        }
    }
}

/// Whether `screen` (plain text) ends on Claude Code's empty input line
/// (`❯` and nothing after it). No input line at all (a permission dialog,
/// a menu) counts as not empty: typing there could pick an option. Ghost
/// text reads as typed here; [`input_is_empty_vt`] tells them apart.
pub(crate) fn prompt_is_empty(screen: &str) -> bool {
    screen
        .lines()
        .rev()
        .find_map(|l| l.trim_start().strip_prefix('❯'))
        .is_some_and(|input| input.trim().is_empty())
}

/// [`prompt_is_empty`] for a capture with its control sequences
/// (`rex capture --format=vt`): on the last line whose first visible
/// character is `❯`, only what is drawn dim, an inverse cursor cell right
/// before dim text, box-drawing borders and whitespace may follow.
pub(crate) fn input_is_empty_vt(vt: &str) -> bool {
    let lines = cells(vt);
    let Some(line) = lines.iter().rev().find(|l| {
        l.iter()
            .find(|c| !c.ch.is_whitespace())
            .is_some_and(|c| c.ch == '❯')
    }) else {
        return false;
    };
    let start = line.iter().position(|c| c.ch == '❯').map_or(0, |i| i + 1);
    let after = &line[start..];
    after.iter().enumerate().all(|(i, c)| {
        c.ch.is_whitespace()
            || is_border(c.ch)
            || c.dim
            || (c.inverse && after.get(i + 1).is_some_and(|n| n.dim))
    })
}

/// One character on screen and how it was drawn.
#[derive(Debug, Clone, Copy)]
struct Cell {
    ch: char,
    dim: bool,
    inverse: bool,
}

/// Box-drawing characters (U+2500–U+257F): input box borders.
fn is_border(ch: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&ch)
}

/// `vt` as lines of cells. SGR state carries across lines as in a
/// terminal; a cursor-forward (`ESC[nC`, how Rex writes runs of blanks)
/// is a space; every other escape sequence and control character draws
/// nothing.
fn cells(vt: &str) -> Vec<Vec<Cell>> {
    let mut lines = vec![Vec::new()];
    let (mut dim, mut inverse) = (false, false);
    let mut it = vt.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\x1b' => match it.next() {
                Some('[') => {
                    let mut params = String::new();
                    let mut last = None;
                    for c in it.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            last = Some(c);
                            break;
                        }
                        params.push(c);
                    }
                    match last {
                        Some('m') => sgr(&params, &mut dim, &mut inverse),
                        Some('C') => put(&mut lines, ' ', dim, inverse),
                        _ => {}
                    }
                }
                // OSC and the other string sequences run to BEL or ST.
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    while let Some(c) = it.next() {
                        if c == '\x07' || (c == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                // Character set designations take one more character.
                Some('(' | ')' | '*' | '+') => {
                    it.next();
                }
                _ => {}
            },
            '\n' => lines.push(Vec::new()),
            '\t' => put(&mut lines, ' ', dim, inverse),
            c if c.is_control() => {}
            c => put(&mut lines, c, dim, inverse),
        }
    }
    lines
}

/// Draws `ch` at the end of the last line.
fn put(lines: &mut [Vec<Cell>], ch: char, dim: bool, inverse: bool) {
    if let Some(line) = lines.last_mut() {
        line.push(Cell { ch, dim, inverse });
    }
}

/// Applies one SGR (`ESC[…m`) parameter list to the dim and inverse
/// flags. Colours are skipped whole (`38;5;n`, `38;2;r;g;b`), so a colour
/// value of 2 or 7 isn't read as dim or inverse.
fn sgr(params: &str, dim: &mut bool, inverse: &mut bool) {
    let mut ps = params.split(';');
    while let Some(p) = ps.next() {
        if p.contains(':') {
            continue; // `38:2::r:g:b`: one parameter, a colour
        }
        match p.parse::<u16>().unwrap_or(0) {
            0 => (*dim, *inverse) = (false, false),
            2 => *dim = true,
            22 => *dim = false,
            7 => *inverse = true,
            27 => *inverse = false,
            38 | 48 | 58 => {
                let skip = match ps.next() {
                    Some("5") => 1,
                    Some("2") => 3,
                    _ => 0,
                };
                for _ in 0..skip {
                    ps.next();
                }
            }
            _ => {}
        }
    }
}
