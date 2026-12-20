//! Basit iki dilli arayüz desteği (Türkçe / English).

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn set_english(v: bool) {
    ENGLISH.store(v, Ordering::Relaxed)
}

/// Sistem dili Türkçe değilse İngilizce kullanılır.
pub fn detect_english() -> bool {
    sys_locale::get_locale().map(|l| !l.to_lowercase().starts_with("tr")).unwrap_or(true)
}

/// Sabit metin: L("Türkçe", "English")
#[allow(non_snake_case)]
pub fn L(tr: &'static str, en: &'static str) -> &'static str {
    if english() {
        en
    } else {
        tr
    }
}

/// Biçimlendirilmiş metin: tr!("{n} kanal", "{n} channels")
#[macro_export]
macro_rules! tr {
    ($tr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::english() { format!($en $(, $arg)*) } else { format!($tr $(, $arg)*) }
    };
}
