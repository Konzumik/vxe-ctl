//! Картинки из символов: крупные цифры, столбики ступеней, мышь, полоска заряда.
//! Только 16 именованных цветов терминала — чтобы подхватывалась тема (cyberpunk/lucy/talia).

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub const ACCENT: Color = Color::Cyan;
pub const SECOND: Color = Color::Magenta;
pub const MUTED: Color = Color::DarkGray;

/// Крупные цифры в 3 строки тонкими линиями — как в speedo.
fn glyph(c: char) -> Option<[&'static str; 3]> {
    Some(match c {
        '0' => ["╭─╮", "│ │", "╰─╯"],
        '1' => ["╶┐ ", " │ ", "╶┴╴"],
        '2' => ["╶─╮", "╭─╯", "╰─╴"],
        '3' => ["╶─╮", "╶─┤", "╶─╯"],
        '4' => ["╷ ╷", "╰─┤", "  ╵"],
        '5' => ["╭─╴", "╰─╮", "╶─╯"],
        '6' => ["╭─╴", "├─╮", "╰─╯"],
        '7' => ["╶─╮", "  │", "  ╵"],
        '8' => ["╭─╮", "├─┤", "╰─╯"],
        '9' => ["╭─╮", "╰─┤", "╶─╯"],
        '.' => [" ", " ", "▪"],
        '×' => ["   ", " ╳ ", "   "],
        '%' => ["o ╱", " ╱ ", "╱ o"],
        ' ' => [" ", " ", " "],
        _ => return None,
    })
}

pub fn big_text(s: &str, style: Style) -> Vec<Line<'static>> {
    let mut rows = [String::new(), String::new(), String::new()];
    for (i, g) in s.chars().filter_map(glyph).enumerate() {
        for (row, part) in rows.iter_mut().zip(g) {
            if i > 0 {
                row.push(' ');
            }
            row.push_str(part);
        }
    }
    rows.into_iter().map(|r| Line::from(Span::styled(r, style))).collect()
}

pub fn big_width(s: &str) -> usize {
    let glyphs: Vec<_> = s.chars().filter_map(glyph).collect();
    glyphs.iter().map(|g| g[0].chars().count()).sum::<usize>() + glyphs.len().saturating_sub(1)
}

/// Столбики ступеней DPI шрифтом Брайля: высота — доля от самой высокой ступени,
/// точность — четверть клетки (4 ряда точек в символе).
pub fn stage_bars(dpis: &[u32], active: usize, height: usize, col: usize) -> Vec<Line<'static>> {
    // сколько нижних рядов точек закрашено: 0..=4 → символ (обе колонки точек)
    const LEVELS: [char; 5] = [' ', '⣀', '⣤', '⣶', '⣿'];
    let top = dpis.iter().copied().max().unwrap_or(1).max(1) as f64;
    let bar_w = col.saturating_sub(3).max(1);
    let mut lines = Vec::with_capacity(height + 2);
    for row in 0..height {
        let from_bottom = (height - 1 - row) as f64;
        let mut spans = Vec::new();
        for (i, &d) in dpis.iter().enumerate() {
            // хотя бы одна точка у самой маленькой ступени
            let total = (d as f64 / top * (height * 4) as f64).max(1.0);
            let dots = (total - from_bottom * 4.0).clamp(0.0, 4.0).round() as usize;
            let style = if i == active { Style::new().fg(ACCENT) } else { Style::new().fg(Color::Blue).dim() };
            let pad = col - bar_w;
            spans.push(Span::raw(" ".repeat(pad / 2)));
            spans.push(Span::styled(LEVELS[dots].to_string().repeat(bar_w), style));
            spans.push(Span::raw(" ".repeat(pad - pad / 2)));
        }
        lines.push(Line::from(spans));
    }
    let label = |text: String, i: usize| {
        let s = format!("{text:^col$}");
        if i == active { Span::styled(s, Style::new().fg(ACCENT).bold()) } else { Span::styled(s, Style::new().dim()) }
    };
    lines.push(Line::from((0..dpis.len()).map(|i| label(format!("{}", i + 1), i)).collect::<Vec<_>>()));
    lines.push(Line::from(dpis.iter().enumerate().map(|(i, d)| label(d.to_string(), i)).collect::<Vec<_>>()));
    lines
}

/// Полоска заряда в одну строку: ━━━━━━━━──── с цветом по уровню.
pub fn battery_line(level: u8, width: usize) -> Vec<Span<'static>> {
    let filled = ((level.min(100) as usize * width) + 50) / 100;
    vec![
        Span::styled("━".repeat(filled), Style::new().fg(battery_color(level))),
        Span::styled("━".repeat(width - filled), Style::new().fg(MUTED)),
    ]
}

pub fn battery_color(level: u8) -> Color {
    match level {
        51.. => Color::Green,
        21..=50 => Color::Yellow,
        _ => Color::Red,
    }
}

/// Точки-индикатор как в speedo: ●●●○○.
pub fn dots(filled: usize, total: usize, color: Color) -> Vec<Span<'static>> {
    vec![
        Span::styled("●".repeat(filled.min(total)), Style::new().fg(color)),
        Span::styled("●".repeat(total.saturating_sub(filled)), Style::new().fg(MUTED)),
    ]
}

// --- мышь сверху ---------------------------------------------------------------------

/// Размер картинки мыши в клетках; в точках Брайля — вдвое шире и вчетверо выше.
pub const MOUSE_WIDTH: u16 = 26;
const MOUSE_ROWS: usize = 15;
const PX_W: usize = MOUSE_WIDTH as usize * 2;
const PX_H: usize = MOUSE_ROWS * 4;

/// Доля длины мыши, где кончаются основные кнопки.
const SPLIT: f64 = 0.42;

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Empty,
    Outline,
    /// Точка внутри области кнопки (для заливки).
    Area(usize),
    /// Сама кнопка, которую видно всегда (колесо, боковые, нижняя).
    Solid(usize),
}

/// Полуширина корпуса на высоте `y` (0 — нос, 1 — хвост): яйцо, нос чуть уже хвоста.
fn half_width(y: f64) -> f64 {
    let mid = 0.55;
    let t = if y < mid { (y - mid) / mid } else { (y - mid) / (1.0 - mid) };
    let round = (1.0 - t * t).max(0.0).sqrt();
    let taper = 0.86 + 0.14 * (y / mid).min(1.0);
    (PX_W as f64 / 2.0 - 3.0) * round.powf(0.8) * taper
}

fn inside(x: f64, y: f64) -> bool {
    let cx = PX_W as f64 / 2.0;
    let ny = y / (PX_H - 1) as f64;
    (0.0..=1.0).contains(&ny) && (x - cx).abs() <= half_width(ny)
}

fn pixel(x: usize, y: usize) -> Px {
    let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
    let cx = PX_W as f64 / 2.0;
    let ny = fy / PX_H as f64;
    let edge = |fx: f64| fx < cx && (cx - half_width(ny) - fx) > 0.5;
    // боковые кнопки: полоски слева снаружи корпуса
    if edge(fx) && cx - half_width(ny) - fx < 2.5 {
        if (0.40..0.52).contains(&ny) {
            return Px::Solid(4);
        }
        if (0.54..0.66).contains(&ny) {
            return Px::Solid(3);
        }
    }
    if !inside(fx, fy) {
        return Px::Empty;
    }
    let border = !(inside(fx - 1.0, fy) && inside(fx + 1.0, fy) && inside(fx, fy - 1.0) && inside(fx, fy + 1.0));
    if border {
        return Px::Outline;
    }
    let dx = fx - cx;
    // колесо
    if dx.abs() < 1.6 && (0.07..0.25).contains(&ny) {
        return Px::Solid(2);
    }
    // разрез между кнопками и линия, где они кончаются
    if (ny < SPLIT && dx.abs() < 0.6) || (ny - SPLIT).abs() < 0.5 / PX_H as f64 * 2.0 {
        return Px::Outline;
    }
    // кнопка снизу — кружок
    // точка Брайля почти квадратная (клетка 1:2, в ней 2×4 точки), так что круг считаем в точках
    let by = (ny - 0.74) * PX_H as f64;
    let r = (dx * dx + by * by).sqrt();
    if (1.4..2.6).contains(&r) {
        return Px::Solid(5);
    }
    if ny < SPLIT {
        return Px::Area(if dx < 0.0 { 0 } else { 1 });
    }
    Px::Empty
}

/// Рисует мышь шрифтом Брайля: `selected` — подсвеченная кнопка (залита точками),
/// `remapped[i]` — кнопка переназначена (вторым цветом).
pub fn mouse(selected: Option<usize>, remapped: &[bool; 6]) -> Vec<Line<'static>> {
    const BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    let mut lines = Vec::with_capacity(MOUSE_ROWS);
    for row in 0..MOUSE_ROWS {
        let mut spans: Vec<Span> = Vec::new();
        for col in 0..MOUSE_WIDTH as usize {
            let mut bits = 0u8;
            // приоритет цвета: выбранная кнопка > переназначенная > контур
            let mut rank = 0;
            let mut style = Style::new();
            for (dy, bit_row) in BIT.iter().enumerate() {
                for (dx, bit) in bit_row.iter().enumerate() {
                    let (x, y) = (col * 2 + dx, row * 4 + dy);
                    let (on, r, st) = match pixel(x, y) {
                        Px::Empty => (false, 0, Style::new()),
                        Px::Outline => (true, 1, Style::new().fg(MUTED)),
                        Px::Solid(i) | Px::Area(i) if selected == Some(i) => {
                            // заливка выбранной кнопки — редкой сеткой, как график в speedo
                            let solid = matches!(pixel(x, y), Px::Solid(_));
                            (solid || (x % 2 == 0 && y % 2 == 0), 3, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))
                        }
                        Px::Solid(i) if remapped[i] => (true, 2, Style::new().fg(SECOND)),
                        Px::Area(i) if remapped[i] => (x % 2 == 0 && y % 4 == 0, 2, Style::new().fg(SECOND)),
                        Px::Solid(_) => (true, 1, Style::new().fg(Color::Gray)),
                        Px::Area(_) => (false, 0, Style::new()),
                    };
                    if on {
                        bits |= bit;
                        if r > rank {
                            rank = r;
                            style = st;
                        }
                    }
                }
            }
            let ch = if bits == 0 { ' ' } else { char::from_u32(0x2800 + bits as u32).unwrap() };
            spans.push(Span::styled(ch.to_string(), style));
        }
        lines.push(Line::from(spans));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_has_every_button() {
        // каждая кнопка видна на картинке хотя бы одной точкой
        for i in 0..6 {
            let found = (0..PX_H).any(|y| (0..PX_W).any(|x| matches!(pixel(x, y), Px::Solid(j) | Px::Area(j) if j == i)));
            assert!(found, "кнопки {i} нет на картинке");
        }
        assert!(mouse(Some(0), &[false; 6]).iter().all(|l| l.width() == MOUSE_WIDTH as usize));
    }

    #[test]
    fn big_text_width_matches() {
        for s in ["400", "26000", "1.0", "0.7"] {
            let lines = big_text(s, Style::new());
            assert!(lines.iter().all(|l| l.width() == big_width(s)), "{s}");
        }
    }
}
