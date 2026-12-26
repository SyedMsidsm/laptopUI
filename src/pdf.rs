//! PDF tools: count, split, put together, make smaller, pages as pictures, and pictures as pages.
use crate::{
    convert::{Fail, Res, go, say},
    pics::{self, Img},
};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub fn open(path: &Path) -> Res<Document> {
    let locked = || say("This PDF has a password");
    let mut d = Document::load(path).map_err(|e| {
        if format!("{e:?}").to_lowercase().contains("password") {
            locked()
        } else {
            say("This PDF is damaged")
        }
    })?;
    // Many PDFs are locked with an empty password, and open anywhere.
    if d.is_encrypted() {
        d.decrypt("").map_err(|_| locked())?
    }
    let n = d.get_pages().len();
    if n == 0 {
        return Err(say("This PDF has no pages"));
    }
    // This reader skips what it can't read, and something would be missing. Windows has to see the same pages.
    // It can't open the newest lock, though.
    match Pages::open(path) {
        Ok(p) if p.count() as usize == n => Ok(d),
        Err(_) if d.was_encrypted() => Ok(d),
        _ => Err(say("This PDF is damaged")),
    }
}
fn bytes(mut d: Document) -> Res<Vec<u8>> {
    d.prune_objects();
    d.compress();
    let mut v = vec![];
    d.save_to(&mut v)
        .map_err(|e| say(&format!("The PDF could not be written ({e})")))?;
    Ok(v)
}
/// `cuts`: after which pages. Gives each part: its first page, its last page, the PDF.
pub fn split(
    path: &Path,
    cuts: &[u32],
    mut each: impl FnMut(u32, u32, Vec<u8>) -> Res<()>,
) -> Res<()> {
    let d = open(path)?;
    let n = d.get_pages().len() as u32;
    let mut from = 1;
    let ends = cuts.iter().copied().filter(|c| *c < n).chain([n]);
    for to in ends {
        if to < from {
            continue;
        }
        let mut one = d.clone();
        let rest: Vec<u32> = (1..=n).filter(|p| *p < from || *p > to).collect();
        one.delete_pages(&rest);
        // The list of chapters points at pages that are gone.
        if let Ok(c) = one.catalog_mut() {
            for k in [
                &b"Outlines"[..],
                b"Names",
                b"Dests",
                b"PageLabels",
                b"StructTreeRoot",
                b"OpenAction",
            ] {
                c.remove(k);
            }
        }
        each(from, to, bytes(one)?)?;
        from = to + 1
    }
    Ok(())
}
/// What a page has from the groups above it.
fn own(d: &Document, page: ObjectId) -> Dictionary {
    let mut p = d.get_dictionary(page).cloned().unwrap_or_default();
    for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
        let (mut at, mut deep) = (p.clone(), 0);
        while !p.has(key) && deep < 40 {
            let Some(up) = at.get(b"Parent").ok().and_then(|o| o.as_reference().ok()) else {
                break;
            };
            at = d.get_dictionary(up).cloned().unwrap_or_default();
            if let Ok(v) = at.get(key) {
                p.set(key, v.clone())
            }
            deep += 1
        }
    }
    p
}
/// All pages of all of them, one after the other.
pub fn join(all: Vec<Document>) -> Res<Vec<u8>> {
    let mut out = Document::with_version("1.7");
    let root = out.new_object_id();
    let mut kids = vec![];
    for mut d in all {
        d.renumber_objects_with(out.max_id + 1);
        let pages: BTreeMap<u32, ObjectId> = d.get_pages();
        for id in pages.values() {
            let mut p = own(&d, *id);
            p.set("Parent", root);
            // Notes that jump to a place inside the old file would lead nowhere.
            for k in [&b"StructParents"[..], b"B"] {
                p.remove(k);
            }
            d.objects.insert(*id, Object::Dictionary(p));
            kids.push(Object::Reference(*id))
        }
        out.max_id = d.max_id.max(out.max_id);
        out.objects.extend(d.objects)
    }
    let n = kids.len() as i64;
    let tree = dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n };
    out.objects.insert(root, tree.into());
    let top = out.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
    out.trailer.set("Root", top);
    bytes(out)
}

// ---- Smaller
/// A PDF whose photos are taken out, to go back smaller. Text and lines stay as they are.
pub struct Slim {
    d: Document,
    /// The place of each photo, 1 for grey or 3 for colours, and the photo.
    pics: Vec<(ObjectId, usize, Stream)>,
    /// How big everything else is.
    rest: u64,
    /// The longer side of the biggest page, in inches.
    long: f32,
    /// A few photos that speak for all at the dial: which one, for how many fifths of the weight, its points.
    some: Vec<(usize, u8, Option<Img>)>,
}
/// 1 for a grey photo, 3 for one in colours. Nothing for everything that has to stay as it is.
fn photo(d: &Document, s: &Stream) -> Option<usize> {
    let get = |k: &[u8]| s.dict.get_deref(k, d).ok();
    // Small ones are icons and lines. In some, one exact colour or the picture's own size has a meaning.
    if get(b"Subtype")?.as_name().ok()? != b"Image"
        || s.content.len() < 8000
        || get(b"BitsPerComponent").is_some_and(|b| b.as_i64().ok() != Some(8))
        || matches!(get(b"Mask"), Some(Object::Array(_)))
        || get(b"SMask").is_some_and(|m| m.as_stream().is_ok_and(|m| m.dict.has(b"Matte")))
    {
        return None;
    }
    let n = match get(b"ColorSpace")? {
        Object::Name(n) if n == b"DeviceGray" => 1,
        Object::Name(n) if n == b"DeviceRGB" => 3,
        Object::Array(a) => match a.first()?.as_name().ok()? {
            b"CalGray" => 1,
            b"CalRGB" => 3,
            b"ICCBased" => {
                let p = d.dereference(a.get(1)?).ok()?.1.as_stream().ok()?;
                p.dict.get_deref(b"N", d).ok()?.as_i64().ok()? as usize
            }
            _ => return None,
        },
        _ => return None,
    };
    let f = s.filters().unwrap_or_default();
    let can = if f == [b"DCTDecode"] {
        !s.dict.has(b"DecodeParms") && jpeg(&s.content).is_some_and(|j| j.2 as usize == n)
    } else {
        f.iter()
            .all(|f| matches!(*f, b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode"))
    };
    (can && matches!(n, 1 | 3)).then_some(n)
}
fn points(s: &Stream, n: usize) -> Option<Img> {
    let side = |k: &[u8]| s.dict.get(k).ok()?.as_i64().ok()?.try_into().ok();
    let (w, h): (u32, u32) = (side(b"Width")?, side(b"Height")?);
    if s.filters().is_ok_and(|f| f == [b"DCTDecode"]) {
        return pics::plain(&s.content)
            .ok()
            .filter(|i| (i.w, i.h) == (w, h));
    }
    let size = (w as usize).checked_mul(h as usize)?.checked_mul(n)?;
    let b = s.decompressed_content_with_limit(1_200_000_000).ok()?;
    let px = b.get(..size)?.chunks_exact(n);
    Some(Img {
        w,
        h,
        px: px.flat_map(|p| [p[0], p[n / 2], p[n - 1], 255]).collect(),
    })
}
/// The photo with fewer points, if that saves something.
fn smaller(s: &Stream, n: usize, i: &Img, (most, k): (u32, f32)) -> Option<Stream> {
    let i = i.fit(most);
    let b = if n == 1 {
        pics::grey(&i, k)
    } else {
        pics::jpg(&i, k)
    };
    let b = b.ok().filter(|b| b.len() < s.content.len() / 10 * 9)?;
    let mut d = s.dict.clone();
    d.remove(b"DecodeParms");
    d.set("Filter", "DCTDecode");
    d.set("BitsPerComponent", 8);
    d.set("Width", i.w as i64);
    d.set("Height", i.h as i64);
    Some(Stream::new(d, b).with_compression(false))
}
fn pack(d: &mut Document) -> Res<Vec<u8>> {
    let mut v = vec![];
    d.save_modern(&mut v)
        .map_err(|e| say(&format!("The PDF could not be written ({e})")))?;
    Ok(v)
}
impl Slim {
    pub fn open(path: &Path) -> Res<Slim> {
        let mut d = open(path)?;
        d.prune_objects();
        let mut long = 72f32;
        for id in d.get_pages().into_values() {
            let p = own(&d, id);
            let Ok(b) = p.get_deref(b"MediaBox", &d).and_then(|b| b.as_array()) else {
                continue;
            };
            let f = |i: usize| b.get(i).and_then(|v| v.as_float().ok()).unwrap_or(0.0);
            long = long.max((f(2) - f(0)).abs()).max((f(3) - f(1)).abs())
        }
        // These say how see-through another picture is.
        let masks: BTreeSet<ObjectId> = d
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .flat_map(|s| [&b"SMask"[..], b"Mask"].map(|k| s.dict.get(k)?.as_reference()))
            .flatten()
            .collect();
        let all: Vec<_> = d
            .objects
            .iter()
            .filter(|(id, _)| !masks.contains(id))
            .filter_map(|(id, o)| Some((*id, photo(&d, o.as_stream().ok()?)?)))
            .collect();
        let mut pics = vec![];
        for (id, n) in all {
            if let Some(Object::Stream(s)) = d.objects.get_mut(&id) {
                let hole = Stream::new(s.dict.clone(), vec![]);
                let mut s = std::mem::replace(s, hole);
                let _ = s.compress();
                pics.push((id, n, s))
            }
        }
        d.compress();
        Ok(Slim {
            rest: pack(&mut d)?.len() as u64,
            d,
            pics,
            long: long / 72.0,
            some: vec![],
        })
    }
    /// The most points a photo keeps at its longer side, and how good it is, for 0 (tiny) to 100 (best).
    fn fine(&self, q: u8) -> (u32, f32) {
        let f = q as f32 / 100.0;
        // shortcut: as if each photo filled its page, 72 to 216 points an inch. Read where it lies when small ones stay too big.
        ((self.long * 72.0 * 3f32.powf(f)) as u32, 0.3 + 0.6 * f)
    }
    /// About how big the PDF gets at this place of the dial.
    pub fn guess(&mut self, q: u8) -> u64 {
        let all: usize = self.pics.iter().map(|p| p.2.content.len()).sum();
        if self.some.is_empty() {
            let best = self.fine(100).0;
            for k in 0..5 {
                let mut left = all / 10 * (2 * k + 1);
                let i = self.pics.iter().position(|p| {
                    let here = left < p.2.content.len();
                    left = left.saturating_sub(p.2.content.len());
                    here
                });
                match (i, self.some.last_mut()) {
                    (None, _) => {}
                    (Some(i), Some(l)) if l.0 == i => l.1 += 1,
                    (Some(i), _) => {
                        let (_, n, s) = &self.pics[i];
                        self.some.push((i, 1, points(s, *n).map(|p| p.fit(best))))
                    }
                }
            }
        }
        let how = self.fine(q);
        let part = |(i, fifths, p): &(usize, u8, Option<Img>)| {
            let (_, n, s) = &self.pics[*i];
            let new = p.as_ref().and_then(|p| smaller(s, *n, p, how));
            let k = new.map_or(1.0, |t| t.content.len() as f64 / s.content.len() as f64);
            k * *fifths as f64 / 5.0
        };
        self.rest + (all as f64 * self.some.iter().map(part).sum::<f64>()) as u64
    }
    pub fn write(mut self, q: u8, step: &mut dyn FnMut(f32)) -> Res<Vec<u8>> {
        let how = self.fine(q);
        let all = self.pics.len() as f32;
        for (i, (id, n, s)) in std::mem::take(&mut self.pics).into_iter().enumerate() {
            go()?;
            let new = points(&s, n).and_then(|p| smaller(&s, n, &p, how));
            self.d.objects.insert(id, new.unwrap_or(s).into());
            step((i + 1) as f32 / all)
        }
        go()?;
        pack(&mut self.d)
    }
}
/// The new PDF must look like the old one, page for page. What this reader skipped would be missing.
pub fn alike(old: &Path, new: &Path) -> Res<bool> {
    let new = Pages::open(new)?;
    // The newest lock again: such a PDF goes unchecked.
    let Ok(old) = Pages::open(old) else {
        return Ok(true);
    };
    let n = old.count();
    if new.count() != n {
        return Ok(false);
    }
    // shortcut: twenty pages of a long one, all of them would take minutes. Look at more when something is ever missed.
    for i in (0..n).step_by(n.div_ceil(20) as usize) {
        go()?;
        // So small that less sharp photos make no difference.
        let look = |p: &Pages| -> Res<Img> { Ok(pics::read(&p.png(i, |_| 800.0)?)?.fit(120)) };
        let (a, b) = (look(&old)?, look(&new)?);
        // Healthy ones stay under 25, even at the smallest size.
        let far = a.px.iter().zip(&b.px).filter(|(a, b)| a.abs_diff(**b) > 40);
        if far.count() > 20 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A picture as one page. A JPG goes in as it is, so it loses nothing.
pub fn picture(path: &Path, ext: &str) -> Res<Document> {
    let raw = std::fs::read(path)?;
    let (held, inks) = pics::facts(&raw);
    // The page turns instead of the photo. Mirrored ones are rare and are written anew.
    let turn = match held {
        3 => 180,
        6 => 90,
        8 => 270,
        _ => 0,
    };
    let plain = if matches!(ext, "jpg" | "jpeg") && (turn > 0 || held < 2) {
        jpeg(&raw)
    } else {
        None
    };
    let straight = plain.is_none();
    let mut d = Document::with_version("1.7");
    let image = |w: u32, h: u32, space: &str| {
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => space, "BitsPerComponent" => 8
        }
    };
    let (w, h, x) = if let Some((w, h, n)) = plain {
        let mut s = image(w, h, if n == 1 { "DeviceGray" } else { "DeviceRGB" });
        s.set("Filter", "DCTDecode");
        if let (Some(p), 3) = (inks, n) {
            let p = d.add_object(Stream::new(dictionary! { "N" => 3 }, p));
            s.set("ColorSpace", vec!["ICCBased".into(), p.into()])
        }
        (
            w,
            h,
            d.add_object(Stream::new(s, raw).with_compression(false)),
        )
    } else {
        let i: Img = pics::read(&raw)?;
        let mut s = image(i.w, i.h, "DeviceRGB");
        if i.clear() {
            let a = i.px.iter().skip(3).step_by(4).copied().collect();
            let m = d.add_object(Stream::new(image(i.w, i.h, "DeviceGray"), a));
            s.set("SMask", m)
        }
        let x = if ext == "png" || i.clear() {
            Stream::new(
                s,
                i.px.chunks_exact(4)
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect(),
            )
        } else {
            // Other photos would grow a lot when every point is kept.
            s.set("Filter", "DCTDecode");
            Stream::new(s, pics::jpg(&i, 0.94)?).with_compression(false)
        };
        (i.w, i.h, d.add_object(x))
    };
    // The longer side is as long as A4 paper.
    let k = 842.0 / w.max(h) as f32;
    let (pw, ph) = (w as f32 * k, h as f32 * k);
    let draw = format!("q {pw} 0 0 {ph} 0 0 cm /P Do Q");
    let c = d.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
    let root = d.new_object_id();
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => root, "Contents" => c, "Rotate" => if straight { 0 } else { turn },
        "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "P" => x } }
    });
    let tree = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    d.objects.insert(root, tree.into());
    let top = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
    d.trailer.set("Root", top);
    Ok(d)
}
/// Width, height and colours of a normal JPG. Rare kinds give nothing and are written anew.
fn jpeg(b: &[u8]) -> Option<(u32, u32, u8)> {
    let mut i = 2;
    while b.get(i)? == &0xFF {
        let (m, n) = (
            *b.get(i + 1)?,
            u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]),
        );
        if matches!(m, 0xC0..=0xC2) {
            let s = b.get(i + 4..i + 10)?;
            let two = |k: usize| u16::from_be_bytes([s[k], s[k + 1]]) as u32;
            return (s[0] == 8 && matches!(s[5], 1 | 3)).then_some((two(3), two(1), s[5]));
        }
        i += 2 + n as usize
    }
    None
}

// ---- Pages as pictures, by the PDF reader inside Windows
pub struct Pages(windows::Data::Pdf::PdfDocument);
impl Pages {
    pub fn open(path: &Path) -> Res<Pages> {
        use windows::{Data::Pdf::PdfDocument, Storage::StorageFile, core::HSTRING};
        let go = || {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
            PdfDocument::LoadFromFileAsync(&f)?.join()
        };
        go().map(Pages).map_err(|e| {
            // Windows' number for a wrong password.
            say(if e.code().0 as u32 == 0x8007_052B {
                "This PDF has a password"
            } else {
                "This PDF is damaged"
            })
        })
    }
    pub fn count(&self) -> u32 {
        self.0.PageCount().unwrap_or(0)
    }
    /// One page as a PNG, `long` points at its longer side.
    pub fn png(&self, i: u32, long: impl Fn(f32) -> f32) -> Res<Vec<u8>> {
        use windows::{Data::Pdf::PdfPageRenderOptions, Storage::Streams::*};
        let go = || -> windows::core::Result<Vec<u8>> {
            let p = self.0.GetPage(i)?;
            let s = p.Size()?;
            let k = long(s.Width.max(s.Height)) / s.Width.max(s.Height).max(1.0);
            let o = PdfPageRenderOptions::new()?;
            o.SetDestinationWidth((s.Width * k).round().max(1.0) as u32)?;
            o.SetDestinationHeight((s.Height * k).round().max(1.0) as u32)?;
            let to = InMemoryRandomAccessStream::new()?;
            p.RenderWithOptionsToStreamAsync(&to, &o)?.join()?;
            let n = to.Size()? as u32;
            let r = DataReader::CreateDataReader(&to.GetInputStreamAt(0)?)?;
            r.LoadAsync(n)?.join()?;
            let mut v = vec![0; n as usize];
            r.ReadBytes(&mut v)?;
            Ok(v)
        };
        go().map_err(|_| -> Fail { say(&format!("Page {} could not be drawn", i + 1)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A grainy photo, dark at the top and light at the bottom.
    fn photo(grey: bool) -> Img {
        let (w, h) = (1200u32, 1600u32);
        let one = |i: u32| {
            let k = (i / w * 200 / h) as u8 + (i.wrapping_mul(2_654_435_761) >> 27) as u8;
            if grey {
                [k, k, k, 255]
            } else {
                [k, 230 - k, 90, 255]
            }
        };
        let px = (0..w * h).flat_map(one).collect();
        Img { w, h, px }
    }
    #[test]
    fn photos_shrink_and_nothing_gets_lost() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, Default::default()) };
        let d = std::env::temp_dir().join(format!("quanta-test-slim-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let put = |n: &str, b: Vec<u8>| {
            std::fs::write(d.join(n), b).unwrap();
            d.join(n)
        };
        let (a, b) = (photo(false), photo(true));
        let (ca, gb) = (pics::jpg(&a, 0.95).unwrap(), pics::grey(&b, 0.95).unwrap());
        // Grey stays as light as it was.
        let mean = |i: &Img| i.px.iter().map(|v| *v as u64).sum::<u64>() / i.px.len() as u64;
        assert!(mean(&pics::plain(&gb).unwrap()).abs_diff(mean(&b)) < 2);
        let one = |n, b| picture(&put(n, b), "jpg").unwrap();
        let (a, b) = (one("a.jpg", ca), one("b.jpg", gb));
        let old = put("old.pdf", join(vec![a.clone(), b.clone()]).unwrap());
        let was = old.metadata().unwrap().len();
        let mut s = Slim::open(&old).unwrap();
        assert_eq!(s.pics.iter().map(|p| p.1).collect::<Vec<_>>(), [3, 1]);
        let far = s.guess(64);
        let new = s.write(64, &mut |_| {}).unwrap();
        assert!((new.len() as u64) < was / 2, "{} of {was}", new.len());
        assert!(
            far.abs_diff(new.len() as u64) < was / 20,
            "{far} {}",
            new.len()
        );
        let new = put("new.pdf", new);
        assert_eq!(alike(&old, &new), Ok(true));
        // A second time there is nothing left to take.
        let twice = Slim::open(&new).unwrap().write(64, &mut |_| {}).unwrap();
        assert!(twice.len() as u64 > new.metadata().unwrap().len() / 10 * 9);
        // A photo is gone, a page is gone.
        let mut hole = Slim::open(&old).unwrap();
        hole.pics.pop();
        let hole = put("hole.pdf", hole.write(64, &mut |_| {}).unwrap());
        assert_eq!(alike(&old, &hole), Ok(false));
        let short = put("short.pdf", join(vec![a]).unwrap());
        assert_eq!(alike(&old, &short), Ok(false));
        std::fs::remove_dir_all(&d).unwrap()
    }
}
