// Vẽ lyrics lên khung Video Preview
use crate::settings::Settings;
use crate::timeline::{blocks_of, Timeline};
use crate::{LineView, LyricRow, MainWindow, MarkView};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{rc::Rc, time::Duration};
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

const FADE: f32 = 0.25; // thời gian fade của countdown (giây)

// Thời gian fade in (hoặc fade out) của dòng lyrics, tính bằng giây
pub(crate) fn line_fade(data: &Value) -> f32 {
    let adv = &data["advanced"];
    let ms = if adv["transition_type"].as_i64() == Some(0) { 0 } else { adv["transition_duration"].as_i64().unwrap_or(500) };
    (ms as f32 / 2000.0).max(0.001) // chia đôi: nửa mờ ra, nửa hiện vào. None = gần như 0 (đổi ngay)
}
const REPLACE_AT: f32 = 0.3; // dòng kế hát được 30% thì dòng cũ mới đổi
const BREAK_GAP: f32 = 4.0; // lặng từ 4 giây trở lên là dạo nhạc
const CD_END_GAP: f32 = 0.5;

// Một dòng lyrics kèm các khối đã record
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) character: String,
    pub(crate) signal: bool,
    pub(crate) indicator: bool, // có Character Indicator không
    pub(crate) segments: Vec<(String, String, f32, f32)>, // (chữ đứng trước, chữ này, bắt đầu, kết thúc)
}

// ===== Phần 1: lúc nào hiện dòng nào (giống slot_state của main.py) =====
struct Timing {
    span: Vec<Option<(f32, f32)>>, // (lúc bắt đầu hát, lúc hát xong); None = chưa record
    signal: Vec<bool>,
    lead: [f32; 2], // countdown hiện trước lúc hát bao lâu (Line 1, Line 2)
    step_in: f32,
    step_out: f32,
    fade: f32, // fade của dòng lyrics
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
            fade: line_fade(data),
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
        Some((end + self.step_out).min(next_in - 2.0 * self.fade).max(end))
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
            return Some(self.appear(n)?.max(t + self.fade));
        }
        if let Some(t) = self.break_time(n - 2) {
            return Some(self.appear(n - 1)?.max(t + self.fade));
        }
        Some(self.swap_time(n - 1)? + self.fade)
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
            let mut alpha = ((now - t_in) / self.fade).min(1.0);
            if let Some(t_out) = self.show_out(r).filter(|&t| now >= t) {
                alpha = alpha.min(1.0 - (now - t_out) / self.fade);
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
pub(crate) struct Fonts {
    pub(crate) options: usvg::Options<'static>,
    widths: HashMap<String, f32>,
    inks: HashMap<String, (f32, f32, f32, f32)>, // hình bao của nét chữ: (trái, trên, rộng, cao), tính từ chỗ đặt chữ
}

impl Fonts {
    pub(crate) fn new() -> Fonts {
        let mut options = usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        Fonts { options, widths: HashMap::new(), inks: HashMap::new() }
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

    // Hình bao của nét chữ (giống tightBoundingRect của Qt), đo rồi nhớ lại
    // Vẽ chữ ra ảnh rồi tìm pixel đậm xa nhất mỗi phía, nên chỉ tính phần nét chữ thật sự
    fn ink(&mut self, font: &str, text: &str, size: f32) -> (f32, f32, f32, f32) {
        let key = format!("{font}|{text}");
        if let Some(&found) = self.inks.get(&key) {
            return found;
        }
        const ZOOM: f32 = 2.0; // vẽ to gấp đôi cho đo chính xác hơn
        let (w, h) = ((size * 2.0 * text.chars().count().max(1) as f32 + 20.0).ceil(), (size * 4.0).ceil());
        let (ox, oy) = (size, size * 2.5); // chỗ đặt chữ (đường nền) trong ảnh
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><text xml:space="preserve" x="{ox}" y="{oy}" {font} fill="black">{}</text></svg>"#, escape(text));
        let mut found = (0.0, 0.0, 0.0, 0.0);
        if let Some(pixmap) = draw(&svg, &self.options, ZOOM) {
            let width = pixmap.width() as usize;
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            for (i, pixel) in pixmap.pixels().iter().enumerate() {
                if pixel.alpha() >= 128 {
                    let (x, y) = (i % width, i / width);
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
            if x0 != usize::MAX {
                found = (x0 as f32 / ZOOM - ox, y0 as f32 / ZOOM - oy, (x1 - x0 + 1) as f32 / ZOOM, (y1 - y0 + 1) as f32 / ZOOM);
            }
        }
        if self.inks.len() > 500 {
            self.inks.clear();
        }
        self.inks.insert(key, found);
        found
    }

    // Chiều cao chữ hoa (capHeight của Qt). Đo không được thì lấy 0.7 cỡ chữ
    fn cap_height(&mut self, font: &str, size: f32) -> f32 {
        let h = self.ink(font, "H", size).3;
        if h > 0.0 { h } else { size * 0.7 }
    }
}

// Ảnh riêng của người dùng (Custom Image), mở rồi thì nhớ lại. Không mở được thì là None
#[derive(Default)]
struct Pictures(HashMap<String, Option<slint::Image>>);

impl Pictures {
    fn get(&mut self, path: &str) -> Option<slint::Image> {
        if path.is_empty() {
            return None;
        }
        self.0.entry(path.to_string()).or_insert_with(|| slint::Image::load_from_path(Path::new(path)).ok()).clone()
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

// Một hình nhỏ: chấm countdown hoặc character indicator (số đo tính theo pixel của video)
pub(crate) struct Mark {
    pub(crate) svg: String, // hình tròn vẽ bằng SVG (rỗng nếu dùng ảnh riêng)
    pub(crate) picture: Option<String>, // đường dẫn ảnh riêng của người dùng
    pub(crate) cx: f32, // tâm
    pub(crate) cy: f32,
    pub(crate) size: f32, // cạnh của hộp chứa hình
    pub(crate) alpha: f32,
}

// Hình tròn có viền, có thể có số nằm giữa: (font, chữ số, cỡ chữ)
fn dot(fonts: &mut Fonts, fill: &str, stroke: &str, radius: f32, border: f32, digits: Option<(&str, &str, f32)>, cx: f32, cy: f32, alpha: f32) -> Mark {
    let half = radius + border;
    // Có số thì chừa chỗ rộng hơn, để số to hơn chấm cũng không bị cắt
    let size = match digits {
        Some((_, _, font_size)) => (2.0 * half).max(font_size * 2.0),
        None => 2.0 * half,
    };
    let c = size / 2.0;
    let (fill, stroke) = (escape(fill), escape(stroke));
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}"><circle cx="{c}" cy="{c}" r="{half}" fill="{stroke}"/><circle cx="{c}" cy="{c}" r="{radius}" fill="{fill}"/>"#
    );
    if let Some((attrs, text, font_size)) = digits {
        // Số nằm chính giữa chấm: lấy tâm hình bao của số làm mốc
        let (x, y, w, h) = fonts.ink(attrs, text, font_size);
        let (tx, ty) = (c - (x + w / 2.0), c - (y + h / 2.0));
        svg.push_str(&format!(r#"<text xml:space="preserve" x="{tx}" y="{ty}" {attrs} fill="{stroke}">{}</text>"#, escape(text)));
    }
    svg.push_str("</svg>");
    Mark { svg, picture: None, cx, cy, size, alpha }
}

fn image_mark(path: String, cx: f32, cy: f32, size: f32, alpha: f32) -> Mark {
    Mark { svg: String::new(), picture: Some(path), cx, cy, size, alpha }
}

fn font_attrs(family: &str, size: f32, bold: bool, italic: bool) -> String {
    let family = escape(&family.replace('\'', ""));
    let weight = if bold { "bold" } else { "normal" };
    let slant = if italic { "italic" } else { "normal" };
    format!(r#"font-family="'{family}', 'Noto Sans', 'DejaVu Sans'" font-size="{size}" font-weight="{weight}" font-style="{slant}""#)
}

// Style của character (font, màu, Character Indicator...). Không tìm thấy thì lấy character đầu tiên
fn settings_of<'a>(data: &'a Value, name: &str) -> Option<&'a Value> {
    let list = data["characters"].as_array()?;
    let c = list.iter().find(|c| c["name"] == name).or(list.first())?;
    Some(&c["settings"])
}

// Một dòng đang hiện: ảnh cần vẽ + chỗ đặt (tính theo pixel của video)
pub(crate) struct Slot {
    pub(crate) svg: [String; 2], // [chữ chưa hát, chữ đã hát]
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) clip_x: f32, // phần chữ đã hát được lộ ra: từ đâu
    pub(crate) clip_width: f32, // và rộng bao nhiêu
    pub(crate) alpha: f32,
    left: f32, // mép trái và mép phải của chữ trên video (countdown Line 2 bám theo)
    right: f32,
    text_cy: f32, // giữa chiều cao chữ hoa
    ci: Option<Mark>, // Character Indicator của dòng này
}

// Tất cả những gì hiện trên preview tại một thời điểm
pub(crate) struct Scene {
    pub(crate) slots: Vec<Option<Slot>>, // 2 ngăn cho mỗi cặp dòng
    pub(crate) marks: Vec<Mark>, // Character Indicator và chấm countdown
}

// Tính 2 ngăn (Line 1, Line 2) và các chấm tại thời điểm `now`
// `has_picture`: ảnh riêng ở đường dẫn này có dùng được không (preview và export tự đọc ảnh theo cách của mình)
pub(crate) fn scene(data: &Value, lines: &[Line], now: f32, fonts: &mut Fonts, has_picture: &mut dyn FnMut(&str) -> bool) -> Scene {
    let basic = &data["basic"];
    let timing = Timing::new(data, lines);
    let mut slots = [0, 1].map(|slot| {
        let (row, alpha) = timing.slot(slot, now)?;
        let line = &lines[row];
        let st = settings_of(data, &line.character)?;

        let family = st["font"].as_str().unwrap_or("Arial");
        let size = st["size"].as_i64().unwrap_or(32).max(1) as f32;
        let font = font_attrs(family, size, st["bold"] == true, st["italic"] == true);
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
        let right = left + text_width * aspect;
        let cap = fonts.cap_height(&font, size);
        let text_cy = y - cap / 2.0;

        // Character Indicator: hình tròn (hoặc ảnh) nằm bên trái hoặc bên phải chữ
        let mut ci = None;
        if line.indicator {
            let side = st["ci_size"].as_i64().unwrap_or(40).max(1) as f32;
            let image = if st["ci_type"].as_i64() == Some(1) { st["ci_image"].as_str().filter(|p| has_picture(p)).map(String::from) } else { None };
            let border = if image.is_some() { 0.0 } else { st["ci_stroke"].as_i64().unwrap_or(2) as f32 };
            let radius = side / 2.0;
            let gap = (side * 0.3).max(6.0);
            let cx = if st["ci_align"].as_i64().unwrap_or(0) == 0 { left - gap - radius - border } else { right + gap + radius + border };
            ci = Some(match image {
                Some(image) => image_mark(image, cx, text_cy, side, alpha),
                None => dot(fonts, st["sung_fill"].as_str().unwrap_or("#ffff00"), st["sung_stroke"].as_str().unwrap_or("#000000"), radius, border, None, cx, text_cy, alpha),
            });
        }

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
        Some(Slot { svg, x: left - origin_x, y: y - origin_y, width, height, clip_x, clip_width, alpha, left, right, text_cy, ci })
    });
    let mut marks = Vec::new();
    for slot in slots.iter_mut().flatten() {
        marks.extend(slot.ci.take());
    }
    marks.extend(countdowns(data, lines, &timing, &slots, now, fonts, has_picture));
    Scene { slots: slots.into(), marks }
}

// Cả 2 cặp: Line 3 + 4 tính y như Line 1 + 2, chỉ khác bộ settings
pub(crate) fn scene_all(data: &Value, lines: &[Vec<Line>; 2], now: f32, fonts: &mut Fonts, has_picture: &mut dyn FnMut(&str) -> bool) -> Scene {
    let mut all = scene(data, &lines[0], now, fonts, has_picture);
    if data["pair2"]["enabled"] == true {
        let second = scene(&data["pair2"], &lines[1], now, fonts, has_picture);
        all.slots.extend(second.slots);
        all.marks.extend(second.marks);
    }
    all
}

// Các chấm countdown đang hiện (giống countdown_state + paint_countdowns của main.py)
fn countdowns(data: &Value, lines: &[Line], timing: &Timing, slots: &[Option<Slot>; 2], now: f32, fonts: &mut Fonts, has_picture: &mut dyn FnMut(&str) -> bool) -> Vec<Mark> {
    let adv = &data["advanced"];
    let mut marks = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        if !line.signal {
            continue;
        }
        let (Some(t_in), Some((start, _))) = (timing.appear(n), timing.get(n)) else { continue };
        let end = start - CD_END_GAP;
        if !(t_in <= now && now < end) {
            continue;
        }
        let side = n % 2; // dòng chẵn = Line 1, dòng lẻ = Line 2
        let p = if side == 0 { "cd" } else { "cd2" };
        let num = |key: &str, or: i64| adv[format!("{p}_{key}")].as_i64().unwrap_or(or) as f32;
        let (total, mode, direction) = (num("count", 3) as i32, num("type", 0) as i32, num("direction", 0) as i32);
        let (x, y, size, border) = (num("x", 0), num("y", 0), num("size", 50).max(1.0), num("stroke_w", 2));

        // Còn mấy chấm, và độ rõ của countdown / của chấm cuối
        let remain = end - now;
        let visible = total.min(remain.ceil() as i32);
        let (mut alpha, mut last_alpha) = (1.0, 1.0);
        if num("transition", 0) == 1.0 {
            alpha = ((now - t_in) / FADE).min(1.0);
            last_alpha = ((remain - (visible - 1) as f32) / FADE).clamp(0.0, 1.0);
        }
        if side == 1 {
            // Countdown Line 2 đi cùng câu ở ngăn 2: câu đó mờ thì nó mờ theo
            let Some(slot) = &slots[1] else { continue };
            alpha *= slot.alpha;
        }
        if visible <= 0 || alpha <= 0.0 {
            continue;
        }

        let fill = if num("color_mode", 1) == 1.0 {
            settings_of(data, &line.character).and_then(|s| s["sung_fill"].as_str()).unwrap_or("#ffffff").to_string()
        } else {
            adv[format!("{p}_fill")].as_str().unwrap_or("#ffffff").to_string()
        };
        let stroke = adv[format!("{p}_stroke")].as_str().unwrap_or("#000000").to_string();
        let radius = size / 2.0;
        let spacing = size * 1.5;

        // Chấm số i nằm ở base + i * spacing
        // Line 1: X, Y cố định. Line 2: bám theo chữ ở ngăn 2 (Left to Right = bên trái chữ, Right to Left = bên phải chữ)
        let count = if mode == 2 { 1 } else { total }; // Countdown Numbers chỉ có 1 hình tròn
        // "Based on the line": chấm đầu thẳng mép trái của câu, nằm phía trên chữ
        let (x, y) = if side == 0 && num("pos", 0) == 0.0 {
            let Some(st) = settings_of(data, &line.character) else { continue };
            let text_size = st["size"].as_i64().unwrap_or(32).max(1) as f32;
            let attrs = font_attrs(st["font"].as_str().unwrap_or("Arial"), text_size, st["bold"] == true, st["italic"] == true);
            let aspect = st["aspect"].as_i64().unwrap_or(100).max(1) as f32 / 100.0;
            let basic = &data["basic"];
            let at = |key: &str| basic[key].as_i64().unwrap_or(0) as f32;
            let centered = basic["align_mode"].as_i64().unwrap_or(0) == 0;
            let left = at("line1_x") - if centered { aspect * fonts.width(&attrs, &line.text) / 2.0 } else { 0.0 };
            let top = at("line1_y") - fonts.cap_height(&attrs, text_size);
            (left + radius + border, top - 0.4 * text_size - radius - border)
        } else {
            (x, y)
        };
        let (base, cy) = match &slots[1] {
            _ if side == 0 => (x, y),
            Some(slot) if direction == 0 => (slot.left - x - radius - border - (count - 1) as f32 * spacing, slot.text_cy + y),
            Some(slot) => (slot.right + x + radius + border, slot.text_cy + y),
            None => continue,
        };

        let font = font_attrs(adv[format!("{p}_font")].as_str().unwrap_or("Arial"), num("font_size", 32), adv[format!("{p}_bold")] == true, adv[format!("{p}_italic")] == true);
        let font_size = num("font_size", 32);

        if mode == 2 {
            // Countdown Numbers: 1 hình tròn, số đổi thẳng, chỉ mờ đi ở số cuối
            let a = alpha * if visible == 1 { last_alpha } else { 1.0 };
            let number = visible.to_string();
            marks.push(dot(fonts, &fill, &stroke, radius, border, Some((font.as_str(), number.as_str(), font_size)), base, cy, a));
            continue;
        }
        let image: Option<String> = if mode == 1 { adv[format!("{p}_image")].as_str().filter(|p| has_picture(p)).map(String::from) } else { None };
        // Left to Right: chấm bên trái biến mất trước. Right to Left: chấm bên phải biến mất trước
        let (range, vanishing) = if direction == 0 { (total - visible..total, total - visible) } else { (0..visible, visible - 1) };
        for i in range {
            let a = if i == vanishing { alpha * last_alpha } else { alpha };
            let cx = base + i as f32 * spacing;
            if let Some(image) = &image {
                marks.push(image_mark(image.clone(), cx, cy, size, a));
                continue;
            }
            // Countdown Numbers (Line): có số nằm trong chấm
            let number = (if direction == 0 { total - i } else { i + 1 }).to_string();
            let digits = (mode == 3).then_some((font.as_str(), number.as_str(), font_size));
            marks.push(dot(fonts, &fill, &stroke, radius, border, digits, cx, cy, a));
        }
    }
    marks
}

// Vẽ SVG thành ảnh, phóng theo `scale`
pub(crate) fn draw(svg: &str, options: &usvg::Options, scale: f32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(svg, options).ok()?;
    let size = tree.size();
    let mut pixmap = tiny_skia::Pixmap::new((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

// ===== Record mode (giống nhánh `if self.record_mode` trong paint_scene của main.py) =====
const REC_X: f32 = 60.0; // cách mép TRÁI video (pixel video)
const REC_BOTTOM: [f32; 2] = [200.0, 100.0]; // cách mép DƯỚI video: [dòng trên, dòng dưới]
const REC_STROKE: [&str; 3] = ["#ff0000", "#ffffff", "#006e1e"]; // viền: chưa record / đang record / đã record

// Các phần của 1 dòng lúc record: (chữ đứng trước, chữ này, trạng thái 0 = chưa, 1 = đang, 2 = xong)
// Trả về cả câu ghép lại và danh sách phần. `current` là chữ đang record (None = chưa chữ nào)
fn record_pieces(row: &LyricRow, by_word: bool, current: Option<usize>) -> (String, Vec<(String, String, u8)>) {
    // (chữ, có phải chữ cuối của một từ không)
    let mut units: Vec<(String, bool)> = Vec::new();
    if by_word {
        for word in row.raw.split_whitespace() {
            let parts: Vec<&str> = word.split('/').filter(|p| !p.is_empty()).collect();
            for (k, part) in parts.iter().enumerate() {
                units.push((part.to_string(), k + 1 == parts.len()));
            }
        }
    }
    if units.is_empty() {
        units.push((row.line.to_string(), true)); // Line by line: cả câu là 1 phần
    }
    let mut full = String::new();
    let mut pieces = Vec::new();
    for (n, (text, ends_word)) in units.iter().enumerate() {
        let state = match current {
            Some(c) if n < c => 2,
            Some(c) if n == c => 1,
            _ => 0,
        };
        pieces.push((full.clone(), text.clone(), state));
        full.push_str(text);
        if *ends_word && n + 1 < units.len() {
            full.push(' ');
        }
    }
    (full, pieces)
}

// Chữ trắng, viền dày 4 (2 mỗi bên) màu `stroke`
fn record_text(font: &str, text: &str, stroke: &str) -> String {
    let text = escape(text);
    format!(
        r##"<text xml:space="preserve" {font} fill="none" stroke="{stroke}" stroke-width="4" stroke-linejoin="round">{text}</text><text xml:space="preserve" {font} fill="#ffffff">{text}</text>"##
    )
}

// Một dòng lúc record. `slot` 0 là dòng trên, 1 là dòng dưới
fn record_slot(data: &Value, character: &str, row: &LyricRow, slot: usize, by_word: bool, current: Option<usize>, video_h: f32, fonts: &mut Fonts) -> Option<Slot> {
    let (text, pieces) = record_pieces(row, by_word, current);
    if text.is_empty() {
        return None;
    }
    // Chỉ cỡ chữ lấy theo character của dòng, font và màu cố định
    let size = settings_of(data, character)?["size"].as_i64().unwrap_or(32).max(1) as f32;
    let font = font_attrs("Noto Sans", size, true, false);
    let text_width = fonts.width(&font, &text);
    let (pad_x, pad_y) = (size * 0.5 + 2.0, 2.0);
    let (origin_x, origin_y) = (pad_x, size * 1.4 + pad_y);
    let (width, height) = (text_width + 2.0 * pad_x, size * 2.0 + 2.0 * pad_y);

    // Vùng của từng trạng thái: từ đầu chữ trước tới cuối chữ này
    let mut clips = [String::new(), String::new(), String::new()];
    for (n, (prefix, piece, state)) in pieces.iter().enumerate() {
        if *state == 0 {
            continue;
        }
        let left = if prefix.is_empty() { -1000.0 } else { fonts.width(&font, prefix) };
        let right = if n + 1 == pieces.len() { 1_000_000.0 } else { fonts.width(&font, &format!("{prefix}{piece}")) };
        clips[*state as usize].push_str(&format!(r#"<rect x="{left}" y="-1000" width="{}" height="2000"/>"#, right - left));
    }
    // Lớp dưới: cả câu viền đỏ. Lớp trên: chỉ phần đang record (viền trắng) và đã record (viền xanh)
    let mut over = String::new();
    for state in [1, 2] {
        if !clips[state].is_empty() {
            over.push_str(&format!(
                r#"<clipPath id="c{state}">{}</clipPath><g clip-path="url(#c{state})">{}</g>"#,
                clips[state],
                record_text(&font, &text, REC_STROKE[state])
            ));
        }
    }
    let wrap = |inner: String| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><g transform="translate({origin_x} {origin_y})">{inner}</g></svg>"#)
    };
    let svg = [wrap(record_text(&font, &text, REC_STROKE[0])), wrap(over)];
    Some(Slot {
        svg,
        x: REC_X - origin_x,
        y: video_h - REC_BOTTOM[slot] - origin_y,
        width,
        height,
        clip_x: 0.0,
        clip_width: width, // lớp trên hiện nguyên, phần nào lộ ra đã cắt bằng clipPath trong SVG
        alpha: 1.0,
        left: REC_X,
        right: REC_X + text_width,
        text_cy: 0.0,
        ci: None,
    })
}

// Lúc record chỉ có 2 dòng: dòng đang record và dòng kế (giống refresh_preview_text của main.py)
fn record_scene(data: &Value, rows: &VecModel<LyricRow>, view: (usize, Option<usize>, bool), video_h: f32, fonts: &mut Fonts) -> [Option<Slot>; 2] {
    let (first, current, by_word) = view;
    let mut slots = [None, None];
    let mut character = String::new();
    for (i, row) in rows.iter().enumerate().take(first + 2) {
        if !row.character.is_empty() {
            character = row.character.to_string(); // character giữ cho tới khi đổi
        }
        if i >= first {
            let k = i - first;
            slots[k] = record_slot(data, &character, &row, k, by_word, if k == 0 { current } else { None }, video_h, fonts);
        }
    }
    slots
}

// ===== Phần 3: gom dữ liệu từ app =====
// Ghép mỗi dòng lyrics với các khối của nó trên timeline
pub(crate) fn collect(timeline: &Timeline) -> [Vec<Line>; 2] {
    timeline.parts().map(|(rows, states)| collect_pair(&rows, blocks_of(&rows, &states)))
}

// blocks: (chữ, bắt đầu, kết thúc, dòng số mấy)
fn collect_pair(rows: &[LyricRow], mut blocks: Vec<(String, f32, f32, usize)>) -> Vec<Line> {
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
        lines.push(Line { text, character: character.clone(), signal: row.has_signal, indicator: row.has_indicator, segments });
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
    let mut font_gen = settings.font_generation();
    let mut pics = Pictures::default();
    // Kho ảnh đã vẽ: mỗi dòng chữ chỉ vẽ một lần
    let mut cache: HashMap<(String, u32), (slint::Image, f32, f32)> = HashMap::new();
    // Ảnh của các chấm (nhỏ nên nhớ riêng) và danh sách chấm đang hiện
    let mut mark_cache: HashMap<(String, u32), slint::Image> = HashMap::new();
    let mut shown: Vec<MarkView> = Vec::new();
    let marks_model = Rc::new(VecModel::<MarkView>::default());
    window.set_mark_views(ModelRc::from(marks_model.clone()));
    let views = Rc::new(VecModel::from(vec![LineView::default(); 4]));
    window.set_line_views(ModelRc::from(views.clone()));
    let weak = window.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(window) = weak.upgrade() else { return };
        // Người dùng bấm Refresh font: nạp lại font hệ thống và xóa các hình chữ đã vẽ bằng font cũ
        if settings.font_generation() != font_gen {
            font_gen = settings.font_generation();
            fonts = Fonts::new();
            cache.clear();
            mark_cache.clear();
        }
        // Đang record: chỉ vẽ 2 dòng record, không có chấm countdown hay character indicator
        let (slots, marks) = if window.get_recording() {
            let view = timeline.record_view();
            let video_h = window.get_video_res_height() as f32;
            let second = timeline.pair() == 1;
            let slots = settings.with_data(|data| {
                let data = if second && data["pair2"].is_object() { &data["pair2"] } else { data };
                record_scene(data, &rows, view, video_h, &mut fonts)
            });
            (Vec::from(slots), Vec::new())
        } else {
            let lines = collect(&timeline);
            let now = window.get_position(); // vị trí playhead (giây)
            let Scene { slots, marks } = settings.with_data(|data| scene_all(data, &lines, now, &mut fonts, &mut |path| pics.get(path).is_some()));
            (slots, marks)
        };
        // 1 pixel của video bằng bao nhiêu pixel trên màn hình
        let scale = window.get_preview_width() * window.window().scale_factor() / window.get_video_res_width() as f32;
        if scale <= 0.0 {
            return;
        }
        let mut slots = slots;
        slots.resize_with(4, || None);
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

        // Character Indicator và chấm countdown
        let mut next = Vec::new();
        for mark in marks {
            let source = match &mark.picture {
                Some(path) => pics.get(path).unwrap_or_default(),
                None => {
                    let key = (mark.svg.clone(), scale.to_bits());
                    if let Some(found) = mark_cache.get(&key) {
                        found.clone()
                    } else {
                        let made = draw(&mark.svg, &fonts.options, scale).map(to_image).unwrap_or_default();
                        if mark_cache.len() >= 64 {
                            mark_cache.clear();
                        }
                        mark_cache.insert(key, made.clone());
                        made
                    }
                }
            };
            next.push(MarkView { source, x: mark.cx - mark.size / 2.0, y: mark.cy - mark.size / 2.0, width: mark.size, height: mark.size, alpha: mark.alpha });
        }
        if next != shown {
            marks_model.set_vec(next.clone());
            shown = next;
        }
    });
    timer
}