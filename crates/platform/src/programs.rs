//! Everything installed, with or without a place in Start, and what Windows knows about it.
use crate::apps::{self, App, Line, STEAM};
use crate::util::{reg_values, to_local};
use smooth_core::programs::{rot13, started, Facts};
use smooth_core::removal::{self, Entries, Remove};
use smooth_core::search::fold;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub app: App,
    /// It can be started from Start. The others are only installed.
    pub start: bool,
    /// The key of its picture; empty if it has none.
    pub icon: String,
    pub facts: Facts,
    /// What it came with, if that stands in the list by itself.
    pub part: String,
    /// The folder to weigh when nobody says how large it is.
    pub home: String,
}

/// The name of an app without what differs between two ways to write it.
pub fn key(name: &str) -> String {
    name.chars().flat_map(|c| fold(c).to_lowercase()).collect()
}
fn after(secs: Option<i64>) -> Option<i64> {
    secs.filter(|s| *s > 0).map(to_local)
}
/// When a folder was made.
fn born(dir: &str) -> Option<i64> {
    let t = std::fs::metadata(dir).ok().filter(|m| m.is_dir())?.created().ok()?;
    after(Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64))
}
/// The folder a program lives in, if it has one of its own.
fn folder(file: &str) -> String {
    let mut p = Path::new(file).parent();
    let inner = |p: &Path| p.file_name().is_some_and(|n| ["bin", "x64", "win64", "binaries"].contains(&n.to_string_lossy().to_lowercase().as_str()));
    while let Some(up) = p.filter(|p| inner(p)).and_then(|p| p.parent()) {
        p = Some(up);
    }
    let dir = p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    // An installer that was kept is not the program.
    if dir.is_empty() || removal::common(&dir) || dir.to_lowercase().contains("\\package cache\\") || !Path::new(&dir).is_absolute() {
        String::new()
    } else {
        dir
    }
}

/// When programs were started last, by app id, by path, and by the name of the shortcut (`lnk:`).
fn usage() -> HashMap<String, i64> {
    const LISTS: [&str; 2] = ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"];
    let mut out = HashMap::<String, i64>::new();
    let mut dirs = HashMap::<String, Option<PathBuf>>::new();
    for l in LISTS {
        for (name, data) in reg_values(HKEY_CURRENT_USER, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{l}\Count")) {
            let Some(t) = after(started(&data)) else { continue };
            let mut name = rot13(&name);
            // The first part can be a folder Windows knows by a number.
            if let Some((id, rest)) = name.strip_prefix('{').and_then(|n| n.split_once("}\\")) {
                let dir = dirs.entry(id.into()).or_insert_with(|| {
                    let n = u128::from_str_radix(&id.replace('-', ""), 16).ok()?;
                    apps::known_dir(&GUID::from_u128(n))
                });
                let Some(d) = dir else { continue };
                name = d.join(rest).to_string_lossy().into_owned();
            }
            let name = match name.strip_suffix(".lnk") {
                Some(l) => format!("lnk:{}", key(l.rsplit('\\').next().unwrap_or(l))),
                None => name.to_lowercase(),
            };
            let e = out.entry(name).or_default();
            *e = t.max(*e);
        }
    }
    out
}

struct Pack {
    family: String,
    full: String,
    facts: Facts,
    home: String,
    /// Only for those that could be missing from Start: the name and the picture.
    looks: Option<(String, String)>,
}
/// The packages of this user. `known`: the families that are in Start already.
fn packages(known: &HashSet<String>) -> Vec<Pack> {
    let read = || -> Result<Vec<Pack>> {
        let mut out = vec![];
        for p in PackageManager::new()?.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main)? {
            let Ok(id) = p.Id() else { continue };
            let text = |s: Result<HSTRING>| s.map(|s| s.to_string()).unwrap_or_default();
            let (family, full, name) = (text(id.FamilyName()), text(id.FullName()), text(id.Name()));
            // What other apps run on, and the shells of what is in the list anyway.
            if ["AppRuntime", "Microsoft.MicrosoftEdge", "Winget.Source"].iter().any(|n| name.contains(n)) {
                continue;
            }
            let shown = known.contains(&family.to_lowercase());
            let own = p.SignatureKind().is_ok_and(|k| k != PackageSignatureKind::System);
            if !shown && (!own || apps::removable(full.clone()) == Remove::No) {
                continue;
            }
            let v = id.Version().unwrap_or_default();
            let since = p.InstalledDate().ok().map(|t| t.UniversalTime / 10_000_000 - 11_644_473_600);
            let facts = Facts { publisher: text(p.PublisherDisplayName()), version: format!("{}.{}.{}", v.Major, v.Minor, v.Build), since: after(since), ..Default::default() };
            let looks = (!shown).then(|| {
                let logo = text(p.Logo().and_then(|u| u.AbsoluteUri())).strip_prefix("file:///").map(|p| p.replace("%20", " ").replace('/', "\\"));
                (text(p.DisplayName()), logo.unwrap_or_default())
            });
            out.push(Pack { family: family.to_lowercase(), full, facts, home: text(p.InstalledPath()), looks });
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// What Steam writes down about its games, by number: the size and when they were played.
fn games() -> HashMap<String, (Option<u64>, Option<i64>)> {
    use smooth_core::feeds::vdf;
    let mut out = HashMap::new();
    for l in apps::steam_libs() {
        for f in std::fs::read_dir(l.join("steamapps")).into_iter().flatten().flatten() {
            if f.path().extension().is_none_or(|e| e != "acf") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(f.path()) else { continue };
            let number = |k: &str| vdf(&t, k).first().and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0);
            if let Some(id) = vdf(&t, "appid").first() {
                out.insert(id.to_string(), (number("SizeOnDisk").map(|n| n as u64), after(number("LastPlayed"))));
            }
        }
    }
    out
}

/// Only there to remove something else.
fn remover(a: &App) -> bool {
    let file = a.target.rsplit('\\').next().unwrap_or_default().to_lowercase();
    file.starts_with("unins") || a.target.is_empty() && a.remove == Remove::No && key(&a.name).starts_with("uninstall")
}

/// What Start has, before anything is known about it.
pub fn plain(all: &[App]) -> Vec<Program> {
    all.iter().map(|a| Program { app: a.clone(), start: true, icon: a.id.clone(), ..Default::default() }).collect()
}
/// Everything installed, by name. `all` is what Start has.
pub fn list(all: &[App]) -> Vec<Program> {
    let lines = apps::lines();
    let (used, games) = (usage(), games());
    let families = all.iter().filter_map(|a| Some(a.id.split_once('!')?.0.to_lowercase())).collect();
    let mut out = merge(all, &lines, &packages(&families), &used, &games);
    for p in &mut out {
        if p.facts.since.is_none() && !p.home.is_empty() {
            p.facts.since = born(&p.home);
        }
    }
    out
}

fn merge(all: &[App], lines: &[Line], packs: &[Pack], used: &HashMap<String, i64>, games: &HashMap<String, (Option<u64>, Option<i64>)>) -> Vec<Program> {
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase() + "\\";
    let fixed = Entries::new(lines.iter().filter(|l| l.fixed).map(|l| l.entry.clone()).collect());
    let line = |key: &str| lines.iter().find(|l| l.entry.key == key);
    // Whoever else lives in the folder of an entry would be weighed with it.
    let place = |l: &Line| {
        let p = l.entry.place.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_string();
        let inside = |o: &Line| o.entry.place.to_lowercase().strip_prefix(&p.to_lowercase()).is_some_and(|r| r.len() > 1 && r.starts_with('\\'));
        if p.is_empty() || removal::common(&p) || lines.iter().any(inside) {
            String::new()
        } else {
            p
        }
    };
    let mut out = vec![];
    // What comes with what: the entry or package, and those of Start that belong to it.
    let mut groups: HashMap<String, (String, Vec<usize>)> = HashMap::new();
    for a in all.iter().filter(|a| !remover(a)) {
        let mut p = Program { app: a.clone(), start: true, icon: a.id.clone(), ..Default::default() };
        let mut group = None;
        if let Some(g) = a.id.strip_prefix(STEAM).and_then(|n| games.get(n)) {
            (p.facts.publisher, p.facts.size, p.facts.used, p.home) = ("Steam".into(), g.0, g.1, a.place.clone());
        } else if let Some((family, _)) = a.id.split_once('!') {
            if let Some(k) = packs.iter().find(|k| k.family == family.to_lowercase()) {
                (p.facts, p.home) = (k.facts.clone(), k.home.clone());
                group = Some((k.family.clone(), String::new()));
            }
            if a.remove == Remove::No {
                p.part = "Windows".into();
            }
        } else {
            let own = !a.target.is_empty() && !a.target.to_lowercase().starts_with(&windows);
            let found = match &a.remove {
                Remove::Entry(e) => line(&e.key),
                _ if own => fixed.find(&a.name, &a.target).and_then(|e| line(&e.key)),
                _ => None,
            };
            if let Some(l) = found {
                (p.facts, p.home) = (l.facts.clone(), place(l));
                group = Some((l.entry.key.clone(), l.entry.name.trim().to_string()));
            }
            if p.home.is_empty() && own {
                p.home = folder(&a.target);
            }
            if a.remove == Remove::No && !own && !a.target.is_empty() {
                p.part = "Windows".into();
            }
        }
        for k in [a.id.to_lowercase(), a.target.to_lowercase(), format!("lnk:{}", key(&a.name))] {
            p.facts.used = p.facts.used.max(used.get(&k).filter(|_| !k.is_empty()).copied());
        }
        if let Some((k, name)) = group {
            groups.entry(k).or_insert((name, vec![])).1.push(out.len());
        }
        out.push(p);
    }
    // Several of Start that came together: one line stands for the whole, so that nothing is counted twice.
    let mut wholes = vec![];
    for (k, (name, of)) in groups.iter().filter(|g| g.1 .1.len() > 1) {
        let last = of.iter().filter_map(|i| out[*i].facts.used).max();
        let main = match of.iter().copied().find(|i| removal::same(&out[*i].app.name, name)) {
            Some(i) => Some(i),
            // None of them has its name: Word and Excel, but no Office. A package has no other name than theirs.
            None if line(k).is_some_and(|l| !l.fixed) => {
                wholes.push((k.as_str(), last));
                None
            }
            None => of.first().copied(),
        };
        let title = main.map_or(name.clone(), |m| out[m].app.name.clone());
        if let Some(m) = main {
            out[m].facts.used = last;
        }
        for i in of.iter().filter(|i| Some(**i) != main) {
            let p = &mut out[*i];
            (p.facts.size, p.home) = (None, String::new());
            if p.part.is_empty() {
                p.part = title.clone();
            }
        }
    }
    for l in lines.iter().filter(|l| !l.fixed) {
        let whole = wholes.iter().find(|w| w.0 == l.entry.key);
        if whole.is_none() && groups.contains_key(&l.entry.key) {
            continue;
        }
        // Steam puts its games into this list too.
        if l.entry.key[1..].strip_prefix("Steam App ").is_some_and(|n| all.iter().any(|a| a.id.strip_prefix(STEAM) == Some(n))) {
            continue;
        }
        let (icon, mut home) = (removal::picture(&l.entry), place(l));
        if home.is_empty() {
            home = folder(&icon);
        }
        let app = App { id: format!("entry:{}", l.entry.key), name: l.entry.name.trim().into(), place: home.clone(), remove: Remove::Entry(l.entry.clone()), ..Default::default() };
        let mut p = Program { app, icon, home, facts: l.facts.clone(), ..Default::default() };
        if !p.home.is_empty() {
            let inside = p.home.to_lowercase() + "\\";
            p.facts.used = used.iter().filter(|u| u.0.starts_with(&inside)).map(|u| *u.1).max();
        }
        p.facts.used = p.facts.used.max(whole.and_then(|w| w.1));
        out.push(p);
    }
    for k in packs {
        let Some((name, logo)) = k.looks.as_ref().filter(|l| !l.0.is_empty() && !l.0.starts_with("ms-resource:")) else { continue };
        let app = App { id: format!("package:{}", k.full), name: name.clone(), place: k.home.clone(), remove: Remove::Package(k.full.clone()), ..Default::default() };
        out.push(Program { app, icon: logo.clone(), home: k.home.clone(), facts: k.facts.clone(), ..Default::default() });
    }
    for p in out.iter_mut().filter(|p| p.part == "Windows") {
        p.home.clear();
    }
    // Two versions side by side under one name, and nothing says which is which but the folder.
    let alike = |p: &Program| !p.start && p.facts.version.is_empty() && !p.home.is_empty();
    let names: Vec<String> = out.iter().filter(|p| alike(p)).map(|p| key(&p.app.name)).collect();
    for p in out.iter_mut().filter(|p| alike(p) && names.iter().filter(|n| **n == key(&p.app.name)).count() > 1) {
        p.app.name = format!("{} ({})", p.app.name, p.home.rsplit('\\').next().unwrap_or_default());
    }
    out.sort_by_cached_key(|p| key(&p.app.name));
    out
}

/// This thread only gets what the others leave of the processor and the disk.
pub fn step_back() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}
/// How many bytes are in a folder. Links are not followed, and the games in the folder of Steam are weighed by
/// themselves. `None` when it cannot be read.
pub fn weigh(dir: &str) -> Option<u64> {
    let (mut sum, mut todo) = (0, vec![PathBuf::from(dir)]);
    std::fs::read_dir(dir).ok()?;
    while let Some(d) = todo.pop() {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = f.metadata() else { continue };
            if m.is_dir() {
                if f.file_name() != "steamapps" {
                    todo.push(f.path());
                }
            } else if !m.is_symlink() {
                sum += m.len();
            }
        }
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::removal::Entry;
    fn app(id: &str, name: &str, target: &str, remove: Remove) -> App {
        App { id: id.into(), name: name.into(), target: target.into(), remove, ..Default::default() }
    }
    fn line(key: &str, name: &str, place: &str, size: Option<u64>) -> Line {
        let entry = Entry { key: format!("0{key}"), name: name.into(), place: place.into(), icon: format!("{place}\\x.exe,0"), command: "u.exe".into() };
        Line { entry, facts: Facts { size, publisher: "P".into(), ..Default::default() }, fixed: false }
    }
    #[test]
    fn one_list_of_everything() {
        let windows = std::env::var("SystemRoot").unwrap();
        let mut lines = vec![
            line("git", "Git 2.4", r"C:\Program Files\Git", Some(300)),
            line("rt", "A Runtime", "", Some(20)),
            line("Steam App 7", "Seven", "", None),
            line("Steam App 8", "Eight", "", None),
            line("edge", "Edge", r"C:\Program Files\Edge", Some(5)),
        ];
        lines[4].fixed = true;
        let git = Remove::Entry(lines[0].entry.clone());
        let mut tool = app("steam://rungameid/7", "Seven", "", Remove::Steam("7".into()));
        tool.place = r"D:\Games\Seven".into();
        let all = [
            app("bash", "Git Bash", r"C:\Program Files\Git\git-bash.exe", git.clone()),
            app("git", "Git GUI", r"C:\Program Files\Git\cmd\git-gui.exe", git.clone()),
            app("un", "Uninstall Git", r"C:\Program Files\Git\unins000.exe", git),
            app("un2", "Uninstall it", "", Remove::No),
            app("edge", "Edge", r"C:\Program Files\Edge\e.exe", Remove::List),
            app("note", "Notepad", &format!(r"{windows}\notepad.exe"), Remove::No),
            app("blend", "Blend", r"C:\Tools\blend-5\bin\x64\blend.exe", Remove::List),
            tool,
        ];
        let used = HashMap::from([("bash".to_string(), 50), ("lnk:git gui".into(), 90), (format!(r"{windows}\notepad.exe").to_lowercase(), 7)]);
        let games = HashMap::from([("7".to_string(), (Some(1000), Some(60)))]);
        let v = merge(&all, &lines, &[], &used, &games);
        let line = |p: &Program| (p.app.name.clone(), p.start, p.facts.size, p.facts.used, p.part.clone());
        let is = |n: &str, start, size, used, part: &str| (n.to_string(), start, size, used, part.to_string());
        assert_eq!(
            v.iter().map(line).collect::<Vec<_>>(),
            [
                is("A Runtime", false, Some(20), None, ""),
                is("Blend", true, None, None, ""),
                is("Edge", true, Some(5), None, ""),
                is("Eight", false, None, None, ""),
                is("Git 2.4", false, Some(300), Some(90), ""),
                is("Git Bash", true, None, Some(50), "Git 2.4"),
                is("Git GUI", true, None, Some(90), "Git 2.4"),
                is("Notepad", true, None, Some(7), "Windows"),
                is("Seven", true, Some(1000), Some(60), ""),
            ]
        );
        assert_eq!((v[1].home.as_str(), v[8].home.as_str(), v[4].home.as_str()), (r"C:\Tools\blend-5", r"D:\Games\Seven", r"C:\Program Files\Git"));
        assert_eq!((v[0].app.id.as_str(), v[0].icon.as_str()), ("entry:0rt", r"\x.exe"));
    }
    #[test]
    fn two_versions_with_one_name_are_told_apart() {
        let lines = [line("a", "Engine", r"C:\Epic\E_5.8", None), line("b", "Engine", r"C:\Epic\E_5.9", None), line("c", "Other", r"C:\Epic\O_1", None)];
        let v = merge(&[], &lines, &[], &HashMap::new(), &HashMap::new());
        assert_eq!(v.iter().map(|p| p.app.name.as_str()).collect::<Vec<_>>(), ["Engine (E_5.8)", "Engine (E_5.9)", "Other"]);
        assert!(matches!(&v[0].app.remove, Remove::Entry(e) if e.name == "Engine"));
    }
    #[test]
    fn weighs_a_folder() {
        let dir = std::env::temp_dir().join(format!("smooth-weigh-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("one"), [0; 100]).unwrap();
        std::fs::write(dir.join("a/b/two"), [0; 23]).unwrap();
        std::fs::create_dir_all(dir.join("steamapps/common")).unwrap();
        std::fs::write(dir.join("steamapps/common/game"), [0; 999]).unwrap();
        assert_eq!(weigh(&dir.to_string_lossy()), Some(123));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(weigh(&dir.to_string_lossy()), None);
    }
}
