//! Text out of a PDF. A PDF only knows where each letter stands, so lines, paragraphs, headings,
//! tables and columns have to be found again. Urdu is read from right to left by place.
use crate::{
    convert::{Res, say},
    words::{Block, Doc, Line, Run, push, right, run},
};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Letter {
    pub c: char,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// How tall the letters are.
    pub size: f32,
    pub bold: bool,
    pub slant: bool,
}
/// Letters that belong together, without a wide hole.
#[derive(Clone, Debug, Default)]
struct Piece {
    x: f32,
    end: f32,
    t: Line,
}
#[derive(Clone, Debug, Default)]
struct Row {
    y: f32,
    size: f32,
    urdu: bool,
    p: Vec<Piece>,
}
impl Piece {
    fn text(&self) -> String {
        crate::words::plain(&self.t)
    }
}
impl Row {
    fn x(&self) -> f32 {
        self.p.iter().map(|p| p.x).fold(f32::MAX, f32::min)
    }
    fn end(&self) -> f32 {
        self.p.iter().map(|p| p.end).fold(f32::MIN, f32::max)
    }
    fn text(&self) -> String {
        self.p.iter().map(Piece::text).collect::<Vec<_>>().join(" ")
    }
}

pub fn read(path: &Path, mut step: impl FnMut(usize, usize)) -> Res<Doc> {
    let bad = |_| say("This PDF is damaged");
    let d = pdf_oxide::PdfDocument::open(path).map_err(bad)?;
    if d.is_encrypted() && !d.authenticate(b"").unwrap_or(false) {
        return Err(say("This PDF has a password"));
    }
    let n = d.page_count().map_err(bad)?;
    let mut pages = vec![];
    for i in 0..n {
        let all = d.extract_chars(i).unwrap_or_default();
        pages.push(rows(
            all.into_iter()
                .map(|c| Letter {
                    c: c.char,
                    x: c.bbox.x,
                    y: c.bbox.y,
                    w: c.bbox.width,
                    size: c.font_size,
                    bold: c.font_weight as u16 >= 600 || c.font_name.contains("Bold"),
                    slant: c.is_italic,
                })
                .collect(),
        ));
        step(i + 1, n)
    }
    if pages.iter().all(Vec::is_empty) {
        return Err(say("This PDF has no text. Its pages are only pictures"));
    }
    Ok(blocks(pages))
}
/// Some PDFs save finished shapes, like the joined "fi" or the four forms of an Urdu letter.
fn whole(c: char) -> String {
    use windows::Win32::Globalization::*;
    if !matches!(c as u32, 0xFB00..=0xFDFF | 0xFE70..=0xFEFC) {
        return c.into();
    }
    let (from, mut to) = ([c as u16], [0; 32]);
    let n = unsafe { NormalizeString(NormalizationKC, &from, Some(&mut to)) };
    String::from_utf16_lossy(&to[..n.max(0) as usize])
}
fn rows(mut all: Vec<Letter>) -> Vec<Row> {
    all.retain(|l| l.c != '\u{FFFD}' && !l.c.is_control() && l.size > 0.5);
    all.sort_by(|a, b| b.y.total_cmp(&a.y));
    // Letters at nearly the same height are a line. Hanging Urdu letters reach further.
    let mut lines: Vec<Vec<Letter>> = vec![];
    for l in all {
        let near = lines.last().and_then(|v| {
            // The line's own height is where most of its solid letters stand.
            let m = v.iter().find(|m| m.w > 0.0).unwrap_or(&v[0]);
            let far = if right(l.c) || v.iter().any(|m| right(m.c)) {
                0.62
            } else {
                0.4
            };
            ((m.y - l.y).abs() < far * m.size.max(l.size)).then_some(())
        });
        match near {
            Some(()) => lines.last_mut().unwrap().push(l),
            None => lines.push(vec![l]),
        }
    }
    let mut out: Vec<Row> = lines.into_iter().filter_map(row).collect();
    out.retain(|r| !r.p.is_empty());
    out
}
fn row(mut v: Vec<Letter>) -> Option<Row> {
    let urdu = v.iter().filter(|l| right(l.c)).count() * 2
        > v.iter().filter(|l| l.c.is_alphabetic()).count();
    let mut sizes: Vec<f32> = v
        .iter()
        .filter(|l| !l.c.is_whitespace())
        .map(|l| l.size)
        .collect();
    sizes.sort_by(f32::total_cmp);
    let size = *sizes.get(sizes.len() / 2)?;
    // Most letters stand at the height of the line, a few hang above or below.
    let mut ys: Vec<f32> = v.iter().filter(|l| l.w > 0.0).map(|l| l.y).collect();
    ys.sort_by(f32::total_cmp);
    let y = *ys.get(ys.len() / 2).unwrap_or(&v[0].y);
    // Word also writes blanks on top of letters. They mean nothing.
    let solid: Vec<(f32, f32)> = v
        .iter()
        .filter(|l| !l.c.is_whitespace() && l.w > 0.0)
        .map(|l| (l.x, l.x + l.w))
        .collect();
    v.retain(|l| {
        !l.c.is_whitespace()
            || !solid
                .iter()
                .any(|(a, b)| l.x.max(*a) + l.w * 0.5 < (l.x + l.w).min(*b))
    });
    if urdu {
        v.sort_by(|a, b| (b.x + b.w).total_cmp(&(a.x + a.w)));
        // Numbers and English words inside still run from left to right.
        let ltr = |l: &Letter| l.c.is_ascii_alphanumeric();
        let mut i = 0;
        while i < v.len() {
            if ltr(&v[i]) {
                let mut e = i + 1;
                let mut last = i;
                while e < v.len() && !right(v[e].c) {
                    if ltr(&v[e]) {
                        last = e
                    }
                    e += 1
                }
                v[i..=last].reverse();
                i = last
            }
            i += 1
        }
    } else {
        v.sort_by(|a, b| a.x.total_cmp(&b.x))
    }
    // Hanging Urdu letters leave holes inside a word, so there only real blanks count.
    let blanks = urdu && v.iter().any(|l| l.c.is_whitespace());
    let mut p: Vec<Piece> = vec![];
    let mut was: Option<Letter> = None;
    for l in v {
        if let Some(o) = &was {
            // Bold is sometimes the same letter printed twice.
            if o.c == l.c && l.w > 0.0 && (o.x - l.x).abs() < l.w * 0.25 {
                continue;
            }
        }
        let gap = was
            .as_ref()
            .map_or(0.0, |o| (l.x - o.x - o.w).max(o.x - l.x - l.w));
        let dot = p
            .last()
            .is_some_and(|p| bullet(&p.text()).is_some_and(|t| t.is_empty()));
        if p.is_empty() || (gap > size * GUTTER && !dot && l.w > 0.0) {
            p.push(Piece {
                x: l.x,
                end: l.x + l.w,
                t: vec![],
            })
        } else if !blanks && gap > size * if urdu { 0.3 } else { 0.18 } && !l.c.is_whitespace() {
            add(p.last_mut().unwrap(), " ", &l)
        }
        let o = p.last_mut().unwrap();
        o.x = o.x.min(l.x);
        o.end = o.end.max(l.x + l.w);
        if l.c.is_whitespace() || l.c == '\u{AD}' {
            add(o, " ", &l)
        } else {
            add(o, &whole(l.c), &l)
        }
        // A blank does not count as something the next letter stands beside.
        if !l.c.is_whitespace() && l.w > 0.0 {
            was = Some(l)
        }
    }
    p.retain(|p| !p.text().trim().is_empty());
    for q in &mut p {
        if let Some(r) = q.t.last_mut() {
            r.t.truncate(r.t.trim_end().len())
        }
    }
    Some(Row { y, size, urdu, p })
}
fn add(p: &mut Piece, t: &str, l: &Letter) {
    let end = p.t.last().map_or(true, |r| r.t.ends_with(' '));
    if t == " " {
        // Never two blanks, and none at the start.
        if !end {
            p.t.last_mut().unwrap().t.push(' ')
        }
        return;
    }
    push(
        &mut p.t,
        Run {
            t: t.into(),
            bold: l.bold,
            slant: l.slant,
        },
    )
}
/// The text behind a dot at the start of a line.
fn bullet(t: &str) -> Option<&str> {
    let mut c = t.chars();
    let first = c.next()?;
    let rest = c.as_str();
    let dot = matches!(
        first,
        '•' | '◦' | '▪' | '‣' | '●' | '○' | '■' | '∙' | '\u{F0B7}' | '\u{F0A7}'
    );
    (dot || (matches!(first, '-' | '–') && rest.starts_with(' '))).then_some(rest.trim_start())
}
/// "1." or "2)" at the start.
fn counted(t: &str) -> bool {
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    (1..=3).contains(&n) && (t[n..].starts_with(". ") || t[n..].starts_with(") "))
}

/// Printed columns stand closer together than the cells of a table.
const GUTTER: f32 = 0.9;
const CELL: f32 = 1.9;
/// Pieces too close for two cells are one text after all.
fn close(mut r: Row) -> Row {
    let mut v: Vec<Piece> = vec![];
    for p in std::mem::take(&mut r.p) {
        match v.last_mut() {
            Some(o) if (p.x - o.end).max(o.x - p.end) <= r.size * CELL => {
                o.x = o.x.min(p.x);
                o.end = o.end.max(p.end);
                for (i, mut t) in p.t.into_iter().enumerate() {
                    if i == 0 {
                        t.t.insert(0, ' ')
                    }
                    push(&mut o.t, t)
                }
            }
            _ => v.push(p),
        }
    }
    r.p = v;
    r
}
/// Two columns next to each other become one after the other.
fn columns(rows: Vec<Row>) -> Vec<Vec<Row>> {
    // Where most lines have a hole, with real text on both sides of it.
    let long = |p: &[Piece]| p.iter().map(|p| p.text().chars().count()).sum::<usize>();
    let sides = |r: &Row, x: f32| -> Option<(Vec<Piece>, Vec<Piece>)> {
        if r.p.iter().any(|p| p.x < x && p.end > x) {
            return None;
        }
        Some(r.p.iter().cloned().partition(|p| p.end <= x))
    };
    let mut best: Option<(usize, f32)> = None;
    for r in &rows {
        let mut p: Vec<&Piece> = r.p.iter().collect();
        p.sort_by(|a, b| a.x.total_cmp(&b.x));
        for w in p.windows(2) {
            let x = (w[0].end + w[1].x) / 2.0;
            if best.is_some_and(|b| (b.1 - x).abs() < 1.0) {
                continue;
            }
            let (mut n, mut l, mut m) = (0, 0, 0);
            for (a, b) in rows.iter().filter_map(|r| sides(r, x)) {
                if !a.is_empty() && !b.is_empty() {
                    n += 1;
                    l += long(&a);
                    m += long(&b)
                }
            }
            let across = rows.iter().filter(|r| sides(r, x).is_none()).count();
            // Short pieces on one side are a table, not a column.
            if n >= 5 && n * 3 > across && l > n * 22 && m > n * 22 && best.is_none_or(|b| n > b.0)
            {
                best = Some((n, x))
            }
        }
    }
    let Some((_, x)) = best else {
        return vec![rows.into_iter().map(close).collect()];
    };
    let mut out: Vec<Vec<Row>> = vec![vec![]];
    let (mut left, mut other): (Vec<Row>, Vec<Row>) = (vec![], vec![]);
    let flush = |out: &mut Vec<Vec<Row>>, l: &mut Vec<Row>, r: &mut Vec<Row>| {
        let urdu = l.iter().filter(|r| r.urdu).count() * 2 > l.len();
        let (a, b) = if urdu {
            (std::mem::take(r), std::mem::take(l))
        } else {
            (std::mem::take(l), std::mem::take(r))
        };
        out.push(a);
        out.push(b);
        out.push(vec![])
    };
    for r in rows {
        match sides(&r, x) {
            Some((a, b)) => {
                for (p, to) in [(a, &mut left), (b, &mut other)] {
                    if !p.is_empty() {
                        to.push(Row { p, ..r })
                    }
                }
            }
            None => {
                flush(&mut out, &mut left, &mut other);
                out.last_mut().unwrap().push(r)
            }
        }
    }
    flush(&mut out, &mut left, &mut other);
    out.retain(|v| !v.is_empty());
    out.into_iter()
        .map(|v| v.into_iter().map(close).collect())
        .collect()
}
/// The words of a line, and the numbers in it.
fn parts(r: &Row) -> (String, Vec<i64>) {
    let t = r.text();
    let digit = |c: char| c.is_ascii_digit();
    let words = t.chars().filter(|c| !digit(*c)).collect();
    let all = t.split(|c| !digit(c)).filter(|n| !n.is_empty());
    (words, all.map(|n| n.parse().unwrap_or(-1)).collect())
}
fn blocks(mut pages: Vec<Vec<Row>>) -> Doc {
    // Page numbers and lines that repeat at the edge of every page are not text.
    if pages.len() > 2 {
        for top in [true, false] {
            let edge = |p: &[Row]| {
                if top {
                    p.first().cloned()
                } else {
                    p.last().cloned()
                }
            };
            let all: Vec<_> = pages
                .iter()
                .enumerate()
                .filter_map(|(i, p)| edge(p).map(|r| (i as i64, parts(&r), r.y as i32)))
                .collect();
            for (i, p) in pages.iter_mut().enumerate() {
                let Some(r) = edge(p) else { continue };
                let (me, y) = (parts(&r), r.y as i32);
                // Each number stays the same or counts with the pages. Other numbers are a table.
                let same = |(k, a, h): &&(i64, (String, Vec<i64>), i32)| {
                    let step = i as i64 - k;
                    *h == y
                        && a.0 == me.0
                        && a.1.len() == me.1.len()
                        && a.1.iter().zip(&me.1).all(|(a, m)| m == a || m - a == step)
                };
                if all.iter().filter(same).count() * 5 > all.len() * 3 {
                    if top {
                        p.remove(0);
                    } else {
                        p.pop();
                    }
                }
            }
        }
    }
    // Most letters have the size of the normal text. Bigger lines are headings.
    let mut count = std::collections::HashMap::<i32, usize>::new();
    let near = |s: f32| (s * 2.0).round() as i32;
    for r in pages.iter().flatten() {
        *count.entry(near(r.size)).or_default() += r.text().len()
    }
    let body = count
        .iter()
        .max_by_key(|c| (*c.1, -*c.0))
        .map_or(22, |c| *c.0);
    let mut big: Vec<i32> = count
        .keys()
        .copied()
        .filter(|s| *s as f32 > body as f32 * 1.12)
        .collect();
    big.sort_by(|a, b| b.cmp(a));
    let level = |r: &Row| {
        big.iter()
            .position(|s| *s == near(r.size))
            .map(|i| (i as u8 + 1).min(6))
    };

    let mut out: Doc = vec![];
    for (i, rows) in pages.into_iter().enumerate() {
        if i > 0 {
            out.push(Block::Page)
        }
        if rows.is_empty() {
            let t = format!("[Page {} has no text that can be read. It may be a picture.]", i + 1);
            out.push(Block::Para(vec![run(&t)]));
            continue;
        }
        for part in columns(rows) {
            let end = part.iter().map(Row::end).fold(f32::MIN, f32::max);
            let start = part.iter().map(Row::x).fold(f32::MAX, f32::min);
            let mut was: Option<Row> = None;
            for (k, r) in part.iter().enumerate() {
                let same =
                    |o: Option<&Row>| o.is_some_and(|o| o.p.len() == r.p.len() || o.p.len() > 1);
                let table = r.p.len() > 1
                    && (same(part.get(k + 1)) || same(k.checked_sub(1).and_then(|k| part.get(k))));
                if table {
                    out.push(Block::Row(r.p.iter().map(|p| p.t.clone()).collect()));
                    was = None;
                    continue;
                }
                let mut l: Line = vec![];
                for p in &r.p {
                    if !l.is_empty() {
                        push(&mut l, run("\t"))
                    }
                    p.t.iter().for_each(|r| push(&mut l, r.clone()))
                }
                let t = r.text();
                let dot = bullet(&t).map(str::len);
                // It goes on with the paragraph when the line before was full and is close.
                let on = was.as_ref().is_some_and(|o| {
                    let full = if r.urdu {
                        o.x() - start < (end - start) * 0.18
                    } else {
                        end - o.end() < (end - start) * 0.18
                    };
                    let gap = o.y - r.y;
                    near(o.size) == near(r.size)
                        && o.urdu == r.urdu
                        && dot.is_none()
                        && !counted(&t)
                        && gap < r.size * 1.75
                        && gap > 0.0
                        && (full || level(r).is_some())
                });
                was = Some(r.clone());
                if on {
                    if let Some(Block::Para(o) | Block::Item(_, _, o) | Block::Head(_, o)) =
                        out.last_mut()
                    {
                        // A word cut at the end of a line grows together again.
                        let cut = o.last().is_some_and(|x| {
                            x.t.ends_with('-')
                                && x.t.chars().rev().nth(1).is_some_and(char::is_alphabetic)
                        }) && t.chars().next().is_some_and(char::is_lowercase);
                        if cut {
                            o.last_mut().unwrap().t.pop();
                        } else if let Some(x) = o.last_mut() {
                            x.t.push(' ')
                        }
                        l.into_iter().for_each(|r| push(o, r));
                        continue;
                    }
                }
                if let Some(n) = dot {
                    // Take the dot away, the list draws its own.
                    let mut skip = t.len() - n;
                    for r in &mut l {
                        let k = skip.min(r.t.len());
                        r.t.drain(..k);
                        skip -= k
                    }
                    l.retain(|r| !r.t.is_empty());
                    let deep = ((r.x() - start) / 30.0).clamp(0.0, 4.0) as u8;
                    out.push(Block::Item(false, if r.urdu { 0 } else { deep }, l))
                } else if let Some(h) = level(r).filter(|_| t.chars().count() < 200) {
                    // A heading is bold by itself.
                    out.push(Block::Head(h, vec![run(&t)]))
                } else {
                    out.push(Block::Para(l))
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(t: &str, x: f32, y: f32) -> Vec<Letter> {
        let one = |(i, c)| Letter {
            c,
            x: x + i as f32 * 6.0,
            y,
            w: 6.0,
            size: 12.0,
            bold: false,
            slant: false,
        };
        t.chars().enumerate().map(one).collect()
    }
    #[test]
    fn urdu_reads_from_the_right() {
        // On the page the first letter stands at the far right.
        let page: String = "سلام 25"
            .chars()
            .rev()
            .collect::<String>()
            .replace("52", "25");
        assert_eq!(rows(put(&page, 100.0, 50.0))[0].text(), "سلام 25");
    }
    #[test]
    fn says_which_page_has_no_text() {
        let d = blocks(vec![rows(put("words", 50.0, 50.0)), vec![]]);
        let t = crate::words::to_text(&d);
        assert!(t.starts_with("words") && t.contains("Page 2 has no text"), "{t}")
    }
    #[test]
    fn page_numbers_go_and_tables_stay() {
        let page = |i: usize| {
            let mut all = put("Report 2026", 50.0, 800.0);
            for k in 0..3 {
                let y = 700.0 - k as f32 * 20.0;
                all.extend(put(&format!("{}", 1000 + i * 137 + k * 11), 50.0, y));
                all.extend(put(&format!("{}", 5000 + i * 71 + k * 7), 300.0, y))
            }
            all
        };
        let text = |pages: Vec<Vec<Letter>>| {
            crate::words::to_text(&blocks(pages.into_iter().map(rows).collect()))
        };
        let foot = |i: usize| put(&format!("Page {} of 12", i + 8), 280.0, 30.0);
        let t = text((0..5).map(|i| [page(i), foot(i)].concat()).collect());
        assert!(!t.contains("Report") && !t.contains("Page"), "{t}");
        // Only the numbers: their first and last row stand at the edge.
        let t = text((0..5).map(|i| page(i).split_off(11)).collect());
        for i in 0..5 {
            for k in 0..3 {
                let n = format!("{}", 1000 + i * 137 + k * 11);
                assert!(t.contains(&n), "{n} is gone: {t}")
            }
        }
    }
    #[test]
    fn two_columns() {
        let mut all = vec![];
        for i in 0..8 {
            all.extend(put(
                "left side has text, enough for a column",
                50.0,
                50.0 + i as f32 * 15.0,
            ));
            all.extend(put(
                "right side has more, enough for a column",
                314.0,
                50.0 + i as f32 * 15.0,
            ));
        }
        let c = columns(rows(all));
        let t: Vec<String> = c.iter().flatten().map(|r| r.text()).collect();
        assert!(t[..8].iter().all(|t| t.starts_with("left")), "{t:?}");
        assert!(
            t[8..].iter().all(|t| t.starts_with("right")) && t.len() == 16,
            "{t:?}"
        )
    }
}
