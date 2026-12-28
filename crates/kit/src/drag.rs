//! Files dragged into a window, and out of it.
use crate::win;
use smooth_platform::clipboard;
use smooth_platform::util::hwnd;
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Copy,
    Move,
    Link,
}
impl Effect {
    fn os(self) -> DROPEFFECT {
        match self {
            Effect::None => DROPEFFECT_NONE,
            Effect::Copy => DROPEFFECT_COPY,
            Effect::Move => DROPEFFECT_MOVE,
            Effect::Link => DROPEFFECT_LINK,
        }
    }
}

/// What is being dragged, and where it is.
#[derive(Clone, Debug, Default)]
pub struct Over {
    pub files: Vec<String>,
    pub x: f32,
    pub y: f32,
    pub body: Option<(u32, f32, f64)>,
    pub ctrl: bool,
    pub shift: bool,
    pub right: bool,
    pub(crate) screen: (i32, i32),
}

#[implement(IDropTarget)]
struct Target {
    win: isize,
    files: RefCell<Vec<String>>,
    /// Draws the picture under the pointer, as Explorer does.
    helper: Option<IDropTargetHelper>,
}
fn files_in(d: &IDataObject) -> Vec<String> {
    unsafe {
        let f = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        let Ok(mut m) = d.GetData(&f) else { return vec![] };
        let v = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::all_dropped(HDROP(m.u.hGlobal.0)) } else { vec![] };
        ReleaseStgMedium(&mut m);
        v
    }
}
impl Target {
    fn over(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> Over {
        Over { files: self.files.borrow().clone(), ctrl: keys.contains(MK_CONTROL), shift: keys.contains(MK_SHIFT), right: keys.contains(MK_RBUTTON), screen: (pt.x, pt.y), ..Default::default() }
    }
    fn ask(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> Effect {
        if self.files.borrow().is_empty() {
            return Effect::None;
        }
        win::drag_over(self.win, Some(&self.over(keys, pt)))
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        self.files.replace(d.as_ref().map(files_in).unwrap_or_default());
        let e = self.ask(keys, pt).os();
        unsafe {
            *out = e;
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(hwnd(self.win), d, &POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let e = self.ask(keys, pt).os();
        unsafe {
            *out = e;
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        win::drag_over(self.win, None);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        let e = self.ask(keys, pt);
        unsafe {
            // A move is carried out here, so whoever began the drag must not delete anything.
            *out = if e == Effect::Move { DROPEFFECT_NONE } else { e.os() };
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, e.os());
            }
        }
        let over = self.over(keys, pt);
        win::drag_over(self.win, None);
        if e != Effect::None {
            win::dropped(self.win, over, e);
        }
        Ok(())
    }
}
pub(crate) fn accept(win: isize) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let t: IDropTarget = Target { win, files: Default::default(), helper }.into();
        let _ = RegisterDragDrop(hwnd(win), &t);
    }
}
pub(crate) fn refuse(win: isize) {
    unsafe {
        let _ = RevokeDragDrop(hwnd(win));
    }
}

/// The object Explorer would hand on for these files.
pub fn data(files: &[String]) -> Result<IDataObject> {
    unsafe {
        let ids: Vec<_> = files.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.replace('/', "\\"))) as *const Common::ITEMIDLIST).filter(|p| !p.is_null()).collect();
        if ids.is_empty() {
            return Err(E_FAIL.into());
        }
        let all = SHCreateShellItemArrayFromIDLists(&ids);
        ids.iter().for_each(|p| ILFree(Some(*p)));
        all?.BindToHandler(None, &BHID_DataObject)
    }
}
/// Drag files out of a window. Returns when they were dropped, and whether anything came of it.
pub fn take(win: isize, files: &[String]) -> bool {
    unsafe {
        let Ok(d) = data(files) else { return false };
        // With no source of our own Windows draws the usual picture of the files.
        SHDoDragDrop(Some(hwnd(win)), &d, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK).is_ok_and(|e| e != DROPEFFECT_NONE)
    }
}
