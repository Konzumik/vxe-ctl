//! Отрисовка окна и карточки `vxe-ctl info`. Стиль как в speedo: без рамок, подписи капсом,
//! крупные тонкие цифры, точки-индикаторы, только 16 цветов темы.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Widget, Wrap};

use super::art::{self, ACCENT, MUTED, SECOND};
use super::{App, Row, TABS, Tab, rows};
use crate::buttons::{self, Action};
use crate::eeprom::{self, Settings};
use crate::hid::{Battery, Info};
use crate::i18n::t;
use crate::models;
use super::worker::Link;

const MIN_W: u16 = 64;
const MIN_H: u16 = 22;
const LABEL_W: usize = 22;

fn dim() -> Style {
    Style::new().fg(MUTED)
}

fn caption(text: &str) -> Span<'static> {
    Span::styled(text.to_uppercase(), Style::new().add_modifier(Modifier::DIM))
}

pub fn draw(f: &mut Frame, app: &App) {
    let full = f.area();
    if full.width < MIN_W || full.height < MIN_H {
        let msg = tr!(
            "The window is too small: need {MIN_W}×{MIN_H}, have {}×{}",
            "Окно маловато: нужно {MIN_W}×{MIN_H}, сейчас {}×{}",
            full.width,
            full.height
        );
        f.render_widget(Paragraph::new(msg).wrap(Wrap { trim: true }).fg(Color::Yellow), full);
        return;
    }
    let [area] = Layout::horizontal([Constraint::Max(100)]).flex(Flex::Center).areas(full);
    let area = Rect { x: area.x + 2, width: area.width - 4, ..area };
    let [head, _, tabs, rule, _, body, help, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(2),
        Constraint::Length(1),
    ])
    .areas(area);

    header(f.buffer_mut(), head, app);
    tab_bar(f.buffer_mut(), tabs, rule, app.tab);

    match (&app.loaded, &app.link) {
        (Some(l), _) => {
            let s = &l.settings;
            match app.tab {
                Tab::Dpi => dpi_tab(f, body, app, s),
                Tab::Buttons => buttons_tab(f, body, app, s),
                Tab::Sensor => list(f, body, app, s, &rows(Tab::Sensor, s)),
                Tab::Info => info_tab(f, body, app, l),
            }
        }
        (None, link) => waiting(f, body, link),
    }

    if let Some((_, row)) = app.selected().filter(|_| app.loaded.is_some() && app.tab != Tab::Info) {
        f.render_widget(Paragraph::new(row.help()).style(dim()).wrap(Wrap { trim: true }), help);
    }
    footer(f, foot, app);
    if app.picker.is_some() {
        picker(f, area, app);
    }
}

// --- шапка и вкладки -----------------------------------------------------------------

fn link_span(link: &Link) -> Span<'static> {
    match link {
        Link::Online => Span::styled(format!("● {}", t("online", "в сети")), Style::new().fg(Color::Green)),
        Link::Asleep => Span::styled(format!("● {}", t("no answer", "не отвечает")), Style::new().fg(Color::Yellow)),
        Link::NoDongle(_) => Span::styled(format!("● {}", t("no dongle", "нет донгла")), Style::new().fg(Color::Red)),
        Link::Searching => Span::styled(format!("● {}", t("connecting…", "подключение…")), dim()),
    }
}

fn battery_spans(b: Option<&Battery>, gauge: usize) -> Vec<Span<'static>> {
    let Some(b) = b else { return vec![caption(t("battery", "батарея")), Span::styled("  —", dim())] };
    let mut v = vec![caption(t("battery", "батарея")), Span::raw("  ")];
    v.extend(art::battery_line(b.level, gauge));
    v.push(Span::styled(format!(" {:>3}%", b.level), Style::new().bold()));
    if b.charging {
        v.push(Span::styled(" ↑", Style::new().fg(Color::Yellow)));
    }
    v
}

fn header(buf: &mut Buffer, area: Rect, app: &App) {
    let name = app.loaded.as_ref().map_or("VXE".to_string(), |l| models::name(l.info.cid, l.info.mid));
    let left = Line::from(vec![Span::styled(name, Style::new().bold()), Span::raw("   "), link_span(&app.link)]);
    left.render(area, buf);
    Line::from(battery_spans(app.battery.as_ref(), 14)).alignment(Alignment::Right).render(area, buf);
}

fn tab_bar(buf: &mut Buffer, tabs: Rect, rule: Rect, active: Tab) {
    let mut spans = Vec::new();
    let mut x = 0u16;
    let mut mark = (0, 0);
    for (i, tab) in TABS.iter().enumerate() {
        let text = format!("{} {}", i + 1, tab.title());
        let w = text.chars().count() as u16;
        if *tab == active {
            mark = (x, w);
            spans.push(Span::styled(text, Style::new().fg(ACCENT).bold()));
        } else {
            spans.push(Span::styled(text, Style::new().add_modifier(Modifier::DIM)));
        }
        spans.push(Span::raw("    "));
        x += w + 4;
    }
    Line::from(spans).render(tabs, buf);
    let mut line = vec![Span::styled("─".repeat(mark.0 as usize), dim())];
    line.push(Span::styled("━".repeat(mark.1 as usize), Style::new().fg(ACCENT)));
    line.push(Span::styled("─".repeat(rule.width.saturating_sub(mark.0 + mark.1) as usize), dim()));
    Line::from(line).render(rule, buf);
}

fn footer(f: &mut Frame, area: Rect, app: &App) {
    let keys: &[(&str, &str)] = if app.picker.as_ref().is_some_and(|p| p.capturing) {
        &[("", t("press a key or shortcut on the keyboard", "нажми клавишу или сочетание")), ("Esc", t("back", "назад"))]
    } else if app.picker.is_some() {
        &[("↑↓", t("choose", "выбор")), ("Enter", t("set", "назначить")), ("Esc", t("cancel", "отмена"))]
    } else if app.input.is_some() {
        &[("0-9", "DPI"), ("Enter", t("save", "сохранить")), ("Esc", t("cancel", "отмена"))]
    } else {
        &[
            ("Tab", t("tabs", "вкладки")),
            ("↑↓", t("select", "выбор")),
            ("←→", t("change", "изменить")),
            ("Enter", t("edit", "правка")),
            ("r", t("reload", "обновить")),
            ("q", t("quit", "выход")),
        ]
    };
    let mut spans = Vec::new();
    for (k, what) in keys {
        if !k.is_empty() {
            spans.push(Span::styled(*k, Style::new().fg(ACCENT).bold()));
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(*what, Style::new().add_modifier(Modifier::DIM)));
        spans.push(Span::raw("   "));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);

    let status = match app.visible_status() {
        _ if app.saving() => Some(Span::styled(format!("… {}", t("saving", "сохраняю")), Style::new().fg(Color::Yellow))),
        Some((text, true)) => Some(Span::styled(format!("✗ {text}"), Style::new().fg(Color::Red))),
        Some((text, false)) => Some(Span::styled(format!("✓ {text}"), Style::new().fg(Color::Green))),
        None => None,
    };
    if let Some(s) = status {
        // статус поверх подсказок справа: он важнее
        let w = (s.width() as u16 + 2).min(area.width);
        let r = Rect { x: area.right() - w, width: w, ..area };
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(Line::from(s)).alignment(Alignment::Right), r);
    }
}

// --- вкладки -----------------------------------------------------------------------------

/// Крупное значение активного DPI и столбики ступеней.
fn dpi_hero(buf: &mut Buffer, area: Rect, s: &Settings, rate_line: bool) {
    let active = s.active as usize;
    let dpi = s.dpi[active];
    let big = if dpi.x == dpi.y { dpi.x.to_string() } else { format!("{}×{}", dpi.x, dpi.y) };
    let left_w = (art::big_width(&big) as u16 + 4).max(28);
    let [left, right] = Layout::horizontal([Constraint::Length(left_w), Constraint::Fill(1)]).areas(area);

    let mut lines = vec![Line::from(caption(&tr!("dpi · stage {} of {}", "dpi · ступень {} из {}", active + 1, s.stages)))];
    lines.push(Line::default());
    lines.extend(art::big_text(&big, Style::new().fg(ACCENT)));
    if rate_line {
        lines.push(Line::default());
        let hz = s.rate_hz().map_or("?".into(), |h| h.to_string());
        lines.push(Line::from(Span::styled(
            tr!("{hz} Hz · LOD {} mm", "{hz} Гц · LOD {} мм", s.lod_mm()),
            Style::new().add_modifier(Modifier::DIM),
        )));
    }
    Paragraph::new(lines).render(left, buf);

    let dpis: Vec<u32> = s.dpi[..s.stages as usize].iter().map(|d| d.x.max(d.y)).collect();
    let col = ((right.width as usize) / dpis.len().max(1)).clamp(6, 9);
    let mut bars = vec![Line::from(caption(t("stages", "ступени"))), Line::default()];
    bars.extend(art::stage_bars(&dpis, active, 4, col));
    Paragraph::new(bars).render(right, buf);
}

fn dpi_tab(f: &mut Frame, area: Rect, app: &App, s: &Settings) {
    let [hero, _, rest] = Layout::vertical([Constraint::Length(8), Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    dpi_hero(f.buffer_mut(), hero, s, true);
    list(f, rest, app, s, &rows(Tab::Dpi, s));
}

fn buttons_tab(f: &mut Frame, area: Rect, app: &App, s: &Settings) {
    let [pic, _, rest] = Layout::horizontal([
        Constraint::Length(art::MOUSE_WIDTH),
        Constraint::Length(3),
        Constraint::Fill(1),
    ])
    .areas(area);
    let selected = app.selected().and_then(|(_, r)| if let Row::Button(i) = r { Some(i) } else { None });
    let remapped: [bool; 6] = std::array::from_fn(|i| s.buttons[i] != Action::default_for(i));
    f.render_widget(Paragraph::new(art::mouse(selected, &remapped)), pic);
    let [rows_area, _, legend] =
        Layout::vertical([Constraint::Length(6), Constraint::Length(1), Constraint::Fill(1)]).areas(rest);
    list(f, rows_area, app, s, &rows(Tab::Buttons, s));
    let legend_lines = vec![
        Line::from(vec![
            Span::styled("· ", Style::new().fg(SECOND)),
            Span::styled(t("remapped", "переназначена"), Style::new().add_modifier(Modifier::DIM)),
        ]),
        Line::from(Span::styled(
            t(
                "Shortcuts: Enter → «key or shortcut…», then press it on the keyboard.",
                "Сочетания: Enter → «клавиша или сочетание…», потом нажми его на клавиатуре.",
            ),
            Style::new().add_modifier(Modifier::DIM),
        )),
    ];
    f.render_widget(Paragraph::new(legend_lines).wrap(Wrap { trim: true }), legend);
}

fn kv(label: &str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut v = vec![caption(&format!("{label:<12}"))];
    v.extend(value);
    Line::from(v)
}

fn info_tab(f: &mut Frame, area: Rect, app: &App, l: &super::worker::Loaded) {
    let model = models::lookup(l.info.cid, l.info.mid);
    let source = if crate::battery::kernel_present() {
        t("Linux kernel (hid-kysona), or the mouse when the kernel lags", "ядро Linux (hid-kysona), а если оно отстаёт — сама мышь")
    } else {
        t("asked from the mouse", "напрямую у мыши")
    };
    let lines = vec![
        kv(t("model", "модель"), vec![
            Span::styled(models::name(l.info.cid, l.info.mid), Style::new().bold()),
            Span::styled(format!("   cid {} · mid {}", l.info.cid, l.info.mid), dim()),
        ]),
        kv(t("sensor", "сенсор"), vec![Span::raw(model.map_or("?", |m| m.sensor))]),
        kv(t("firmware", "прошивка"), vec![Span::raw(tr!(
            "mouse {} · dongle {}",
            "мышь {} · донгл {}",
            l.info.mouse_fw,
            l.info.dongle_fw.as_deref().unwrap_or("—")
        ))]),
        kv(t("dongle", "донгл"), vec![
            Span::raw(if l.dongle.is_empty() { "?".to_string() } else { l.dongle.clone() }),
            Span::styled(format!("   {}", l.path.display()), dim()),
        ]),
        kv(t("battery", "батарея"), vec![Span::styled(source, dim())]),
    ];
    let [top, _, bat, _, tip] = Layout::vertical([
        Constraint::Length(lines.len() as u16),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    f.render_widget(Paragraph::new(lines), top);

    if let Some(b) = &app.battery {
        let pct = b.level.to_string();
        let w = art::big_width(&pct) as u16 + 3;
        let [big, side] = Layout::horizontal([Constraint::Length(w + 12), Constraint::Fill(1)]).areas(bat);
        let mut big_lines = art::big_text(&pct, Style::new().fg(art::battery_color(b.level)));
        for l in &mut big_lines {
            l.spans.insert(0, Span::raw(" ".repeat(12)));
        }
        f.render_widget(Paragraph::new(big_lines), big);
        let state = if b.charging { t("charging", "заряжается") } else { t("on battery", "от батареи") };
        let side_lines = vec![
            Line::from(Span::styled("%", Style::new().fg(art::battery_color(b.level)).bold())),
            Line::from(Span::styled(state, Style::new().add_modifier(Modifier::DIM))),
            Line::from(Span::styled(format!("{:.2} V", b.millivolts as f32 / 1000.0), Style::new().add_modifier(Modifier::DIM))),
        ];
        f.render_widget(Paragraph::new(side_lines), side);
    }

    let tips = vec![Line::from(vec![
        Span::styled("vxe-ctl backup", Style::new().fg(ACCENT)),
        Span::styled(
            t(
                "  saves the mouse memory to a file;  vxe-ctl restore <file>  brings it back.",
                "  сохраняет память мыши в файл;  vxe-ctl restore <файл>  возвращает её.",
            ),
            Style::new().add_modifier(Modifier::DIM),
        ),
    ])];
    f.render_widget(Paragraph::new(tips).wrap(Wrap { trim: true }), tip);
}

fn waiting(f: &mut Frame, area: Rect, link: &Link) {
    let (title, text) = match link {
        Link::Asleep => (
            t("The mouse doesn't answer", "Мышь не отвечает"),
            t(
                "Asleep or out of battery. Move it or plug in the cable — settings will load by themselves.",
                "Спит или села. Подвигай её или поставь на провод — настройки подтянутся сами.",
            )
            .to_string(),
        ),
        Link::NoDongle(e) => (t("No dongle", "Донгл не найден"), e.clone()),
        Link::Searching | Link::Online => (t("Connecting…", "Подключаюсь…"), String::new()),
    };
    let [pic, txt] = Layout::horizontal([Constraint::Length(art::MOUSE_WIDTH + 4), Constraint::Fill(1)]).areas(area);
    let mouse: Vec<Line> = art::mouse(None, &[false; 6]).into_iter().map(|l| l.style(dim())).collect();
    f.render_widget(Paragraph::new(mouse), pic);
    let lines = vec![
        Line::default(),
        Line::default(),
        Line::from(Span::styled(title, Style::new().bold())),
        Line::default(),
        Line::from(Span::styled(text, Style::new().add_modifier(Modifier::DIM))),
    ];
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), txt);
}

// --- список настроек ------------------------------------------------------------------

/// Переключатель с вариантами в строку: выбранный — акцентом.
fn segmented(options: &[String], current: usize) -> Vec<Span<'static>> {
    let mut v = Vec::new();
    for (i, o) in options.iter().enumerate() {
        if i > 0 {
            v.push(Span::styled("  ", dim()));
        }
        if i == current {
            v.push(Span::styled(o.clone(), Style::new().fg(ACCENT).bold()));
        } else {
            v.push(Span::styled(o.clone(), Style::new().add_modifier(Modifier::DIM)));
        }
    }
    v
}

fn switch(on: bool) -> Vec<Span<'static>> {
    if on {
        vec![Span::styled(format!("● {}", t("on", "вкл")), Style::new().fg(Color::Green))]
    } else {
        vec![Span::styled(format!("○ {}", t("off", "выкл")), Style::new().add_modifier(Modifier::DIM))]
    }
}

fn value(row: Row, s: &Settings, app: &App, selected: bool) -> Vec<Span<'static>> {
    let arrows = |text: String| -> Vec<Span<'static>> {
        if selected {
            vec![Span::styled("◀ ", Style::new().fg(ACCENT)), Span::styled(text, Style::new().bold()), Span::styled(" ▶", Style::new().fg(ACCENT))]
        } else {
            vec![Span::raw(format!("  {text}"))]
        }
    };
    match row {
        Row::Rate => {
            let allowed: Vec<_> = eeprom::RATES.iter().filter(|r| r.0 <= app.max_rate()).collect();
            let cur = allowed.iter().position(|r| r.1 == s.rate).unwrap_or(usize::MAX);
            let mut v = vec![Span::raw("  ")];
            v.extend(segmented(&allowed.iter().map(|r| r.0.to_string()).collect::<Vec<_>>(), cur));
            v.push(Span::styled(format!("  {}", t("Hz", "Гц")), dim()));
            v
        }
        Row::Stages => {
            let mut v = arrows(s.stages.to_string());
            v.push(Span::raw("   "));
            v.extend(art::dots(s.stages as usize, eeprom::MAX_STAGES as usize, ACCENT));
            v
        }
        Row::Active => arrows((s.active + 1).to_string()),
        Row::Dpi(i) => {
            let mut v = if selected && app.input.is_some() {
                vec![Span::styled(format!("  [{}▏]", app.input.as_deref().unwrap_or("")), Style::new().fg(Color::Yellow).bold())]
            } else {
                arrows(s.dpi[i].to_string())
            };
            if i == s.active as usize {
                v.push(Span::styled(format!("   ● {}", t("active", "активна")), Style::new().fg(ACCENT)));
            }
            v
        }
        Row::Mode => {
            let mut v = vec![Span::raw("  ")];
            v.extend(segmented(&[eeprom::sensor_mode_name(0), eeprom::sensor_mode_name(1)], s.sensor_mode as usize));
            if s.sensor_mode > 1 {
                v.push(Span::styled(format!("   {}", s.sensor_mode_name()), Style::new().fg(ACCENT)));
            }
            v
        }
        Row::Lod => {
            let cur = eeprom::LODS.iter().position(|l| l.0 == s.lod).unwrap_or(usize::MAX);
            let mut v = vec![Span::raw("  ")];
            v.extend(segmented(&eeprom::LODS.iter().map(|l| l.1.to_string()).collect::<Vec<_>>(), cur));
            v.push(Span::styled(format!("  {}", t("mm", "мм")), dim()));
            v
        }
        Row::Sleep => arrows(eeprom::fmt_sleep(s.sleep_s)),
        Row::Debounce => {
            let mut v = arrows(tr!("{} ms", "{} мс", s.debounce));
            if s.debounce < 4 {
                v.push(Span::styled(format!("   {}", t("ATK recommends ≥ 4", "ATK советует ≥ 4")), Style::new().fg(Color::Yellow)));
            }
            v
        }
        Row::MotionSync => prefixed(switch(s.motion_sync)),
        Row::Ripple => prefixed(switch(s.ripple)),
        Row::AngleSnap => prefixed(switch(s.angle_snap)),
        Row::Angle => {
            if s.angle_on {
                arrows(format!("{:+}°", s.angle))
            } else {
                prefixed(switch(false))
            }
        }
        Row::Button(i) => {
            let a = &s.buttons[i];
            let mut v = vec![Span::raw("  ")];
            if *a == Action::default_for(i) {
                v.push(Span::raw(a.to_string()));
            } else {
                v.push(Span::styled(a.to_string(), Style::new().fg(SECOND)));
                v.push(Span::styled(
                    tr!("   default: {}", "   заводская: {}", Action::default_for(i)),
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            v
        }
    }
}

fn prefixed(mut v: Vec<Span<'static>>) -> Vec<Span<'static>> {
    v.insert(0, Span::raw("  "));
    v
}

fn list(f: &mut Frame, area: Rect, app: &App, s: &Settings, rows: &[Row]) {
    let sel = app.selected().map(|(i, _)| i);
    let online = app.editable();
    // если строк больше, чем места, прокручиваем к выбранной
    let height = area.height as usize;
    let start = sel.map_or(0, |i| (i + 1).saturating_sub(height));
    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(start)
        .take(height)
        .map(|(i, &row)| {
            let is_sel = sel == Some(i) && app.picker.is_none();
            let mut spans = vec![if is_sel {
                Span::styled("▍", Style::new().fg(ACCENT))
            } else {
                Span::raw(" ")
            }];
            let label = format!(" {:<w$}", row.label(), w = LABEL_W);
            spans.push(if is_sel { Span::styled(label, Style::new().bold()) } else { Span::raw(label) });
            spans.extend(value(row, s, app, is_sel));
            let line = Line::from(spans);
            if online { line } else { line.style(dim()) }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

fn picker(f: &mut Frame, area: Rect, app: &App) {
    let Some(p) = &app.picker else { return };
    let h = (p.items.len() as u16 + 4).min(area.height);
    let w = 44.min(area.width);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .padding(Padding::horizontal(1))
        .title(Line::from(format!(" {} ", buttons::button_name(p.button))).bold());
    let inner = block.inner(r);
    f.render_widget(block, r);
    if p.capturing {
        let lines = vec![
            Line::default(),
            Line::from(Span::styled(t("Press a key or shortcut…", "Нажми клавишу или сочетание…"), Style::new().fg(ACCENT).bold())),
            Line::default(),
            Line::from(Span::styled(
                t("Ctrl, Shift, Alt and Super are supported. Esc goes back.", "Можно с Ctrl, Shift, Alt и Super. Esc — назад."),
                Style::new().add_modifier(Modifier::DIM),
            )),
        ];
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
        return;
    }
    let height = inner.height as usize;
    let start = (p.sel + 1).saturating_sub(height);
    let current = app.settings().map(|s| s.buttons[p.button].clone());
    let lines: Vec<Line> = p
        .items
        .iter()
        .enumerate()
        .skip(start)
        .take(height)
        .map(|(i, (label, action))| {
            let mark = if action.is_some() && *action == current { "● " } else { "  " };
            if i == p.sel {
                Line::from(vec![Span::styled(mark, Style::new().fg(ACCENT)), Span::styled(label.clone(), Style::new().fg(ACCENT).bold())])
            } else {
                Line::from(vec![Span::styled(mark, Style::new().fg(ACCENT)), Span::raw(label.clone())])
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// --- карточка для `vxe-ctl info` ---------------------------------------------------------

/// Сводка настроек одним кадром — тот же стиль, что у окна.
pub fn render_card(s: &Settings, info: &Info, battery: Option<&Battery>, width: u16) -> Buffer {
    let width = width.clamp(MIN_W, 96);
    let left_rows = [Row::Rate, Row::Mode, Row::Lod, Row::Sleep, Row::Debounce, Row::MotionSync, Row::Ripple, Row::AngleSnap];
    let height = 1 + 1 + 8 + 1 + left_rows.len() as u16;
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    let [head, _, hero, _, rest] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(8),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);

    Line::from(Span::styled(models::name(info.cid, info.mid), Style::new().bold())).render(head, &mut buf);
    Line::from(battery_spans(battery, 14)).alignment(Alignment::Right).render(head, &mut buf);
    dpi_hero(&mut buf, hero, s, false);

    let [left, right] = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(rest);
    let short = |r: Row| -> Vec<Span<'static>> {
        let text = match r {
            Row::Rate => s.rate_hz().map_or("?".into(), |h| tr!("{h} Hz", "{h} Гц")),
            Row::Mode => s.sensor_mode_name(),
            Row::Lod => tr!("{} mm", "{} мм", s.lod_mm()),
            Row::Sleep => eeprom::fmt_sleep(s.sleep_s),
            Row::Debounce => tr!("{} ms", "{} мс", s.debounce),
            Row::MotionSync => return switch(s.motion_sync),
            Row::Ripple => return switch(s.ripple),
            Row::AngleSnap => return switch(s.angle_snap),
            _ => String::new(),
        };
        vec![Span::raw(text)]
    };
    let lines: Vec<Line> = left_rows
        .iter()
        .map(|&r| {
            let mut v = vec![Span::styled(format!("{:<21}", r.label()), Style::new().add_modifier(Modifier::DIM))];
            v.extend(short(r));
            Line::from(v)
        })
        .collect();
    Paragraph::new(lines).render(left, &mut buf);

    let mut blines = vec![Line::from(caption(t("buttons", "кнопки")))];
    for i in 0..6 {
        let a = &s.buttons[i];
        let style = if *a == Action::default_for(i) { Style::new() } else { Style::new().fg(SECOND) };
        blines.push(Line::from(vec![
            Span::styled(format!("{:<17}", buttons::button_name(i)), Style::new().add_modifier(Modifier::DIM)),
            Span::styled(a.to_string(), style),
        ]));
    }
    Paragraph::new(blines).render(right, &mut buf);
    buf
}
