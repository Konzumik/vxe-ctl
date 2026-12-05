//! Что делает кнопка мыши: кодировка Compx, названия, текстовая запись для команд.
//!
//! Назначение кнопки — 4 байта в EEPROM: класс, значение 1, значение 2, crc = 0x55 - сумма.
//! Клавиши и комбинации (класс 5) живут отдельно: по 32 байта на кнопку с адреса 256 —
//! счётчик действий, действия по 3 байта (флаги, значение 1, значение 2), crc.

use std::fmt;

use crate::i18n::t;

/// Название кнопки по порядку в EEPROM (адреса 96, 100, …).
pub fn button_name(i: usize) -> &'static str {
    match i {
        0 => t("Left", "Левая"),
        1 => t("Right", "Правая"),
        2 => t("Wheel", "Колесо"),
        3 => t("Back (side)", "Назад (боковая)"),
        4 => t("Forward (side)", "Вперёд (боковая)"),
        _ => t("Bottom", "Снизу"),
    }
}
/// Короткие имена для команд: `vxe-ctl button back key:f13`.
pub const BUTTON_IDS: [&str; 6] = ["left", "right", "middle", "back", "forward", "bottom"];

const CLASS_OFF: u8 = 0;
const CLASS_MOUSE: u8 = 1;
const CLASS_DPI: u8 = 2;
const CLASS_TILT: u8 = 3;
const CLASS_FIRE: u8 = 4;
const CLASS_SHORTCUT: u8 = 5;
const CLASS_MACRO: u8 = 6;
const CLASS_RATE: u8 = 7;
const CLASS_WHEEL: u8 = 11;

// флаги действия клавиатуры
const DOWN: u8 = 0x80;
const UP: u8 = 0x40;
const TYPE_MODIFIER: u8 = 0;
const TYPE_KEY: u8 = 1;
const TYPE_MEDIA: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left = 1,
    Right = 2,
    Middle = 4,
    Back = 8,
    Forward = 16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Код клавиши по таблице HID Usage (Keyboard page).
    Keyboard(u8),
    /// Мультимедиа, HID Consumer page.
    Media(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Off,
    Click(Click),
    DpiCycle,
    DpiUp,
    DpiDown,
    WheelUp,
    WheelDown,
    TiltLeft,
    TiltRight,
    RateCycle,
    /// Очередь кликов: интервал и количество, как задаёт веб-драйвер.
    Fire { interval: u8, count: u8 },
    /// Клавиша с модификаторами (битовая маска: 1 Ctrl, 2 Shift, 4 Alt, 8 Super; правые — << 4).
    Combo { mods: u8, key: Key },
    /// Последовательность, которую записал кто-то другой (например, ATK) и которую мы не разбираем.
    Keys(Vec<[u8; 3]>),
    Macro(u8),
    Unknown([u8; 3]),
}

impl Action {
    /// Заводское назначение кнопки.
    pub fn default_for(button: usize) -> Action {
        match button {
            0 => Action::Click(Click::Left),
            1 => Action::Click(Click::Right),
            2 => Action::Click(Click::Middle),
            3 => Action::Click(Click::Back),
            4 => Action::Click(Click::Forward),
            _ => Action::DpiCycle,
        }
    }

    /// 3 байта назначения без crc.
    pub fn code(&self) -> [u8; 3] {
        match *self {
            Action::Off => [CLASS_OFF, 0, 0],
            Action::Click(c) => [CLASS_MOUSE, c as u8, 0],
            Action::DpiCycle => [CLASS_DPI, 1, 0],
            Action::DpiUp => [CLASS_DPI, 2, 0],
            Action::DpiDown => [CLASS_DPI, 3, 0],
            Action::TiltLeft => [CLASS_TILT, 1, 0],
            Action::TiltRight => [CLASS_TILT, 2, 0],
            Action::Fire { interval, count } => [CLASS_FIRE, interval, count],
            Action::Combo { .. } | Action::Keys(_) => [CLASS_SHORTCUT, 0, 0],
            Action::Macro(n) => [CLASS_MACRO, n, 0],
            Action::RateCycle => [CLASS_RATE, 0, 0],
            Action::WheelUp => [CLASS_WHEEL, 1, 0],
            Action::WheelDown => [CLASS_WHEEL, 2, 0],
            Action::Unknown(c) => c,
        }
    }

    /// Разбирает назначение; `shortcut` — 20 байт области клавиш этой кнопки.
    pub fn decode(code: [u8; 3], shortcut: &[u8]) -> Action {
        match code {
            [CLASS_OFF, ..] => Action::Off,
            [CLASS_MOUSE, 1, _] => Action::Click(Click::Left),
            [CLASS_MOUSE, 2, _] => Action::Click(Click::Right),
            [CLASS_MOUSE, 4, _] => Action::Click(Click::Middle),
            [CLASS_MOUSE, 8, _] => Action::Click(Click::Back),
            [CLASS_MOUSE, 16, _] => Action::Click(Click::Forward),
            [CLASS_DPI, 1, _] => Action::DpiCycle,
            [CLASS_DPI, 2, _] => Action::DpiUp,
            [CLASS_DPI, 3, _] => Action::DpiDown,
            [CLASS_TILT, 1, _] => Action::TiltLeft,
            [CLASS_TILT, 2, _] => Action::TiltRight,
            [CLASS_FIRE, interval, count] => Action::Fire { interval, count },
            [CLASS_SHORTCUT, ..] => decode_shortcut(shortcut).unwrap_or(Action::Unknown(code)),
            [CLASS_MACRO, n, _] => Action::Macro(n),
            [CLASS_RATE, ..] => Action::RateCycle,
            [CLASS_WHEEL, 1, _] => Action::WheelUp,
            [CLASS_WHEEL, 2, _] => Action::WheelDown,
            _ => Action::Unknown(code),
        }
    }

    /// Данные области клавиш (до 20 байт), если действие — клавиатурное.
    pub fn shortcut_bytes(&self) -> Option<Vec<u8>> {
        let steps: Vec<[u8; 3]> = match self {
            Action::Combo { mods, key } => {
                let (kind, v1, v2) = match *key {
                    Key::Keyboard(u) => (TYPE_KEY, u, 0),
                    Key::Media(u) => (TYPE_MEDIA, (u & 0xff) as u8, (u >> 8) as u8),
                };
                let mut s = Vec::new();
                if *mods != 0 {
                    s.push([DOWN | TYPE_MODIFIER, *mods, 0]);
                }
                s.push([DOWN | kind, v1, v2]);
                s.push([UP | kind, v1, v2]);
                if *mods != 0 {
                    s.push([UP | TYPE_MODIFIER, *mods, 0]);
                }
                s
            }
            Action::Keys(steps) => steps.clone(),
            _ => return None,
        };
        let mut out = vec![steps.len() as u8];
        out.extend(steps.iter().flatten());
        out.push(crate::hid::crc(&out));
        Some(out)
    }

    /// Кнопка с этим действием даёт левый клик — без такой мышью не покликать.
    pub fn is_left_click(&self) -> bool {
        *self == Action::Click(Click::Left)
    }
}

fn decode_shortcut(data: &[u8]) -> Option<Action> {
    let count = *data.first()? as usize;
    if count == 0 || 1 + count * 3 + 1 > data.len() {
        return None;
    }
    let body = &data[..1 + count * 3];
    if crate::hid::crc(body) != data[1 + count * 3] {
        return None;
    }
    let steps: Vec<[u8; 3]> = body[1..].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let key_of = |s: [u8; 3]| match s[0] & 7 {
        TYPE_KEY => Some(Key::Keyboard(s[1])),
        TYPE_MEDIA => Some(Key::Media(s[1] as u16 | (s[2] as u16) << 8)),
        _ => None,
    };
    let combo = match steps.as_slice() {
        [d, u] if d[0] == DOWN | (d[0] & 7) && u[0] == UP | (d[0] & 7) && d[1..] == u[1..] => {
            key_of(*d).map(|key| Action::Combo { mods: 0, key })
        }
        [md, d, u, mu]
            if md[0] == DOWN && mu[0] == UP && md[1] == mu[1] && d[0] & DOWN != 0 && u[0] & UP != 0 && d[1..] == u[1..] =>
        {
            key_of(*d).map(|key| Action::Combo { mods: md[1], key })
        }
        _ => None,
    };
    Some(combo.unwrap_or(Action::Keys(steps)))
}

// --- названия ---------------------------------------------------------------------

const KEY_NAMES: &[(u8, &str)] = &[
    (0x28, "Enter"), (0x29, "Esc"), (0x2a, "Backspace"), (0x2b, "Tab"), (0x2c, "Space"),
    (0x2d, "-"), (0x2e, "="), (0x2f, "["), (0x30, "]"), (0x31, "\\"), (0x33, ";"), (0x34, "'"),
    (0x35, "`"), (0x36, ","), (0x37, "."), (0x38, "/"), (0x39, "CapsLock"),
    (0x46, "PrintScreen"), (0x47, "ScrollLock"), (0x48, "Pause"), (0x49, "Insert"), (0x4a, "Home"),
    (0x4b, "PageUp"), (0x4c, "Delete"), (0x4d, "End"), (0x4e, "PageDown"), (0x4f, "Right"),
    (0x50, "Left"), (0x51, "Down"), (0x52, "Up"), (0x65, "Menu"),
];

/// Мультимедиа: код, имя для команд, подписи en/ru.
pub const MEDIA: &[(u16, &str, &str, &str)] = &[
    (0xcd, "play", "play / pause", "пауза / play"),
    (0xb5, "next", "next track", "следующий трек"),
    (0xb6, "prev", "previous track", "предыдущий трек"),
    (0xb7, "stop", "stop", "стоп"),
    (0xe2, "mute", "mute", "без звука"),
    (0xe9, "vol+", "volume up", "громкость +"),
    (0xea, "vol-", "volume down", "громкость −"),
];

pub fn media_name(code: u16) -> String {
    MEDIA.iter().find(|m| m.0 == code).map_or(format!("media 0x{code:x}"), |m| t(m.2, m.3).to_string())
}

const MODS: [(u8, &str); 8] = [
    (1, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Super"),
    (16, "RCtrl"), (32, "RShift"), (64, "RAlt"), (128, "RSuper"),
];

pub fn key_name(usage: u8) -> String {
    match usage {
        0x04..=0x1d => ((b'A' + usage - 0x04) as char).to_string(),
        0x1e..=0x26 => ((b'1' + usage - 0x1e) as char).to_string(),
        0x27 => "0".into(),
        0x3a..=0x45 => format!("F{}", usage - 0x3a + 1),
        0x68..=0x73 => format!("F{}", usage - 0x68 + 13),
        _ => KEY_NAMES.iter().find(|(u, _)| *u == usage).map_or(format!("key 0x{usage:02x}"), |(_, n)| n.to_string()),
    }
}

/// Имя клавиши (как пишет `key_name`, без учёта регистра) → код HID.
pub fn key_by_name(name: &str) -> Option<u8> {
    let lower = name.to_lowercase();
    (0u8..=0xe7).find(|&u| key_name(u).to_lowercase() == lower && !key_name(u).starts_with("key 0x")).or(
        match lower.as_str() {
            "space" | "пробел" => Some(0x2c),
            "esc" | "escape" => Some(0x29),
            "del" => Some(0x4c),
            "ins" => Some(0x49),
            "pgup" => Some(0x4b),
            "pgdn" => Some(0x4e),
            _ => None,
        },
    )
}

fn mods_name(mods: u8) -> String {
    MODS.iter().filter(|(bit, _)| mods & bit != 0).map(|(_, n)| format!("{n}+")).collect()
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let s = match self {
            Action::Off => t("disabled", "выключена").to_string(),
            Action::Click(Click::Left) => t("left click", "левый клик").into(),
            Action::Click(Click::Right) => t("right click", "правый клик").into(),
            Action::Click(Click::Middle) => t("middle click", "средний клик").into(),
            Action::Click(Click::Back) => t("back", "назад").into(),
            Action::Click(Click::Forward) => t("forward", "вперёд").into(),
            Action::DpiCycle => t("DPI cycle", "DPI по кругу").into(),
            Action::DpiUp => "DPI +".into(),
            Action::DpiDown => "DPI −".into(),
            Action::WheelUp => t("scroll up", "колесо вверх").into(),
            Action::WheelDown => t("scroll down", "колесо вниз").into(),
            Action::TiltLeft => t("scroll left", "прокрутка влево").into(),
            Action::TiltRight => t("scroll right", "прокрутка вправо").into(),
            Action::RateCycle => t("polling rate cycle", "частота опроса по кругу").into(),
            Action::Fire { interval, count } => tr!("burst {count}× every {interval}", "очередь {count}× через {interval}"),
            Action::Combo { mods, key: Key::Keyboard(u) } => format!("{}{}", mods_name(*mods), key_name(*u)),
            Action::Combo { mods, key: Key::Media(u) } => format!("{}{}", mods_name(*mods), media_name(*u)),
            Action::Keys(steps) => tr!("key sequence, {} steps", "комбинация из {} шагов", steps.len()),
            Action::Macro(n) => tr!("macro M{}", "макрос M{}", n + 1),
            Action::Unknown([c, a, b]) => tr!("unknown ({c} {a} {b})", "неизвестно ({c} {a} {b})"),
        };
        f.write_str(&s)
    }
}

// --- текстовая запись для команд -----------------------------------------------------

/// Варианты, которые понимает `parse` (кроме `key:` и `media:`).
pub const SIMPLE: &[(&str, Action)] = &[
    ("left", Action::Click(Click::Left)),
    ("right", Action::Click(Click::Right)),
    ("middle", Action::Click(Click::Middle)),
    ("back", Action::Click(Click::Back)),
    ("forward", Action::Click(Click::Forward)),
    ("dpi", Action::DpiCycle),
    ("dpi+", Action::DpiUp),
    ("dpi-", Action::DpiDown),
    ("wheel-up", Action::WheelUp),
    ("wheel-down", Action::WheelDown),
    ("tilt-left", Action::TiltLeft),
    ("tilt-right", Action::TiltRight),
    ("rate", Action::RateCycle),
    ("off", Action::Off),
];

/// `left`, `dpi+`, `key:ctrl+shift+f13`, `media:play`, `fire:10:3`.
pub fn parse(spec: &str) -> Result<Action, String> {
    let s = spec.trim().to_lowercase();
    if let Some((_, a)) = SIMPLE.iter().find(|(name, _)| *name == s) {
        return Ok(a.clone());
    }
    if let Some(rest) = s.strip_prefix("media:") {
        let (_, rest) = split_mods(rest)?;
        return MEDIA
            .iter()
            .find(|m| m.1 == rest)
            .map(|m| Action::Combo { mods: 0, key: Key::Media(m.0) })
            .ok_or_else(|| tr!("media keys: {}", "медиа-клавиши: {}", MEDIA.iter().map(|m| m.1).collect::<Vec<_>>().join(", ")));
    }
    if let Some(rest) = s.strip_prefix("key:") {
        let (mods, key) = split_mods(rest)?;
        let usage = key_by_name(key).ok_or_else(|| tr!("unknown key \"{key}\"", "не знаю клавишу «{key}»"))?;
        return Ok(Action::Combo { mods, key: Key::Keyboard(usage) });
    }
    if let Some(rest) = s.strip_prefix("fire:") {
        let mut it = rest.split(':').map(str::parse::<u8>);
        if let (Some(Ok(interval)), Some(Ok(count)), None) = (it.next(), it.next(), it.next()) {
            return Ok(Action::Fire { interval, count });
        }
        return Err(t("a burst is written as fire:<interval>:<clicks>", "очередь задаётся как fire:<интервал>:<кликов>").into());
    }
    let simple = SIMPLE.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ");
    let media = MEDIA.iter().map(|m| m.1).collect::<Vec<_>>().join("|");
    Err(tr!(
        "can't parse \"{spec}\". Options: {simple}, key:<key> (key:ctrl+c), media:<{media}>, fire:<interval>:<clicks>",
        "не понимаю «{spec}». Варианты: {simple}, key:<клавиша> (key:ctrl+c), media:<{media}>, fire:<интервал>:<кликов>"
    ))
}

fn split_mods(s: &str) -> Result<(u8, &str), String> {
    let parts: Vec<&str> = s.split('+').collect();
    let (key, mods) = parts.split_last().ok_or(t("empty key", "пустая клавиша"))?;
    let mut mask = 0;
    for m in mods {
        let bit = match *m {
            "ctrl" | "control" => 1,
            "shift" => 2,
            "alt" => 4,
            "super" | "win" | "meta" => 8,
            "rctrl" => 16,
            "rshift" => 32,
            "ralt" | "altgr" => 64,
            "rsuper" => 128,
            other => return Err(tr!("unknown modifier \"{other}\"", "не знаю модификатор «{other}»")),
        };
        mask |= bit;
    }
    Ok((mask, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_factory_layout() {
        let img = include_bytes!("testdata/r1-pro-max.bin");
        let got: Vec<Action> =
            (0..6).map(|i| Action::decode(img[96 + i * 4..99 + i * 4].try_into().unwrap(), &[])).collect();
        let want: Vec<Action> = (0..6).map(Action::default_for).collect();
        assert_eq!(got, want);
        // crc из EEPROM совпадает с нашим
        for i in 0..6 {
            assert_eq!(crate::hid::crc(&img[96 + i * 4..99 + i * 4]), img[99 + i * 4]);
        }
    }

    #[test]
    fn combo_roundtrip() {
        for spec in ["key:ctrl+shift+f13", "key:a", "media:play", "key:alt+tab"] {
            let a = parse(spec).unwrap();
            let bytes = a.shortcut_bytes().unwrap();
            assert!(bytes.len() <= 20);
            assert_eq!(Action::decode(a.code(), &bytes), a, "{spec}");
        }
    }

    #[test]
    fn combo_layout() {
        // Ctrl+C: Ctrl вниз, C вниз, C вверх, Ctrl вверх
        let a = parse("key:ctrl+c").unwrap();
        let b = a.shortcut_bytes().unwrap();
        assert_eq!(&b[..13], &[4, 0x80, 1, 0, 0x81, 0x06, 0, 0x41, 0x06, 0, 0x40, 1, 0]);
        assert_eq!(b[13], crate::hid::crc(&b[..13]));
    }

    #[test]
    fn names_roundtrip() {
        for u in [0x04, 0x1d, 0x1e, 0x27, 0x3a, 0x45, 0x68, 0x73, 0x2c, 0x4f] {
            assert_eq!(key_by_name(&key_name(u)), Some(u), "{u:#x}");
        }
        assert!(parse("key:hyper+a").is_err());
        assert_eq!(parse("fire:10:3"), Ok(Action::Fire { interval: 10, count: 3 }));
    }
}
