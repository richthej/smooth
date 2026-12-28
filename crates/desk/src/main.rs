//! What lies on the desktop: widgets, and the pictures behind them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod calendar;
mod clock;
mod data;
mod engine;
mod host;
mod list;
mod papers;
mod widget;

use smooth_kit::win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A copy with data of its own is for trying things out and stands beside the real one.
    let class = if std::env::var_os("SMOOTH_HOME").is_some() { "SmoothDesktopTrial" } else { "SmoothDesktop" };
    let render = args.first().is_some_and(|a| a == "--render");
    if !render && win::call(class, &args.join("\n")) {
        return;
    }
    if args.iter().any(|a| a == "--quit") {
        return;
    }
    let _queue = match win::start(class, papers::thumbnail, 3) {
        Ok(q) => q,
        Err(e) => {
            eprintln!("cannot start: {e}");
            std::process::exit(1);
        }
    };
    data::load();
    if render {
        host::render(&args[1..]);
        win::finish();
    }
    if host::start(&args).is_ok() {
        win::run();
    }
    win::finish();
}
