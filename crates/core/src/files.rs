//! Working with lists of files, without touching any: order, filters, paths, new names.
use std::cmp::Ordering;

/// Bytes that sort the way people count: `file2` before `file10`, and capitals make no difference.
/// Made once for each name, so that long lists sort without looking at the names again.
pub fn key(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 4);
    let mut c = name.chars().peekable();
    while let Some(x) = c.next() {
        if !x.is_ascii_digit() {
            let mut b = [0; 4];
            x.to_lowercase().for_each(|l| out.extend_from_slice(l.encode_utf8(&mut b).as_bytes()));
            continue;
        }
        let mut n: Vec<u8> = vec![x as u8];
        while let Some(d) = c.next_if(|d| d.is_ascii_digit()) {
            n.push(d as u8);
        }
        let zeros = n.iter().take_while(|d| **d == b'0').count();
        let n = &n[zeros..];
        // The sign of a digit, so that numbers stay where they belong among other signs; the longer number is larger.
        out.push(b'0');
        out.extend_from_slice(&(n.len().min(u16::MAX as usize) as u16).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}
pub fn natural(a: &str, b: &str) -> Ordering {
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// What a list is narrowed down to: all words have to be in the name, `*` and `?` stand for anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    words: Vec<String>,
}
impl Filter {
    pub fn new(s: &str) -> Filter {
        Filter { words: s.to_lowercase().split_whitespace().map(str::to_string).collect() }
    }
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
    pub fn takes(&self, name: &str) -> bool {
        if self.words.is_empty() {
            return true;
        }
        let low = name.to_lowercase();
        self.words.iter().all(|w| if w.contains(['*', '?']) { wild(w, &low) } else { low.contains(w.as_str()) })
    }
}
/// `*.txt` and the like, over the whole name.
fn wild(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) && p[i] != '*' {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// How well letters typed in a hurry fit a path: `None` if they do not. The last part counts most.
pub fn fits(typed: &str, path: &str) -> Option<i32> {
    let (low, t) = (path.to_lowercase(), typed.to_lowercase());
    let last = low.trim_end_matches('\\').rsplit('\\').next().unwrap_or("");
    let mut score = 0;
    for w in t.split_whitespace() {
        score += if last == w {
            100
        } else if last.starts_with(w) {
            70
        } else if last.contains(w) {
            45
        } else if low.contains(w) {
            15
        } else {
            // The letters in order, such as `prfl` for `profile`.
            let mut left = w.chars().peekable();
            last.chars().for_each(|c| {
                left.next_if_eq(&c);
            });
            if left.peek().is_some() || w.chars().count() < 3 {
                return None;
            }
            8
        };
    }
    Some(score)
}

/// A path as people type it, made into one that Windows takes. Quotes, slashes and `%TEMP%`-like names are fine.
pub fn tidy(typed: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut s = typed.trim().trim_matches('"').trim().replace('/', "\\");
    while let Some((a, b)) = s.find('%').and_then(|a| Some((a, a + 1 + s[a + 1..].find('%')?))) {
        let Some(v) = var(&s[a + 1..b]) else { break };
        s.replace_range(a..=b, &v);
    }
    if s == "~" || s.starts_with("~\\") {
        if let Some(h) = var("USERPROFILE") {
            s.replace_range(..1, &h);
        }
    }
    let net = s.starts_with("\\\\");
    while s[if net { 2 } else { 0 }..].contains("\\\\") {
        s = if net { format!("\\\\{}", s[2..].replace("\\\\", "\\")) } else { s.replace("\\\\", "\\") };
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    } else if s.len() > 3 {
        s.truncate(s.trim_end_matches('\\').len().max(3));
    }
    let mut c = s.chars();
    if let (Some(d), Some(':')) = (c.next(), c.next()) {
        s.replace_range(..1, &d.to_ascii_uppercase().to_string());
    }
    s
}
/// The folder above; `None` for a drive and for a share.
pub fn parent(path: &str) -> Option<&str> {
    let p = path.trim_end_matches('\\');
    let (up, _) = p.rsplit_once('\\')?;
    if let Some(share) = p.strip_prefix("\\\\") {
        return (share.matches('\\').count() > 1).then_some(up);
    }
    // `C:\` keeps its stroke.
    Some(if up.len() == 2 { &path[..3] } else { up })
}
pub fn name(path: &str) -> &str {
    let p = path.trim_end_matches('\\');
    p.rsplit('\\').next().unwrap_or(p)
}
pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}
/// Is `path` this folder, or something in it?
pub fn within(path: &str, dir: &str) -> bool {
    let (p, d) = (path.to_lowercase(), dir.trim_end_matches('\\').to_lowercase());
    p.strip_prefix(&d).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}
/// Every step to a path, from the drive on: what it is called, and where it leads.
pub fn crumbs(path: &str) -> Vec<(String, String)> {
    let mut v = vec![];
    let mut at = Some(path);
    while let Some(p) = at {
        let up = parent(p);
        let label = if up.is_none() { p.trim_end_matches('\\').to_string() } else { name(p).to_string() };
        v.push((label, p.to_string()));
        at = up;
    }
    v.reverse();
    v
}

/// The name and its ending: `a.tar.gz` gives `a.tar` and `.gz`, `.git` has none.
pub fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name.split_at(i),
        _ => (name, ""),
    }
}
/// Why a file cannot be called this; `None` if it can.
pub fn wrong(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device =
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| ('1'..='9').contains(&c));
    if name.trim().is_empty() {
        Some("A name is needed.")
    } else if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || name.chars().any(char::is_control) {
        Some("A name can't have any of these: \\ / : * ? \" < > |")
    } else if name.ends_with(['.', ' ']) {
        Some("A name can't end with a dot or a space.")
    } else if device {
        Some("Windows keeps this name for itself.")
    } else if name.encode_utf16().count() > 255 {
        Some("This name is too long.")
    } else {
        None
    }
}
/// A name nobody has yet: `New folder`, then `New folder (2)`.
pub fn free(name: &str, dir: bool, taken: impl Fn(&str) -> bool) -> String {
    let (stem, end) = if dir { (name, "") } else { split(name) };
    let mut s = name.to_string();
    let mut n = 2;
    while taken(&s) {
        s = format!("{stem} ({n}){end}");
        n += 1;
    }
    s
}

/// New names for many files at once.
#[derive(Clone, Debug, PartialEq)]
pub struct Rename {
    pub find: String,
    pub with: String,
    /// `*` is the old name, `#` a number, `###` one with at least three digits.
    pub form: String,
    pub first: u64,
}
impl Default for Rename {
    fn default() -> Self {
        Rename { find: String::new(), with: String::new(), form: "*".into(), first: 1 }
    }
}
impl Rename {
    /// The ending stays as it is.
    pub fn of(&self, name: &str, dir: bool, i: usize) -> String {
        let (stem, end) = if dir { (name, "") } else { split(name) };
        let stem = if self.find.is_empty() { stem.to_string() } else { swap(stem, &self.find, &self.with) };
        let mut out = String::new();
        let mut c = self.form.chars().peekable();
        while let Some(x) = c.next() {
            match x {
                '*' => out.push_str(&stem),
                '#' => {
                    let mut width = 1;
                    while c.next_if_eq(&'#').is_some() {
                        width += 1;
                    }
                    out.push_str(&format!("{:0width$}", self.first + i as u64));
                }
                x => out.push(x),
            }
        }
        out + end
    }
}
/// Replace without looking at capitals.
fn swap(s: &str, find: &str, with: &str) -> String {
    let (chars, find): (Vec<char>, Vec<char>) = (s.chars().collect(), find.chars().collect());
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        if i + find.len() <= chars.len() && find.iter().zip(&chars[i..]).all(|(a, b)| same(*a, *b)) {
            out.push_str(with);
            i += find.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}
/// What is wrong with a set of new names, by position. `others`: names in the same folder that stay.
pub fn clashes(new: &[String], others: impl Fn(&str) -> bool) -> Vec<Option<&'static str>> {
    let mut seen = std::collections::HashMap::new();
    new.iter().for_each(|n| *seen.entry(n.to_lowercase()).or_insert(0) += 1);
    new.iter().map(|n| wrong(n).or_else(|| (seen[&n.to_lowercase()] > 1).then_some("Two files would get this name.")).or_else(|| others(n).then_some("This name is taken."))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_count_as_numbers() {
        let mut v = ["b10", "b9", "B1", "a", "b09", "b", "ä", "1 x", "10", "2"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["1 x", "2", "10", "a", "b", "B1", "b09", "b9", "b10", "ä"]);
        assert_eq!(natural("x", "x"), Ordering::Equal);
        assert_ne!(natural("x1", "x01"), Ordering::Equal, "two files are never the same");
        assert_eq!(natural("a-1", "a1"), Ordering::Less, "a sign before the digits stays before them");
        assert_eq!(natural("v99999999999999999999999", "v100000000000000000000000"), Ordering::Less);
    }
    #[test]
    fn a_filter_wants_every_word() {
        let f = |s: &str, n: &str| Filter::new(s).takes(n);
        assert!(f("", "anything") && f("rep 26", "Report 2026.pdf") && !f("rep 27", "Report 2026.pdf"));
        assert!(f("*.PDF", "Report.pdf") && !f("*.pdf", "Report.pdf.zip") && f("r*t.?df", "Report.pdf"));
        assert!(f("*", "x") && f("a*b*c", "aXbYbZc") && !f("a*b*c", "aXc") && !f("?", "ab"));
        assert!(f("ÄRGER", "ärger.txt"));
    }
    #[test]
    fn hurried_letters_find_the_folder() {
        let best = |t: &str| {
            let all = [r"C:\Users\me\Downloads", r"C:\Users\me\Documents", r"D:\Down\Old", r"C:\"];
            all.iter().filter_map(|p| Some((fits(t, p)?, *p))).max_by_key(|x| x.0).map(|x| x.1)
        };
        assert_eq!(best("down"), Some(r"C:\Users\me\Downloads"));
        assert_eq!(best("d: old"), Some(r"D:\Down\Old"));
        assert_eq!(best("dcmnt"), Some(r"C:\Users\me\Documents"));
        assert_eq!(best("zzz"), None);
    }
    #[test]
    fn typed_paths_are_understood() {
        let var = |v: &str| match v {
            "TEMP" => Some(r"C:\Temp".to_string()),
            "USERPROFILE" => Some(r"C:\Users\me".to_string()),
            _ => None,
        };
        let t = |s: &str| tidy(s, var);
        assert_eq!(t(" \"c:/Users/me/\" "), r"C:\Users\me");
        assert_eq!((t("d:").as_str(), t(r"C:\").as_str(), t(r"C:\\a\\\b").as_str()), (r"D:\", r"C:\", r"C:\a\b"));
        assert_eq!((t(r"%TEMP%\x").as_str(), t("%NO%").as_str(), t("100%").as_str()), (r"C:\Temp\x", "%NO%", "100%"));
        assert_eq!((t("~").as_str(), t("~/Music").as_str()), (r"C:\Users\me", r"C:\Users\me\Music"));
        assert_eq!(t(r"\\server\\share\"), r"\\server\share");
    }
    #[test]
    fn the_way_up() {
        assert_eq!(parent(r"C:\a\b"), Some(r"C:\a"));
        assert_eq!((parent(r"C:\a"), parent(r"C:\")), (Some(r"C:\"), None));
        assert_eq!((parent(r"\\s\share\x"), parent(r"\\s\share")), (Some(r"\\s\share"), None));
        let c = crumbs(r"C:\Users\me");
        assert_eq!(c.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["C:", "Users", "me"]);
        assert_eq!((c[0].1.as_str(), c[1].1.as_str()), (r"C:\", r"C:\Users"));
        assert_eq!(crumbs(r"\\s\share\x")[0].0, r"\\s\share");
        assert_eq!((join(r"C:\", "a"), join(r"C:\a", "b")), (r"C:\a".to_string(), r"C:\a\b".to_string()));
        assert!(within(r"C:\A\b", r"c:\a") && within(r"C:\a", r"C:\a\") && !within(r"C:\ab", r"C:\a") && within(r"C:\x", r"C:\"));
    }
    #[test]
    fn names_that_windows_takes() {
        assert_eq!((split("a.tar.gz"), split(".git"), split("a."), split("x")), (("a.tar", ".gz"), (".git", ""), ("a.", ""), ("x", "")));
        for bad in ["", " ", "a/b", "a:b", "x.", "x ", "con", "NUL.txt", "com1", "a\u{7}"] {
            assert!(wrong(bad).is_some(), "{bad:?}");
        }
        for good in ["a", ".git", "console", "com0", "a.b c", "日本"] {
            assert!(wrong(good).is_none(), "{good:?}");
        }
        assert!(wrong(&"x".repeat(256)).is_some());
        let taken = |n: &str| ["a.txt", "a (2).txt"].contains(&n);
        assert_eq!((free("a.txt", false, taken), free("b", true, taken)), ("a (3).txt".to_string(), "b".to_string()));
        assert_eq!(free("v1.2", true, |n| n == "v1.2"), "v1.2 (2)");
    }
    #[test]
    fn many_names_at_once() {
        let r = |find: &str, with: &str, form: &str, first: u64| Rename { find: find.into(), with: with.into(), form: form.into(), first };
        assert_eq!(Rename::default().of("x.y.png", false, 3), "x.y.png");
        assert_eq!(r("img_", "", "Trip ## *", 9).of("IMG_7.jpg", false, 1), "Trip 10 7.jpg");
        assert_eq!(r("", "", "###", 1).of("folder.old", true, 0), "001");
        assert_eq!(r("a", "bb", "*", 1).of("aAx.txt", false, 0), "bbbbx.txt");
        let new = ["a".to_string(), "A".into(), "b".into(), "c".into(), "x:".into()];
        let c = clashes(&new, |n| n == "b");
        assert_eq!(c.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, true, false, true]);
    }
}
