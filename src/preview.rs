// Vẽ lyrics lên khung Video Preview
use crate::settings::Settings;
use crate::timeline::Timeline;
use crate::{LineView, LyricRow, MainWindow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{rc::Rc, time::Duration};
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::collections::HashMap;

const FADE: f32 = 0.25; // thời gian fade in / fade out (giây)
const REPLACE_AT: f32 = 0.3; // dòng kế hát được 30% thì dòng cũ mới đổi
const BREAK_GAP: f32 = 4.0; // lặng từ 4 giây trở lên là dạo nhạc
const CD_END_GAP: f32 = 0.5;

// Một dòng lyrics kèm các khối đã record
struct Line {
    text: String,
    character: String,
    signal: bool,
    segments: Vec<(String, String, f32, f32)>, // (chữ đứng trước, chữ này, bắt đầu, kết thúc)
}

// ===== Phần 1: lúc nào hiện dòng nào (giống slot_state của main.py) =====
struct Timing {
    span: Vec<Option<(f32, f32)>>, // (lúc bắt đầu hát, lúc hát xong); None = chưa record
    signal: Vec<bool>,
    lead: [f32; 2], // countdown hiện trước lúc hát bao lâu (Line 1, Line 2)
    step_in: f32,
    step_out: f32,
}

impl Timing {
    fn new(data: &Value, lines: &[Line]) -> Timing {
        let secs = |v: &Value, or: i64| v.as_i64().unwrap_or(or) as f32 / 1000.0;
        let lead = ["cd", "cd2"].map(|p| {
            let count = data["advanced"][format!("{p}_count")].as_i64().unwrap_or(3) as f32;
            count + secs(&data["advanced"][format!("{p}_duration")], 3000) + CD_END_GAP
        });
        let span = lines.iter().map(|l| {
            let start = l.segments.iter().map(|s| s.2).reduce(f32::min)?;
            let end = l.segments.iter().map(|s| s.3).reduce(f32::max)?;
            Some((start, end))
        });
        Timing {
            span: span.collect(),
            signal: lines.iter().map(|l| l.signal).collect(),
            lead,
            step_in: secs(&data["basic"]["step_in"], 1500),
            step_out: secs(&data["basic"]["step_out"], 1500),
        }
    }

    fn get(&self, n: usize) -> Option<(f32, f32)> {
        self.span.get(n).copied().flatten()
    }

    fn appear(&self, n: usize) -> Option<f32> {
        let start = self.get(n)?.0;
        Some(start - if self.signal[n] { self.lead[n % 2] } else { self.step_in })
    }

    // Sau dòng k có dạo nhạc thì trả về lúc 2 dòng cuối bắt đầu mờ
    fn break_time(&self, k: usize) -> Option<f32> {
        let end = self.get(k)?.1;
        let next = self.get(k + 1)?.0;
        if next - end < BREAK_GAP {
            return None;
        }
        let next_in = if self.signal[k + 1] { self.appear(k + 1)? } else { next };
        Some((end + self.step_out).min(next_in - 2.0 * FADE).max(end))
    }

    fn section_end(&self, k: usize) -> Option<f32> {
        let end = self.get(k)?.1;
        if k + 1 == self.span.len() { Some(end + self.step_out) } else { self.break_time(k) }
    }

    fn swap_time(&self, k: usize) -> Option<f32> {
        let (start, end) = self.get(k)?;
        Some(start + REPLACE_AT * (end - start))
    }

    fn planned_in(&self, n: usize) -> Option<f32> {
        if n < 2 {
            return self.appear(0);
        }
        if let Some(t) = self.break_time(n - 1) {
            return Some(self.appear(n)?.max(t + FADE));
        }
        if let Some(t) = self.break_time(n - 2) {
            return Some(self.appear(n - 1)?.max(t + FADE));
        }
        Some(self.swap_time(n - 1)? + FADE)
    }

    fn show_in(&self, n: usize) -> Option<f32> {
        if self.span.iter().all(Option::is_none) {
            return (n < 2).then_some(-1e9); // chưa record gì: hiện 2 dòng đầu để căn layout
        }
        self.get(n)?;
        self.planned_in(n).or_else(|| self.appear(n))
    }

    fn show_out(&self, r: usize) -> Option<f32> {
        // Dòng cuối của cụm đã record: giữ một lúc rồi mờ
        let last = |k: usize| self.get(k).filter(|_| self.get(k + 1).is_none()).map(|s| s.1 + self.step_out);
        self.section_end(r)
            .or_else(|| last(r))
            .or_else(|| self.section_end(r + 1))
            .or_else(|| last(r + 1))
            .or_else(|| if r + 2 < self.span.len() { self.swap_time(r + 1) } else { None })
            .or_else(|| self.get(r).map(|s| s.1 + self.step_out))
    }

    // Ngăn 0 chứa dòng chẵn, ngăn 1 chứa dòng lẻ. Trả về (dòng đang hiện, độ rõ 0..1)
    fn slot(&self, slot: usize, now: f32) -> Option<(usize, f32)> {
        for r in (slot..self.span.len()).step_by(2) {
            let Some(t_in) = self.show_in(r) else { continue };
            if t_in > now {
                break;
            }
            let mut alpha = ((now - t_in) / FADE).min(1.0);
            if let Some(t_out) = self.show_out(r).filter(|&t| now >= t) {
                alpha = alpha.min(1.0 - (now - t_out) / FADE);
                if alpha <= 0.0 {
                    continue;
                }
            }
            return Some((r, alpha));
        }
        None
    }
}

// ===== Phần 2: vẽ =====
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// Đo bề rộng chữ, đo rồi thì nhớ lại
struct Fonts {
    options: usvg::Options<'static>,
    widths: HashMap<String, f32>,
}

impl Fonts {
    fn new() -> Fonts {
        let mut options = usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        Fonts { options, widths: HashMap::new() }
    }

    fn width(&mut self, font: &str, text: &str) -> f32 {
        let key = format!("{font}|{text}");
        if let Some(&w) = self.widths.get(&key) {
            return w;
        }
        // Thêm dấu | ở cuối rồi trừ ra, để dấu cách cuối cũng được tính
        let measure = |t: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10000" height="1000"><text xml:space="preserve" y="500" {font}>{}|</text></svg>"#, escape(t));
            usvg::Tree::from_str(&svg, &self.options).map_or(0.0, |tree| tree.root().bounding_box().width())
        };
        let w = (measure(text) - measure("")).max(0.0);
        if self.widths.len() > 2000 {
            self.widths.clear();
        }
        self.widths.insert(key, w);
        w
    }
}

// Đã hát tới đâu (tính bằng pixel từ đầu dòng), giống wipe_boundary
fn boundary(line: &Line, font: &str, fonts: &mut Fonts, now: f32, margin: f32) -> f32 {
    let mut done = 0.0f32;
    for (n, (prefix, text, start, end)) in line.segments.iter().enumerate() {
        let left = fonts.width(font, prefix);
        let full = format!("{prefix}{text}");
        let mut right = fonts.width(font, &full);
        // Cuối từ hoặc cuối dòng thì quét luôn phần viền thò ra
        if line.segments.get(n + 1).is_none_or(|next| next.0.len() > full.len()) {
            right += margin;
        }
        if now >= *end {
            done = done.max(right);
        } else if now > *start {
            return done.max(left + (right - left) * (now - start) / (end - start));
        } else {
            return done;
        }
    }
    if line.segments.is_empty() { 0.0 } else { 1e6 }
}

// Viền: độ rộng và độ lệch của viền (Advanced stroke)
fn stroke_of(data: &Value, side: &str) -> (f32, f32, f32) {
    let fx = &data["stroke_fx"];
    let num = |key: &str| fx[format!("{side}_{key}")].as_i64().unwrap_or(0) as f32;
    let width = num("w");
    if fx[format!("{side}_enabled")] != true {
        return (width, 0.0, 0.0);
    }
    let (mut dx, mut dy) = (num("x"), num("y"));
    let angle = num("angle");
    if angle >= 0.0 {
        dx += angle.to_radians().cos() * width;
        dy -= angle.to_radians().sin() * width;
    }
    (width, dx, dy)
}

// Một lớp chữ: viền (có thể lệch) nằm dưới, ruột chữ nằm trên
fn layer(data: &Value, st: &Value, side: &str, attrs: &str, text: &str) -> String {
    let (width, dx, dy) = stroke_of(data, side);
    let color = |key: &str, or: &str| escape(st[format!("{side}_{key}")].as_str().unwrap_or(or));
    let text = escape(text);
    let mut svg = String::new();
    if width > 0.0 {
        svg = format!(
            r#"<text xml:space="preserve" transform="translate({dx} {dy})" {attrs} fill="none" stroke="{}" stroke-width="{}" stroke-linejoin="round">{text}</text>"#,
            color("stroke", "#000000"),
            width * 2.0
        );
    }
    svg.push_str(&format!(r#"<text xml:space="preserve" {attrs} fill="{}">{text}</text>"#, color("fill", "#ffffff")));
    svg
}

// Một dòng đang hiện: ảnh cần vẽ + chỗ đặt (tính theo pixel của video)
struct Slot {
    svg: [String; 2], // [chữ chưa hát, chữ đã hát]
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    clip_x: f32, // phần chữ đã hát được lộ ra: từ đâu
    clip_width: f32, // và rộng bao nhiêu
    alpha: f32,
}

// Tính 2 ngăn (Line 1, Line 2) tại thời điểm `now`
fn scene(data: &Value, lines: &[Line], now: f32, fonts: &mut Fonts) -> [Option<Slot>; 2] {
    let basic = &data["basic"];
    let timing = Timing::new(data, lines);
    let list = data["characters"].as_array().map(Vec::as_slice).unwrap_or_default();
    [0, 1].map(|slot| {
        let (row, alpha) = timing.slot(slot, now)?;
        let line = &lines[row];
        let c = list.iter().find(|c| c["name"] == line.character.as_str()).or(list.first())?;
        let st = &c["settings"];

        let family = escape(&st["font"].as_str().unwrap_or("Arial").replace('\'', ""));
        let size = st["size"].as_i64().unwrap_or(32).max(1) as f32;
        let weight = if st["bold"] == true { "bold" } else { "normal" };
        let slant = if st["italic"] == true { "italic" } else { "normal" };
        let font = format!(r#"font-family="'{family}', 'Noto Sans', 'DejaVu Sans'" font-size="{size}" font-weight="{weight}" font-style="{slant}""#);
        let aspect = st["aspect"].as_i64().unwrap_or(100).max(1) as f32 / 100.0;
        let text_width = fonts.width(&font, &line.text);

        // Ảnh của dòng chữ: chừa lề đủ cho viền, độ lệch và chữ nghiêng
        let (unsung, sung) = (stroke_of(data, "unsung"), stroke_of(data, "sung"));
        let stroke = unsung.0.max(sung.0);
        let pad_x = (size * 0.5 + stroke + unsung.1.abs().max(sung.1.abs())) * aspect;
        let pad_y = stroke + unsung.2.abs().max(sung.2.abs());
        let (origin_x, origin_y) = (pad_x, size * 1.4 + pad_y); // chỗ đặt chữ bên trong ảnh
        let width = text_width * aspect + 2.0 * pad_x;
        let height = size * 2.0 + 2.0 * pad_y;
        let svg = ["unsung", "sung"].map(|side| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><g transform="translate({origin_x} {origin_y}) scale({aspect} 1)">{}</g></svg>"#,
                layer(data, st, side, &font, &line.text)
            )
        });

        // Mép trái của dòng chữ trên video, tính theo kiểu căn lề
        let x = basic[format!("line{}_x", slot + 1)].as_i64().unwrap_or(0) as f32;
        let y = basic[format!("line{}_y", slot + 1)].as_i64().unwrap_or(0) as f32;
        let left = x - aspect * match (basic["align_mode"].as_i64().unwrap_or(0), slot) {
            (0, _) => text_width / 2.0,
            (_, 0) => 0.0,
            _ => text_width,
        };

        // Chữ đã hát lộ ra tới đâu (RTL thì lộ từ phải sang)
        let italic = if st["italic"] == true { size * 0.25 } else { 0.0 };
        let margin = stroke + unsung.1.abs() + sung.1.abs() + italic;
        let done = boundary(line, &font, fonts, now, margin);
        let (clip_x, clip_width) = if done <= 0.0 {
            (0.0, 0.0)
        } else if basic["rtl"] == true {
            let from = (origin_x + (text_width - done) * aspect).max(0.0);
            (from, width - from)
        } else {
            (0.0, (origin_x + done * aspect).min(width))
        };
        Some(Slot { svg, x: left - origin_x, y: y - origin_y, width, height, clip_x, clip_width, alpha })
    })
}

// Vẽ SVG thành ảnh, phóng theo `scale`
fn draw(svg: &str, options: &usvg::Options, scale: f32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(svg, options).ok()?;
    let size = tree.size();
    let mut pixmap = tiny_skia::Pixmap::new((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

// ===== Phần 3: gom dữ liệu từ app =====
// Ghép mỗi dòng lyrics với các khối của nó trên timeline
fn collect(rows: &VecModel<LyricRow>, timeline: &Timeline) -> Vec<Line> {
    let mut blocks = timeline.blocks(rows); // (chữ, bắt đầu, kết thúc, dòng số mấy)
    blocks.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut character = String::new();
    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if !row.character.is_empty() {
            character = row.character.to_string(); // character giữ cho tới khi đổi
        }
        let mine: Vec<_> = blocks.iter().filter(|b| b.3 == i).collect();
        // Chữ nào là chữ cuối của một từ (phía sau có dấu cách)
        let ends: Vec<bool> = row
            .raw
            .split_whitespace()
            .flat_map(|word| {
                let parts = word.split('/').filter(|p| !p.is_empty()).count();
                (0..parts).map(move |k| k + 1 == parts)
            })
            .collect();
        let mut full = String::new();
        let mut segments = Vec::new();
        for (n, b) in mine.iter().enumerate() {
            segments.push((full.clone(), b.0.clone(), b.1, b.2));
            full.push_str(&b.0);
            let ends_word = ends.len() != mine.len() || ends[n];
            if ends_word && n + 1 < mine.len() {
                full.push(' ');
            }
        }
        let text = if mine.is_empty() { row.line.to_string() } else { full };
        lines.push(Line { text, character: character.clone(), signal: row.has_signal, segments });
    }
    lines
}

// Đổi ảnh của tiny-skia thành ảnh của Slint
fn to_image(p: tiny_skia::Pixmap) -> slint::Image {
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(p.data(), p.width(), p.height());
    slint::Image::from_rgba8_premultiplied(buffer)
}

pub fn setup(window: &MainWindow, rows: Rc<VecModel<LyricRow>>, timeline: Timeline, settings: Settings) -> slint::Timer {
    let mut fonts = Fonts::new();
    // Kho ảnh đã vẽ: mỗi dòng chữ chỉ vẽ một lần
    let mut cache: HashMap<(String, u32), (slint::Image, f32, f32)> = HashMap::new();
    let views = Rc::new(VecModel::from(vec![LineView::default(), LineView::default()]));
    window.set_line_views(ModelRc::from(views.clone()));
    let weak = window.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(window) = weak.upgrade() else { return };
        let lines = collect(&rows, &timeline);
        let now = window.get_position(); // vị trí playhead (giây)
        let slots = settings.with_data(|data| scene(data, &lines, now, &mut fonts));
        // 1 pixel của video bằng bao nhiêu pixel trên màn hình
        let scale = window.get_preview_width() * window.window().scale_factor() / window.get_video_res_width() as f32;
        if scale <= 0.0 {
            return;
        }
        for (i, slot) in slots.into_iter().enumerate() {
            let mut view = LineView::default(); // ngăn trống: trong suốt
            if let Some(slot) = slot {
                let mut picture = |svg: &String| {
                    let key = (svg.clone(), scale.to_bits());
                    if let Some(found) = cache.get(&key) {
                        return found.clone();
                    }
                    let made = draw(svg, &fonts.options, scale).map_or_else(Default::default, |p| {
                        let (w, h) = (p.width() as f32 / scale, p.height() as f32 / scale);
                        (to_image(p), w, h)
                    });
                    if cache.len() >= 32 {
                        cache.clear();
                    }
                    cache.insert(key, made.clone());
                    made
                };
                let (unsung, width, height) = picture(&slot.svg[0]);
                let (sung, ..) = picture(&slot.svg[1]);
                view = LineView {
                    unsung,
                    sung,
                    x: slot.x,
                    y: slot.y,
                    width,
                    height,
                    clip_x: slot.clip_x,
                    clip_width: slot.clip_width,
                    alpha: slot.alpha,
                };
            }
            // Chỉ báo cho màn hình khi có gì đổi
            if views.row_data(i).as_ref() != Some(&view) {
                views.set_row_data(i, view);
            }
        }
    });
    timer
}