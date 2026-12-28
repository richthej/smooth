//! Colours, typeface and movement, taken from the settings of Smooth and of Windows.
use serde::{Deserialize, Serialize};
use smooth_compose::Gfx;
use smooth_core::color::{self, Color, Palette};
use smooth_core::config::{Clock, Config, Glass, MotionSpeed, MotionStyle, Theme};
use smooth_core::store;
use smooth_motion::{Motion, Speed, Style};
use smooth_platform::{util, wallpaper};
use std::path::PathBuf;
use std::time::SystemTime;

pub struct Look {
    pub cfg: Config,
    /// For what lies on the desktop, as clear as the bar.
    pub pal: Palette,
    /// For windows with a lot to read in them.
    pub page: Palette,
    pub motion: Motion,
    /// Blur what is behind; otherwise a plain colour.
    pub live: bool,
    pub h24: bool,
    pub monday: bool,
    stamp: Option<SystemTime>,
}

/// The colour found in the desktop picture, kept because finding it means decoding the picture.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    of: String,
    accent: String,
}
fn kept() -> PathBuf {
    util::data_dir().join("accent.json")
}
pub fn settings() -> PathBuf {
    util::data_dir().join("config.toml")
}
fn stamp() -> Option<SystemTime> {
    std::fs::metadata(settings()).and_then(|m| m.modified()).ok()
}

/// The accent for the current desktop picture. Slow when the picture is new.
pub fn find_accent() -> Option<Color> {
    let p = wallpaper::current(0, 0);
    let of = match &p {
        wallpaper::Picture::File(f) => {
            let at = std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            format!("{f}|{at}")
        }
        wallpaper::Picture::Colour(r, g, b) => format!("{r},{g},{b}"),
    };
    let old: Kept = store::load(&kept());
    if old.of == of {
        return Color::parse(&old.accent);
    }
    let found = color::accent(&wallpaper::pixels(&p, 320, 180).rgba());
    let _ = store::save(&kept(), &Kept { of, accent: found.map(|c| c.hex()).unwrap_or_default() });
    found
}
fn last_accent() -> Option<Color> {
    Color::parse(&store::load::<Kept>(&kept()).accent)
}

impl Look {
    /// `accent`: what `find_accent` said, if it has been asked.
    pub fn read(gfx: Option<&Gfx>, accent: Option<Color>) -> Look {
        let stamp = stamp();
        // Only read: the file belongs to Smooth.
        let cfg = std::fs::read_to_string(settings()).map(|t| Config::parse(&t)).unwrap_or_default();
        let sys = util::system_look();
        smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, sys.language));
        if let Some(g) = gfx {
            g.shared.set_family(&g.shared.typeface(&cfg.look.font).unwrap_or_default());
            g.shared.set_locale(smooth_core::i18n::tag());
        }
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let chosen = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| color::readable(color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = chosen.or(accent).or_else(last_accent).unwrap_or(color::rgb(0x8ab4f8));
        let motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        let live = sys.transparency && cfg.look.glass != Glass::Solid;
        Look {
            pal: Palette::new(dark, accent, cfg.look.tint),
            page: Palette::new(dark, accent, cfg.look.tint.max(0.86)),
            motion,
            live,
            h24: match cfg.general.clock {
                Clock::H24 => true,
                Clock::H12 => false,
                _ => sys.h24,
            },
            monday: cfg.general.week_starts_monday,
            stamp,
            cfg,
        }
    }
    /// Were the settings written since?
    pub fn stale(&self) -> bool {
        self.stamp != stamp()
    }
}
