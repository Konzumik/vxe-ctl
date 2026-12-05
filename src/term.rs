//! Вывод отрисованного кадра в обычный терминал (для `vxe-ctl info`), без полноэкранного режима.

use std::io::IsTerminal;

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

/// Цвет только в терминале и без NO_COLOR / TERM=dumb (как советует clig.dev).
pub fn color_enabled() -> bool {
    std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").map_or(true, |t| t != "dumb")
}

fn fg_code(c: Color) -> &'static str {
    match c {
        Color::Black => "30",
        Color::Red => "31",
        Color::Green => "32",
        Color::Yellow => "33",
        Color::Blue => "34",
        Color::Magenta => "35",
        Color::Cyan => "36",
        Color::Gray => "37",
        Color::DarkGray => "90",
        Color::LightRed => "91",
        Color::LightGreen => "92",
        Color::LightYellow => "93",
        Color::LightBlue => "94",
        Color::LightMagenta => "95",
        Color::LightCyan => "96",
        Color::White => "97",
        _ => "39",
    }
}

fn sgr(fg: Color, m: Modifier) -> String {
    let mut codes = vec!["0"];
    if m.contains(Modifier::BOLD) {
        codes.push("1");
    }
    if m.contains(Modifier::DIM) {
        codes.push("2");
    }
    codes.push(fg_code(fg));
    format!("\x1b[{}m", codes.join(";"))
}

/// Кадр → строки с ANSI-цветами. Пустые хвосты строк и пустые строки в конце отрезаются.
pub fn buffer_to_ansi(buf: &Buffer, color: bool) -> String {
    let area = buf.area;
    let mut out: Vec<(String, bool)> = Vec::new();
    for y in area.top()..area.bottom() {
        let mut line = String::new();
        let mut cur: Option<(Color, Modifier)> = None;
        let mut cut = 0;
        for x in area.left()..area.right() {
            let cell = &buf[(x, y)];
            let style = (cell.fg, cell.modifier);
            if color && cur != Some(style) {
                line.push_str(&sgr(style.0, style.1));
                cur = Some(style);
            }
            line.push_str(cell.symbol());
            if cell.symbol() != " " {
                cut = line.len();
            }
        }
        line.truncate(cut);
        let empty = cut == 0;
        if color {
            line.push_str("\x1b[0m");
        }
        out.push((line, empty));
    }
    while out.last().is_some_and(|l| l.1) {
        out.pop();
    }
    out.into_iter().map(|l| l.0).collect::<Vec<_>>().join("\n")
}
