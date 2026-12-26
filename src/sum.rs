//! Sums you type into Start: + - * / ^ % and brackets.
struct Read<'a> {
    s: &'a [char],
    at: usize,
    /// How deep the brackets go.
    deep: u32,
    did: bool,
}
impl Read<'_> {
    fn see(&mut self) -> Option<char> {
        while self.s.get(self.at) == Some(&' ') {
            self.at += 1
        }
        self.s.get(self.at).copied()
    }
    fn take(&mut self, all: &str) -> Option<char> {
        let c = self.see().filter(|c| all.contains(*c))?;
        self.at += 1;
        Some(c)
    }
    fn plus(&mut self) -> Option<f64> {
        let mut a = self.times()?;
        while let Some(c) = self.take("+-−") {
            let b = self.times()?;
            self.did = true;
            a = if c == '+' { a + b } else { a - b }
        }
        Some(a)
    }
    fn times(&mut self) -> Option<f64> {
        let mut a = self.sign()?;
        while let Some(c) = self.take("*x×·/÷:") {
            let b = self.sign()?;
            self.did = true;
            a = if "*x×·".contains(c) { a * b } else { a / b }
        }
        Some(a)
    }
    fn sign(&mut self) -> Option<f64> {
        if self.take("-−").is_some() {
            self.deep += 1;
            if self.deep > 50 {
                return None;
            }
            return self.sign().map(|v| -v);
        }
        let a = self.one()?;
        if self.take("^").is_some() {
            self.did = true;
            return Some(a.powf(self.sign()?));
        }
        Some(a)
    }
    fn one(&mut self) -> Option<f64> {
        let mut v = if self.take("(").is_some() {
            self.deep += 1;
            if self.deep > 50 {
                return None;
            }
            let v = self.plus()?;
            self.take(")")?;
            v
        } else {
            self.see()?;
            let from = self.at;
            while self
                .s
                .get(self.at)
                .is_some_and(|c| c.is_ascii_digit() || *c == '.')
            {
                self.at += 1
            }
            self.s[from..self.at]
                .iter()
                .collect::<String>()
                .parse()
                .ok()?
        };
        while self.take("%").is_some() {
            self.did = true;
            v /= 100.0
        }
        Some(v)
    }
}
/// None: these words are not a sum.
pub fn sum(t: &str) -> Option<String> {
    let s: Vec<char> = t
        .trim()
        .trim_end_matches('=')
        .to_lowercase()
        .replace(" of ", " * ")
        .chars()
        .collect();
    let mut r = Read {
        s: &s,
        at: 0,
        deep: 0,
        did: false,
    };
    let v = r.plus()?;
    if r.see().is_some() || !r.did || !v.is_finite() {
        return None;
    }
    if v != 0.0 && !(1e-9..1e15).contains(&v.abs()) {
        return Some(format!("{v:e}"));
    }
    // Twelve digits: 0.1+0.2 is 0.3 then.
    let whole = v.abs().max(1.0).log10() as usize + 1;
    let s = format!("{v:.*}", 12usize.saturating_sub(whole));
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    Some(if s == "-0" { "0".into() } else { s.into() })
}

#[cfg(test)]
mod tests {
    use super::sum;
    #[test]
    fn sums() {
        for (t, r) in [
            ("12*7", "84"),
            ("2+3*4", "14"),
            ("(2+3)*4 =", "20"),
            ("0.1+0.2", "0.3"),
            ("10/4", "2.5"),
            ("15% of 80", "12"),
            ("-3^2", "-9"),
            ("2^-1", "0.5"),
            ("12 x 12", "144"),
            ("100000000*1000", "100000000000"),
            ("1-1", "0"),
        ] {
            assert_eq!(sum(t).as_deref(), Some(r), "{t}")
        }
        for t in [
            "12", "word", "1/0", "2+", "(1+2", "3 4", "", "7zip", "C:\\x", "1.2.3+1", "-", "x",
        ] {
            assert_eq!(sum(t), None, "{t}")
        }
        assert_eq!(sum(&"(".repeat(9999)), None);
        assert_eq!(sum(&"-".repeat(9999)), None)
    }
}
