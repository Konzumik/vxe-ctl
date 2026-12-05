#[macro_use]
mod i18n;
mod battery;
mod buttons;
mod eeprom;
mod hid;
mod models;
mod term;
mod tui;

use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use clap::{Parser, Subcommand};

use eeprom::{DPI_MAX, DPI_MIN, DPI_STEP, Dpi, Image, Settings};
use hid::{Device, Error, Result};
use i18n::t;

/// Размер полного дампа EEPROM: всё, что использует веб-драйвер (до адреса 6992 + запас).
const BACKUP_LEN: usize = 7040;

#[derive(Parser)]
#[command(
    name = "vxe-ctl",
    version,
    about = "Configure VXE / ATK mice (Compx dongles) on Linux. Add -ru for Russian."
)]
struct Cli {
    /// hidraw path (found automatically by default)
    #[arg(long, global = true)]
    device: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Interactive settings window (default in a terminal)
    Ui,
    /// Print current settings and exit
    Info,
    /// DPI of the active stage, or of stage -s
    Dpi {
        #[arg(value_parser = parse_dpi)]
        value: u32,
        /// Stage number (1-8)
        #[arg(short, long, value_parser = clap::value_parser!(u8).range(1..=eeprom::MAX_STAGES as i64))]
        stage: Option<u8>,
        /// Separate DPI for the Y axis
        #[arg(short, value_parser = parse_dpi)]
        y: Option<u32>,
    },
    /// How many DPI stages the DPI button cycles through
    Stages {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=eeprom::MAX_STAGES as i64))]
        count: u8,
    },
    /// Make a stage active
    Select { stage: u8 },
    /// Polling rate, Hz
    Rate {
        #[arg(value_parser = parse_rate)]
        hz: u32,
    },
    /// Button debounce, ms
    Debounce {
        #[arg(value_parser = clap::value_parser!(u8).range(0..=eeprom::DEBOUNCE_MAX as i64))]
        ms: u8,
    },
    /// Lift-off distance, mm: 0.7, 1 or 2
    Lod {
        #[arg(value_parser = parse_lod)]
        mm: u8,
    },
    /// Sensor mode: basic, competitive or max (max needs newer firmware)
    Mode {
        #[arg(value_parser = parse_mode)]
        mode: u8,
    },
    /// Sleep after this much idle time: 30, 90s, 5m…
    Sleep {
        #[arg(value_parser = parse_sleep)]
        time: u16,
    },
    /// Sensor angle in degrees (-30…30) or off
    Angle {
        #[arg(value_parser = parse_angle, allow_hyphen_values = true)]
        degrees: AngleArg,
    },
    /// Motion sync: on/off
    MotionSync {
        #[arg(value_parser = parse_switch)]
        state: bool,
    },
    /// Angle snap (straightens lines): on/off
    AngleSnap {
        #[arg(value_parser = parse_switch)]
        state: bool,
    },
    /// Ripple control: on/off
    Ripple {
        #[arg(value_parser = parse_switch)]
        state: bool,
    },
    /// Remap a button: `button back key:ctrl+c`; without arguments lists the buttons
    Button {
        /// left, right, middle, back, forward, bottom
        button: Option<String>,
        /// left, dpi+, wheel-up, key:f13, media:play, default …
        action: Option<String>,
    },
    /// Save the whole mouse memory (EEPROM) to a file
    Backup { file: Option<PathBuf> },
    /// Write settings back from a backup file
    Restore { file: PathBuf },
    /// Watch the battery and send notifications
    Watch {
        /// Poll period, s
        #[arg(short, long, default_value_t = 60)]
        interval: u64,
        /// Send a test notification and exit
        #[arg(long)]
        test: bool,
    },
}

// --- разбор аргументов ------------------------------------------------------------

pub fn parse_dpi(s: &str) -> std::result::Result<u32, String> {
    let v: u32 = s.parse().map_err(|_| tr!("\"{s}\" is not a number", "«{s}» — не число"))?;
    if (DPI_MIN..=DPI_MAX).contains(&v) && v % DPI_STEP == 0 {
        Ok(v)
    } else {
        Err(tr!(
            "DPI must be {DPI_MIN}…{DPI_MAX} in steps of {DPI_STEP}",
            "DPI должен быть от {DPI_MIN} до {DPI_MAX} с шагом {DPI_STEP}"
        ))
    }
}

fn parse_rate(s: &str) -> std::result::Result<u32, String> {
    let allowed = eeprom::RATES.iter().map(|r| r.0.to_string()).collect::<Vec<_>>().join(", ");
    match s.parse::<u32>() {
        Ok(hz) if eeprom::RATES.iter().any(|r| r.0 == hz) => Ok(hz),
        _ => Err(tr!("allowed: {allowed}", "допустимо: {allowed}")),
    }
}

fn parse_switch(s: &str) -> std::result::Result<bool, String> {
    match s.to_lowercase().as_str() {
        "on" | "1" | "yes" | "вкл" => Ok(true),
        "off" | "0" | "no" | "выкл" => Ok(false),
        _ => Err(t("expected on or off", "ожидается on или off").into()),
    }
}

fn parse_lod(s: &str) -> std::result::Result<u8, String> {
    let s = s.trim_end_matches("mm").replace(',', ".");
    eeprom::LODS.iter().find(|l| l.1 == s || (s == "1.0" && l.1 == "1") || (s == "2.0" && l.1 == "2")).map(|l| l.0).ok_or_else(
        || t("allowed: 0.7, 1, 2", "допустимо: 0.7, 1, 2").into(),
    )
}

fn parse_mode(s: &str) -> std::result::Result<u8, String> {
    match s.to_lowercase().as_str() {
        "basic" | "base" | "0" => Ok(0),
        "competitive" | "1" => Ok(1),
        "max" | "2" => Ok(2),
        _ => Err(t("allowed: basic, competitive, max", "допустимо: basic, competitive, max").into()),
    }
}

fn parse_sleep(s: &str) -> std::result::Result<u16, String> {
    let err = || t("examples: 30, 90s, 5m (from 10 s to 42 min)", "например: 30, 90s, 5m (от 10 с до 42 мин)").to_string();
    let (num, mult) = match s.strip_suffix('m') {
        Some(n) => (n, 60),
        None => (s.trim_end_matches('s'), 1),
    };
    let secs = num.parse::<u32>().map_err(|_| err())? * mult;
    if (10..=2550).contains(&secs) { Ok(secs as u16) } else { Err(err()) }
}

/// Угол сенсора или «выключить».
#[derive(Clone)]
struct AngleArg(Option<i8>);

fn parse_angle(s: &str) -> std::result::Result<AngleArg, String> {
    let lim = eeprom::ANGLE_LIMIT;
    if matches!(s, "off" | "выкл") {
        return Ok(AngleArg(None));
    }
    match s.parse::<i8>() {
        Ok(v) if (-lim..=lim).contains(&v) => Ok(AngleArg(Some(v))),
        _ => Err(tr!("from -{lim} to {lim}, or off", "от -{lim} до {lim} или off")),
    }
}

// --- команды -----------------------------------------------------------------------

fn ok(msg: impl std::fmt::Display) {
    if term::color_enabled() {
        println!("\x1b[32m✓\x1b[0m {msg}");
    } else {
        println!("✓ {msg}");
    }
}

fn cmd_info(dev: &mut Device) -> Result<()> {
    dev.require_online()?;
    let info = dev.info()?;
    let s = Settings::decode(&Image::read(dev)?);
    let bat = battery::from_kernel().or_else(|| dev.battery().ok());
    if std::io::stdout().is_terminal() {
        let width = ratatui::crossterm::terminal::size().map_or(80, |(w, _)| w);
        let buf = tui::render_card(&s, &info, bat.as_ref(), width);
        println!("{}", term::buffer_to_ansi(&buf, term::color_enabled()));
        return Ok(());
    }
    // в пайп — простые строки «ключ: значение»
    println!("model: {}", models::name(info.cid, info.mid));
    if let Some(b) = bat {
        println!("battery: {}%{}", b.level, if b.charging { " charging" } else { "" });
    }
    println!("rate: {}", s.rate_hz().unwrap_or(0));
    println!("stages: {}", s.stages);
    println!("active: {}", s.active + 1);
    for (i, d) in s.dpi[..s.stages as usize].iter().enumerate() {
        println!("dpi{}: {d}", i + 1);
    }
    println!("mode: {}", s.sensor_mode);
    println!("lod: {}", s.lod_mm());
    println!("sleep: {}", s.sleep_s);
    println!("debounce: {}", s.debounce);
    println!("motion-sync: {}", s.motion_sync as u8);
    println!("angle-snap: {}", s.angle_snap as u8);
    println!("ripple: {}", s.ripple as u8);
    println!("angle: {}", if s.angle_on { s.angle.to_string() } else { "off".into() });
    for (i, id) in buttons::BUTTON_IDS.iter().enumerate() {
        println!("button-{id}: {}", s.buttons[i]);
    }
    Ok(())
}

/// Меняет настройки и печатает, что получилось.
fn set(dev: &mut Device, change: impl FnOnce(&mut Settings) -> std::result::Result<String, String>) -> Result<()> {
    let mut msg = String::new();
    eeprom::modify(dev, |s| {
        msg = change(s)?;
        Ok(())
    })?;
    ok(msg);
    Ok(())
}

fn cmd_button(dev: &mut Device, button: Option<String>, action: Option<String>) -> Result<()> {
    let Some(button) = button else {
        dev.require_online()?;
        let s = Settings::decode(&Image::read(dev)?);
        for (i, id) in buttons::BUTTON_IDS.iter().enumerate() {
            println!("{id:<8} {:<18} {}", buttons::button_name(i), s.buttons[i]);
        }
        return Ok(());
    };
    let i = buttons::BUTTON_IDS.iter().position(|b| *b == button.to_lowercase()).ok_or_else(|| {
        Error::Invalid(tr!(
            "no button \"{button}\". Buttons: {}",
            "нет кнопки «{button}». Кнопки: {}",
            buttons::BUTTON_IDS.join(", ")
        ))
    })?;
    let spec = action.ok_or_else(|| Error::Invalid(t("what should the button do? e.g. dpi+ or key:f13", "что назначить? например dpi+ или key:f13").into()))?;
    let action = if spec == "default" {
        buttons::Action::default_for(i)
    } else {
        buttons::parse(&spec).map_err(Error::Invalid)?
    };
    set(dev, |s| {
        s.buttons[i] = action;
        Ok(format!("{} → {}", buttons::button_name(i), s.buttons[i]))
    })
}

fn local_stamp() -> String {
    // SAFETY: localtime_r пишет только в переданную структуру.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn cmd_backup(dev: &mut Device, file: Option<PathBuf>) -> Result<()> {
    dev.require_online()?;
    let info = dev.info()?;
    let data = dev.read_eeprom(0, BACKUP_LEN)?;
    let file = file.unwrap_or_else(|| PathBuf::from(format!("vxe-{}-{}-{}.bin", info.cid, info.mid, local_stamp())));
    fs::write(&file, &data)?;
    ok(tr!("Saved {} bytes of mouse memory to {}", "Сохранил {} байт памяти мыши в {}", data.len(), file.display()));
    Ok(())
}

fn cmd_restore(dev: &mut Device, file: &Path) -> Result<()> {
    let data = fs::read(file)?;
    if data.len() < eeprom::IMAGE_LEN {
        return Err(Error::Invalid(tr!(
            "{} is too short for a backup ({} bytes)",
            "{} слишком короткий для бэкапа ({} байт)",
            file.display(),
            data.len()
        )));
    }
    dev.require_online()?;
    let current = Image::read(dev)?;
    let mut saved = current.clone();
    saved.0.copy_from_slice(&data[..eeprom::IMAGE_LEN]);
    Settings::decode(&saved).validate().map_err(Error::Invalid)?;
    let n = saved.write_diff(&current, dev)?;
    ok(tr!(
        "Restored from {}: {n} blocks written (settings, DPI, buttons; macros are not touched)",
        "Восстановил из {}: записано блоков — {n} (настройки, DPI, кнопки; макросы не трогаются)",
        file.display()
    ));
    Ok(())
}

// --- уведомления о батарее -----------------------------------------------------------

fn notify(alert: &battery::Alert) {
    let urgency = if alert.critical { "critical" } else { "normal" };
    // notify-send может отсутствовать — тогда остаётся только запись в журнал
    let _ = Command::new("notify-send")
        .args(["-a", "VXE", "-i", alert.icon, "-u", urgency, &alert.title, alert.body])
        .status();
    println!("{}: {}", alert.title, alert.body);
}

fn cmd_watch(device: Option<&Path>, interval: u64, test: bool) {
    if test {
        notify(&battery::Alert {
            title: tr!("Mouse: 15%", "Мышь: 15%"),
            body: t("vxe-ctl test notification", "Тестовое уведомление vxe-ctl"),
            icon: "battery-low",
            critical: false,
        });
        return;
    }
    let source = if battery::kernel_present() { "hid-kysona" } else { "hidraw" };
    let thresholds: Vec<String> = battery::LOW_THRESHOLDS.iter().map(u8::to_string).collect();
    println!(
        "{}",
        tr!(
            "Watching the battery every {interval} s via {source}, thresholds: 100, {}%",
            "Слежу за батареей каждые {interval} с через {source}, пороги: 100, {}%",
            thresholds.join(", ")
        )
    );
    let mut watcher = battery::Watcher::default();
    loop {
        if let Some(b) = battery::read(device) {
            if let Some(alert) = watcher.update(b.level, b.charging) {
                notify(&alert);
            }
        }
        thread::sleep(Duration::from_secs(interval));
    }
}

// --- запуск ------------------------------------------------------------------------------

fn run(cli: Cli) -> Result<()> {
    // без команды: в терминале — окно, в скрипте/пайпе — просто вывод настроек
    let default = if std::io::stdout().is_terminal() { Cmd::Ui } else { Cmd::Info };
    let device = cli.device.as_deref();
    let cmd = cli.cmd.unwrap_or(default);
    match cmd {
        Cmd::Ui => return tui::run(cli.device.clone()).map_err(Error::Io),
        Cmd::Watch { interval, test } => {
            cmd_watch(device, interval, test);
            return Ok(());
        }
        _ => {}
    }
    let mut dev = Device::open(device)?;
    let d = &mut dev;
    match cmd {
        Cmd::Info => cmd_info(d),
        Cmd::Dpi { value, stage, y } => set(d, |s| {
            // без -s меняем активную ступень
            let i = stage.map_or(s.active as usize, |n| n as usize - 1);
            s.dpi[i] = Dpi { x: value, y: y.unwrap_or(value) };
            if i >= s.stages as usize {
                s.stages = i as u8 + 1;
            }
            Ok(tr!("DPI of stage {} → {}", "DPI ступени {} → {}", i + 1, s.dpi[i]))
        }),
        Cmd::Stages { count } => set(d, |s| {
            s.stages = count;
            s.active = s.active.min(count - 1);
            Ok(tr!("DPI stages: {count}", "Ступеней DPI: {count}"))
        }),
        Cmd::Select { stage } => set(d, |s| {
            if !(1..=s.stages).contains(&stage) {
                return Err(tr!("The stage must be 1…{}", "Ступень должна быть от 1 до {}", s.stages));
            }
            s.active = stage - 1;
            Ok(tr!("Stage {stage} active", "Активна ступень {stage}"))
        }),
        Cmd::Rate { hz } => set(d, |s| {
            s.rate = eeprom::RATES.iter().find(|r| r.0 == hz).unwrap().1;
            let note = if hz > 1000 { t(" (needs a 4K/8K dongle)", " (нужен донгл 4K/8K)") } else { "" };
            Ok(tr!("Polling rate → {hz} Hz{note}", "Частота опроса → {hz} Гц{note}"))
        }),
        Cmd::Debounce { ms } => set(d, |s| {
            s.debounce = ms;
            Ok(tr!("Debounce → {ms} ms", "Антидребезг → {ms} мс"))
        }),
        Cmd::Lod { mm } => set(d, |s| {
            s.lod = mm;
            Ok(tr!("LOD → {} mm", "LOD → {} мм", s.lod_mm()))
        }),
        Cmd::Mode { mode } => set(d, |s| {
            s.sensor_mode = mode;
            Ok(tr!("Sensor mode → {}", "Режим сенсора → {}", s.sensor_mode_name()))
        }),
        Cmd::Sleep { time } => set(d, |s| {
            s.sleep_s = time / 10 * 10;
            Ok(tr!("Sleep after {}", "Сон через {}", eeprom::fmt_sleep(s.sleep_s)))
        }),
        Cmd::Angle { degrees } => set(d, |s| match degrees.0 {
            Some(v) => {
                s.angle = v;
                s.angle_on = true;
                Ok(tr!("Sensor angle → {v:+}°", "Поворот сенсора → {v:+}°"))
            }
            None => {
                s.angle_on = false;
                Ok(t("Sensor angle off", "Поворот сенсора выключен").into())
            }
        }),
        Cmd::MotionSync { state } => set(d, |s| {
            s.motion_sync = state;
            Ok(format!("Motion sync → {}", on_off(state)))
        }),
        Cmd::AngleSnap { state } => set(d, |s| {
            s.angle_snap = state;
            Ok(format!("Angle snap → {}", on_off(state)))
        }),
        Cmd::Ripple { state } => set(d, |s| {
            s.ripple = state;
            Ok(format!("Ripple control → {}", on_off(state)))
        }),
        Cmd::Button { button, action } => cmd_button(d, button, action),
        Cmd::Backup { file } => cmd_backup(d, file),
        Cmd::Restore { file } => cmd_restore(d, &file),
        Cmd::Ui | Cmd::Watch { .. } => unreachable!(),
    }
}

fn on_off(v: bool) -> &'static str {
    if v { t("on", "вкл") } else { t("off", "выкл") }
}

fn main() -> ExitCode {
    let (args, ru) = i18n::take_lang_flag(std::env::args().collect());
    i18n::set_ru(ru);
    match run(Cli::parse_from(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if term::color_enabled() {
                eprintln!("\x1b[31m✗\x1b[0m {e}");
            } else {
                eprintln!("✗ {e}");
            }
            ExitCode::FAILURE
        }
    }
}
