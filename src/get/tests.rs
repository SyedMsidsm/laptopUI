use super::*;
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Read},
    net::{TcpListener, TcpStream},
};

thread_local! { pub static KEPT_AT: RefCell<PathBuf> = RefCell::new(std::env::temp_dir().join("quanta-get-none")); }

#[test]
fn links() {
    let file = |t: &str| Some(What::File(t.into()));
    let torrent = |t: &str| Some(What::Torrent(t.into()));
    assert_eq!(What::find(" https://a.com/x.zip\n"), file("https://a.com/x.zip"));
    assert_eq!(What::find("HTTP://127.0.0.1:8000/d?id=1"), file("HTTP://127.0.0.1:8000/d?id=1"));
    assert_eq!(What::find("magnet:?xt=urn:btih:ab&dn=x"), torrent("magnet:?xt=urn:btih:ab&dn=x"));
    assert_eq!(What::find("https://a.com/X.Torrent?k=1"), torrent("https://a.com/X.Torrent?k=1"));
    assert!(matches!(What::find("look https://youtu.be/aqz-KE-bpKQ"), Some(What::Page(_))));
    for t in [
        "",
        "a.com/x.zip",
        "see https://a.com/x.zip",
        "ftp://a.com/x",
        "file:///C:/x",
        "javascript:alert(1)",
        "https://bank.com@evil.com/x",
        "https://",
        "https://:80/x",
        "https://a.com:0/x",
        "magnet:x",
        "https://a.com/\u{7}",
    ] {
        assert_eq!(What::find(t), None, "{t}")
    }
    let u = |t: &str| Url::read(t).map(|u| (u.secure, u.host, u.port, u.path));
    assert_eq!(u("https://A.com/x y#z"), Some((true, "a.com".into(), 443, "/x y".into())));
    assert_eq!(u("http://[::1]:81?q=1"), Some((false, "::1".into(), 81, "/?q=1".into())));
    // Only a whole place on this laptop counts as a torrent file.
    assert_eq!(What::typed("x.torrent"), None);
    let f = std::env::temp_dir().join(format!("quanta-{}.torrent", std::process::id()));
    fs::write(&f, "d").unwrap();
    let t = f.to_string_lossy().into_owned();
    assert_eq!(What::typed(&format!("\"{t}\"")), torrent(&t));
    fs::remove_file(f).unwrap();
    // The history holds no link.
    let key = What::find("https://a.com/x.zip?key=secret").unwrap().key();
    assert!(!key.contains("secret") && key == What::find("https://a.com/x.zip?key=secret#2").unwrap().key());
}

#[test]
fn names_from_servers() {
    let from = |d: &str| called(d, "https://a.com/dir/the%20end.zip?x=/y.exe");
    assert_eq!(from(""), "the end.zip");
    assert_eq!(from("attachment; filename=\"a.pdf\""), "a.pdf");
    assert_eq!(from("attachment; filename=\"a.pdf\"; filename*=UTF-8''%D8%B3%20b.pdf"), "س b.pdf");
    assert_eq!(from("attachment; filename=\"..\\..\\Windows\\evil.dll\""), "evil.dll");
    assert_eq!(from("attachment; filename=\"../../x\""), "x");
    assert_eq!(from("attachment; filename=\"photo\u{202e}gpj.exe\""), "photo gpj.exe");
    assert_eq!(from("attachment; filename=\"CON.txt\""), "_CON.txt");
    assert_eq!(from("attachment; filename=\" ... \""), "download");
    assert_eq!(from("attachment; filename=\"a:b?c.zip. . \""), "a b c.zip");
    assert_eq!(clean(&format!("{}.iso", "ä".repeat(300))).chars().count(), 124);
    assert_eq!(called("", "https://a.com/"), "download");
}

#[test]
fn parts_and_what_is_kept() {
    assert_eq!(spans(100, true), [Span { from: 0, to: 100, done: 0 }]);
    let all = spans(100 << 20, true);
    assert_eq!((all.len(), all[0].from, all[7].to), (8, 0, 100 << 20));
    assert!(all.windows(2).all(|w| w[0].to == w[1].from));
    assert_eq!(spans(100 << 20, false).len(), 1);
    assert_eq!(spans(0, true)[0].to, u64::MAX);
    let k = Kept {
        url: "https://a.com/x".into(),
        folder: "C:\\d".into(),
        name: "x (2).zip".into(),
        size: 9,
        tag: "\"e\"".into(),
        paused: true,
        secs: 4,
        spans: vec![Span { from: 0, to: 9, done: 3 }],
    };
    assert_eq!(Kept::read(&k.write()), Some(k));
    assert_eq!(Kept::read("1\tu\tC:\\d\t..\\x\t9\t\t0\t0\n0\t9\t0"), None);
    assert_eq!(Kept::read("junk"), None);
}

// ---- A server of our own
#[derive(Default)]
struct Site {
    body: Mutex<Vec<u8>>,
    tag: Mutex<String>,
    no_ranges: bool,
    /// Sent in pieces, and nobody says how long it is.
    chunked: bool,
    /// This many answers break off in the middle.
    drops: AtomicUsize,
    /// Milliseconds for each 64 KB.
    slow: u64,
    /// So many at once and no more. 0: any number.
    most: usize,
    busy: AtomicUsize,
    /// The first bytes that were asked for, of each answer with a body.
    asked: Mutex<Vec<u64>>,
}
fn serve(site: Arc<Site>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    thread::spawn(move || {
        for c in l.incoming().flatten() {
            let site = site.clone();
            thread::spawn(move || answer(&site, c));
        }
    });
    at
}
struct Held<'a>(&'a AtomicUsize, usize);
impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}
fn answer(site: &Site, mut c: TcpStream) -> Option<()> {
    let mut lines = BufReader::new(c.try_clone().ok()?).lines().map_while(|l| l.ok());
    let first = lines.next()?;
    let path = first.split(' ').nth(1)?.to_string();
    let head: Vec<String> = lines.take_while(|l| !l.is_empty()).map(|l| l.to_ascii_lowercase()).collect();
    let said = |k: &str| head.iter().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string());
    let simple = |c: &mut TcpStream, status: &str, more: &str| {
        write!(c, "HTTP/1.1 {status}\r\n{more}Content-Length: 0\r\nConnection: close\r\n\r\n").ok()
    };
    match &path[..] {
        "/old" => return simple(&mut c, "302 Found", "Location: /new.bin\r\n"),
        "/page" => return simple(&mut c, "200 OK", "Content-Type: text/html; charset=utf-8\r\n"),
        "/login" => return simple(&mut c, "401 Unauthorized", "WWW-Authenticate: Basic\r\n"),
        "/gone" => return simple(&mut c, "404 Not Found", ""),
        _ => {}
    }
    // The look at the first byte never counts.
    let looks = said("range:").as_deref() == Some("bytes=0-0");
    let _held = (site.most > 0 && !looks).then(|| Held(&site.busy, site.busy.fetch_add(1, SeqCst)));
    if _held.as_ref().is_some_and(|h| h.1 >= site.most) {
        return simple(&mut c, "429 Too Many Requests", "");
    }
    let body = site.body.lock().unwrap().clone();
    let tag = site.tag.lock().unwrap().clone();
    let all = body.len();
    let range = said("range:").filter(|_| !site.no_ranges && said("if-range:").is_none_or(|t| t == tag.to_ascii_lowercase()));
    let (from, to, status) = match range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-')) {
        Some((a, b)) => {
            let a: usize = a.parse().ok()?;
            (a, b.parse().map_or(all, |b: usize| (b + 1).min(all)), "206 Partial Content")
        }
        None => (0, all, "200 OK"),
    };
    let mut h = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n");
    if !tag.is_empty() {
        h += &format!("ETag: {tag}\r\n")
    }
    if path == "/name" {
        h += "Content-Disposition: attachment; filename=\"..\\..\\bad<name>.exe\"\r\n"
    }
    if status.starts_with("206") {
        h += &format!("Content-Range: bytes {from}-{}/{all}\r\n", to - 1)
    }
    h += &match site.chunked {
        true => "Transfer-Encoding: chunked\r\n\r\n".into(),
        false => format!("Content-Length: {}\r\n\r\n", to - from),
    };
    c.write_all(h.as_bytes()).ok()?;
    let mut data = &body[from..to];
    let real = to - from > 1;
    let breaks = real && site.drops.try_update(SeqCst, SeqCst, |n| n.checked_sub(1)).is_ok();
    if real {
        site.asked.lock().unwrap().push(from as u64)
    }
    if breaks {
        data = &data[..data.len() / 2]
    }
    for piece in data.chunks(64 << 10) {
        if site.chunked {
            write!(c, "{:x}\r\n", piece.len()).ok()?
        }
        c.write_all(piece).ok()?;
        if site.chunked {
            c.write_all(b"\r\n").ok()?
        }
        thread::sleep(Duration::from_millis(site.slow))
    }
    if site.chunked && !breaks {
        c.write_all(b"0\r\n\r\n").ok()?
    }
    c.flush().ok()?;
    // Read what is left, so that closing does not throw away what was sent.
    let _ = c.shutdown(std::net::Shutdown::Write);
    let _ = c.read(&mut [0; 16]);
    Some(())
}
/// Bytes that are not the same twice.
fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}
fn site(n: usize) -> Site {
    Site { body: Mutex::new(noise(n, 7)), tag: Mutex::new("\"one\"".into()), ..Default::default() }
}
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quanta-get-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    KEPT_AT.set(d.join("kept.txt"));
    d
}
/// What the helper does after "go".
fn job(url: &str, dir: &Path) -> Kept {
    let f = look(url).unwrap();
    Kept {
        url: url.into(),
        name: free(dir, &f.name).unwrap(),
        folder: dir.into(),
        size: f.size,
        tag: f.tag,
        spans: spans(f.size, f.parts),
        ..Default::default()
    }
}
/// Gets it, and pauses after `after` bytes. Gives what it said.
fn get(k: Kept, new: bool, after: Option<u64>) -> (std::result::Result<bool, &'static str>, Vec<String>) {
    let pause = AtomicBool::new(false);
    let mut said = vec![];
    let r = fetch_all(k, new, &pause, &mut |l: String| {
        let done: u64 = l.split('\t').nth(4).and_then(|n| n.parse().ok()).unwrap_or(0);
        if after.is_some_and(|a| done >= a) && l.starts_with("go") {
            pause.store(true, SeqCst)
        }
        said.push(l)
    });
    (r, said)
}
/// The file it made has these bytes, under this name, and nothing is left over.
fn whole(dir: &Path, name: &str, bytes: &[u8], said: &[String]) {
    let to = dir.join(name);
    assert!(said.last().unwrap().starts_with(&format!("done\t{}\t\t{}\t", to.display(), bytes.len())), "{said:?}");
    let got = fs::read(&to).unwrap();
    assert_eq!(got.len(), bytes.len());
    assert!(got == bytes, "other bytes");
    assert!(!part_of(dir, name).exists() && !dir.join("kept.txt").exists());
    let mark = fs::read_to_string(format!("{}:Zone.Identifier", to.display())).unwrap();
    assert!(mark.contains("ZoneId=3"));
}

#[test]
fn in_several_parts() {
    let s = Arc::new(site(20 << 20));
    let at = serve(s.clone());
    let d = folder("parts");
    fs::write(d.join("new.bin"), "yours").unwrap();
    let f = look(&format!("{at}/old")).unwrap();
    assert_eq!((f.name.as_str(), f.size, f.parts), ("new.bin", 20 << 20, true));
    let k = job(&format!("{at}/old"), &d);
    assert_eq!((k.name.as_str(), k.spans.len()), ("new (2).bin", 5));
    let (r, said) = get(k, true, None);
    assert_eq!(r, Ok(true));
    let mut asked = s.asked.lock().unwrap().clone();
    asked.sort();
    assert_eq!(asked, [0, 4 << 20, 8 << 20, 12 << 20, 16 << 20]);
    whole(&d, "new (2).bin", &s.body.lock().unwrap(), &said);
    // Never over a file that was there.
    assert_eq!(fs::read_to_string(d.join("new.bin")).unwrap(), "yours");
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn a_server_that_allows_two() {
    let s = Arc::new(Site { most: 2, slow: 5, ..site(20 << 20) });
    let at = serve(s.clone());
    let d = folder("two");
    let k = job(&format!("{at}/x.bin"), &d);
    assert_eq!(k.spans.len(), 5);
    let began = Instant::now();
    let (r, said) = get(k, true, None);
    assert_eq!(r, Ok(true));
    // A place that gets free is taken at once, not after the next long wait.
    assert!(began.elapsed() < Duration::from_secs(9), "{:?}", began.elapsed());
    whole(&d, "x.bin", &s.body.lock().unwrap(), &said);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn without_parts_and_with_drops() {
    for (name, no_ranges, drops) in [("plain", true, 0), ("broken", false, 3), ("broken-plain", true, 2)] {
        let s = Arc::new(Site { no_ranges, drops: drops.into(), ..site(9 << 20) });
        let at = serve(s.clone());
        let d = folder(name);
        let k = job(&format!("{at}/x.bin"), &d);
        assert_eq!(k.spans.len(), if no_ranges { 1 } else { 2 }, "{name}");
        let (r, said) = get(k, true, None);
        assert_eq!(r, Ok(true), "{name}");
        whole(&d, "x.bin", &s.body.lock().unwrap(), &said);
        fs::remove_dir_all(d).unwrap()
    }
}

#[test]
fn when_nobody_knows_how_long() {
    let s = Arc::new(Site { chunked: true, no_ranges: true, drops: 1.into(), ..site(3 << 20) });
    let at = serve(s.clone());
    let d = folder("chunked");
    let k = job(&format!("{at}/x"), &d);
    assert_eq!((k.size, k.spans[0].to), (0, u64::MAX));
    let (r, said) = get(k, true, None);
    assert_eq!(r, Ok(true));
    whole(&d, "x", &s.body.lock().unwrap(), &said);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn an_empty_file() {
    let s = Arc::new(site(0));
    let at = serve(s);
    let d = folder("empty");
    let (r, said) = get(job(&format!("{at}/e.txt"), &d), true, None);
    assert_eq!(r, Ok(true));
    whole(&d, "e.txt", b"", &said);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn pause_and_go_on() {
    let s = Arc::new(Site { slow: 15, ..site(16 << 20) });
    let at = serve(s.clone());
    let d = folder("pause");
    let (r, _) = get(job(&format!("{at}/big.bin"), &d), true, Some(1 << 20));
    assert_eq!(r, Ok(false));
    let b = before().unwrap();
    assert!(b.paused && b.done >= 1 << 20 && b.done < 16 << 20, "{}", b.done);
    assert!(part_of(&d, "big.bin").exists() && !d.join("big.bin").exists());
    s.asked.lock().unwrap().clear();
    // As after a restart: only what is kept is known.
    let (r, said) = get(kept().unwrap(), false, None);
    assert_eq!(r, Ok(true));
    // It did not start at the start again.
    assert!(s.asked.lock().unwrap().iter().all(|a| *a % (4 << 20) != 0 || *a == 0) && s.asked.lock().unwrap().iter().any(|a| *a > 0));
    whole(&d, "big.bin", &s.body.lock().unwrap(), &said);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn a_file_that_changed_starts_again() {
    let s = Arc::new(Site { slow: 15, ..site(12 << 20) });
    let at = serve(s.clone());
    let d = folder("changed");
    let (r, _) = get(job(&format!("{at}/v.bin"), &d), true, Some(1 << 20));
    assert_eq!(r, Ok(false));
    // Same size, other bytes.
    *s.body.lock().unwrap() = noise(12 << 20, 99);
    *s.tag.lock().unwrap() = "\"two\"".into();
    s.asked.lock().unwrap().clear();
    let (r, said) = get(kept().unwrap(), false, None);
    assert_eq!(r, Ok(true));
    assert!(s.asked.lock().unwrap().contains(&0));
    whole(&d, "v.bin", &s.body.lock().unwrap(), &said);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn cancel_leaves_nothing() {
    let s = Arc::new(Site { slow: 15, ..site(12 << 20) });
    let at = serve(s);
    let d = folder("cancel");
    let (r, _) = get(job(&format!("{at}/c.bin"), &d), true, Some(1));
    assert_eq!(r, Ok(false));
    forget();
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    fs::remove_dir_all(d).unwrap()
}

#[test]
fn what_is_no_file() {
    let at = serve(Arc::new(site(10)));
    for (path, why) in [("page", "page"), ("login", "login"), ("gone", "gone")] {
        assert_eq!(look(&format!("{at}/{path}")).unwrap_err(), why);
    }
    assert_eq!(look(&format!("{at}/name")).unwrap().name, "bad name.exe");
}

/// By hand, with the real internet. QUANTA_GET: a link to a big harmless file.
#[test]
#[ignore]
fn a_real_download() {
    let url = std::env::var("QUANTA_GET").unwrap();
    let d = folder("real");
    let k = job(&url, &d);
    println!("{} bytes, {} parts, name {}", k.size, k.spans.len(), k.name);
    let (name, size) = (k.name.clone(), k.size);
    let began = Instant::now();
    // Pause in the middle, then go on, as after a restart.
    let (r, _) = get(k, true, Some(size / 3));
    assert_eq!(r, Ok(false));
    println!("paused at {} bytes", before().unwrap().done);
    let (r, said) = get(kept().unwrap(), false, None);
    assert_eq!(r, Ok(true));
    let took = began.elapsed().as_secs_f64();
    for l in said.iter().filter(|l| l.starts_with("go")) {
        println!("{l}")
    }
    let got = fs::metadata(d.join(&name)).unwrap().len();
    println!("{got} bytes in {took:.1} s, {:.1} MB/s", got as f64 / took / 1048576.0);
    assert_eq!(got, size);
    let to = std::env::var_os("QUANTA_KEEP").map(PathBuf::from);
    if let Some(to) = to {
        fs::copy(d.join(&name), to).unwrap();
    }
    fs::remove_dir_all(d).unwrap()
}
