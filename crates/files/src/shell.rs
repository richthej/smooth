//! What only Windows can do with a file: its own menu, properties, "Open with". All of it runs loops of its own, so call it from a job.
use smooth_core::files;
use smooth_kit::drag;
use smooth_platform::util::{self, hwnd};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// The menu that is open: it draws some of its items itself.
    static OPEN: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}
unsafe extern "system" fn helper(w: HWND, m: u32, p: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        if let Some(c) = OPEN.with_borrow(Clone::clone) {
            unsafe {
                if let Ok(c) = c.cast::<IContextMenu3>() {
                    let mut r = LRESULT(0);
                    if c.HandleMenuMsg2(m, p, l, Some(&mut r)).is_ok() {
                        return r;
                    }
                } else if let Ok(c) = c.cast::<IContextMenu2>() {
                    if c.HandleMenuMsg(m, p, l).is_ok() {
                        return LRESULT((m != WM_INITMENUPOPUP) as isize);
                    }
                }
            }
        }
    }
    unsafe { DefWindowProcW(w, m, p, l) }
}

/// The menu Windows shows for these files, or for the empty part of a folder.
pub fn menu(win: isize, of: &[String], dir: &str, more: bool) -> Result<()> {
    unsafe {
        let m: IContextMenu = if of.is_empty() {
            let f: IShellFolder = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)?.BindToHandler(None, &BHID_SFObject)?;
            f.CreateViewObject(hwnd(win))?
        } else {
            array(of)?.BindToHandler(None, &BHID_SFUIObject)?
        };
        let class = w!("SmoothFilesMenu");
        let hi = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(helper), hInstance: hi.into(), lpszClassName: class, ..Default::default() });
        let own = CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WS_POPUP, 0, 0, 0, 0, Some(hwnd(win)), None, Some(hi.into()), None)?;
        let h = CreatePopupMenu()?;
        let done = (|| {
            m.QueryContextMenu(h, 0, 1, 0x7fff, CMF_NORMAL | CMF_ITEMMENU | if more { CMF_EXTENDEDVERBS } else { 0 }).ok()?;
            OPEN.set(Some(m.clone()));
            let (x, y) = util::cursor();
            let pick = TrackPopupMenuEx(h, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, own, None).0;
            OPEN.set(None);
            if pick > 0 {
                let verb = (pick - 1) as usize;
                let (a, d) = (HSTRING::from(dir), std::ffi::CString::new(dir).unwrap_or_default());
                let i = CMINVOKECOMMANDINFOEX {
                    cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE,
                    hwnd: hwnd(win),
                    lpVerb: PCSTR(verb as _),
                    lpVerbW: PCWSTR(verb as _),
                    lpDirectory: PCSTR(d.as_ptr() as _),
                    lpDirectoryW: PCWSTR(a.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ptInvoke: POINT { x, y },
                    ..Default::default()
                };
                m.InvokeCommand(&i as *const _ as _)?;
            }
            Ok(())
        })();
        let _ = DestroyMenu(h);
        let _ = DestroyWindow(own);
        done
    }
}
fn array(of: &[String]) -> Result<IShellItemArray> {
    unsafe {
        let ids: Vec<_> = of.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p)) as *const Common::ITEMIDLIST).filter(|p| !p.is_null()).collect();
        if ids.is_empty() {
            return Err(E_FAIL.into());
        }
        let r = SHCreateShellItemArrayFromIDLists(&ids);
        ids.iter().for_each(|p| ILFree(Some(*p)));
        r
    }
}
pub fn properties(win: isize, of: &[String]) -> Result<()> {
    if let [one] = of {
        if unsafe { SHObjectProperties(Some(hwnd(win)), SHOP_FILEPATH, &HSTRING::from(one), None) }.as_bool() {
            return Ok(());
        }
    }
    let d: IDataObject = drag::data(of)?;
    unsafe { SHMultiFileProperties(&d, 0) }
}
pub fn open_with(win: isize, path: &str) {
    let p = HSTRING::from(path);
    let i = OPENASINFO { pcszFile: PCWSTR(p.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION };
    // Closing the box counts as an error.
    let _ = unsafe { SHOpenWithDialog(Some(hwnd(win)), &i) };
}
/// Windows Terminal if there is one, else PowerShell.
pub fn terminal(dir: &str) {
    // A backslash before the closing quote would take its meaning away.
    let dir = if dir.ends_with('\\') { format!("{dir}.") } else { dir.to_string() };
    if !util::run("wt.exe", &format!("-d \"{dir}\""), false) {
        util::run("powershell.exe", &format!("-NoExit -Command Set-Location -LiteralPath '{}'", dir.replace('\'', "''")), false);
    }
}
pub fn explorer(path: &str) {
    if files::parent(path).is_some() && !crate::disk::is_dir(path) {
        util::reveal(path);
    } else {
        util::run("explorer.exe", &format!("\"{path}\""), false);
    }
}
