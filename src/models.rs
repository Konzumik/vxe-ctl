//! Модели мышей на донглах Compx: cid/mid → название. Таблица из веб-драйвера ATK V HUB 3.2.35.

pub struct Model {
    pub name: &'static str,
    pub sensor: &'static str,
}

const MODELS: &[((u8, u8), &str, &str)] = &[
    ((2, 1), "ATK Dragonfly F1 PRO", "PAW3395"),
    ((2, 2), "ATK Dragonfly F1 PRO", "PAW3395"),
    ((2, 3), "ATK Dragonfly F1 PRO MAX", "PAW3395"),
    ((2, 4), "ATK Dragonfly F1 PRO MAX", "PAW3395"),
    ((2, 5), "ATK Dragonfly F1 MOBA", "PAW3395"),
    ((2, 6), "ATK Dragonfly F1 MOBA", "PAW3395"),
    ((2, 7), "VXE R1 PRO", "PAW3395"),
    ((2, 8), "VXE R1 PRO", "PAW3395"),
    ((2, 11), "VXE R1", "PAW3395"),
    ((2, 12), "VXE R1", "PAW3395"),
    ((2, 19), "ATK Dragonfly F1S", "PAW3395"),
    ((2, 20), "ATK Dragonfly F1S", "PAW3395"),
    ((2, 27), "VXE R1 PRO MAX", "PAW3395"),
    ((2, 28), "VXE R1 PRO MAX", "PAW3395"),
    ((2, 29), "VXE R1SE", "PAW3395SE"),
    ((2, 30), "VXE R1SE", "PAW3395SE"),
    ((2, 31), "VXE R1SE+", "PAW3395SE"),
    ((2, 32), "VXE R1SE+", "PAW3395SE"),
    ((2, 33), "ATK Dragonfly F1 MOBA", "PAW3395"),
    ((2, 34), "VXE R1 PRO MAX", "PAW3395"),
    ((2, 48), "ATK Dragonfly F1 PRO MAX Elden", "PAW3395"),
    ((2, 52), "ATK Dragonfly F1 PRO MAX JOJO", "PAW3395"),
    ((2, 104), "ATK Dragonfly F1 PRO", "PAW3395"),
    ((2, 105), "ATK Dragonfly F1 PRO MAX", "PAW3395"),
    ((2, 106), "ATK Dragonfly F1 MOBA", "PAW3395"),
    ((2, 116), "VXE R1SE+", "PAW3395SE"),
];

pub fn lookup(cid: u8, mid: u8) -> Option<Model> {
    MODELS.iter().find(|m| m.0 == (cid, mid)).map(|m| Model { name: m.1, sensor: m.2 })
}

pub fn name(cid: u8, mid: u8) -> String {
    lookup(cid, mid).map_or(format!("Compx {cid}/{mid}"), |m| m.name.to_string())
}

/// Донгл 1K не тянет частоту выше 1000 Гц; 4K/8K видно по имени устройства.
pub fn dongle_max_rate(dongle_name: &str) -> u32 {
    let n = dongle_name.to_uppercase();
    if n.contains("8K") {
        8000
    } else if n.contains("4K") {
        4000
    } else {
        1000
    }
}
