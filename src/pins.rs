//! The pinned apps in Start: one line for each app, or for a group with a name: ">Name<tab>app<tab>app".
pub fn group(line: &str) -> Option<(&str, Vec<&str>)> {
    let mut p = line.strip_prefix('>')?.split('\t');
    Some((p.next()?, p.collect()))
}
pub fn write(name: &str, ids: &[&str]) -> String {
    let name = name.replace(['\t', '\n', '\r'], " ");
    let name = if name.trim().is_empty() {
        NEW
    } else {
        name.trim()
    };
    format!(">{}", [&[name], ids].concat().join("\t"))
}
pub const NEW: &str = "New group";
/// Every app in it, also those in groups.
pub fn ids(pins: &[String]) -> Vec<&str> {
    pins.iter()
        .flat_map(|l| group(l).map_or(vec![l.as_str()], |g| g.1))
        .collect()
}
pub fn has(pins: &[String], id: &str) -> bool {
    ids(pins).contains(&id)
}
/// Takes an app out, wherever it is. A group with nothing left in it goes.
pub fn without(pins: &[String], id: &str) -> Vec<String> {
    let one = |l: &String| match group(l) {
        None => (l != id).then(|| l.clone()),
        Some((n, mut v)) => {
            v.retain(|i| *i != id);
            (!v.is_empty()).then(|| write(n, &v))
        }
    };
    pins.iter().filter_map(one).collect()
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    /// Before this place, counted before anything moves.
    At(usize),
    Onto(usize),
}
/// `what`: an app, or the whole line of a group.
pub fn put(pins: &[String], what: &str, to: To) -> Vec<String> {
    let (To::At(i) | To::Onto(i)) = to;
    let mark = pins.get(i).cloned();
    if mark.as_deref() == Some(what) {
        return pins.into();
    }
    if let (To::Onto(_), None, Some(m)) = (to, group(what), &mark) {
        let mut v = without(pins, what);
        let (name, mut all) = group(m).unwrap_or((NEW, vec![m]));
        all.retain(|a| *a != what);
        all.push(what);
        let new = write(name, &all);
        // The group may have lost this app a moment ago, or gone.
        let old = without(std::slice::from_ref(m), what).pop();
        match old.and_then(|o| v.iter().position(|l| *l == o)) {
            Some(at) => v[at] = new,
            None => v.push(new),
        }
        return v;
    }
    let mut v: Vec<Option<String>> = if group(what).is_some() {
        pins.iter()
            .map(|l| (l != what).then(|| l.clone()))
            .collect()
    } else {
        pins.iter()
            .map(|l| without(std::slice::from_ref(l), what).pop())
            .collect()
    };
    v.insert(i.min(v.len()), Some(what.into()));
    v.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_and_group() {
        let p: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let s = |v: Vec<String>| v.join(",");
        assert_eq!(s(put(&p, "a", To::At(3))), "b,c,a");
        assert_eq!(s(put(&p, "c", To::At(0))), "c,a,b");
        assert_eq!(s(put(&p, "b", To::At(1))), "a,b,c");
        let g = put(&p, "a", To::Onto(2));
        assert_eq!(s(g.clone()), "b,>New group\tc\ta");
        assert_eq!(s(put(&g, "b", To::Onto(1))), ">New group\tc\ta\tb");
        assert_eq!(s(put(&g, "a", To::At(0))), "a,b,>New group\tc");
        assert_eq!(s(put(&g, &g[1], To::At(0))), ">New group\tc\ta,b");
        // A group is never put into a group.
        assert_eq!(put(&g, &g[1], To::Onto(0)).len(), 2);
        assert_eq!(s(without(&without(&g, "a"), "c")), "b");
        assert!(has(&g, "a") && !has(&g, "x"));
        assert_eq!(write(" \t", &["a"]), ">New group\ta");
        assert_eq!(group(">A\tb\tc"), Some(("A", vec!["b", "c"])));
    }
}
