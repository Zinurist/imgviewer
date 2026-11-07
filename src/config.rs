//! Optional keybinding config.
//!
//! Deliberately NOT in ~/.config or any XDG location: the file is looked for next
//! to the executable and in the current directory. It is never created
//! automatically — absent config means the built-in defaults, full stop.
//!
//! Format (one action per line, comma-separated keys, `#` comments):
//!
//! ```text
//! next              = Right
//! prev              = Left
//! trash             = Delete, x
//! fit               = f, 0
//! toggle_rendition  = a
//! toggle_prefer_arw = shift+a
//! hide_chrome       = Tab
//! open_folder       = o
//! quit              = Escape, q
//! ```

use std::path::{Path, PathBuf};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub const FILENAME: &str = "imgviewer.conf";

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Next,
    Prev,
    Trash,
    Fit,
    ToggleRendition,
    TogglePreferArw,
    HideChrome,
    OpenFolder,
    Quit,
}

impl Action {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "next" => Action::Next,
            "prev" => Action::Prev,
            "trash" => Action::Trash,
            "fit" => Action::Fit,
            "toggle_rendition" => Action::ToggleRendition,
            "toggle_prefer_arw" => Action::TogglePreferArw,
            "hide_chrome" => Action::HideChrome,
            "open_folder" => Action::OpenFolder,
            "quit" => Action::Quit,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum BindKey {
    Named(NamedKey),
    /// Stored lowercase; matching is case-insensitive so Caps Lock cannot change
    /// which action fires. Shift is matched explicitly via `shift` instead.
    Char(char),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bind {
    shift: bool,
    ctrl: bool,
    key: BindKey,
}

impl Bind {
    fn parse(spec: &str) -> Option<Self> {
        let mut shift = false;
        let mut ctrl = false;
        let mut rest = spec.trim();

        loop {
            let lower = rest.to_ascii_lowercase();
            if let Some(r) = lower.strip_prefix("shift+") {
                shift = true;
                rest = &rest[rest.len() - r.len()..];
            } else if let Some(r) = lower.strip_prefix("ctrl+") {
                ctrl = true;
                rest = &rest[rest.len() - r.len()..];
            } else {
                break;
            }
        }

        let key = match rest.to_ascii_lowercase().as_str() {
            "right" => BindKey::Named(NamedKey::ArrowRight),
            "left" => BindKey::Named(NamedKey::ArrowLeft),
            "up" => BindKey::Named(NamedKey::ArrowUp),
            "down" => BindKey::Named(NamedKey::ArrowDown),
            "delete" => BindKey::Named(NamedKey::Delete),
            "backspace" => BindKey::Named(NamedKey::Backspace),
            "tab" => BindKey::Named(NamedKey::Tab),
            "escape" | "esc" => BindKey::Named(NamedKey::Escape),
            "enter" | "return" => BindKey::Named(NamedKey::Enter),
            "space" => BindKey::Named(NamedKey::Space),
            "home" => BindKey::Named(NamedKey::Home),
            "end" => BindKey::Named(NamedKey::End),
            "pageup" => BindKey::Named(NamedKey::PageUp),
            "pagedown" => BindKey::Named(NamedKey::PageDown),
            other => {
                let mut it = other.chars();
                let c = it.next()?;
                if it.next().is_some() {
                    return None; // multi-char, unknown name
                }
                BindKey::Char(c)
            }
        };
        Some(Bind { shift, ctrl, key })
    }

    fn matches(&self, key: &Key, mods: ModifiersState) -> bool {
        if self.ctrl != mods.control_key() {
            return false;
        }
        match &self.key {
            BindKey::Named(n) => {
                // Shift is ignored for named keys unless explicitly required, so
                // Shift+Right still navigates.
                if self.shift && !mods.shift_key() {
                    return false;
                }
                matches!(key, Key::Named(k) if k == n)
            }
            BindKey::Char(c) => {
                if self.shift != mods.shift_key() {
                    return false;
                }
                key.to_text()
                    .and_then(|t| t.chars().next())
                    .map(|k| k.to_ascii_lowercase() == *c)
                    .unwrap_or(false)
            }
        }
    }
}

pub struct Keymap {
    binds: Vec<(Bind, Action)>,
    pub source: Option<PathBuf>,
}

impl Keymap {
    fn defaults() -> Vec<(Bind, Action)> {
        let b = |s: &str, a: Action| (Bind::parse(s).expect("valid default bind"), a);
        vec![
            b("Right", Action::Next),
            b("Left", Action::Prev),
            b("Delete", Action::Trash),
            b("x", Action::Trash),
            b("f", Action::Fit),
            b("0", Action::Fit),
            b("a", Action::ToggleRendition),
            b("shift+a", Action::TogglePreferArw),
            b("Tab", Action::HideChrome),
            b("o", Action::OpenFolder),
            b("Escape", Action::Quit),
            b("q", Action::Quit),
        ]
    }

    /// Look next to the executable, then in the current directory. Never creates
    /// anything. An explicit path (CLI or env) wins and is an error if unreadable,
    /// since the user clearly meant to use it.
    pub fn load(explicit: Option<&Path>) -> anyhow::Result<Self> {
        if let Some(p) = explicit {
            let text = std::fs::read_to_string(p)
                .map_err(|e| anyhow::anyhow!("reading config {}: {e}", p.display()))?;
            return Ok(Self::from_text(&text, Some(p.to_path_buf())));
        }

        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join(FILENAME));
        }
        candidates.push(PathBuf::from(FILENAME));

        for c in candidates {
            if let Ok(text) = std::fs::read_to_string(&c) {
                return Ok(Self::from_text(&text, Some(c)));
            }
        }
        Ok(Self {
            binds: Self::defaults(),
            source: None,
        })
    }

    /// Actions named in the file replace that action's default bindings; actions
    /// left unmentioned keep their defaults.
    fn from_text(text: &str, source: Option<PathBuf>) -> Self {
        let mut binds = Self::defaults();
        let mut overridden: Vec<Action> = Vec::new();

        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((lhs, rhs)) = line.split_once('=') else {
                eprintln!("config line {}: expected `action = key`", lineno + 1);
                continue;
            };
            let Some(action) = Action::parse(lhs.trim().to_ascii_lowercase().as_str()) else {
                eprintln!(
                    "config line {}: unknown action `{}`",
                    lineno + 1,
                    lhs.trim()
                );
                continue;
            };

            if !overridden.contains(&action) {
                binds.retain(|(_, a)| *a != action);
                overridden.push(action);
            }
            for spec in rhs.split(',') {
                let spec = spec.trim();
                if spec.is_empty() {
                    continue;
                }
                match Bind::parse(spec) {
                    Some(b) => binds.push((b, action)),
                    None => eprintln!("config line {}: unknown key `{spec}`", lineno + 1),
                }
            }
        }

        Self { binds, source }
    }

    pub fn action(&self, key: &Key, mods: ModifiersState) -> Option<Action> {
        self.binds
            .iter()
            .find(|(b, _)| b.matches(key, mods))
            .map(|(_, a)| *a)
    }
}
