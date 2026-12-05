//! Интерактивное окно: вкладки DPI / Кнопки / Сенсор / Инфо.

mod art;
mod view;
mod worker;

pub use view::render_card;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;

use crate::buttons::{self, Action, Key};
use crate::eeprom::{self, DPI_MAX, DPI_MIN, DPI_STEP, Dpi, Settings};
use crate::hid::Battery;
use crate::i18n::t;
use crate::models;
use worker::{Link, Loaded, Msg, Req};

/// Пауза после последнего нажатия перед записью в мышь: пока держишь стрелку, не пишем на каждый шаг.
const WRITE_DELAY: Duration = Duration::from_millis(350);
const STATUS_TTL: Duration = Duration::from_secs(4);
const BIG_STEP: u32 = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Dpi,
    Buttons,
    Sensor,
    Info,
}

pub const TABS: [Tab; 4] = [Tab::Dpi, Tab::Buttons, Tab::Sensor, Tab::Info];

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Tab::Dpi => "DPI",
            Tab::Buttons => t("BUTTONS", "КНОПКИ"),
            Tab::Sensor => t("SENSOR", "СЕНСОР"),
            Tab::Info => t("INFO", "ИНФО"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Rate,
    Stages,
    Active,
    Dpi(usize),
    Mode,
    Lod,
    Sleep,
    Debounce,
    MotionSync,
    Ripple,
    AngleSnap,
    Angle,
    Button(usize),
}

impl Row {
    pub fn label(self) -> String {
        match self {
            Row::Rate => t("Polling rate", "Частота опроса").into(),
            Row::Stages => t("DPI stages", "Ступеней DPI").into(),
            Row::Active => t("Active stage", "Активная ступень").into(),
            Row::Dpi(i) => format!("DPI {}", i + 1),
            Row::Mode => t("Sensor mode", "Режим сенсора").into(),
            Row::Lod => t("Lift-off distance", "Высота отрыва (LOD)").into(),
            Row::Sleep => t("Sleep after", "Сон через").into(),
            Row::Debounce => t("Debounce", "Антидребезг").into(),
            Row::MotionSync => "Motion sync".into(),
            Row::Ripple => "Ripple control".into(),
            Row::AngleSnap => "Angle snap".into(),
            Row::Angle => t("Sensor angle", "Поворот сенсора").into(),
            Row::Button(i) => buttons::button_name(i).into(),
        }
    }

    /// Подсказка к настройке. Где можно — формулировки ATK V HUB (английская и русская локали).
    pub fn help(self) -> &'static str {
        match self {
            Row::Rate => t(
                "How often the mouse reports to the PC. Higher rate means lower latency but more power draw.",
                "Частота связи с ПК. Выше частота — ниже задержка, но выше энергопотребление.",
            ),
            Row::Stages => t("How many stages the DPI button cycles through.", "Сколько ступеней перебирает кнопка DPI на мыши."),
            Row::Active => t(
                "The stage in use right now. The DPI button on the mouse switches it too.",
                "Ступень, которая работает сейчас. Её же переключает кнопка DPI.",
            ),
            Row::Dpi(_) => t(
                "Mouse speed. ←→ step 50, Shift+←→ step 500, Enter to type a number.",
                "Скорость мыши. ←→ шаг 50, Shift+←→ шаг 500, Enter — ввести число.",
            ),
            Row::Mode => t(
                "Basic saves the battery. Competitive: higher scan rate, more responsive, drains the battery faster.",
                "Базовый экономит батарею. Киберспортивный — выше частота сканирования и отзывчивость, но садит батарею.",
            ),
            Row::Lod => t(
                "The highest distance from sensor to surface at which it still tracks.",
                "Максимальное расстояние от сенсора до поверхности, на котором он ещё работает.",
            ),
            Row::Sleep => t(
                "After this much idle time the mouse sleeps to save power. Shorter means longer battery life.",
                "После простоя мышь засыпает для экономии энергии. Короче — дольше живёт батарея.",
            ),
            Row::Debounce => t(
                "Prevents double and false clicks. ATK recommends 4 ms or more.",
                "Предотвращает двойные и ложные срабатывания кнопок. ATK советует от 4 мс.",
            ),
            Row::MotionSync => t(
                "Smooths movement algorithmically: a more precise path, but adds a little latency.",
                "Сглаживание движений алгоритмом: траектория точнее, но добавляет небольшую задержку.",
            ),
            Row::Ripple => t(
                "Removes wave-like jitter at high speed (useful at high DPI).",
                "Убирает волнообразное дрожание при высокой скорости (нужно на большом DPI).",
            ),
            Row::AngleSnap => t(
                "Straightens movement lines. Meant for drawing; usually off for games.",
                "Выпрямляет линии движения. Для рисования; в играх обычно выключают.",
            ),
            Row::Angle => t(
                "Rotates the sensor to match your grip: ←→ by one degree, Enter toggles it.",
                "Поворот сенсора под твой хват: ←→ на градус, Enter — вкл/выкл.",
            ),
            Row::Button(_) => t("Enter to pick an action, Del to restore the default.", "Enter — выбрать действие, Del — вернуть заводское."),
        }
    }
}

pub fn rows(tab: Tab, s: &Settings) -> Vec<Row> {
    match tab {
        Tab::Dpi => {
            let mut r = vec![Row::Rate, Row::Stages, Row::Active];
            r.extend((0..s.stages as usize).map(Row::Dpi));
            r
        }
        Tab::Buttons => (0..6).map(Row::Button).collect(),
        Tab::Sensor => vec![
            Row::Mode,
            Row::Lod,
            Row::Sleep,
            Row::Debounce,
            Row::MotionSync,
            Row::Ripple,
            Row::AngleSnap,
            Row::Angle,
        ],
        Tab::Info => Vec::new(),
    }
}

/// Список действий для кнопки. `None` — «нажми клавишу».
pub struct Picker {
    pub button: usize,
    pub items: Vec<(String, Option<Action>)>,
    pub sel: usize,
    pub capturing: bool,
}

impl Picker {
    fn new(button: usize, current: &Action) -> Picker {
        let mut items: Vec<(String, Option<Action>)> =
            buttons::SIMPLE.iter().map(|(_, a)| (a.to_string(), Some(a.clone()))).collect();
        items.extend(buttons::MEDIA.iter().map(|m| {
            let a = Action::Combo { mods: 0, key: Key::Media(m.0) };
            (tr!("media: {}", "медиа: {}", buttons::media_name(m.0)), Some(a))
        }));
        items.push((t("key or shortcut…", "клавиша или сочетание…").into(), None));
        let sel = items.iter().position(|(_, a)| a.as_ref() == Some(current)).unwrap_or(0);
        Picker { button, items, sel, capturing: false }
    }
}

pub struct App {
    tx: Sender<Req>,
    pub link: Link,
    pub loaded: Option<Loaded>,
    pub battery: Option<Battery>,
    pub tab: Tab,
    sel: [usize; 4],
    pub input: Option<String>,
    pub picker: Option<Picker>,
    pending: Option<String>,
    last_edit: Instant,
    pub status: Option<(String, bool)>,
    status_at: Instant,
    quit: bool,
}

impl App {
    fn new(tx: Sender<Req>) -> Self {
        App {
            tx,
            link: Link::Searching,
            loaded: None,
            battery: None,
            tab: Tab::Dpi,
            sel: [0; 4],
            input: None,
            picker: None,
            pending: None,
            last_edit: Instant::now(),
            status: None,
            status_at: Instant::now(),
            quit: false,
        }
    }

    pub fn settings(&self) -> Option<&Settings> {
        self.loaded.as_ref().map(|l| &l.settings)
    }

    pub fn editable(&self) -> bool {
        self.link == Link::Online && self.loaded.is_some()
    }

    pub fn saving(&self) -> bool {
        self.pending.is_some()
    }

    pub fn max_rate(&self) -> u32 {
        self.loaded.as_ref().map_or(1000, |l| models::dongle_max_rate(&l.dongle))
    }

    fn tab_index(&self) -> usize {
        TABS.iter().position(|&t| t == self.tab).unwrap()
    }

    pub fn selected(&self) -> Option<(usize, Row)> {
        let rows = rows(self.tab, self.settings()?);
        let i = self.sel[self.tab_index()].min(rows.len().checked_sub(1)?);
        Some((i, rows[i]))
    }

    fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = Some((text.into(), error));
        self.status_at = Instant::now();
    }

    pub fn visible_status(&self) -> Option<&(String, bool)> {
        self.status.as_ref().filter(|_| self.status_at.elapsed() < STATUS_TTL)
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Link(l) => self.link = l,
            Msg::Loaded(l) => {
                self.loaded = Some(*l);
                self.pending = None;
            }
            Msg::Changed(s) => {
                // пока есть несохранённая правка, не затираем её тем, что прочитали из мыши
                if let (Some(l), None) = (&mut self.loaded, &self.pending) {
                    l.settings = *s;
                }
            }
            Msg::Battery(b) => self.battery = b,
            Msg::Saved(label) => self.set_status(label, false),
            Msg::Failed(e) => self.set_status(e, true),
        }
    }

    // --- правки ---------------------------------------------------------------------

    /// Меняет настройки, если результат проходит проверки; `label` — что написать после записи.
    fn edit(&mut self, f: impl FnOnce(&mut Settings) -> Option<String>) {
        let Some(l) = &mut self.loaded else { return };
        let mut s = l.settings.clone();
        let Some(label) = f(&mut s) else { return };
        if let Err(e) = s.validate() {
            self.set_status(e, true);
            return;
        }
        l.settings = s;
        self.pending = Some(label);
        self.last_edit = Instant::now();
    }

    fn adjust(&mut self, row: Row, delta: i32, big: bool) {
        let max_rate = self.max_rate();
        self.edit(|s| {
            Some(match row {
                Row::Rate => {
                    let allowed: Vec<_> = eeprom::RATES.iter().filter(|r| r.0 <= max_rate).collect();
                    let idx = allowed.iter().position(|r| r.1 == s.rate).unwrap_or(allowed.len() - 1) as i32;
                    let r = allowed[(idx + delta).clamp(0, allowed.len() as i32 - 1) as usize];
                    s.rate = r.1;
                    tr!("Polling rate → {} Hz", "Частота опроса → {} Гц", r.0)
                }
                Row::Stages => {
                    s.stages = (s.stages as i32 + delta).clamp(1, eeprom::MAX_STAGES as i32) as u8;
                    s.active = s.active.min(s.stages - 1);
                    tr!("DPI stages → {}", "Ступеней DPI → {}", s.stages)
                }
                Row::Active => {
                    s.active = (s.active as i32 + delta).clamp(0, s.stages as i32 - 1) as u8;
                    tr!("Stage {} active", "Активна ступень {}", s.active + 1)
                }
                Row::Dpi(i) => {
                    let step = (if big { BIG_STEP } else { DPI_STEP }) as i32 * delta;
                    let shift = |v: u32| (v as i32 + step).clamp(DPI_MIN as i32, DPI_MAX as i32) as u32;
                    s.dpi[i] = Dpi { x: shift(s.dpi[i].x), y: shift(s.dpi[i].y) };
                    format!("DPI {} → {}", i + 1, s.dpi[i])
                }
                Row::Mode => {
                    // «MAX» не во всех прошивках — в окне только базовый и киберспортивный
                    s.sensor_mode = (s.sensor_mode as i32 + delta).clamp(0, 1) as u8;
                    tr!("Sensor mode → {}", "Режим сенсора → {}", s.sensor_mode_name())
                }
                Row::Lod => {
                    let idx = eeprom::LODS.iter().position(|l| l.0 == s.lod).unwrap_or(1) as i32;
                    let l = eeprom::LODS[(idx + delta).clamp(0, 2) as usize];
                    s.lod = l.0;
                    tr!("LOD → {} mm", "LOD → {} мм", l.1)
                }
                Row::Sleep => {
                    let steps = eeprom::SLEEP_STEPS;
                    let idx = steps.iter().position(|&v| v >= s.sleep_s).unwrap_or(steps.len() - 1) as i32;
                    s.sleep_s = steps[(idx + delta).clamp(0, steps.len() as i32 - 1) as usize];
                    tr!("Sleep after {}", "Сон через {}", eeprom::fmt_sleep(s.sleep_s))
                }
                Row::Debounce => {
                    s.debounce = (s.debounce as i32 + delta).clamp(0, eeprom::DEBOUNCE_MAX as i32) as u8;
                    tr!("Debounce → {} ms", "Антидребезг → {} мс", s.debounce)
                }
                Row::MotionSync => toggle(&mut s.motion_sync, "Motion sync"),
                Row::Ripple => toggle(&mut s.ripple, "Ripple control"),
                Row::AngleSnap => toggle(&mut s.angle_snap, "Angle snap"),
                Row::Angle => {
                    let lim = eeprom::ANGLE_LIMIT as i32;
                    s.angle = (s.angle as i32 + delta).clamp(-lim, lim) as i8;
                    s.angle_on = true;
                    tr!("Sensor angle → {}°", "Поворот сенсора → {}°", s.angle)
                }
                Row::Button(_) => return None,
            })
        });
    }

    fn set_button(&mut self, i: usize, action: Action) {
        self.edit(|s| {
            s.buttons[i] = action;
            Some(format!("{} → {}", buttons::button_name(i), s.buttons[i]))
        });
    }

    fn flush(&mut self) {
        if let (Some(label), Some(l)) = (self.pending.take(), &self.loaded) {
            let _ = self.tx.send(Req::Apply(Box::new(l.settings.clone()), label));
        }
    }

    // --- клавиши ----------------------------------------------------------------------

    fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.input.is_some() {
            return self.on_input_key(key);
        }
        if self.picker.is_some() {
            return self.on_picker_key(key);
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let editable = self.editable();
        let selected = self.selected();
        let ti = self.tab_index();
        let count = self.settings().map_or(0, |s| rows(self.tab, s).len());
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Tab => self.tab = TABS[(ti + 1) % TABS.len()],
            KeyCode::BackTab => self.tab = TABS[(ti + TABS.len() - 1) % TABS.len()],
            KeyCode::Char(c @ '1'..='4') => self.tab = TABS[c as usize - '1' as usize],
            KeyCode::Up | KeyCode::Char('k') => self.sel[ti] = self.sel[ti].min(count.max(1) - 1).saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.sel[ti] = (self.sel[ti] + 1).min(count.max(1) - 1),
            KeyCode::Char('r') => {
                let _ = self.tx.send(Req::Reload);
                self.set_status(t("Re-reading settings from the mouse…", "Перечитываю настройки из мыши…"), false);
            }
            _ if !editable => {}
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Char('H') => {
                if let Some((_, row)) = selected {
                    self.adjust(row, -1, shift || key.code == KeyCode::Char('H'));
                }
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char('L') => {
                if let Some((_, row)) = selected {
                    self.adjust(row, 1, shift || key.code == KeyCode::Char('L'));
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => match selected {
                Some((_, Row::Dpi(_))) => self.input = Some(String::new()),
                Some((_, row @ (Row::MotionSync | Row::Ripple | Row::AngleSnap))) => self.adjust(row, 1, false),
                Some((_, Row::Angle)) => self.edit(|s| {
                    s.angle_on = !s.angle_on;
                    Some(if s.angle_on {
                        t("Sensor angle on", "Поворот сенсора включён").into()
                    } else {
                        t("Sensor angle off", "Поворот сенсора выключен").into()
                    })
                }),
                Some((_, Row::Button(i))) => {
                    let current = self.settings().unwrap().buttons[i].clone();
                    self.picker = Some(Picker::new(i, &current));
                }
                _ => {}
            },
            KeyCode::Delete | KeyCode::Backspace => {
                if let Some((_, Row::Button(i))) = selected {
                    self.set_button(i, Action::default_for(i));
                }
            }
            _ => {}
        }
    }

    fn on_input_key(&mut self, key: KeyEvent) {
        let Some(buf) = &mut self.input else { return };
        match key.code {
            KeyCode::Char(c) if c.is_ascii_digit() && buf.len() < 5 => buf.push(c),
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Esc => self.input = None,
            KeyCode::Enter => {
                let parsed = crate::parse_dpi(buf);
                self.input = None;
                match (parsed, self.selected()) {
                    (Ok(v), Some((_, Row::Dpi(i)))) => self.edit(|s| {
                        s.dpi[i] = Dpi { x: v, y: v };
                        Some(format!("DPI {} → {v}", i + 1))
                    }),
                    (Err(e), _) => self.set_status(e, true),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn on_picker_key(&mut self, key: KeyEvent) {
        let Some(p) = &mut self.picker else { return };
        if p.capturing {
            match key_to_action(key) {
                _ if key.code == KeyCode::Esc => p.capturing = false,
                Some(a) => {
                    let i = p.button;
                    self.picker = None;
                    self.set_button(i, a);
                }
                None => self.set_status(t("The mouse can't send this key — pick another", "Эту клавишу мышь не умеет — выбери другую"), true),
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.picker = None,
            KeyCode::Up | KeyCode::Char('k') => p.sel = p.sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => p.sel = (p.sel + 1).min(p.items.len() - 1),
            KeyCode::Enter | KeyCode::Char(' ') => match p.items[p.sel].1.clone() {
                Some(a) => {
                    let i = p.button;
                    self.picker = None;
                    self.set_button(i, a);
                }
                None => p.capturing = true,
            },
            _ => {}
        }
    }
}

/// Русская раскладка → та же клавиша в латинской (ЙЦУКЕН → QWERTY): горячие клавиши и коды для мыши
/// зависят от места клавиши, а не от буквы на ней.
fn latin(c: char) -> char {
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбю.ёЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,Ё";
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,./`QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>?~";
    RU.chars().position(|r| r == c).and_then(|i| EN.chars().nth(i)).unwrap_or(c)
}

fn normalize(mut key: KeyEvent) -> KeyEvent {
    if let KeyCode::Char(c) = key.code {
        key.code = KeyCode::Char(latin(c));
    }
    key
}

fn toggle(v: &mut bool, label: &str) -> String {
    *v = !*v;
    format!("{label} → {}", if *v { t("on", "вкл") } else { t("off", "выкл") })
}

/// Нажатие в терминале → действие «клавиша» для мыши.
fn key_to_action(key: KeyEvent) -> Option<Action> {
    let m = key.modifiers;
    let mut mods = 0;
    if m.contains(KeyModifiers::CONTROL) {
        mods |= 1;
    }
    if m.contains(KeyModifiers::ALT) {
        mods |= 4;
    }
    if m.contains(KeyModifiers::SUPER) {
        mods |= 8;
    }
    let mut shift = m.contains(KeyModifiers::SHIFT);
    let usage = match key.code {
        KeyCode::Char(c) => {
            const SHIFTED: &str = "!@#$%^&*()_+{}|:\"<>?~";
            const BASE: &str = "1234567890-=[]\\;',./`";
            let c = match SHIFTED.chars().position(|s| s == c) {
                Some(i) => {
                    shift = true;
                    BASE.chars().nth(i).unwrap()
                }
                None if c.is_ascii_uppercase() => {
                    shift = true;
                    c.to_ascii_lowercase()
                }
                None => c,
            };
            if c == ' ' { Some(0x2c) } else { buttons::key_by_name(&c.to_string()) }
        }
        KeyCode::F(n @ 1..=12) => Some(0x3a + n - 1),
        KeyCode::F(n @ 13..=24) => Some(0x68 + n - 13),
        KeyCode::Enter => Some(0x28),
        KeyCode::Tab => Some(0x2b),
        KeyCode::BackTab => {
            shift = true;
            Some(0x2b)
        }
        KeyCode::Backspace => Some(0x2a),
        KeyCode::Delete => Some(0x4c),
        KeyCode::Insert => Some(0x49),
        KeyCode::Home => Some(0x4a),
        KeyCode::End => Some(0x4d),
        KeyCode::PageUp => Some(0x4b),
        KeyCode::PageDown => Some(0x4e),
        KeyCode::Right => Some(0x4f),
        KeyCode::Left => Some(0x50),
        KeyCode::Down => Some(0x51),
        KeyCode::Up => Some(0x52),
        KeyCode::CapsLock => Some(0x39),
        KeyCode::ScrollLock => Some(0x47),
        KeyCode::PrintScreen => Some(0x46),
        KeyCode::Pause => Some(0x48),
        KeyCode::Menu => Some(0x65),
        _ => None,
    }?;
    if shift {
        mods |= 2;
    }
    Some(Action::Combo { mods, key: Key::Keyboard(usage) })
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App, rx: &Receiver<Msg>) -> io::Result<()> {
    while !app.quit {
        while let Ok(msg) = rx.try_recv() {
            app.on_msg(msg);
        }
        terminal.draw(|f| view::draw(f, app))?;
        if event::poll(Duration::from_millis(80))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.on_key(normalize(key));
                }
            }
        }
        if app.saving() && app.last_edit.elapsed() >= WRITE_DELAY {
            app.flush();
        }
    }
    Ok(())
}

pub fn run(device: Option<PathBuf>) -> io::Result<()> {
    let (req_tx, req_rx) = mpsc::channel();
    let (msg_tx, msg_rx) = mpsc::channel();
    let handle = thread::spawn(move || worker::run(device, req_rx, msg_tx));

    let mut app = App::new(req_tx);
    let mut terminal = ratatui::init();
    // протокол клавиатуры kitty: без него Ctrl+I не отличить от Tab, а Super не виден вовсе
    let enhanced = execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )
    .is_ok();
    let result = event_loop(&mut terminal, &mut app, &msg_rx);
    if enhanced {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    ratatui::restore();

    // дописываем несохранённое и ждём, пока поток доотправит всё в мышь
    app.flush();
    drop(app);
    let _ = handle.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_layout_maps_to_qwerty() {
        let both = |a: &str, b: &str| a.chars().zip(b.chars()).all(|(r, e)| latin(r) == e);
        assert!(both("йкролд", "qrhjkl"));
        assert!(both("ЙС", "QC"));
        assert_eq!(latin('1'), '1');
        // Ctrl+С в русской раскладке — это Ctrl+C для мыши
        let key = KeyEvent::new(KeyCode::Char('с'), KeyModifiers::CONTROL);
        assert_eq!(key_to_action(normalize(key)), Some(Action::Combo { mods: 1, key: Key::Keyboard(0x06) }));
    }
}
