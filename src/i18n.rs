//! Два языка: английский по умолчанию, русский — флагом `-ru` (или `--ru`).

use std::sync::atomic::{AtomicBool, Ordering};

static RU: AtomicBool = AtomicBool::new(false);

pub fn set_ru(on: bool) {
    RU.store(on, Ordering::Relaxed);
}

pub fn ru() -> bool {
    RU.load(Ordering::Relaxed)
}

/// Выбор готовой строки: `t("Battery", "Батарея")`.
pub fn t(en: &'static str, ru: &'static str) -> &'static str {
    if self::ru() { ru } else { en }
}

/// Как `format!`, но с двумя шаблонами: `tr!("DPI {i} → {v}", "DPI {i} → {v}")`.
#[macro_export]
macro_rules! tr {
    ($en:literal, $ru:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::ru() { format!($ru $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

/// `-ru` — не стандартный флаг для clap (у коротких флагов одна буква), поэтому
/// вынимаем его из аргументов сами, до разбора.
pub fn take_lang_flag(args: Vec<String>) -> (Vec<String>, bool) {
    let ru = args.iter().skip(1).any(|a| a == "-ru" || a == "--ru");
    (args.into_iter().filter(|a| a != "-ru" && a != "--ru").collect(), ru)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_is_removed() {
        let args = ["vxe-ctl", "-ru", "dpi", "800"].map(String::from).to_vec();
        let (rest, ru) = take_lang_flag(args);
        assert!(ru);
        assert_eq!(rest, ["vxe-ctl", "dpi", "800"]);
    }
}
