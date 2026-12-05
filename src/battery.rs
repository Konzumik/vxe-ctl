//! Заряд мыши: откуда брать и когда о нём напоминать.
//!
//! Ядро (драйвер hid-kysona) само опрашивает донгл и отдаёт заряд в
//! `/sys/class/power_supply/kysona-*`. Если его нет — спрашиваем мышь напрямую через hidraw.

use std::fs;
use std::path::{Path, PathBuf};

use crate::hid::{Battery, Device};
use crate::i18n::t as t_;

/// Заряд по данным ядра, если драйвер есть и считает мышь на связи. Флаг связи у ядра запаздывает
/// (бывает 0, когда мышь уже отвечает), поэтому `None` — повод спросить мышь напрямую.
pub fn from_kernel() -> Option<Battery> {
    let dir = kernel_supply()?;
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string());
    if read("online").as_deref() != Some("1") {
        return None;
    }
    let level = read("capacity")?.parse::<u8>().ok()?.min(100);
    let status = read("status").unwrap_or_default();
    let millivolts = read("voltage_now").and_then(|v| v.parse::<u32>().ok()).map_or(0, |uv| (uv / 1000) as u16);
    Some(Battery { level, charging: status == "Charging" || status == "Full", millivolts })
}

pub fn kernel_present() -> bool {
    kernel_supply().is_some()
}

fn kernel_supply() -> Option<PathBuf> {
    fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("kysona-")))
}

/// Заряд из ядра, а без драйвера — напрямую у мыши. `None` — мышь недоступна.
pub fn read(device: Option<&Path>) -> Option<Battery> {
    if device.is_none() {
        if let Some(b) = from_kernel() {
            return Some(b);
        }
    }
    let mut dev = Device::open(device).ok()?;
    if !dev.online().ok()? {
        return None;
    }
    dev.battery().ok()
}

pub const LOW_THRESHOLDS: [u8; 4] = [50, 20, 10, 5];
/// Пороги снова срабатывают только после зарядки (или если заряд вдруг выше этого уровня).
/// Процент мышь считает по напряжению, и он гуляет: на проводе завышен, после отключения
/// падает обратно, в покое чуть отскакивает. Маленький запас давал повторы «5% → 20% → 5%».
const REARM_LEVEL: u8 = 90;

#[derive(Debug, PartialEq)]
pub struct Alert {
    pub title: String,
    pub body: &'static str,
    pub icon: &'static str,
    pub critical: bool,
}

/// Шлёт одно уведомление на каждый порог; порог снова «взводится» после зарядки выше него.
#[derive(Default)]
pub struct Watcher {
    notified_low: Vec<u8>,
    notified_full: Option<bool>, // None — ещё не было первого замера
}

impl Watcher {
    pub fn update(&mut self, level: u8, charging: bool) -> Option<Alert> {
        if charging || level >= REARM_LEVEL {
            self.notified_low.clear();
        }

        if self.notified_full.is_none() {
            // если при запуске мышь уже полная и не на зарядке — не спамим
            self.notified_full = Some(level >= 100 && !charging);
        }

        let crossed = LOW_THRESHOLDS.iter().copied().filter(|&t| level <= t && !self.notified_low.contains(&t)).min();
        if let (Some(t), false) = (crossed, charging) {
            let newly: Vec<u8> =
                LOW_THRESHOLDS.iter().copied().filter(|&x| level <= x && !self.notified_low.contains(&x)).collect();
            self.notified_low.extend(newly);
            let (body, icon) = match t {
                ..=10 => (t_("Almost empty — put it on the charger", "Батарея почти села — поставь на зарядку"), "battery-caution"),
                ..=20 => (t_("Battery low", "Низкий заряд батареи"), "battery-low"),
                _ => (t_("Half the charge is left", "Половина заряда"), "battery-good"),
            };
            return Some(Alert { title: tr!("Mouse: {level}%", "Мышь: {level}%"), body, icon, critical: t <= 10 });
        }

        if level >= 100 && self.notified_full == Some(false) {
            self.notified_full = Some(true);
            return Some(Alert {
                title: tr!("Mouse: {level}%", "Мышь: {level}%"),
                body: t_("Fully charged", "Полностью заряжена"),
                icon: "battery-full-charged",
                critical: false,
            });
        }
        if level < 95 {
            self.notified_full = Some(false);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discharge_charge_discharge() {
        let mut w = Watcher::default();
        let seq = [
            (15, false, Some(15)), (15, false, None), (14, false, None), (10, false, Some(10)),
            (9, false, None), (5, false, Some(5)), (4, false, None),
            (30, true, None), (60, true, None), (99, true, None), (100, true, Some(100)),
            (100, false, None), (52, false, None), (50, false, Some(50)), (49, false, None),
            (21, false, None), (20, false, Some(20)), (10, false, Some(10)),
        ];
        for (level, charging, expected) in seq {
            let alert = w.update(level, charging);
            let got = alert.map(|a| a.title.trim_start_matches("Mouse: ").trim_end_matches('%').parse::<u8>().unwrap());
            assert_eq!(got, expected, "level {level}, charging {charging}");
        }
    }

    #[test]
    fn no_full_alert_on_start_when_already_full() {
        assert_eq!(Watcher::default().update(100, false), None);
    }

    #[test]
    fn short_charge_rearms() {
        // подзарядка посреди игры: после отключения снова напоминаем
        let mut w = Watcher::default();
        assert!(w.update(5, false).is_some());
        assert!(w.update(30, true).is_none());
        assert!(w.update(20, false).is_some());
    }

    #[test]
    fn critical_only_for_10_and_5() {
        let mut w = Watcher::default();
        assert!(!w.update(20, false).unwrap().critical);
        assert!(w.update(10, false).unwrap().critical);
    }

    #[test]
    fn rebound_without_charging_does_not_repeat() {
        // заряд отскочил до 40 без зарядки — повторов быть не должно
        let mut w = Watcher::default();
        let alerts: Vec<bool> = [30, 20, 5, 40, 15, 5].iter().map(|&l| w.update(l, false).is_some()).collect();
        assert_eq!(alerts, [true, true, true, false, false, false]);
    }
}
