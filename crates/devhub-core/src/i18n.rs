//! Language of the text the core writes for people (errors shown in the UI, Telegram messages,
//! tray and notifications). English by default; Thai when the user picks it (`/settings`
//! `language`). One app-wide value, set at start from the DB and on every change.
//!
//! Write both texts side by side: `t("Not found", "ไม่พบ")`, or with values
//! `tr!("{n} files", "{n} ไฟล์")` (same arguments as `format!`).

use std::sync::atomic::{AtomicBool, Ordering};

static THAI: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Th,
}

impl Lang {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "en" => Some(Self::En),
            "th" => Some(Self::Th),
            _ => None,
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Th => "th",
        }
    }
}

pub fn set(l: Lang) {
    THAI.store(l == Lang::Th, Ordering::Relaxed);
}

pub fn get() -> Lang {
    if is_th() {
        Lang::Th
    } else {
        Lang::En
    }
}

pub fn is_th() -> bool {
    THAI.load(Ordering::Relaxed)
}

/// The text in the current language.
pub fn t(en: &'static str, th: &'static str) -> &'static str {
    if is_th() {
        th
    } else {
        en
    }
}

/// `format!` in the current language: `tr!("{n} files", "{n} ไฟล์")`.
#[macro_export]
macro_rules! tr {
    ($en:literal, $th:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_th() { format!($th $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}
