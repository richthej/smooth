//! A file explorer in the look of Smooth.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod copy;
mod data;
mod disk;
mod ops;
mod pane;
mod pics;
mod recent;
mod shell;
mod view;
mod zip;

use smooth_kit::win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A copy with data of its own is for trying things out and stands beside the real one.
    let class = if std::env::var_os("SMOOTH_HOME").is_some() { "SmoothFilesTrial" } else { "SmoothFiles" };
    let render = args.first().is_some_and(|a| a == "--render");
    // Paths are meant from where the program was started.
    let args: Vec<String> = if render { args } else { args.iter().map(|a| if a.starts_with("--") { a.clone() } else { full(a) }).collect() };
    if !render && win::call(class, &args.join("\n")) {
        return;
    }
    if args.iter().any(|a| a == "--quit") {
        return;
    }
    let _queue = match win::start(class, pics::load, 6) {
        Ok(q) => q,
        Err(e) => {
            eprintln!("cannot start: {e}");
            std::process::exit(1);
        }
    };
    data::load();
    if render {
        view::render(&args[1..]);
        win::finish();
    }
    let v = app::places(&args);
    let mut paths: Vec<String> = v.into_iter().map(|p| p.0).collect();
    if paths.is_empty() {
        paths = data::keep(|k| if k.resume { k.tabs.clone() } else { vec![] });
    }
    app::Files::show(paths);
    if !win::windows().is_empty() {
        win::run();
    }
    win::finish();
}
fn full(a: &str) -> String {
    let p = std::path::Path::new(a);
    if a.is_empty() || a.contains(':') || a.starts_with(r"\\") || a.starts_with('%') || a.starts_with('~') {
        return a.into();
    }
    std::env::current_dir().map_or(a.into(), |d| d.join(p).to_string_lossy().into_owned())
}
