//! Darner's stats panel (F3) as Darner draws it (its `host/panel.rs`): a slim dark box in the
//! upper left corner, a pink-to-cyan bar along its top, names on the left and numbers on the
//! right in Consolas, lines between the parts, then the history graphs (FPS, the game's CPU,
//! the PC's RAM, the card's memory) and the bars under them, each split into its parts
//! largest first: the frame's time and the card's memory. Every part of the frame's time is
//! also told on a line of its own under its bar, so that each millisecond of the frame is
//! named (in Darner the mouse on a part tells it).
//!
//! The numbers are the sampler's (`super::perf`); this file only lays them out and paints
//! them ([`super::dfont`]) into a picture the overlay blends over the corner
//! ([`super::show_painted_in_corner`]).

use super::dfont::{Canvas, Face, Rgb, border, layout_scale, s, shadow, text_px, theme, ui_scale};

/// Graphs under the rows, the newest sample on the right: [`HISTORY`] samples across each.
pub(super) const GRAPHS: usize = 4;
pub(super) const HISTORY: usize = 240;
/// What each graph shows, written in its corner, and its colour.
const GRAPH_NAMES: [&str; GRAPHS] = ["perf.graph.fps", "perf.graph.cpu", "perf.graph.ram", "perf.graph.vram"];
const GRAPH_COLOURS: [Rgb; GRAPHS] = [theme::CYAN, theme::PINK, theme::AMBER, theme::MINT];

/// The short name of the joined small parts.
pub(super) const OTHER: &str = "OTH";
/// The ground of a time bar past the time a frame may take.
const OVER_BG: Rgb = (64, 22, 40);
/// The stats panel's width at 100%.
const STATS_WIDTH: u32 = 264;

/// A part of a bar: its short and full name, amount (bytes, or microseconds), how many
/// objects it is (none where that is not known) and colour.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub(super) name: String,
    pub(super) full: String,
    pub(super) amount: u64,
    pub(super) count: Option<u64>,
    pub(super) color: Rgb,
}

/// What a bar's amounts are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Bytes,
    Micros,
}

/// `all` largest first, those under `least` and those named [`OTHER`] joined into one
/// [`OTHER`] part at the end, called `other`.
pub(super) fn largest_first(all: Vec<Piece>, least: u64, other: &str) -> Vec<Piece> {
    let (mut out, small): (Vec<Piece>, Vec<Piece>) = all.into_iter().partition(|p| p.name != OTHER && p.amount >= least);
    out.sort_by(|a, b| b.amount.cmp(&a.amount).then(a.name.cmp(&b.name)));
    let amount: u64 = small.iter().map(|p| p.amount).sum();
    if amount > 0 {
        let count = small.iter().any(|p| p.count.is_some()).then(|| small.iter().filter_map(|p| p.count).sum());
        out.push(Piece { name: OTHER.to_owned(), full: other.to_owned(), amount, count, color: theme::MUTED });
    }
    out
}

/// Where each part of a bar lies across `x0..x1`, as its parts over `whole`: at least a pixel
/// each, none past `x1`.
fn spans(pieces: &[Piece], whole: u64, x0: u32, x1: u32) -> Vec<(u32, u32)> {
    let across = u64::from(x1.saturating_sub(x0));
    let whole = whole.max(1);
    let mut at = x0;
    let mut out = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let wide = ((piece.amount * across + whole / 2) / whole).max(1) as u32;
        let end = (at + wide).min(x1);
        if at >= end {
            break;
        }
        out.push((at, end));
        at = end;
    }
    out
}

/// The line under a bar for a part: its full name, and its GB and objects or its
/// milliseconds.
pub(super) fn detail(piece: &Piece, unit: Unit) -> StatRow {
    let value = match (unit, piece.count) {
        (Unit::Bytes, Some(n)) => format!("{:.2} GB ({n})", piece.amount as f64 / (1u64 << 30) as f64),
        (Unit::Bytes, None) => format!("{:.2} GB", piece.amount as f64 / (1u64 << 30) as f64),
        (Unit::Micros, _) => format!("{:.1} MS", piece.amount as f64 / 1e3),
    };
    StatRow::Metric { label: piece.full.clone(), value, color: piece.color, bold: false, small: true }
}

/// A row of the stats panel.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StatRow {
    /// A name on the left and its number on the right, in `color`; `small`: in the smaller
    /// text of what matters less.
    Metric { label: String, value: String, color: Rgb, bold: bool, small: bool },
    /// A whole line of small text (the PC's parts).
    Line(String),
    /// A line between two parts.
    Divider,
    /// A bar under the graphs, named in its corner: its parts left to right across `whole`,
    /// where a line marks `mark` (the budget, the time a frame may take), and whether what
    /// lies past the mark is too much (on a red ground).
    Bar { name: String, pieces: Vec<Piece>, whole: u64, mark: u64, over: bool },
}

/// A name and its number, as Darner's rows: the name in capitals.
pub(super) fn metric(label: &str, value: String, color: Rgb) -> StatRow {
    StatRow::Metric { label: label.to_uppercase(), value, color, bold: false, small: false }
}

/// The measures of the stats panel at a scale, in pixels.
#[derive(Clone, Copy)]
struct StatsMeasures {
    width: u32,
    pad: u32,
    /// The first row's top, and the room under the last.
    top: u32,
    bottom: u32,
    /// The rows' text and their step down, and the smaller rows'.
    face: u32,
    step: u32,
    small_face: u32,
    small_step: u32,
    /// A dividing line's room, and how far under the row above it lies.
    divider: u32,
    divider_at: u32,
    graph: u32,
    graph_gap: u32,
}

fn stats_measures(pct: u32) -> StatsMeasures {
    let lp = layout_scale(pct);
    StatsMeasures {
        width: s(STATS_WIDTH, lp),
        pad: s(10, lp),
        top: bar(pct) + s(7, lp),
        bottom: s(7, lp),
        face: text_px(12, pct),
        step: s(15, lp),
        small_face: text_px(10, pct),
        small_step: s(13, lp),
        divider: s(7, lp),
        divider_at: s(2, lp),
        graph: s(14, lp),
        graph_gap: s(4, lp),
    }
}

/// Where the stats panel's rows lie: the top of each row, of each graph and of each row under
/// the graphs, and the height of the box that holds them.
#[derive(Debug, PartialEq)]
struct StatsPlaces {
    rows: Vec<u32>,
    graphs: Vec<u32>,
    below: Vec<u32>,
    height: u32,
}

/// How far down the next row lies after `row`.
fn row_step(m: &StatsMeasures, row: &StatRow) -> u32 {
    match row {
        StatRow::Metric { small: false, .. } => m.step,
        StatRow::Metric { small: true, .. } | StatRow::Line(_) => m.small_step,
        StatRow::Divider => m.divider,
        StatRow::Bar { .. } => m.graph + m.graph_gap,
    }
}

fn stats_places(rows: &[StatRow], graphs: bool, below: &[StatRow], pct: u32) -> StatsPlaces {
    let m = stats_measures(pct);
    let mut y = m.top;
    let mut tops = Vec::with_capacity(rows.len());
    for row in rows {
        tops.push(y);
        y += row_step(&m, row);
    }
    // A dividing line, unless the graphs and what is under them are all there is.
    if (graphs || !below.is_empty()) && !rows.is_empty() {
        y += m.divider;
    }
    let mut graph_tops = Vec::new();
    if graphs {
        for _ in 0..GRAPHS {
            graph_tops.push(y);
            y += m.graph + m.graph_gap;
        }
        y -= m.graph_gap;
        if !below.is_empty() {
            y += m.graph_gap;
        }
    }
    let mut below_tops = Vec::with_capacity(below.len());
    for row in below {
        below_tops.push(y);
        y += row_step(&m, row);
    }
    StatsPlaces { rows: tops, graphs: graph_tops, below: below_tops, height: y + m.bottom }
}

/// Draws `row` at `y` in a stats box `w` wide at `pct` percent.
fn draw_row(c: &mut Canvas, row: &StatRow, y: u32, w: u32, pct: u32) {
    let m = stats_measures(pct);
    let line = border(pct);
    let shade = shadow(pct);
    let (left, right) = (m.pad as i32, (w - m.pad) as i32);
    match row {
        StatRow::Metric { label, value, color, bold, small } => {
            let px = if *small { m.small_face } else { m.face };
            let name = if *small { theme::MUTED } else { theme::LABEL };
            // (A name too long for its row is cut, as Darner cuts a number.)
            let label = c.fitted(label, Face::mono(px, false), (right - left) * 2 / 3);
            c.text(left, y as i32, label, Face::mono(px, false), name, shade);
            let room = right - left - c.text_width(label, Face::mono(px, false)) - c.text_width(" ", Face::mono(px, false));
            let value = c.fitted(value, Face::mono(px, *bold), room);
            c.text_right(right, y as i32, value, Face::mono(px, *bold), *color, shade);
        }
        StatRow::Line(text) => {
            let face = Face::mono(m.small_face, false);
            let text = c.fitted(text, face, right - left);
            c.text(left, y as i32, text, face, theme::MUTED, shade);
        }
        StatRow::Divider => c.fill_rect(m.pad, y + m.divider_at, w - m.pad, y + m.divider_at + line, theme::DIVIDER),
        StatRow::Bar { name, pieces, whole, mark, over } => {
            let (x0, x1) = (m.pad, w - m.pad);
            let whole = (*whole).max(1);
            let at_mark = x0 + (mark.min(&whole) * u64::from(x1 - x0) / whole) as u32;
            c.fill_rect(x0, y, x1, y + m.graph, theme::GRAPH_BG);
            if *over {
                c.fill_rect(at_mark, y, x1, y + m.graph, OVER_BG);
            }
            let face = Face::mono(text_px(9, pct), true);
            for (piece, &(at, end)) in pieces.iter().zip(&spans(pieces, whole, x0, x1)) {
                // A line of the background between two parts.
                let right = if end - at > 2 { end - line.max(1) } else { end };
                c.fill_rect(at, y, right, y + m.graph, piece.color);
                if c.text_width(&piece.name, face) + 2 <= (right - at) as i32 {
                    c.text(at as i32 + 2, y as i32, &piece.name, face, theme::BG, 0);
                }
            }
            if *mark > 0 && (*over || *mark < whole) {
                c.fill_rect(at_mark, y, (at_mark + line).min(x1), y + m.graph, theme::TEXT);
            }
            // Its name in the right corner, on a patch of the bar's background; in the warning
            // colour when the bar is too short for its parts.
            let cut = pieces.iter().map(|p| p.amount).sum::<u64>() > whole;
            let patch = c.text_width(name, face).max(0) as u32 + 2 * line + 2;
            c.fill_rect(x1.saturating_sub(patch).max(x0), y, x1, y + (face.px + 2 * line).min(m.graph), theme::GRAPH_BG);
            c.text_right(x1 as i32 - 2, y as i32, name, face, if cut { theme::CORAL } else { theme::TEXT }, 0);
        }
    }
}

/// The coloured bar along the top of a box.
fn bar(pct: u32) -> u32 {
    s(3, layout_scale(pct))
}

/// The stats panel's picture. `graphs`: the samples of each graph, 0 to 1 of its scale, or
/// none for a panel without graphs.
pub(super) fn render_stats(rows: &[StatRow], graphs: Option<&[Vec<f32>]>, below: &[StatRow], pct: u32) -> Option<Canvas> {
    let m = stats_measures(pct);
    let places = stats_places(rows, graphs.is_some(), below, pct);
    let (w, height) = (m.width, places.height);
    let mut c = Canvas::new(w, height)?;
    let line = border(pct);

    c.clear(theme::BG);
    c.stroke_border(line, height, theme::BORDER);
    c.top_gradient_bar(w, bar(pct), theme::PINK, theme::CYAN);

    for (row, &y) in rows.iter().zip(&places.rows) {
        draw_row(&mut c, row, y, w, pct);
    }
    if let (Some(&first), false) = (places.graphs.first().or(places.below.first()), rows.is_empty()) {
        let at = first - m.divider + m.divider_at;
        c.fill_rect(m.pad, at, w - m.pad, at + line, theme::DIVIDER);
    }
    if let Some(history) = graphs {
        let (x0, x1) = (m.pad, w - m.pad);
        let across = x1 - x0;
        for (i, &top) in places.graphs.iter().enumerate() {
            c.fill_rect(x0, top, x1, top + m.graph, theme::GRAPH_BG);
            let samples = history.get(i).map_or(&[][..], Vec::as_slice);
            for dx in 0..across {
                // The newest on the right; the whole history across the graph, whatever its width.
                let back = ((across - 1 - dx) as usize * HISTORY) / across as usize;
                let Some(&value) = samples.len().checked_sub(1 + back).and_then(|k| samples.get(k)) else { continue };
                let high = (value.clamp(0.0, 1.0) * m.graph as f32).round() as u32;
                c.fill_rect(x0 + dx, top + m.graph - high, x0 + dx + 1, top + m.graph, GRAPH_COLOURS[i]);
            }
            // Its name in its corner, on a patch of the graph's background: the bars under it
            // are bright.
            let face = Face::mono(text_px(9, pct), true);
            let label = darner_core::i18n::text(GRAPH_NAMES[i]).to_uppercase();
            let patch = c.text_width(&label, face).max(0) as u32 + 2 * line + 2;
            c.fill_rect(x0, top, (x0 + patch).min(x1), top + (face.px + 2 * line).min(m.graph), theme::GRAPH_BG);
            c.text(x0 as i32 + 2, top as i32, &label, face, theme::TEXT, 0);
        }
    }
    for (row, &y) in below.iter().zip(&places.below) {
        draw_row(&mut c, row, y, w, pct);
    }
    Some(c)
}

/// How solid the box's ground is over the picture: solid, as in Darner, unless
/// `DARNER_PANEL_SEE` (percent seen through) says otherwise.
fn ground_alpha() -> u8 {
    let see: f32 = std::env::var("DARNER_PANEL_SEE").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
    ((1.0 - see.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8
}

/// The panel painted for an output `height` lines high (the scale Darner's boxes take,
/// [`ui_scale`]), as the overlay takes a painted picture: its size and RGBA pixels.
pub(super) fn paint(rows: &[StatRow], graphs: Option<&[Vec<f32>]>, below: &[StatRow], height: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let pct = ui_scale(height.max(1));
    let (rows, graphs, below) = fit(rows, graphs, below, pct, room(height));
    let c = render_stats(rows, graphs, below, pct)?;
    Some((c.width, c.height, c.rgba(theme::BG, ground_alpha())))
}

/// How high the panel may be on an output `height` lines high: the output less the corner's
/// inset above and below. A picture any higher is not drawn at all, so the panel would vanish.
fn room(height: u32) -> u32 {
    height.saturating_sub(2 * (14 * height).div_ceil(941))
}

/// The rows, graphs and rows under them that fit in `limit` lines: the rows under the graphs
/// go first, from the last, then the graphs, then the rows from the last (and a dividing line
/// left last). The panel then stays on the screen, shorter, instead of not being drawn.
fn fit<'a, G: ?Sized>(rows: &'a [StatRow], graphs: Option<&'a G>, below: &'a [StatRow], pct: u32, limit: u32) -> (&'a [StatRow], Option<&'a G>, &'a [StatRow]) {
    let (mut r, mut g, mut b) = (rows.len(), graphs, below.len());
    while stats_places(&rows[..r], g.is_some(), &below[..b], pct).height > limit {
        if b > 0 {
            b -= 1;
        } else if g.is_some() {
            g = None;
        } else if r > 0 {
            r -= 1;
            while r > 0 && matches!(rows[r - 1], StatRow::Divider) {
                r -= 1;
            }
        } else {
            break;
        }
    }
    (&rows[..r], g, &below[..b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_too_high_for_the_output_is_cut_to_fit_not_dropped() {
        let row = || metric("FPS", "60".into(), theme::TEXT);
        let rows: Vec<StatRow> = (0..120).map(|_| row()).collect();
        let below: Vec<StatRow> = (0..20).map(|_| StatRow::Line("part".into())).collect();
        let graphs: Vec<Vec<f32>> = vec![vec![0.5; 4]; GRAPHS];
        let height = 720;
        let pct = ui_scale(height);
        // As it is, it is higher than the output.
        assert!(stats_places(&rows, true, &below, pct).height > room(height));
        let (r, g, b) = fit(&rows, Some(graphs.as_slice()), &below, pct, room(height));
        assert!(stats_places(r, g.is_some(), b, pct).height <= room(height));
        // What goes first: the rows under the graphs, then the graphs; the top rows stay.
        assert!(b.is_empty() && g.is_none() && !r.is_empty());
        let (_, h, _) = paint(&rows, Some(graphs.as_slice()), &below, height).expect("painted");
        assert!(h <= room(height));
        // A panel that fits keeps everything.
        let few = &rows[..3];
        let (r, g, b) = fit(few, Some(graphs.as_slice()), &below[..2], pct, room(height));
        assert_eq!((r.len(), g.is_some(), b.len()), (3, true, 2));
    }

    fn piece(name: &str, amount: u64) -> Piece {
        Piece { name: name.to_owned(), full: name.to_owned(), amount, count: None, color: theme::CYAN }
    }

    #[test]
    fn the_bar_goes_largest_first_and_joins_the_small_parts() {
        let out = largest_first(vec![piece("A", 600), piece("B", 9000), piece("C", 100), piece("D", 200)], 500, "other");
        let names: Vec<&str> = out.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["B", "A", OTHER]);
        assert_eq!(out[2].amount, 300);
    }

    #[test]
    fn the_parts_fill_the_bar_without_running_past_it() {
        let parts = [piece("A", 30), piece("B", 20)];
        let s = spans(&parts, 100, 10, 110);
        assert_eq!(s, [(10, 40), (40, 60)]);
        let s = spans(&parts, 40, 0, 40);
        assert_eq!(s.last().map(|p| p.1), Some(40));
    }

    #[test]
    fn a_box_is_painted_with_its_rows_graphs_and_bars() {
        let rows = vec![metric("fps", "30.0".into(), theme::CYAN), StatRow::Divider, metric("frame", "33.3 MS".into(), theme::TEXT)];
        let graphs = vec![vec![0.5; 10]; GRAPHS];
        let below = vec![
            StatRow::Bar { name: "FRAME".into(), pieces: vec![piece("PRS", 20_000), piece("TTL", 13_000)], whole: 50_000, mark: 33_333, over: true },
            detail(&piece("PRS", 20_000), Unit::Micros),
        ];
        let (w, h, px) = paint(&rows, Some(&graphs), &below, 1080).expect("painted");
        assert_eq!(px.len(), (w * h) as usize);
        assert!(w >= STATS_WIDTH && h > 100, "{w}x{h}");
        // The bar along the top: pink on the left, cyan on the right; and the solid ground.
        let (left, right) = (px[w as usize + w as usize / 20], px[w as usize + w as usize * 19 / 20]);
        assert!(left[0] > 200 && left[1] < 120, "{left:?}");
        assert!(right[2] > 200 && right[1] > 180, "{right:?}");
        assert!(px.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn the_box_is_as_high_as_its_rows() {
        let few = stats_places(&[metric("a", "1".into(), theme::TEXT)], false, &[], 117).height;
        let more = stats_places(&vec![metric("a", "1".into(), theme::TEXT); 5], false, &[], 117).height;
        assert!(more > few);
        let with = stats_places(&[metric("a", "1".into(), theme::TEXT)], true, &[], 117).height;
        assert!(with > few);
    }

    #[test]
    fn a_time_part_is_told_in_milliseconds() {
        let StatRow::Metric { value, .. } = detail(&piece("X", 1234), Unit::Micros) else { panic!() };
        assert_eq!(value, "1.2 MS");
    }
}

/// `DARNER_PANEL_PICTURE_OUT=<file.ppm> cargo test -- --ignored panel_picture`: a full panel to
/// look at.
#[cfg(test)]
#[test]
#[ignore]
fn panel_picture() {
    let Ok(out) = std::env::var("DARNER_PANEL_PICTURE_OUT") else { return };
    let p = |name: &str, full: &str, amount: u64, color: Rgb| Piece { name: name.into(), full: full.into(), amount, count: None, color };
    let rows = vec![
        StatRow::Metric { label: "FPS".into(), value: "33.4".into(), color: theme::CYAN, bold: true, small: false },
        metric("Frame", "29.9 MS".into(), theme::TEXT),
        metric("1% low", "24.1 FPS".into(), theme::TEXT),
        metric("longest", "61 MS".into(), theme::MUTED),
        StatRow::Divider,
        metric("Console", "SERIES X".into(), theme::TEXT),
        metric("Build", "V2026.12.09.01".into(), theme::MUTED),
        StatRow::Divider,
        metric("Output", "2560X1440".into(), theme::TEXT),
        metric("Upscaler", "THE TITLE'S OWN".into(), theme::MUTED),
        StatRow::Divider,
        metric("GPU busy", "27.1 MS".into(), theme::TEXT),
        metric("Dropped", "0".into(), theme::MINT),
        StatRow::Line("RTX 5070 12 GB  RYZEN 7 7800X3D".into()),
    ];
    let graphs: Vec<Vec<f32>> = (0..GRAPHS).map(|g| (0..HISTORY).map(|i| 0.3 + 0.2 * ((i + g * 30) as f32 / 17.0).sin()).collect()).collect();
    let pieces = vec![p("PRS", "PRESENT", 22_000, (86, 156, 255)), p("TTL", "TITLE'S OWN WORK", 5_500, (84, 92, 110)), p("FW", "FRAME WAIT", 1_400, (136, 140, 150)), p(OTHER, "THE SMALLER PARTS", 800, theme::MUTED)];
    let mut below = vec![StatRow::Bar { name: "FRAME".into(), pieces: pieces.clone(), whole: 50_000, mark: 33_333, over: true }];
    below.extend(pieces.iter().map(|x| detail(x, Unit::Micros)));
    let (w, h, px) = paint(&rows, Some(&graphs), &below, 1440).expect("painted");
    let mut bytes = format!("P6\n{w} {h}\n255\n").into_bytes();
    bytes.extend(px.iter().flat_map(|p| [p[0], p[1], p[2]]));
    std::fs::write(out, bytes).expect("written");
}
