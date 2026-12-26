//! Documents: Word, PowerPoint, text and Markdown go in, and Word, text, Markdown and EPUB come out.
//! All of them pass through the same plain form: a list of blocks.
use crate::{
    convert::{Res, say},
    gfx::rtl,
};
use roxmltree::{Document as Xml, Node};
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{Read, Write as _},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub t: String,
    pub bold: bool,
    pub slant: bool,
}
pub type Line = Vec<Run>;
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// 1 is the biggest.
    Head(u8, Line),
    Para(Line),
    /// Numbered or not, and how deep.
    Item(bool, u8, Line),
    Row(Vec<Line>),
    Code(String),
    Pic(Vec<u8>, &'static str),
    /// A new page starts here.
    Page,
}
use Block::*;
pub type Doc = Vec<Block>;

pub fn run(t: &str) -> Run {
    Run {
        t: t.into(),
        ..Default::default()
    }
}
pub fn plain(l: &[Run]) -> String {
    l.iter().map(|r| r.t.as_str()).collect()
}
/// Adds text, together with the last piece when it looks the same.
pub fn push(l: &mut Line, r: Run) {
    match l.last_mut() {
        Some(o) if (o.bold, o.slant) == (r.bold, r.slant) => o.t += &r.t,
        _ if r.t.is_empty() => {}
        _ => l.push(r),
    }
}
pub fn right(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC)
}
fn empty(l: &[Run]) -> bool {
    l.iter().all(|r| r.t.trim().is_empty())
}

// ---- Text and Markdown
/// The text of a file, whatever way it was saved.
pub fn text_of(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        let v: Vec<u16> = b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
        String::from_utf16_lossy(&v)
    };
    let s = match b {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)) {
            Ok(s) => s.into(),
            Err(_) => old(b),
        },
    };
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\0', "")
}
/// Old files use the letters of this Windows' own language.
fn old(b: &[u8]) -> String {
    use windows::Win32::Globalization::*;
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut v = vec![0; n.max(0) as usize];
        MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut v));
        String::from_utf16_lossy(&v)
    }
}
pub fn from_text(s: &str) -> Doc {
    s.trim_end()
        .split('\n')
        .map(|l| {
            let l = l.replace('\x0C', "");
            Para(if l.trim().is_empty() {
                vec![]
            } else {
                vec![run(&l)]
            })
        })
        .collect()
}
/// `beside`: the folder of the file, for pictures that lie next to it.
pub fn from_md(s: &str, beside: Option<&Path>) -> Doc {
    let mut out: Doc = vec![];
    let mut para = String::new();
    let mut lines = s.split('\n').peekable();
    while let Some(raw) = lines.next() {
        let l = raw.trim_start();
        let deep = raw
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum::<usize>();
        let hashes = l.bytes().take_while(|b| *b == b'#').count();
        let end = |para: &mut String, out: &mut Doc| {
            if !para.trim().is_empty() {
                out.push(Para(inline(para.trim_end())))
            }
            para.clear()
        };
        if l.starts_with("```") || l.starts_with("~~~") {
            end(&mut para, &mut out);
            let fence = &l[..3];
            let mut code = vec![];
            for c in lines.by_ref() {
                if c.trim_start().starts_with(fence) {
                    break;
                }
                code.push(c)
            }
            out.push(Code(code.join("\n")))
        } else if l.trim().is_empty() {
            end(&mut para, &mut out)
        } else if (1..=6).contains(&hashes) && l[hashes..].starts_with([' ', '\t']) {
            end(&mut para, &mut out);
            let t = l[hashes..].trim().trim_end_matches('#').trim_end();
            out.push(Head(hashes as u8, inline(t)))
        } else if !para.is_empty()
            && l.trim_end().len() > 1
            && (l.trim_end().bytes().all(|b| b == b'=') || l.trim_end().bytes().all(|b| b == b'-'))
        {
            out.push(Head(
                if l.starts_with('=') { 1 } else { 2 },
                inline(para.trim()),
            ));
            para.clear()
        } else if l.trim_end().len() > 2
            && ['-', '*', '_']
                .iter()
                .any(|c| l.chars().all(|x| x == *c || x.is_whitespace()))
        {
            end(&mut para, &mut out)
        } else if let Some((num, t)) = item(l) {
            end(&mut para, &mut out);
            let mut t = t.to_string();
            // Lines that go on with the same point.
            while let Some(n) = lines.peek() {
                let s = n.trim_start();
                if s.is_empty() || item(s).is_some() || s.starts_with('#') || s.starts_with("```") {
                    break;
                }
                t = t + " " + s;
                lines.next();
            }
            out.push(Item(num, (deep / 2).min(8) as u8, inline(&t)))
        } else if l.starts_with('|') && l.trim_end().ends_with('|') && l.trim().len() > 2 {
            end(&mut para, &mut out);
            let t = l.trim();
            if t.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ')) {
                continue;
            }
            let t = t[1..t.len() - 1].replace("\\|", "\u{1}");
            out.push(Row(t
                .split('|')
                .map(|c| inline(&c.trim().replace('\u{1}', "|")))
                .collect()))
        } else if let Some((b, k)) = picture(l.trim(), beside) {
            end(&mut para, &mut out);
            out.push(Pic(b, k))
        } else {
            let t = l.trim_start_matches(['>', ' ']);
            if !para.is_empty() && !para.ends_with('\n') {
                para.push(' ')
            }
            para += t.trim_end();
            // Two spaces at the end mean a new line.
            if t.ends_with("  ") || t.ends_with('\\') {
                para = para.trim_end_matches('\\').to_string() + "\n"
            }
        }
    }
    if !para.trim().is_empty() {
        out.push(Para(inline(para.trim_end())))
    }
    out
}
fn item(l: &str) -> Option<(bool, &str)> {
    for m in ["- ", "* ", "+ "] {
        if let Some(t) = l.strip_prefix(m) {
            return Some((false, t.trim_start()));
        }
    }
    let n = l.bytes().take_while(u8::is_ascii_digit).count();
    let t = l.get(n..)?;
    let t = t.strip_prefix(". ").or(t.strip_prefix(") "))?;
    (1..=9).contains(&n).then_some((true, t.trim_start()))
}
fn picture(l: &str, beside: Option<&Path>) -> Option<(Vec<u8>, &'static str)> {
    let to = l
        .strip_prefix("![")?
        .split_once("](")?
        .1
        .strip_suffix(')')?;
    // Only files next to it or deeper: nothing from the net or from other places.
    if to.contains([':', '?']) || to.starts_with(['/', '\\']) || to.contains("..") {
        return None;
    }
    let b = std::fs::read(beside?.join(to.replace("%20", " "))).ok()?;
    kind(&b).map(|k| (b, k))
}
/// PNG or JPG, by what is inside.
fn kind(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, ..] => Some("jpg"),
        _ => None,
    }
}
fn inline(s: &str) -> Line {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut now) = (vec![], Run::default());
    let mut i = 0;
    let find = |from: usize, what: &[char]| {
        (from..c.len().saturating_sub(what.len() - 1)).find(|k| c[*k..].starts_with(what))
    };
    while i < c.len() {
        let at = c[i];
        match at {
            '\\' if c.get(i + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                now.t.push(c[i + 1]);
                i += 2;
                continue;
            }
            '`' => {
                if let Some(e) = find(i + 1, &['`']) {
                    now.t.extend(&c[i + 1..e]);
                    i = e + 1;
                    continue;
                }
            }
            '*' | '_' => {
                let two = c.get(i + 1) == Some(&at);
                let n = 1 + two as usize;
                let on = if two { now.bold } else { now.slant };
                let (before, after) = (i.checked_sub(1).map(|k| c[k]), c.get(i + n));
                let word = |x: Option<&char>| x.is_some_and(|x| x.is_alphanumeric());
                // In the middle_of_a_word it is just a letter.
                let inside = at == '_' && word(before.as_ref()) && word(after);
                let opens = after.is_some_and(|a| !a.is_whitespace())
                    && find(i + n, &[at, at][..n]).is_some();
                let shuts = before.is_some_and(|b| !b.is_whitespace());
                if !inside && if on { shuts } else { opens } {
                    let t = std::mem::take(&mut now.t);
                    push(&mut out, Run { t, ..now.clone() });
                    if two {
                        now.bold = !on
                    } else {
                        now.slant = !on
                    }
                    i += n;
                    continue;
                }
            }
            '[' | '!' if at == '[' || c.get(i + 1) == Some(&'[') => {
                let from = i + 1 + (at == '!') as usize;
                if let Some(m) = find(from, &[']', '(']) {
                    if let Some(e) = find(m + 2, &[')']) {
                        for r in inline(&c[from..m].iter().collect::<String>()) {
                            now.t += &r.t
                        }
                        i = e + 1;
                        continue;
                    }
                }
            }
            _ => {}
        }
        now.t.push(at);
        i += 1
    }
    push(&mut out, now);
    out
}

// ---- Word and PowerPoint
type Zip = ZipArchive<std::fs::File>;
fn unzip(path: &Path) -> Res<Zip> {
    let f = std::fs::File::open(path)?;
    ZipArchive::new(f).map_err(|_| say("This file is damaged"))
}
fn part(z: &mut Zip, name: &str) -> Option<Vec<u8>> {
    let f = z.by_name(name).ok()?;
    let mut v = vec![];
    // A tiny file can hide a giant one, which would fill the memory.
    f.take(200 << 20).read_to_end(&mut v).ok()?;
    Some(v)
}
fn xml(z: &mut Zip, name: &str) -> Option<String> {
    String::from_utf8(part(z, name)?).ok()
}
fn is(n: Node, name: &str) -> bool {
    n.tag_name().name() == name
}
fn kid<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(*c, name))
}
/// An attribute, whatever its prefix is.
fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}
fn val<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    attr(kid(n, name)?, "val")
}
fn on(n: Node, name: &str) -> Option<bool> {
    Some(!matches!(
        attr(kid(n, name)?, "val"),
        Some("0" | "false" | "off")
    ))
}
/// Which file each short name of a part stands for.
fn links(z: &mut Zip, dir: &str, name: &str) -> HashMap<String, String> {
    let Some(s) = xml(z, &format!("{dir}/_rels/{name}.rels")) else {
        return HashMap::new();
    };
    let Ok(x) = Xml::parse(&s) else {
        return HashMap::new();
    };
    x.root_element()
        .children()
        .filter(|r| attr(*r, "TargetMode") != Some("External"))
        .filter_map(|r| {
            let to = attr(r, "Target")?;
            let to = if let Some(t) = to.strip_prefix('/') {
                t.to_string()
            } else {
                let mut p: Vec<&str> = dir.split('/').collect();
                for s in to.split('/') {
                    if s == ".." {
                        p.pop();
                    } else {
                        p.push(s)
                    }
                }
                p.join("/")
            };
            Some((attr(r, "Id")?.to_string(), to))
        })
        .collect()
}
#[derive(Default, Clone)]
struct Style {
    head: Option<u8>,
    list: Option<(String, u8)>,
    look: Run,
    base: Option<String>,
}
struct Word {
    z: Zip,
    links: HashMap<String, String>,
    styles: HashMap<String, Style>,
    /// List and depth: true when it counts.
    lists: HashMap<(String, u8), bool>,
}
fn list_of(p: Node) -> Option<(String, u8)> {
    let n = kid(p, "numPr")?;
    let deep = val(n, "ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
    Some((val(n, "numId")?.to_string(), deep))
}
pub fn docx(path: &Path) -> Res<Doc> {
    let mut z = unzip(path)?;
    let bad = || say("This Word file is damaged");
    let main = xml(&mut z, "word/document.xml").ok_or_else(bad)?;
    let mut w = Word {
        links: links(&mut z, "word", "document.xml"),
        styles: HashMap::new(),
        lists: HashMap::new(),
        z,
    };
    if let Some(s) = xml(&mut w.z, "word/styles.xml") {
        w.styles(&s)
    }
    if let Some(s) = xml(&mut w.z, "word/numbering.xml") {
        w.lists(&s)
    }
    let x = Xml::parse(&main).map_err(|_| bad())?;
    let mut out = vec![];
    let body = kid(x.root_element(), "body").ok_or_else(bad)?;
    w.blocks(body, &mut out);
    Ok(out)
}
impl Word {
    fn styles(&mut self, s: &str) {
        let Ok(x) = Xml::parse(s) else { return };
        for n in x.root_element().children().filter(|n| is(*n, "style")) {
            let Some(id) = attr(n, "styleId") else {
                continue;
            };
            let name = val(n, "name").unwrap_or("").to_lowercase();
            let p = kid(n, "pPr");
            let level = name.strip_prefix("heading ").and_then(|v| v.parse().ok());
            let outline = p
                .and_then(|p| val(p, "outlineLvl"))
                .and_then(|v| v.parse::<u8>().ok());
            let r = kid(n, "rPr");
            let st = Style {
                head: if name == "title" {
                    Some(1)
                } else {
                    level.or(outline.filter(|v| *v < 9).map(|v| v + 1))
                },
                list: p.and_then(list_of),
                look: Run {
                    bold: r.and_then(|r| on(r, "b")).unwrap_or(false),
                    slant: r.and_then(|r| on(r, "i")).unwrap_or(false),
                    t: String::new(),
                },
                base: val(n, "basedOn").map(Into::into),
            };
            self.styles.insert(id.into(), st);
        }
    }
    fn lists(&mut self, s: &str) {
        let Ok(x) = Xml::parse(s) else { return };
        let r = x.root_element();
        for n in r.children().filter(|n| is(*n, "num")) {
            let (Some(id), Some(of)) = (attr(n, "numId"), val(n, "abstractNumId")) else {
                continue;
            };
            let Some(a) = r
                .children()
                .find(|a| is(*a, "abstractNum") && attr(*a, "abstractNumId") == Some(of))
            else {
                continue;
            };
            for l in a.children().filter(|l| is(*l, "lvl")) {
                let deep = attr(l, "ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
                let counts = !matches!(val(l, "numFmt"), Some("bullet" | "none"));
                self.lists.insert((id.into(), deep), counts);
            }
        }
    }
    /// The style and the ones it is made from.
    fn look(&self, id: Option<&str>) -> Style {
        let mut out = Style::default();
        let mut at = id.and_then(|i| self.styles.get(i));
        for _ in 0..20 {
            let Some(s) = at else { break };
            out.head = out.head.or(s.head);
            out.list = out.list.or(s.list.clone());
            out.look.bold |= s.look.bold;
            out.look.slant |= s.look.slant;
            at = s.base.as_ref().and_then(|b| self.styles.get(b))
        }
        out
    }
    fn blocks(&mut self, n: Node, out: &mut Doc) {
        for c in n.children() {
            match c.tag_name().name() {
                "p" => self.para(c, out),
                "tbl" => {
                    for r in c.children().filter(|r| is(*r, "tr")) {
                        let cells = r.children().filter(|d| is(*d, "tc")).map(|d| {
                            let mut inner = vec![];
                            self.blocks(d, &mut inner);
                            let mut l: Line = vec![];
                            for b in inner {
                                if let Head(_, t) | Para(t) | Item(_, _, t) = b {
                                    if !l.is_empty() && !t.is_empty() {
                                        push(&mut l, run("\n"))
                                    }
                                    t.into_iter().for_each(|r| push(&mut l, r))
                                }
                            }
                            l
                        });
                        let cells = cells.collect();
                        out.push(Row(cells))
                    }
                }
                "sdt" | "sdtContent" | "ins" | "customXml" | "smartTag" => self.blocks(c, out),
                "AlternateContent" => {
                    if let Some(c) = kid(c, "Choice") {
                        self.blocks(c, out)
                    }
                }
                _ => {}
            }
        }
    }
    fn para(&mut self, p: Node, out: &mut Doc) {
        let pr = kid(p, "pPr");
        let st = self.look(pr.and_then(|p| val(p, "pStyle")));
        let own = pr
            .and_then(|p| val(p, "outlineLvl"))
            .and_then(|v| v.parse::<u8>().ok());
        let head = own.filter(|v| *v < 9).map(|v| v + 1).or(st.head);
        let list = pr.and_then(list_of).or(st.list).filter(|l| l.0 != "0");
        // A heading is bold by itself.
        let look = if head.is_some() {
            Run::default()
        } else {
            st.look
        };
        if pr.is_some_and(|p| on(p, "pageBreakBefore") == Some(true)) && !out.is_empty() {
            out.push(Page)
        }
        let (mut l, mut more) = (vec![], vec![]);
        self.runs(p, &look, &mut l, &mut more);
        let brk = more.first() == Some(&Page) && l.is_empty();
        if !brk || more.len() > 1 {
            match (head, list) {
                _ if empty(&l) && !more.is_empty() => {}
                (Some(h), _) if !empty(&l) => out.push(Head(h.min(6), l)),
                (_, Some((id, deep))) if !empty(&l) => {
                    let counts = self.lists.get(&(id, deep)).copied().unwrap_or(false);
                    out.push(Item(counts, deep.min(8), l))
                }
                _ => out.push(Para(l)),
            }
        }
        out.append(&mut more)
    }
    fn runs(&mut self, n: Node, base: &Run, l: &mut Line, more: &mut Doc) {
        for c in n.children() {
            match c.tag_name().name() {
                "r" => {
                    let pr = kid(c, "rPr");
                    let st = self.look(pr.and_then(|p| val(p, "rStyle"))).look;
                    let is_on = |k, b: bool| pr.and_then(|p| on(p, k)).unwrap_or(b);
                    let look = Run {
                        t: String::new(),
                        bold: is_on("b", base.bold || st.bold),
                        slant: is_on("i", base.slant || st.slant),
                    };
                    self.runs(c, &look, l, more)
                }
                "t" => push(
                    l,
                    Run {
                        t: c.text().unwrap_or("").into(),
                        ..base.clone()
                    },
                ),
                "tab" if !is(n, "tabs") => push(l, run("\t")),
                "noBreakHyphen" => push(l, run("-")),
                "br" | "cr" => match attr(c, "type") {
                    Some("page") => more.push(Page),
                    _ => push(l, run("\n")),
                },
                "drawing" | "pict" | "object" => {
                    for d in c.descendants() {
                        match d.tag_name().name() {
                            "blip" | "imagedata" => {
                                let id = attr(d, "embed").or(attr(d, "id"));
                                let b = id
                                    .and_then(|i| self.links.get(i).cloned())
                                    .and_then(|f| part(&mut self.z, &f));
                                if let Some(b) = b {
                                    self.pic(b, more)
                                }
                            }
                            // Text in a box comes after the paragraph it hangs on.
                            "txbxContent" => self.blocks(d, more),
                            _ => {}
                        }
                    }
                }
                "AlternateContent" => {
                    if let Some(c) = kid(c, "Choice") {
                        self.runs(c, base, l, more)
                    }
                }
                "del" | "moveFrom" | "pPr" | "rPr" | "instrText" => {}
                _ => self.runs(c, base, l, more),
            }
        }
    }
    fn pic(&self, b: Vec<u8>, out: &mut Doc) {
        match kind(&b) {
            Some(k) => out.push(Pic(b, k)),
            // Other kinds become PNG. Drawings that Windows can't read stay out.
            None => {
                if let Ok(p) = crate::pics::read(&b).and_then(|i| crate::pics::png(&i)) {
                    out.push(Pic(p, "png"))
                }
            }
        }
    }
}
pub fn pptx(path: &Path) -> Res<Doc> {
    let mut z = unzip(path)?;
    let bad = || say("This PowerPoint file is damaged");
    let s = xml(&mut z, "ppt/presentation.xml").ok_or_else(bad)?;
    let l = links(&mut z, "ppt", "presentation.xml");
    let x = Xml::parse(&s).map_err(|_| bad())?;
    let mut out = vec![];
    for id in x.descendants().filter(|n| is(*n, "sldId")) {
        // It has two: its own number, and the short name of the slide's file.
        let Some(f) = id
            .attributes()
            .filter(|a| a.name() == "id")
            .find_map(|a| l.get(a.value()))
        else {
            continue;
        };
        let Some(s) = xml(&mut z, f) else { continue };
        let Ok(x) = Xml::parse(&s) else { continue };
        if !out.is_empty() {
            out.push(Page)
        }
        for sh in x.descendants().filter(|n| is(*n, "sp") || is(*n, "tbl")) {
            if is(sh, "tbl") {
                for r in sh.children().filter(|r| is(*r, "tr")) {
                    let cells = r.children().filter(|c| is(*c, "tc"));
                    out.push(Row(cells
                        .map(|c| {
                            vec![run(&slide_lines(c)
                                .into_iter()
                                .map(|t| t.1)
                                .collect::<Vec<_>>()
                                .join("\n"))]
                        })
                        .collect()))
                }
                continue;
            }
            let ph = sh
                .descendants()
                .find(|n| is(*n, "ph"))
                .and_then(|n| attr(n, "type"));
            if matches!(ph, Some("sldNum" | "dt" | "ftr")) {
                continue;
            }
            let title = matches!(ph, Some("title" | "ctrTitle"));
            for (deep, t) in slide_lines(sh) {
                if title {
                    out.push(Head(1, vec![run(&t)]))
                } else if deep > 0 {
                    out.push(Item(false, deep, vec![run(&t)]))
                } else {
                    out.push(Para(vec![run(&t)]))
                }
            }
        }
    }
    Ok(out)
}
fn slide_lines(n: Node) -> Vec<(u8, String)> {
    let mut out = vec![];
    for p in n.descendants().filter(|n| is(*n, "p")) {
        let mut t = String::new();
        for d in p.descendants() {
            match d.tag_name().name() {
                "t" => t += d.text().unwrap_or(""),
                "br" => t.push('\n'),
                _ => {}
            }
        }
        if !t.trim().is_empty() {
            let deep = kid(p, "pPr")
                .and_then(|p| attr(p, "lvl"))
                .and_then(|v| v.parse().ok());
            out.push((deep.unwrap_or(0), t))
        }
    }
    out
}

// ---- Writing
/// The number in front of each counted point.
#[derive(Default)]
pub struct Count([u32; 9]);
impl Count {
    pub fn next(&mut self, b: &Block) -> u32 {
        match b {
            Item(true, d, _) => {
                let d = (*d as usize).min(8);
                self.0[d] += 1;
                self.0[d + 1..].fill(0);
                self.0[d]
            }
            Item(false, d, _) => {
                self.0[(*d as usize).min(8)..].fill(0);
                0
            }
            _ => {
                self.0.fill(0);
                0
            }
        }
    }
}
pub fn to_text(d: &Doc) -> String {
    let (mut o, mut c) = (String::new(), Count::default());
    let mut was: Option<&Block> = None;
    for b in d {
        let n = c.next(b);
        // Air between parts, but not between points or rows.
        let gap = match (was, b) {
            (None, _) => false,
            (Some(Row(_)), Row(_)) | (Some(Item(..)), Item(..)) => false,
            (_, Page | Pic(..)) => false,
            _ => true,
        };
        if gap {
            o += "\n"
        }
        match b {
            Head(_, l) | Para(l) => o += &plain(l),
            Item(num, deep, l) => {
                o += &"  ".repeat(*deep as usize);
                if *num {
                    let _ = write!(o, "{n}. ");
                } else {
                    o += "• "
                }
                o += &plain(l)
            }
            Row(r) => {
                o += &r
                    .iter()
                    .map(|c| plain(c).replace('\n', " "))
                    .collect::<Vec<_>>()
                    .join("\t")
            }
            Code(t) => o += t,
            Pic(..) | Page => continue,
        }
        o += "\n";
        was = Some(b)
    }
    let mut t = o;
    while t.contains("\n\n\n") {
        t = t.replace("\n\n\n", "\n\n")
    }
    t.trim_start_matches('\n').replace('\n', "\r\n")
}
fn md_line(l: &[Run]) -> String {
    let mut o = String::new();
    for r in l {
        let mut t = String::new();
        for c in r.t.chars() {
            if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '#') {
                t.push('\\')
            }
            t.push(c)
        }
        let (body, m) = (
            t.trim(),
            match (r.bold, r.slant) {
                (true, true) => "***",
                (true, _) => "**",
                (_, true) => "*",
                _ => "",
            },
        );
        if body.is_empty() || m.is_empty() {
            o += &t
        } else {
            // The marks have to touch the word.
            let at = t.find(body).unwrap_or(0);
            let _ = write!(o, "{}{m}{body}{m}{}", &t[..at], &t[at + body.len()..]);
        }
    }
    o.trim().replace('\n', "  \n")
}
pub fn to_md(d: &Doc) -> String {
    let (mut o, mut c) = (String::new(), Count::default());
    let mut rows = 0;
    let mut item = false;
    for b in d {
        let n = c.next(b);
        let row = matches!(b, Row(_));
        if (rows > 0 && !row) || (item && !matches!(b, Item(..))) {
            o += "\n"
        }
        rows = if row { rows + 1 } else { 0 };
        item = matches!(b, Item(..));
        match b {
            Head(h, l) => {
                let _ = write!(
                    o,
                    "{} {}\n\n",
                    "#".repeat(*h as usize),
                    md_line(l).replace("  \n", " ")
                );
            }
            Para(l) if empty(l) => {}
            Para(l) => {
                let mut t = md_line(l);
                // Would be read as a point or a number.
                if t.starts_with(['-', '+', '>', '|']) {
                    t.insert(0, '\\')
                } else if let Some((true, _)) = self::item(&t) {
                    let k = t.find(['.', ')']).unwrap_or(0);
                    t.insert(k, '\\')
                }
                o += &(t + "\n\n")
            }
            Item(num, deep, l) => {
                let m = if *num { format!("{n}.") } else { "-".into() };
                let _ = writeln!(
                    o,
                    "{}{m} {}",
                    "    ".repeat(*deep as usize),
                    md_line(l).replace("  \n", " ")
                );
            }
            Row(r) => {
                let t: Vec<_> = r
                    .iter()
                    .map(|c| md_line(c).replace("  \n", " ").replace('|', "\\|"))
                    .collect();
                let _ = writeln!(o, "| {} |", t.join(" | "));
                if rows == 1 {
                    let _ = writeln!(o, "|{}", " --- |".repeat(r.len()));
                }
            }
            Code(t) => {
                let _ = write!(o, "```\n{t}\n```\n\n");
            }
            // shortcut: Markdown can't hold pictures, only point at files next to it.
            Pic(..) | Page => {}
        }
    }
    o.trim_end().to_string() + "\n"
}
/// Text inside XML, without the letters XML does not allow.
fn safe(t: &str) -> String {
    let mut o = String::new();
    for c in t.chars() {
        match c {
            '&' => o += "&amp;",
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '"' => o += "&quot;",
            '\n' | '\t' => o.push(c),
            c if (c as u32) < 32 || matches!(c as u32, 0xFFFE | 0xFFFF) => {}
            c => o.push(c),
        }
    }
    o
}
struct Pack(ZipWriter<std::io::Cursor<Vec<u8>>>);
impl Pack {
    fn new() -> Pack {
        Pack(ZipWriter::new(std::io::Cursor::new(vec![])))
    }
    fn add(&mut self, name: &str, b: impl AsRef<[u8]>, small: bool) -> Res<()> {
        let o = SimpleFileOptions::default().compression_method(if small {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        });
        let no = |_| say("The file could not be packed");
        self.0.start_file(name, o).map_err(no)?;
        Ok(self.0.write_all(b.as_ref())?)
    }
    fn end(self) -> Res<Vec<u8>> {
        let c = self
            .0
            .finish()
            .map_err(|_| say("The file could not be packed"))?;
        Ok(c.into_inner())
    }
}
/// Width and height, for a picture that must fit on a page.
fn size(b: &[u8]) -> Option<(f32, f32)> {
    let i = crate::pics::read(b).ok()?;
    Some((i.w as f32, i.h as f32))
}
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
pub fn to_docx(d: &Doc) -> Res<Vec<u8>> {
    fn runs(o: &mut String, l: &[Run], urdu: bool) {
        for r in l {
            // Each part of a line gets its own direction, or numbers and English turn around.
            let look = format!(
                "<w:rPr>{}{}{}</w:rPr>",
                if r.bold { "<w:b/><w:bCs/>" } else { "" },
                if r.slant { "<w:i/><w:iCs/>" } else { "" },
                if urdu && r.t.chars().any(right) {
                    "<w:rtl/>"
                } else {
                    ""
                }
            );
            for (i, line) in r.t.split('\n').enumerate() {
                if i > 0 {
                    *o += "<w:r><w:br/></w:r>"
                }
                for (k, t) in line.split('\t').enumerate() {
                    if k > 0 {
                        *o += "<w:r><w:tab/></w:r>"
                    }
                    if !t.is_empty() {
                        let _ = write!(
                            o,
                            "<w:r>{look}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                            safe(t)
                        );
                    }
                }
            }
        }
    }
    fn para(o: &mut String, props: &str, l: &[Run]) {
        let urdu = rtl(&plain(l));
        let _ = write!(
            o,
            "<w:p><w:pPr>{props}{}</w:pPr>",
            if urdu { "<w:bidi/>" } else { "" }
        );
        runs(o, l, urdu);
        *o += "</w:p>"
    }
    let mut p = Pack::new();
    let mut o = format!(
        "{HEAD}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>"
    );
    let (mut rels, mut pics, mut lists) = (String::new(), 0, 1);
    let mut count = Count::default();
    let mut at = 0;
    while let Some(b) = d.get(at) {
        at += 1;
        let n = count.next(b);
        match b {
            Head(h, l) => para(&mut o, &format!("<w:pStyle w:val=\"Heading{h}\"/>"), l),
            Para(l) => para(&mut o, "", l),
            Item(num, deep, l) => {
                // Each new list starts at one again.
                if *num && (n == 1 && *deep == 0 || lists == 1) {
                    lists += 1
                }
                let id = if *num { lists } else { 1 };
                para(
                    &mut o,
                    &format!(
                        "<w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"{deep}\"/><w:numId w:val=\"{id}\"/></w:numPr>"
                    ),
                    l,
                )
            }
            Row(_) => {
                let rows: Vec<&Vec<Line>> = d[at - 1..]
                    .iter()
                    .map_while(|b| if let Row(r) = b { Some(r) } else { None })
                    .collect();
                at += rows.len() - 1;
                let n = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                let urdu = rows.iter().flat_map(|r| r.iter()).any(|c| rtl(&plain(c)));
                o += "<w:tbl><w:tblPr>";
                if urdu {
                    o += "<w:bidiVisual/>"
                }
                o += "<w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>";
                for s in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                    let _ = write!(
                        o,
                        "<w:{s} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A0A0A0\"/>"
                    );
                }
                o += "</w:tblBorders></w:tblPr><w:tblGrid>";
                o += &format!("<w:gridCol w:w=\"{}\"/>", 9000 / n).repeat(n);
                o += "</w:tblGrid>";
                for r in rows {
                    o += "<w:tr>";
                    for i in 0..n {
                        let _ = write!(
                            o,
                            "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>",
                            9000 / n
                        );
                        para(&mut o, "", r.get(i).map_or(&[], |c| c.as_slice()));
                        o += "</w:tc>"
                    }
                    o += "</w:tr>"
                }
                o += "</w:tbl><w:p/>"
            }
            Code(t) => {
                for l in t.split('\n') {
                    para(&mut o, "<w:pStyle w:val=\"Code\"/>", &[run(l)])
                }
            }
            Pic(b, k) => {
                let Some((w, h)) = size(b) else { continue };
                pics += 1;
                // At most as big as the page, in Word's own tiny unit.
                let f = (600.0 / w).min(850.0 / h).min(1.0) * 9525.0;
                let (w, h) = ((w * f) as i64, (h * f) as i64);
                p.add(&format!("word/media/p{pics}.{k}"), b, false)?;
                let _ = write!(
                    rels,
                    "<Relationship Id=\"p{pics}\" Type=\"{R}/image\" Target=\"media/p{pics}.{k}\"/>"
                );
                let _ = write!(
                    o,
                    "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"{w}\" cy=\"{h}\"/><wp:docPr id=\"{pics}\" name=\"Picture {pics}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{pics}\" name=\"p{pics}.{k}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"p{pics}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
                );
            }
            Page => o += "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>",
        }
    }
    o += "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>";
    let mut st = format!(
        "{HEAD}<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Arial\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"24\"/><w:lang w:val=\"en-US\" w:bidi=\"ur-PK\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"140\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>"
    );
    for (i, s) in [36, 30, 26, 24, 22, 22].iter().enumerate() {
        let h = i + 1;
        let _ = write!(
            st,
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{h}\"><w:name w:val=\"heading {h}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"280\" w:after=\"100\"/><w:outlineLvl w:val=\"{i}\"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"{s}\"/><w:szCs w:val=\"{s}\"/></w:rPr></w:style>"
        );
    }
    st += "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"60\"/></w:pPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Code\"><w:name w:val=\"Code\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/><w:sz w:val=\"20\"/></w:rPr></w:style></w:styles>";
    let mut nu = format!("{HEAD}<w:numbering xmlns:w=\"{W}\">");
    for (a, f) in [(0, "bullet"), (1, "decimal")] {
        let _ = write!(
            nu,
            "<w:abstractNum w:abstractNumId=\"{a}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"
        );
        for l in 0..9 {
            let t = if a == 0 {
                "•".into()
            } else {
                format!("%{}.", l + 1)
            };
            let _ = write!(
                nu,
                "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{f}\"/><w:lvlText w:val=\"{t}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                720 * (l + 1)
            );
        }
        nu += "</w:abstractNum>"
    }
    nu += "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>";
    for i in 2..=lists {
        let _ = write!(
            nu,
            "<w:num w:numId=\"{i}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"
        );
    }
    nu += "</w:numbering>";
    const T: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    p.add("[Content_Types].xml", format!("{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Override PartName=\"/word/document.xml\" ContentType=\"{T}.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"{T}.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"{T}.numbering+xml\"/></Types>"), true)?;
    const RELS: &str =
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";
    p.add("_rels/.rels", format!("{HEAD}{RELS}<Relationship Id=\"r1\" Type=\"{R}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"), true)?;
    p.add("word/_rels/document.xml.rels", format!("{HEAD}{RELS}<Relationship Id=\"s1\" Type=\"{R}/styles\" Target=\"styles.xml\"/><Relationship Id=\"n1\" Type=\"{R}/numbering\" Target=\"numbering.xml\"/>{rels}</Relationships>"), true)?;
    p.add("word/styles.xml", st, true)?;
    p.add("word/numbering.xml", nu, true)?;
    p.add("word/document.xml", o, true)?;
    p.end()
}

pub fn to_epub(d: &Doc, title: &str) -> Res<Vec<u8>> {
    let mut p = Pack::new();
    // Readers look for this one first, and it must not be packed.
    p.add("mimetype", "application/epub+zip", false)?;
    p.add("META-INF/container.xml", format!("{HEAD}<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"book/book.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>"), true)?;
    let all: String = d
        .iter()
        .map(|b| {
            if let Para(l) | Head(_, l) = b {
                plain(l)
            } else {
                String::new()
            }
        })
        .collect();
    let urdu = all.chars().filter(|c| right(*c)).count() * 2
        > all.chars().filter(|c| c.is_alphabetic()).count().max(1);
    let lang = if urdu { "ur" } else { "en" };
    let line = |l: &[Run]| -> String {
        l.iter()
            .map(|r| {
                let mut t = safe(&r.t).replace('\n', "<br/>");
                if r.slant {
                    t = format!("<em>{t}</em>")
                }
                if r.bold {
                    t = format!("<strong>{t}</strong>")
                }
                t
            })
            .collect()
    };
    let tag = |n: bool| if n { "ol" } else { "ul" };
    let way = |l: &[Run]| if rtl(&plain(l)) { " dir=\"rtl\"" } else { "" };
    // Every big heading starts a chapter.
    let top = d
        .iter()
        .filter_map(|b| if let Head(h, _) = b { Some(*h) } else { None })
        .min()
        .unwrap_or(1);
    let mut parts: Vec<(String, String)> = vec![(title.into(), String::new())];
    // Open lists, each with an open point. True: numbered.
    let (mut heads, mut pics, mut list, mut table) = (0, vec![], vec![], false);
    for b in d.iter().chain([&Page]) {
        let o = &mut parts.last_mut().unwrap().1;
        if table && !matches!(b, Row(_)) {
            *o += "</table>\n";
            table = false
        }
        let keep = if let Item(_, deep, _) = b {
            *deep as usize + 1
        } else {
            0
        };
        while list.len() > keep {
            let _ = write!(o, "</li></{}>\n", tag(list.pop() == Some(true)));
        }
        if let Head(h, l) = b {
            if *h == top {
                parts.push((plain(l), String::new()));
                heads += 1
            }
        }
        let o = &mut parts.last_mut().unwrap().1;
        match b {
            Head(h, l) => {
                let _ = writeln!(o, "<h{h}{}>{}</h{h}>", way(l), line(l));
            }
            Para(l) if empty(l) => {}
            Para(l) => {
                let _ = writeln!(o, "<p{}>{}</p>", way(l), line(l));
            }
            Item(num, _, l) => {
                if list.len() == keep {
                    *o += "</li>";
                    if list.last() != Some(num) {
                        let _ = write!(o, "</{}>", tag(!num));
                        list.pop();
                    }
                }
                while list.len() < keep {
                    let _ = write!(o, "<{}{}>", tag(*num), way(l));
                    list.push(*num);
                    // Levels in between hold nothing but the next list.
                    if list.len() < keep {
                        *o += "<li>"
                    }
                }
                let _ = write!(o, "<li>{}", line(l));
            }
            Row(r) => {
                if !table {
                    let _ = write!(o, "<table{}>", r.first().map_or("", |c| way(c)));
                    table = true
                }
                let _ = writeln!(
                    o,
                    "<tr>{}</tr>",
                    r.iter()
                        .map(|c| format!("<td>{}</td>", line(c)))
                        .collect::<String>()
                );
            }
            Code(t) => {
                let _ = writeln!(o, "<pre>{}</pre>", safe(t));
            }
            Pic(b, k) => {
                pics.push(*k);
                p.add(&format!("book/p{}.{k}", pics.len()), b, false)?;
                let _ = writeln!(o, "<p><img src=\"p{}.{k}\" alt=\"\"/></p>", pics.len());
            }
            Page => {}
        }
    }
    parts.retain(|c| !c.1.trim().is_empty());
    if parts.is_empty() {
        return Err(say("There is no text in this file"));
    }
    if heads < 2 {
        parts[0].0 = title.into()
    }
    let page = |t: &str, body: &str| {
        format!(
            "{HEAD}<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\"{}><head><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"book.css\"/></head><body>{body}</body></html>",
            if urdu { " dir=\"rtl\"" } else { "" },
            safe(t)
        )
    };
    let (mut items, mut spine, mut nav) = (String::new(), String::new(), String::new());
    for (i, (t, body)) in parts.iter().enumerate() {
        p.add(&format!("book/c{i}.xhtml"), page(t, body), true)?;
        let _ = write!(
            items,
            "<item id=\"c{i}\" href=\"c{i}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        );
        let _ = write!(spine, "<itemref idref=\"c{i}\"/>");
        let _ = write!(nav, "<li><a href=\"c{i}.xhtml\">{}</a></li>", safe(t));
    }
    for (i, k) in pics.iter().enumerate() {
        let _ = write!(
            items,
            "<item id=\"p{0}\" href=\"p{0}.{k}\" media-type=\"image/{1}\"/>",
            i + 1,
            if *k == "jpg" { "jpeg" } else { k }
        );
    }
    p.add("book/book.css", "body{line-height:1.5}img{max-width:100%}table{border-collapse:collapse}td{border:1px solid #999;padding:.3em .6em}pre{white-space:pre-wrap}", true)?;
    p.add(
        "book/nav.xhtml",
        page(
            title,
            &format!(
                "<nav epub:type=\"toc\"><h1>{}</h1><ol>{nav}</ol></nav>",
                safe(title)
            ),
        ),
        true,
    )?;
    let (id, now) = unsafe {
        let t = windows::Win32::System::SystemInformation::GetSystemTime();
        let g = windows::Win32::System::Com::CoCreateGuid().unwrap_or_default();
        (
            format!("{g:?}").to_lowercase(),
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
            ),
        )
    };
    p.add("book/book.opf", format!("{HEAD}<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">urn:uuid:{id}</dc:identifier><dc:title>{}</dc:title><dc:language>{lang}</dc:language><meta property=\"dcterms:modified\">{now}</meta></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"css\" href=\"book.css\" media-type=\"text/css\"/>{items}</manifest><spine{}>{spine}</spine></package>", safe(title), if urdu { " page-progression-direction=\"rtl\"" } else { "" }), true)?;
    p.end()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_there_and_back() {
        let s = "# One\n\nSome **bold** and *slanted* words.\n\n- a\n- b\n\n1. first\n2. second\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n";
        let d = from_md(s, None);
        assert!(matches!(&d[0], Head(1, l) if plain(l) == "One"));
        assert_eq!(from_md(&to_md(&d), None), d);
        assert!(to_text(&d).contains("2. second"));
    }
    #[test]
    fn word_there_and_back() {
        let d = vec![
            Head(1, vec![run("اردو <&> \"text\"")]),
            Para(vec![run("یہ ایک جملہ ہے۔")]),
            Item(true, 0, vec![run("one")]),
            Row(vec![vec![run("a")], vec![run("b")]]),
        ];
        let p = std::env::temp_dir().join(format!("quanta-test-{}.docx", std::process::id()));
        std::fs::write(&p, to_docx(&d).ok().unwrap()).unwrap();
        let back = docx(&p).ok().unwrap();
        std::fs::remove_file(&p).unwrap();
        // Word wants an empty line behind a table.
        assert_eq!(to_text(&back).trim_end(), to_text(&d).trim_end());
    }
}
