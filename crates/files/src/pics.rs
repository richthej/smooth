//! Icons and previews of files, each under a key that says all that is needed to load it.
use smooth_platform::image::{self, Pixels};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::UI::Controls::{IImageList2, ILD_TRANSPARENT, ILFIP_ALWAYS};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

/// These have icons of their own, all others share one for their ending.
const OWN: [&str; 7] = [".exe", ".lnk", ".ico", ".url", ".msc", ".cur", ".scr"];

pub fn icon(path: &str, ending: &str, dir: bool, px: u32) -> String {
    let e = ending.to_lowercase();
    if dir {
        format!("i{px}:\\")
    } else if OWN.contains(&e.as_str()) {
        format!("o{px}:{path}")
    } else {
        format!("i{px}:{e}")
    }
}
/// The time is in it, so that a changed file gets a new picture.
pub fn preview(path: &str, time: u64, px: u32) -> String {
    format!("p{px}:{time}:{path}")
}
pub fn load(key: &str) -> Option<Pixels> {
    let (head, rest) = key.split_once(':')?;
    let px: i32 = head.get(1..)?.parse().ok()?;
    match head.as_bytes().first()? {
        b'i' => listed(rest, true, px),
        b'o' => smooth_platform::apps::icon(rest, px).or_else(|| listed(rest, false, px)),
        _ => smooth_platform::apps::preview(rest.split_once(':')?.1, px),
    }
}
/// From the pictures Explorer keeps for all programs.
fn listed(what: &str, any: bool, px: i32) -> Option<Pixels> {
    unsafe {
        let mut i = SHFILEINFOW::default();
        let (name, kind) = if what == "\\" { ("x".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (if any { format!("x{what}") } else { what.into() }, FILE_ATTRIBUTE_NORMAL) };
        let how = SHGFI_SYSICONINDEX | if any { SHGFI_USEFILEATTRIBUTES } else { Default::default() };
        SHGetFileInfoW(&HSTRING::from(name), kind, Some(&mut i), size_of::<SHFILEINFOW>() as u32, how);
        let size = match px {
            ..=16 => SHIL_SMALL,
            17..=32 => SHIL_LARGE,
            33..=48 => SHIL_EXTRALARGE,
            _ => SHIL_JUMBO,
        };
        let all: IImageList2 = SHGetImageList(size as i32).ok()?;
        // Explorer adds a picture in all sizes, but fetches each only when somebody wants it.
        let _ = all.ForceImagePresent(i.iIcon, ILFIP_ALWAYS);
        let h = all.GetIcon(i.iIcon, ILD_TRANSPARENT.0).ok()?;
        let p = image::from_hicon(h);
        let _ = DestroyIcon(h);
        p.map(image::trim)
    }
}
/// Is there more to see than an icon?
pub fn shows(ending: &str) -> bool {
    const YES: [&str; 40] = [
        ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".tif", ".tiff", ".heic", ".avif", ".ico", ".jxr", ".svg", ".cr2", ".cr3", ".nef", ".arw", ".dng", ".psd", ".raw", ".mp4", ".mkv", ".mov",
        ".avi", ".wmv", ".webm", ".m4v", ".mpg", ".mpeg", ".pdf", ".docx", ".pptx", ".xlsx", ".mp3", ".flac", ".m4a", ".ttf", ".otf", ".stl", ".blend",
    ];
    YES.contains(&ending.to_lowercase().as_str())
}
