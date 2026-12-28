//! Dialogs of Windows. They run a loop of their own, so call them from a job.
use smooth_platform::util::{hwnd, take};
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn folder(win: isize, title: &str) -> Option<String> {
    pick(win, title, FOS_PICKFOLDERS, None)
}
/// `kinds`: such as `*.png;*.jpg`.
pub fn file(win: isize, title: &str, name: &str, kinds: &str) -> Option<String> {
    pick(win, title, FOS_FILEMUSTEXIST, Some((name, kinds)))
}
fn pick(win: isize, title: &str, how: FILEOPENDIALOGOPTIONS, kinds: Option<(&str, &str)>) -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        d.SetOptions(d.GetOptions().ok()? | how | FOS_FORCEFILESYSTEM).ok()?;
        d.SetTitle(&HSTRING::from(title)).ok()?;
        if let Some((name, spec)) = kinds {
            let (name, spec) = (HSTRING::from(name), HSTRING::from(spec));
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }]).ok()?;
        }
        d.Show(Some(hwnd(win))).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(take)
    }
}
/// A question with Yes and No; No is the answer that is picked by itself.
pub fn sure(win: isize, title: &str, text: &str) -> bool {
    unsafe { MessageBoxW(Some(hwnd(win)), &HSTRING::from(text), &HSTRING::from(title), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
}
