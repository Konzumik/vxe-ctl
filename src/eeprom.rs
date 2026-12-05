//! Настройки мыши в EEPROM: адреса, разбор, запись только изменённого.
//!
//! Схема — та же, что у веб-драйвера ATK (см. `ref/PROTOCOL.md`). Почти каждое поле хранится парой
//! (значение, 0x55 - значение); если пара не сходится, поле считается незаданным.
//!
//! Работаем с «образом» — копией нужных кусков EEPROM в памяти. Читаем его целиком (~0.1 с),
//! правим поля, а в мышь пишем только те блоки, где байты поменялись, теми же блоками, что и ATK.

use crate::buttons::Action;
use crate::hid::{self, Device};
use crate::i18n::t;

pub const IMAGE_LEN: usize = 448;

/// Что читаем: настройки (0..250) и области клавиш шести кнопок (по 20 байт из 32).
const READ_RANGES: [(u16, usize); 7] = [(0, 250), (256, 20), (288, 20), (320, 20), (352, 20), (384, 20), (416, 20)];

// адреса полей
const RATE: usize = 0;
const STAGES: usize = 2;
const ACTIVE: usize = 4;
const LOD: usize = 10;
const DPI: usize = 12;
const KEYS: usize = 96;
const DEBOUNCE: usize = 169;
const MOTION_SYNC: usize = 171;
const SLEEP: usize = 173;
const ANGLE_SNAP: usize = 175;
const RIPPLE: usize = 177;
const SENSOR_SLEEP_ON: usize = 181;
const SENSOR_SLEEP: usize = 183;
const SENSOR_MODE: usize = 185;
const ANGLE: usize = 189;
const ANGLE_ON: usize = 191;
const SHORTCUTS: usize = 256;

/// Блоки записи в том порядке, в каком их пишет веб-драйвер.
/// Области клавиш — раньше назначений кнопок: кнопка должна сразу ссылаться на готовые данные.
fn write_blocks() -> Vec<(usize, usize)> {
    let mut b = vec![(RATE, 10), (LOD, 2), (12, 8), (20, 8), (28, 8), (36, 8)];
    for i in 0..6 {
        b.push((SHORTCUTS + i * 32, 10));
        b.push((SHORTCUTS + i * 32 + 10, 10));
    }
    b.extend((0..6).map(|i| (KEYS + i * 4, 4)));
    b.extend([(DEBOUNCE, 10), (SENSOR_SLEEP_ON, 6), (ANGLE, 4)]);
    b
}

/// Частота опроса в Гц и её код.
pub const RATES: [(u32, u8); 7] = [(125, 8), (250, 4), (500, 2), (1000, 1), (2000, 16), (4000, 32), (8000, 64)];
pub const MAX_STAGES: u8 = 8;
pub const DPI_MIN: u32 = 50;
pub const DPI_MAX: u32 = 26000;
pub const DPI_STEP: u32 = 50;
pub const DEBOUNCE_MAX: u8 = 30;
pub const ANGLE_LIMIT: i8 = 30;
/// Высота отрыва: код → мм (порядок от низкой к высокой).
pub const LODS: [(u8, &str); 3] = [(3, "0.7"), (1, "1"), (2, "2")];
/// Режим сенсора: код → название (как в ATK). «MAX» есть не во всех прошивках, поэтому в окне его нет.
pub fn sensor_mode_name(code: u8) -> String {
    match code {
        0 => t("basic", "базовый").into(),
        1 => t("competitive", "киберспортивный").into(),
        2 => t("competitive MAX", "киберспортивный MAX").into(),
        3 => t("competitive MAX 13K", "киберспортивный MAX 13K").into(),
        _ => tr!("code {code}", "код {code}"),
    }
}
/// Через сколько секунд простоя мышь засыпает (в EEPROM хранится в десятках секунд).
pub const SLEEP_STEPS: [u16; 9] = [10, 30, 60, 120, 300, 600, 900, 1200, 1800];

#[derive(Clone)]
pub struct Image(pub [u8; IMAGE_LEN]);

impl Image {
    pub fn read(dev: &mut Device) -> hid::Result<Image> {
        let mut img = [0xffu8; IMAGE_LEN];
        for (addr, len) in READ_RANGES {
            let data = dev.read_eeprom(addr, len)?;
            img[addr as usize..addr as usize + len].copy_from_slice(&data);
        }
        Ok(Image(img))
    }

    fn pair(&self, at: usize) -> Option<u8> {
        let v = self.0[at];
        (self.0[at + 1] == hid::crc(&[v])).then_some(v)
    }

    fn set_pair(&mut self, at: usize, v: u8) {
        self.0[at] = v;
        self.0[at + 1] = hid::crc(&[v]);
    }

    /// Блоки, в которых `self` отличается от `old`: (адрес, байты).
    pub fn diff(&self, old: &Image) -> Vec<(u16, Vec<u8>)> {
        write_blocks()
            .into_iter()
            .filter(|&(a, n)| self.0[a..a + n] != old.0[a..a + n])
            .map(|(a, n)| (a as u16, self.0[a..a + n].to_vec()))
            .collect()
    }

    /// Пишет в мышь отличия от `old`. Возвращает, сколько блоков записано.
    pub fn write_diff(&self, old: &Image, dev: &mut Device) -> hid::Result<usize> {
        let blocks = self.diff(old);
        for (addr, data) in &blocks {
            dev.write_eeprom(*addr, data)?;
        }
        Ok(blocks.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dpi {
    pub x: u32,
    pub y: u32,
}

impl std::fmt::Display for Dpi {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.x == self.y { write!(f, "{}", self.x) } else { write!(f, "{}×{}", self.x, self.y) }
    }
}

/// Кодировка DPI сенсоров PixArt (как в ATK): шаг 50, старшие биты в байте ex.
pub fn decode_dpi(x: u8, y: u8, ex: u8) -> Dpi {
    let (x, y, ex) = (x as u32, y as u32, ex as u32);
    let mut xv = ((x | ((ex & 0x0C) >> 2) << 8) + 1) * 50;
    let mut yv = ((y | ((ex & 0xC0) >> 6) << 8) + 1) * 50;
    if ex & 0x01 != 0 {
        xv *= 2;
    }
    if ex & 0x10 != 0 {
        yv *= 2;
    }
    Dpi { x: xv, y: yv }
}

pub fn encode_dpi(d: Dpi) -> [u8; 3] {
    let (x, y) = (d.x / 50 - 1, d.y / 50 - 1);
    let ex = ((y >> 8) & 3) << 6 | ((x >> 8) & 3) << 2;
    [x as u8, y as u8, ex as u8]
}

/// Настройки в человеческом виде.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Код частоты (см. `RATES`); неизвестный код сохраняется как есть.
    pub rate: u8,
    pub stages: u8,
    /// Активная ступень, с нуля.
    pub active: u8,
    pub dpi: [Dpi; 8],
    pub lod: u8,
    pub debounce: u8,
    pub motion_sync: bool,
    pub angle_snap: bool,
    pub ripple: bool,
    pub sleep_s: u16,
    pub sensor_mode: u8,
    pub angle: i8,
    pub angle_on: bool,
    pub buttons: [Action; 6],
}

impl Settings {
    pub fn decode(img: &Image) -> Settings {
        let on = |at| img.pair(at).is_some_and(|v| v != 0);
        let dpi = std::array::from_fn(|i| {
            let at = DPI + i * 4;
            decode_dpi(img.0[at], img.0[at + 1], img.0[at + 2])
        });
        let buttons = std::array::from_fn(|i| {
            let at = KEYS + i * 4;
            let code: [u8; 3] = img.0[at..at + 3].try_into().unwrap();
            if hid::crc(&code) != img.0[at + 3] {
                return Action::default_for(i);
            }
            Action::decode(code, &img.0[SHORTCUTS + i * 32..SHORTCUTS + i * 32 + 20])
        });
        let stages = img.pair(STAGES).unwrap_or(1).clamp(1, MAX_STAGES);
        Settings {
            rate: img.pair(RATE).unwrap_or(1),
            stages,
            active: img.pair(ACTIVE).unwrap_or(0).min(stages - 1),
            dpi,
            lod: img.pair(LOD).unwrap_or(1),
            debounce: img.pair(DEBOUNCE).unwrap_or(4),
            motion_sync: on(MOTION_SYNC),
            angle_snap: on(ANGLE_SNAP),
            ripple: on(RIPPLE),
            sleep_s: img.pair(SLEEP).map_or(60, |v| v as u16 * 10),
            sensor_mode: img.pair(SENSOR_MODE).unwrap_or(0),
            angle: img.pair(ANGLE).map_or(0, |v| v as i8),
            angle_on: on(ANGLE_ON),
            buttons,
        }
    }

    /// Переносит в образ поля, которые отличаются от `base` (настроек, из которых образ получен).
    /// Нетронутые поля не трогаем вовсе — даже если в EEPROM там мусор.
    pub fn apply(&self, base: &Settings, img: &mut Image) {
        macro_rules! pair {
            ($field:ident, $at:expr, $val:expr) => {
                if self.$field != base.$field {
                    img.set_pair($at, $val);
                }
            };
        }
        pair!(rate, RATE, self.rate);
        pair!(stages, STAGES, self.stages);
        pair!(active, ACTIVE, self.active);
        pair!(lod, LOD, self.lod);
        pair!(debounce, DEBOUNCE, self.debounce);
        pair!(motion_sync, MOTION_SYNC, self.motion_sync as u8);
        pair!(angle_snap, ANGLE_SNAP, self.angle_snap as u8);
        pair!(ripple, RIPPLE, self.ripple as u8);
        pair!(sensor_mode, SENSOR_MODE, self.sensor_mode);
        pair!(angle, ANGLE, self.angle as u8);
        pair!(angle_on, ANGLE_ON, self.angle_on as u8);
        if self.sleep_s != base.sleep_s {
            // как в ATK: сон мыши и сон сенсора задаются вместе
            let tens = (self.sleep_s / 10).clamp(1, 255) as u8;
            img.set_pair(SLEEP, tens);
            img.set_pair(SENSOR_SLEEP_ON, 1);
            img.set_pair(SENSOR_SLEEP, tens);
        }
        for i in 0..8 {
            if self.dpi[i] != base.dpi[i] {
                let at = DPI + i * 4;
                let code = encode_dpi(self.dpi[i]);
                img.0[at..at + 3].copy_from_slice(&code);
                img.0[at + 3] = hid::crc(&code);
            }
        }
        for i in 0..6 {
            if self.buttons[i] != base.buttons[i] {
                if let Some(data) = self.buttons[i].shortcut_bytes() {
                    let at = SHORTCUTS + i * 32;
                    img.0[at..at + data.len()].copy_from_slice(&data);
                }
                let at = KEYS + i * 4;
                let code = self.buttons[i].code();
                img.0[at..at + 3].copy_from_slice(&code);
                img.0[at + 3] = hid::crc(&code);
            }
        }
    }

    pub fn rate_hz(&self) -> Option<u32> {
        RATES.iter().find(|r| r.1 == self.rate).map(|r| r.0)
    }

    pub fn lod_mm(&self) -> &'static str {
        LODS.iter().find(|l| l.0 == self.lod).map_or("?", |l| l.1)
    }

    pub fn sensor_mode_name(&self) -> String {
        sensor_mode_name(self.sensor_mode)
    }

    /// Проверки, которые не даёт обойти ни окно, ни команды.
    pub fn validate(&self) -> Result<(), String> {
        if !self.buttons.iter().any(Action::is_left_click) {
            return Err(t(
                "At least one button must stay a left click, or the mouse can't click at all",
                "Хоть одна кнопка должна остаться левым кликом — иначе мышью не покликать",
            )
            .into());
        }
        if !(1..=MAX_STAGES).contains(&self.stages) || self.active >= self.stages {
            return Err(t("The active stage is outside the stage count", "Активная ступень вне числа ступеней").into());
        }
        Ok(())
    }
}

/// Читает настройки, применяет `change`, проверяет и пишет только изменённое.
pub fn modify(dev: &mut Device, change: impl FnOnce(&mut Settings) -> Result<(), String>) -> hid::Result<Settings> {
    dev.require_online()?;
    let img = Image::read(dev)?;
    let base = Settings::decode(&img);
    let mut new = base.clone();
    change(&mut new).map_err(hid::Error::Invalid)?;
    new.validate().map_err(hid::Error::Invalid)?;
    let mut out = img.clone();
    new.apply(&base, &mut out);
    out.write_diff(&img, dev)?;
    Ok(new)
}

pub fn fmt_sleep(s: u16) -> String {
    let (m, sec) = (s / 60, s % 60);
    match s {
        0..60 => tr!("{s} s", "{s} с"),
        _ if sec == 0 => tr!("{m} min", "{m} мин"),
        _ => tr!("{m} min {sec} s", "{m} мин {sec} с"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buttons::{self, Click};

    fn real() -> Image {
        let mut img = [0xffu8; IMAGE_LEN];
        let dump = include_bytes!("testdata/r1-pro-max.bin");
        img[..250].copy_from_slice(&dump[..250]);
        Image(img)
    }

    #[test]
    fn decodes_real_dump() {
        let s = Settings::decode(&real());
        assert_eq!(s.rate_hz(), Some(1000));
        assert_eq!((s.stages, s.active), (2, 0));
        assert_eq!(s.dpi[0], Dpi { x: 400, y: 400 });
        assert_eq!(s.dpi[1], Dpi { x: 850, y: 850 });
        assert_eq!(s.lod_mm(), "1");
        assert_eq!(s.debounce, 1);
        assert!(s.motion_sync && s.angle_snap && s.ripple);
        assert_eq!(s.sleep_s, 60);
        assert_eq!(s.sensor_mode, 1);
        // угол сенсора в этой мыши ни разу не задавали — там 0xff, пара не сходится
        assert_eq!((s.angle, s.angle_on), (0, false));
        assert_eq!(s.buttons[5], Action::DpiCycle);
    }

    #[test]
    fn untouched_settings_write_nothing() {
        let img = real();
        let s = Settings::decode(&img);
        let mut out = img.clone();
        s.apply(&s, &mut out);
        assert!(out.diff(&img).is_empty());
    }

    #[test]
    fn changes_touch_only_their_blocks() {
        let img = real();
        let base = Settings::decode(&img);
        let mut s = base.clone();
        s.dpi[1] = Dpi { x: 1600, y: 1600 };
        s.sleep_s = 300;
        let mut out = img.clone();
        s.apply(&base, &mut out);
        let blocks: Vec<u16> = out.diff(&img).iter().map(|b| b.0).collect();
        assert_eq!(blocks, [12, 169, 181]);
        assert_eq!(Settings::decode(&out), s);
    }

    #[test]
    fn button_with_combo_writes_shortcut_first() {
        let img = real();
        let base = Settings::decode(&img);
        let mut s = base.clone();
        s.buttons[3] = buttons::parse("key:ctrl+c").unwrap();
        let mut out = img.clone();
        s.apply(&base, &mut out);
        let blocks: Vec<u16> = out.diff(&img).iter().map(|b| b.0).collect();
        assert_eq!(blocks, [352, 362, 108]);
        assert_eq!(Settings::decode(&out).buttons[3], s.buttons[3]);
    }

    #[test]
    fn left_click_is_protected() {
        let mut s = Settings::decode(&real());
        s.buttons[0] = Action::Click(Click::Back);
        assert!(s.validate().is_err());
        s.buttons[2] = Action::Click(Click::Left);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn dpi_roundtrip() {
        for v in (50..=26000).step_by(50) {
            let d = Dpi { x: v, y: 26050 - v };
            let [x, y, ex] = encode_dpi(d);
            assert_eq!(decode_dpi(x, y, ex), d);
        }
    }

    #[test]
    fn dpi_crc_matches_dump() {
        let img = real();
        for i in 0..8 {
            let at = DPI + i * 4;
            assert_eq!(hid::crc(&img.0[at..at + 3]), img.0[at + 3]);
        }
    }
}
