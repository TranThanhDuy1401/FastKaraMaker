// Vẽ từng khung hình cho Export: ảnh nền -> logo -> chữ -> chấm countdown / character indicator
// Dùng lại phần tính toán của preview.rs (scene), chỉ khác là vẽ vào ảnh trong RAM chứ không lên màn hình
use crate::preview::{draw, scene_all, Fonts, Line, Scene};
use resvg::tiny_skia::{BlendMode, Color, FillRule, FilterQuality, Mask, PathBuilder, Pixmap, PixmapPaint, Rect, Transform};
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

// Mọi thứ cần để vẽ (đều gửi sang thread phụ được)
pub struct Job {
    pub ffmpeg: String, // ffmpeg dùng để đọc ảnh
    pub data: Value, // settings của project
    pub lines: [Vec<Line>; 2], // [Line 1 + 2, Line 3 + 4]
    pub width: u32,
    pub height: u32,
    pub image: Option<PathBuf>, // ảnh nền
    pub logo: Option<PathBuf>,
    pub background: Option<(u8, u8, u8)>, // None = nền trong suốt, Some = tô màu này (Key Color)
}

type Cache = HashMap<String, Option<Arc<Pixmap>>>;

// Ảnh nền / logo đã co sẵn theo cỡ khung, để mỗi khung chỉ cần dán
struct Layer {
    pixmap: Pixmap,
    transform: Transform,
    opacity: f32,
    quality: FilterQuality,
}

pub struct Renderer {
    job: Job,
    fonts: Fonts,
    svgs: Cache,     // SVG -> hình đã vẽ (cỡ 1:1 với video)
    pictures: Cache, // đường dẫn -> ảnh riêng (Custom Image của countdown / indicator)
    layers: Vec<Layer>,
    canvas: Pixmap,
    bytes: Vec<u8>, // khung vừa vẽ, dạng RGBA alpha thẳng như ffmpeg cần
    last: Option<u64>,
}

// Đọc ảnh: SVG thì tự vẽ, còn lại nhờ ffmpeg (giống media.rs)
pub fn load_pixmap(ffmpeg: &str, path: &Path) -> Option<Pixmap> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let tree = usvg::Tree::from_data(&std::fs::read(path).ok()?, &usvg::Options::default()).ok()?;
        let size = tree.size();
        let mut pixmap = Pixmap::new(size.width().ceil() as u32, size.height().ceil() as u32)?;
        resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
        return Some(pixmap);
    }
    let out = crate::proc::command(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-an", "-pix_fmt", "rgba", "-f", "image2pipe", "-c:v", "png", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Pixmap::decode_png(&out.stdout).ok()
}

fn picture(cache: &mut Cache, ffmpeg: &str, path: &str) -> Option<Arc<Pixmap>> {
    if path.is_empty() {
        return None;
    }
    cache.entry(path.to_string()).or_insert_with(|| load_pixmap(ffmpeg, Path::new(path)).map(Arc::new)).clone()
}

fn rendered(cache: &mut Cache, options: &usvg::Options, svg: &str) -> Option<Arc<Pixmap>> {
    if let Some(found) = cache.get(svg) {
        return found.clone();
    }
    let made = draw(svg, options, 1.0).map(Arc::new);
    if cache.len() >= 64 {
        cache.clear();
    }
    cache.insert(svg.to_string(), made.clone());
    made
}

// Hình vừa khung (giữ tỉ lệ) rồi mới áp scale X/Y và vị trí, giống LayerImage trên preview
fn prepare(ffmpeg: &str, path: &Path, data: &Value, name: &str, width: u32, height: u32) -> Option<Layer> {
    let source = load_pixmap(ffmpeg, path)?;
    let l = &data["layers"][name];
    let num = |key: &str, default: f32| l[key].as_f64().map_or(default, |v| v as f32);
    let (x, y) = (num("x", width as f32 / 2.0), num("y", height as f32 / 2.0));
    let (scale_x, scale_y, opacity) = (num("scale_x", 100.0) / 100.0, num("scale_y", 100.0) / 100.0, num("opacity", 100.0) / 100.0);
    let (iw, ih) = (source.width() as f32, source.height() as f32);
    let fit = (width as f32 / iw).min(height as f32 / ih);
    let (w, h) = (iw * fit * scale_x, ih * fit * scale_y);
    let (left, top) = (x - w / 2.0, y - h / 2.0);
    let (tw, th) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
    let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
    // Co sẵn một lần. Hình quá to (scale rất lớn) thì để mỗi khung tự co cho đỡ tốn RAM
    if (tw as u64) * (th as u64) <= 40_000_000 {
        let mut scaled = Pixmap::new(tw, th)?;
        scaled.draw_pixmap(0, 0, source.as_ref(), &paint, Transform::from_scale(tw as f32 / iw, th as f32 / ih), None);
        let transform = Transform::from_translate(left.round(), top.round());
        return Some(Layer { pixmap: scaled, transform, opacity, quality: FilterQuality::Nearest });
    }
    let transform = Transform::from_row(w / iw, 0.0, 0.0, h / ih, left, top);
    Some(Layer { pixmap: source, transform, opacity, quality: FilterQuality::Bicubic })
}

// Hai khung giống hệt nhau (khoảng lặng, chữ đứng yên) thì khỏi vẽ lại
fn signature(scene: &Scene) -> u64 {
    let mut h = DefaultHasher::new();
    for slot in &scene.slots {
        match slot {
            None => 0u8.hash(&mut h),
            Some(s) => {
                1u8.hash(&mut h);
                s.svg.hash(&mut h);
                for v in [s.x, s.y, s.width, s.height, s.clip_x, s.clip_width, s.alpha] {
                    v.to_bits().hash(&mut h);
                }
            }
        }
    }
    for m in &scene.marks {
        m.svg.hash(&mut h);
        m.picture.hash(&mut h);
        for v in [m.cx, m.cy, m.size, m.alpha] {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

impl Renderer {
    pub fn new(job: Job) -> Option<Renderer> {
        let canvas = Pixmap::new(job.width, job.height)?;
        let mut layers = Vec::new();
        // Key Color nằm trước ảnh nền và logo (chỉ chữ nằm trên nó), mà nó đặc nên che hết: khỏi nạp ảnh cho đỡ tốn
        if job.background.is_none() {
            for (path, name) in [(&job.image, "image"), (&job.logo, "logo")] {
                if let Some(path) = path {
                    layers.extend(prepare(&job.ffmpeg, path, &job.data, name, job.width, job.height));
                }
            }
        }
        let bytes = vec![0; job.width as usize * job.height as usize * 4];
        Some(Renderer { fonts: Fonts::new(), svgs: Cache::new(), pictures: Cache::new(), layers, canvas, bytes, last: None, job })
    }

    // Khung hình tại giây `now`: RGBA, alpha thẳng (không nhân sẵn)
    pub fn frame(&mut self, now: f32) -> &[u8] {
        let Renderer { job, fonts, svgs, pictures, layers, canvas, bytes, last } = self;
        let scene = scene_all(&job.data, &job.lines, now, fonts, &mut |path| picture(pictures, &job.ffmpeg, path).is_some());
        let sign = signature(&scene);
        if *last == Some(sign) {
            return bytes;
        }
        *last = Some(sign);

        // Nền trong suốt -> ảnh nền -> logo. Có Key Color thì nó phủ đặc lên trước mọi thứ (không có layer nào, xem Renderer::new)
        canvas.fill(job.background.map_or(Color::TRANSPARENT, |(r, g, b)| Color::from_rgba8(r, g, b, 255)));
        for layer in layers.iter() {
            let paint = PixmapPaint { opacity: layer.opacity, quality: layer.quality, ..PixmapPaint::default() };
            canvas.draw_pixmap(0, 0, layer.pixmap.as_ref(), &paint, layer.transform, None);
        }

        // Chữ: dòng chưa hát nằm dưới, phần đã hát lộ ra bên trên, cả hai cùng mờ theo alpha
        for slot in scene.slots.iter().flatten() {
            let Some(unsung) = rendered(svgs, &fonts.options, &slot.svg[0]) else { continue };
            let (w, h) = (unsung.width(), unsung.height());
            let Some(mut group) = Pixmap::new(w, h) else { continue };
            let paint = PixmapPaint::default();
            group.draw_pixmap(0, 0, Pixmap::as_ref(&unsung), &paint, Transform::identity(), None);
            let (from, to) = (slot.clip_x.max(0.0), (slot.clip_x + slot.clip_width).min(w as f32));
            if to > from {
                if let (Some(sung), Some(rect)) = (rendered(svgs, &fonts.options, &slot.svg[1]), Rect::from_ltrb(from, 0.0, to, h as f32)) {
                    if let Some(mut mask) = Mask::new(w, h) {
                        mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, true, Transform::identity());
                        group.draw_pixmap(0, 0, Pixmap::as_ref(&sung), &paint, Transform::identity(), Some(&mask));
                    }
                }
            }
            let paint = PixmapPaint { opacity: slot.alpha.clamp(0.0, 1.0), blend_mode: BlendMode::SourceOver, ..PixmapPaint::default() };
            canvas.draw_pixmap(slot.x.round() as i32, slot.y.round() as i32, group.as_ref(), &paint, Transform::identity(), None);
        }

        // Character indicator và chấm countdown nằm trên chữ
        for mark in &scene.marks {
            let opacity = mark.alpha.clamp(0.0, 1.0);
            if let Some(path) = &mark.picture {
                let Some(pic) = picture(pictures, &job.ffmpeg, path) else { continue };
                let (pw, ph) = (pic.width() as f32, pic.height() as f32);
                let s = (mark.size / pw).min(mark.size / ph); // vừa hộp, giữ tỉ lệ
                let (left, top) = (mark.cx - pw * s / 2.0, mark.cy - ph * s / 2.0);
                let paint = PixmapPaint { opacity, quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
                canvas.draw_pixmap(0, 0, Pixmap::as_ref(&pic), &paint, Transform::from_row(s, 0.0, 0.0, s, left, top), None);
            } else if let Some(dot) = rendered(svgs, &fonts.options, &mark.svg) {
                let paint = PixmapPaint { opacity, ..PixmapPaint::default() };
                let (x, y) = ((mark.cx - mark.size / 2.0).round() as i32, (mark.cy - mark.size / 2.0).round() as i32);
                canvas.draw_pixmap(x, y, Pixmap::as_ref(&dot), &paint, Transform::identity(), None);
            }
        }

        // Pixmap nhân sẵn alpha, ffmpeg cần alpha thẳng
        for (out, px) in bytes.chunks_exact_mut(4).zip(canvas.data().chunks_exact(4)) {
            let a = px[3] as u32;
            if a == 255 || a == 0 {
                out.copy_from_slice(px);
            } else {
                for c in 0..3 {
                    out[c] = ((px[c] as u32 * 255 + a / 2) / a).min(255) as u8;
                }
                out[3] = px[3];
            }
        }
        bytes
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<Job>();
    let _ = tiny_skia::Transform::identity();
}
