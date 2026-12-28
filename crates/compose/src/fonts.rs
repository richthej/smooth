//! The typefaces that are installed.
use windows::core::*;
use windows::Win32::Graphics::DirectWrite::*;

/// What can be chosen as the typeface of the interface: name in the settings, and name in this language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typeface {
    pub name: String,
    pub label: String,
}

/// Every name something goes by, with the language of each.
fn names(s: &IDWriteLocalizedStrings) -> Vec<(String, String)> {
    let text = |len: u32, get: &dyn Fn(&mut [u16]) -> Result<()>| {
        let mut b = vec![0; len as usize + 1];
        get(&mut b).ok().map(|_| String::from_utf16_lossy(&b[..len as usize]))
    };
    unsafe {
        let one = |i| Some((text(s.GetLocaleNameLength(i).ok()?, &|b| s.GetLocaleName(i, b))?.to_lowercase(), text(s.GetStringLength(i).ok()?, &|b| s.GetString(i, b))?));
        (0..s.GetCount()).filter_map(one).collect()
    }
}
/// The name for a tag such as `ja-JP`, or else the English one, which every other program shows too.
fn named(all: &[(String, String)], tag: &str) -> Option<String> {
    let tag = tag.to_lowercase();
    let main = tag.split('-').next().unwrap_or("");
    let by = |f: &dyn Fn(&str) -> bool| all.iter().find(|n| f(&n.0));
    let found = by(&|l| l == tag).or_else(|| by(&|l| !main.is_empty() && l.split('-').next() == Some(main))).or_else(|| by(&|l| l == "en-us")).or(all.first());
    found.map(|n| n.1.clone())
}

pub(crate) fn collection(dwrite: &IDWriteFactory, look: bool) -> Option<IDWriteFontCollection> {
    let mut c = None;
    unsafe { dwrite.GetSystemFontCollection(&mut c, look) }.ok()?;
    c
}
fn families(c: &IDWriteFontCollection) -> impl Iterator<Item = IDWriteFontFamily> + '_ {
    unsafe { (0..c.GetFontFamilyCount()).filter_map(|i| c.GetFontFamily(i).ok()) }
}

/// All that can write the interface, in alphabetical order. Takes a moment, and may be called from any thread.
pub fn installed(tag: &str) -> Vec<Typeface> {
    let Ok(dwrite) = (unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }) else { return vec![] };
    let Some(all) = collection(&dwrite, true) else { return vec![] };
    let mut v: Vec<_> = families(&all)
        .filter_map(|f| unsafe {
            let font = f.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL).ok()?;
            // Pictures instead of letters: nobody could find the way back.
            let writes = !font.IsSymbolFont().as_bool() && ['a', 'Z', '0'].iter().all(|c| font.HasCharacter(*c as u32).is_ok_and(|b| b.as_bool()));
            let n = names(&f.GetFamilyNames().ok()?);
            // One that starts with @ is meant for writing downwards.
            let name = named(&n, "en-us").filter(|n| writes && !n.starts_with('@'))?;
            Some(Typeface { label: named(&n, tag)?, name })
        })
        .collect();
    v.sort_by_cached_key(|t| (t.label.to_lowercase(), t.name.clone()));
    v.dedup_by(|a, b| a.name == b.name);
    v
}

/// What is left of a name for comparing: letters and digits only, so that `AlteHaasGroteskRegular` is `Alte Haas Grotesk`.
pub fn plain(s: &str) -> String {
    let s: String = s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    s.strip_suffix("regular").filter(|s| !s.is_empty()).map_or(s.clone(), String::from)
}

/// What the settings should call a typeface somebody wrote down: by its name, by that of one of its styles, or by the
/// one its file has, however they put spaces and capitals.
pub(crate) fn meant(all: &IDWriteFontCollection, text: &str) -> Option<String> {
    let text = text.trim();
    let own = |f: &IDWriteFontFamily| named(&names(&unsafe { f.GetFamilyNames() }.ok()?), "en-us");
    unsafe {
        let (mut i, mut ok) = (0, BOOL(0));
        if all.FindFamilyName(&HSTRING::from(text), &mut i, &mut ok).is_ok() && ok.as_bool() {
            return own(&all.GetFontFamily(i).ok()?);
        }
        let want = plain(text);
        if want.is_empty() {
            return None;
        }
        let is = |s: &IDWriteLocalizedStrings| names(s).iter().any(|n| plain(&n.1) == want);
        if let Some(f) = families(all).find(|f| f.GetFamilyNames().is_ok_and(|n| is(&n))) {
            return own(&f);
        }
        let styled = |f: &IDWriteFontFamily| {
            (0..f.GetFontCount()).filter_map(|i| f.GetFont(i).ok()).any(|font| {
                [DWRITE_INFORMATIONAL_STRING_FULL_NAME, DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME, DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES].into_iter().any(|id| {
                    let (mut s, mut ok) = (None, BOOL(0));
                    font.GetInformationalStrings(id, &mut s, &mut ok).is_ok() && ok.as_bool() && s.is_some_and(|s| is(&s))
                })
            })
        };
        families(all).find(styled).and_then(|f| own(&f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> IDWriteFontCollection {
        collection(&unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.unwrap(), false).unwrap()
    }

    #[test]
    fn a_typeface_has_many_names() {
        let c = all();
        // The first is how Windows calls it, the second is one of its styles, the rest is what files are called.
        for t in ["Segoe UI", "segoe ui", " Segoe UI ", "SegoeUI", "Segoe UI Semibold", "SegoeUI-Light", "segoe_ui-regular"] {
            assert_eq!(meant(&c, t).as_deref(), Some("Segoe UI"), "{t}");
        }
        for t in ["", " ", "-", "Regular", "No Such Typeface"] {
            assert_eq!(meant(&c, t), None, "{t:?}");
        }
    }

    #[test]
    fn the_list_can_be_read() {
        let v = installed("de-DE");
        let has = |n: &str| v.iter().any(|t| t.name == n);
        assert!(has("Segoe UI") && has("Consolas"));
        assert!(!has("Segoe Fluent Icons") && !has("Segoe MDL2 Assets") && !has("Wingdings"));
        assert!(v.windows(2).all(|w| w[0].label.to_lowercase() <= w[1].label.to_lowercase()));
        let c = all();
        assert!(v.iter().all(|t| meant(&c, &t.name).as_ref() == Some(&t.name)));
    }

    #[test]
    fn names_follow_the_language() {
        let n = |v: &[(&str, &str)]| v.iter().map(|x| (x.0.to_string(), x.1.to_string())).collect::<Vec<_>>();
        let v = n(&[("en-us", "Yu Gothic"), ("ja-jp", "游ゴシック")]);
        assert_eq!(named(&v, "ja-JP").unwrap(), "游ゴシック");
        assert_eq!(named(&v, "ja").unwrap(), "游ゴシック");
        assert_eq!(named(&v, "de-DE").unwrap(), "Yu Gothic");
        assert_eq!(named(&n(&[("cs-cz", "Písmo")]), "").unwrap(), "Písmo");
        assert_eq!(named(&[], "en"), None);
    }

    #[test]
    #[ignore = "times this computer"]
    fn how_long() {
        let t = std::time::Instant::now();
        let v = installed("en-US");
        eprintln!("{} typefaces in {:?}", v.len(), t.elapsed());
        let c = all();
        for n in std::env::var("FONT").unwrap_or("No Such Typeface".into()).split('|') {
            let t = std::time::Instant::now();
            eprintln!("{n} -> {:?} in {:?}", meant(&c, n), t.elapsed());
        }
    }
}
