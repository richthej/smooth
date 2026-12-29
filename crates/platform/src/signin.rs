//! Starting as soon as somebody signs in.
//!
//! Windows works through its list of programs to start (the `Run` key) one by one, and waits for each of them. The last one
//! can be minutes behind. A task of the Task Scheduler does not stand in that line. It belongs to the user and needs no
//! administrator.
use crate::util;
use windows::core::*;
use windows::Win32::Foundation::VARIANT_TRUE;
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// What is in the list of programs that Windows starts one after the other, unless it is switched off there.
pub fn listed(app: &str) -> Option<String> {
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, app).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    util::reg_text(HKEY_CURRENT_USER, RUN, app).filter(|_| !off)
}
pub fn unlist(app: &str) {
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, app);
    util::reg_delete(HKEY_CURRENT_USER, RUN, app);
}
/// Whether Windows starts a program, one way or the other.
pub fn starts(app: &str) -> bool {
    listed(app).is_some() || on(app)
}
pub fn start(app: &str, exe: &str, args: &str) -> Result<()> {
    if register(app, exe, args, TASK_CREATE_OR_UPDATE).is_ok() {
        // Not before: one of the two there always has to be.
        unlist(app);
        return Ok(());
    }
    // Where tasks are not allowed there still is the list.
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, app);
    util::reg_set_text(HKEY_CURRENT_USER, RUN, app, format!("\"{exe}\" {args}").trim_end())
}
pub fn stop(app: &str) {
    unlist(app);
    let _ = unsafe { folder().and_then(|f| f.DeleteTask(&BSTR::from(name(app, &user())), 0)) };
}

/// The user with the computer or domain in front.
fn user() -> String {
    unsafe {
        let (mut b, mut n) = ([0u16; 512], 512u32);
        if GetUserNameExW(NameSamCompatible, Some(PWSTR(b.as_mut_ptr())), &mut n) {
            return util::text(&b);
        }
    }
    let var = |k| std::env::var(k).unwrap_or_default();
    format!("{}\\{}", var("USERDOMAIN"), var("USERNAME"))
}
/// All users of a computer share the list of tasks.
fn name(app: &str, user: &str) -> String {
    format!("{app} for {}", user.rsplit('\\').next().unwrap_or(user))
}
fn definition(app: &str, user: &str, exe: &str, args: &str, dir: &str) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (user, exe, dir) = (safe(user), safe(exe), safe(dir));
    let args = if args.is_empty() { String::new() } else { format!("<Arguments>{}</Arguments>", safe(args)) };
    // Left to itself a task gets less of the processor and the disk than others, is not started on battery, and is ended after three days.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>{user}</Author><Description>Starts {app} when you sign in. Switch it off in the settings of {app}.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Me"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Me"><Exec><Command>{exe}</Command>{args}<WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn folder() -> Result<ITaskFolder> {
    unsafe {
        // Whatever it is already, it will do.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}
fn register(app: &str, exe: &str, args: &str, how: TASK_CREATION) -> Result<()> {
    let user = user();
    let xml = definition(app, &user, exe, args, &std::env::var("USERPROFILE").unwrap_or_default());
    let none = VARIANT::default();
    unsafe {
        let f = folder()?;
        // Asked only to look at it, Windows has no task to hand back, and says so without an error.
        match f.RegisterTask(&BSTR::from(name(app, &user)), &BSTR::from(xml), how.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) {
            Err(e) if e.code().is_err() => Err(e),
            _ => Ok(()),
        }
    }
}

fn on(app: &str) -> bool {
    unsafe { folder().and_then(|f| f.GetTask(&BSTR::from(name(app, &user())))).and_then(|t| t.Enabled()).is_ok_and(|e| e == VARIANT_TRUE) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_stays_what_it_is() {
        assert_eq!(name("Smooth", r"PC\ann"), "Smooth for ann");
        let d = definition("Smooth", r"PC\ann", r"C:\Q&A <1>\smooth.exe", "", r"C:\Users\ann");
        assert!(d.contains(r"<Command>C:\Q&amp;A &lt;1&gt;\smooth.exe</Command>"));
        assert_eq!(d.matches(r"<UserId>PC\ann</UserId>").count(), 2);
        assert!(!d.contains("Arguments"));
    }
    #[test]
    fn windows_understands_the_task() {
        // Only looked at, nothing is registered.
        let app = "Smooth test";
        register(app, r"C:\Q&A\smooth.exe", "", TASK_VALIDATE_ONLY).unwrap();
        register(app, r"C:\Q&A\smooth.exe", "--sign-in <&>", TASK_VALIDATE_ONLY).unwrap();
        assert!(!on(app));
        let bad = unsafe {
            folder().unwrap().RegisterTask(&BSTR::from(app), &BSTR::from("<Task/>"), TASK_VALIDATE_ONLY.0, &VARIANT::default(), &VARIANT::default(), TASK_LOGON_INTERACTIVE_TOKEN, &VARIANT::default())
        };
        assert!(bad.is_err_and(|e| e.code().is_err()));
    }
}
