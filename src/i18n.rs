//! Zero-dependency lightweight UI localization (`System` / `Simplified Chinese` / `English`).
//!
//! Uses an atomic language flag so every UI frame checks the active language with zero locking
//! and zero heap allocation.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// Persisted user preference for interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiLanguage {
    /// Follow the operating system UI language (Chinese systems -> `ZhCn`, others -> `En`).
    #[default]
    System,
    /// Force Simplified Chinese.
    ZhCn,
    /// Force English.
    En,
}

impl UiLanguage {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => tr("跟随系统", "System"),
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }
}

/// Resolved runtime UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    En,
}

const LANG_ZH: u8 = 0;
const LANG_EN: u8 = 1;

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(LANG_ZH);

/// Updates the active UI language immediately.
pub fn set_language(pref: UiLanguage) {
    let resolved = match pref {
        UiLanguage::System => detect_system_lang(),
        UiLanguage::ZhCn => Lang::ZhCn,
        UiLanguage::En => Lang::En,
    };
    let val = match resolved {
        Lang::ZhCn => LANG_ZH,
        Lang::En => LANG_EN,
    };
    ACTIVE_LANG.store(val, Ordering::Release);
}

/// Returns the currently active resolved language.
#[inline]
pub fn current_lang() -> Lang {
    if ACTIVE_LANG.load(Ordering::Acquire) == LANG_EN {
        Lang::En
    } else {
        Lang::ZhCn
    }
}

/// Convenience helper returning `true` when English UI is active.
#[inline]
pub fn is_en() -> bool {
    ACTIVE_LANG.load(Ordering::Acquire) == LANG_EN
}

/// Selects the localized static string slice for the active UI language.
#[inline]
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        zh
    }
}

/// Detects the OS UI language (Chinese -> `ZhCn`, everything else -> `En`).
#[cfg(windows)]
pub fn detect_system_lang() -> Lang {
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: Win32 API takes no parameters and returns a LANGID scalar.
    let langid = unsafe { GetUserDefaultUILanguage() };
    let primary_lang = langid & 0x03FF;
    // LANG_CHINESE == 0x04
    if primary_lang == 0x04 {
        Lang::ZhCn
    } else {
        Lang::En
    }
}

/// Detects the OS UI language from POSIX locale environment variables.
#[cfg(not(windows))]
pub fn detect_system_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let low = val.trim().to_ascii_lowercase();
            if low.is_empty() || low == "c" || low == "posix" {
                continue;
            }
            if low.starts_with("zh") {
                return Lang::ZhCn;
            }
            return Lang::En;
        }
    }
    Lang::En
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_language_updates_tr() {
        set_language(UiLanguage::En);
        assert!(is_en());
        assert_eq!(current_lang(), Lang::En);
        assert_eq!(tr("播放", "Play"), "Play");

        set_language(UiLanguage::ZhCn);
        assert!(!is_en());
        assert_eq!(current_lang(), Lang::ZhCn);
        assert_eq!(tr("播放", "Play"), "播放");
    }
}
