// Menu File > Export: Export Video Overlay, Export Video, Export .ass, Export .srt, Export .lrc
use crate::formats::{self, AudioSource, Caps, Format, Gpu, VideoLayer, FPS_PRESETS, KEY_COLORS};
use crate::media::Media;
use crate::preferences;
use crate::render::{Job, Renderer};
use crate::settings::Settings;
use crate::timeline::Timeline;
use crate::timeline::blocks_of;
use crate::{lrc, preview, subtitles, ExportState, LyricRow, MainWindow};
use resvg::tiny_skia;
use serde_json::{json, Value};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FFMPEG_DOWNLOAD_URL: &str = "https://github.com/BtbN/FFmpeg-Builds/releases"; // trang tải các bản ffmpeg dựng sẵn
const KEY_WARN_DISTANCE: f32 = 90.0; // màu chữ gần Key Color hơn mức này (khoảng cách RGB) thì cảnh báo
const PREVIEW_WIDTH: u32 = 480; // hình xem trước trong hộp tiến độ (Export Video)
const PNG_END: &[u8] = b"IEND\xaeB`\x82";
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";

// ---------- Những thứ chọn trước khi mở hộp thoại ----------
#[derive(Clone)]
struct Context {
    video_mode: bool,
    width: u32,
    height: u32,
    duration: f64,          // số giây sẽ xuất
    music: Option<PathBuf>, // file nhạc, chỉ khi còn tồn tại
    video: Option<PathBuf>,
    colors: Vec<(u8, u8, u8)>, // màu chữ đang dùng (để cảnh báo Key Color)
    settings_key: (u8, u8, u8),
}

// Kết quả dò ffmpeg ở thread phụ
struct Detected {
    options: Vec<(String, String)>, // (tên hiện trong danh sách, lệnh chạy ffmpeg)
    index: usize,
    caps: Arc<Caps>,
    source_fps: Option<f64>,
    video_duration: Option<f64>,
}

// Những gì đã chọn trong hộp thoại, đang chờ chọn nơi lưu
struct Pending {
    ctx: Context,
    caps: Arc<Caps>,
    ffmpeg: String,
    format: Format,
    fps_text: String,
    fps: f64,
    key: (u8, u8, u8),
    with_audio: bool,
}

const CUSTOM_PREFIX: &str = "Custom: ";

struct Dialog {
    ctx: Context,
    options: Vec<(String, String)>,
    index: usize,
    caps: Arc<Caps>,
    formats: Vec<Format>, // các format dùng được (ffmpeg có encoder)
    gpus: Vec<Gpu>,       // GPU encoder dùng được cho format đang chọn
}

fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

// Line 3 + 4 có đang bật không
fn second_on(data: &Value) -> bool {
    data["pair2"]["enabled"] == true
}

// Settings của các cặp dòng đang dùng
fn pairs(data: &Value) -> Vec<&Value> {
    if second_on(data) { vec![data, &data["pair2"]] } else { vec![data] }
}

// Lời + block để xuất: gộp Line 3 + 4 nếu đang bật
fn lyrics_of(timeline: &Timeline, settings: &Settings) -> (VecModel<LyricRow>, Vec<(String, f32, f32, usize)>, Vec<(usize, Option<usize>)>) {
    let (rows, states) = timeline.merged(settings.with_data(second_on));
    let blocks = blocks_of(&rows, &states);
    let units = states.iter().filter_map(|b| Some((rows.iter().position(|r| r.id == b.id)?, b.unit))).collect();
    (VecModel::from(rows), blocks, units)
}

fn text_colors(data: &Value) -> Vec<(u8, u8, u8)> {
    let mut colors = Vec::new();
    for data in pairs(data) {
        for c in data["characters"].as_array().into_iter().flatten() {
            for key in ["unsung_fill", "unsung_stroke", "sung_fill", "sung_stroke"] {
                colors.extend(c["settings"][key].as_str().and_then(parse_hex));
            }
        }
        for p in ["cd", "cd2"] {
            for key in ["fill", "stroke"] {
                colors.extend(data["advanced"][format!("{p}_{key}")].as_str().and_then(parse_hex));
            }
        }
    }
    colors
}

fn distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let d = |x: u8, y: u8| (x as f32 - y as f32).powi(2);
    (d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)).sqrt()
}

fn labels(list: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn show_message(window: &MainWindow, text: impl Into<String>) {
    window.set_error_message(text.into().into());
    window.set_error_dialog_open(true);
}

fn resolution(data: &Value) -> (u32, u32) {
    let get = |key: &str, default: i64| data["basic"][key].as_i64().unwrap_or(default).clamp(1, 20000) as u32;
    (get("res_w", 1920), get("res_h", 1080))
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

// ffmpeg của hệ thống (nếu có) và các ffmpeg người dùng đã thêm (nhớ trong settings.json)
fn ffmpeg_options() -> Vec<(String, String)> {
    let mut list = Vec::new();
    if let Some(system) = formats::system_ffmpeg() {
        list.push(("System ffmpeg".to_string(), system));
    }
    for path in custom_paths() {
        if Path::new(&path).is_file() {
            list.push((format!("{CUSTOM_PREFIX}{path}"), path));
        }
    }
    list
}

fn custom_paths() -> Vec<String> {
    let data = preferences::read();
    data["custom_ffmpegs"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect()
}

fn save_custom_paths(paths: &[String]) {
    let mut data = preferences::read();
    data["custom_ffmpegs"] = json!(paths);
    let _ = preferences::write(&data);
}

impl Dialog {
    fn ffmpeg(&self) -> Option<String> {
        self.options.get(self.index).map(|o| o.1.clone())
    }

    // Đổi ffmpeg: xếp lại danh sách format theo encoder của ffmpeg mới, giữ format đang chọn nếu còn
    fn apply_caps(&mut self, window: &MainWindow, caps: Arc<Caps>) {
        let st = window.global::<ExportState>();
        let previous = usize::try_from(st.get_format_index()).ok().and_then(|i| self.formats.get(i)).map(|f| f.id);
        self.caps = caps;
        self.formats = formats::all_formats()
            .into_iter()
            .filter(|f| self.caps.encoders.contains(&f.encoder))
            .filter(|f| !self.ctx.video_mode || (!f.alpha && !f.sequence))
            .collect();
        let video_mode = self.ctx.video_mode;
        let names = self.formats.iter().map(|f| if video_mode || f.alpha { f.label.to_string() } else { format!("{} + Key Color", f.label) }).collect();
        let default = if video_mode { self.formats.iter().position(|f| f.id == "h264").unwrap_or(0) } else { 0 };
        let index = previous.and_then(|id| self.formats.iter().position(|f| f.id == id)).unwrap_or(default);
        st.set_format_labels(labels(names));
        st.set_format_index(index as i32);
        self.fill_encoders(window);
        self.refresh(window);
    }

    fn format(&self, window: &MainWindow) -> Option<Format> {
        let st = window.global::<ExportState>();
        let base = self.formats.get(usize::try_from(st.get_format_index()).ok()?)?;
        let gpu = match st.get_encoder_index() {
            i if i > 0 => self.gpus.get(i as usize - 1),
            _ => None,
        };
        Some(formats::with_encoder(base, gpu))
    }

    fn fps(&self, window: &MainWindow) -> (i64, i64) {
        let st = window.global::<ExportState>();
        match usize::try_from(st.get_fps_index()).ok().and_then(|i| FPS_PRESETS.get(i)) {
            Some(&(_, num, den)) => (num, den),
            None => {
                let value = st.get_fps_custom().trim().parse::<f64>().unwrap_or(30.0).clamp(1.0, 240.0);
                ((value * 1000.0).round() as i64, 1000)
            }
        }
    }

    fn key(&self, window: &MainWindow) -> (u8, u8, u8) {
        let st = window.global::<ExportState>();
        match st.get_key_index() as usize {
            0 => self.ctx.settings_key,
            i if i <= KEY_COLORS.len() => KEY_COLORS[i - 1].1,
            _ => parse_hex(&st.get_key_custom()).unwrap_or((255, 128, 0)),
        }
    }

    // Đổi format thì xếp lại danh sách encoder: CPU trước, rồi các GPU dùng được. Giữ lựa chọn cũ nếu còn
    fn fill_encoders(&mut self, window: &MainWindow) {
        let st = window.global::<ExportState>();
        let previous = match st.get_encoder_index() {
            i if i > 0 => self.gpus.get(i as usize - 1).map(|g| g.id),
            _ => None,
        };
        let base = usize::try_from(st.get_format_index()).ok().and_then(|i| self.formats.get(i));
        self.gpus = base.and_then(|f| self.caps.gpu.get(f.id)).cloned().unwrap_or_default();
        let mut names = Vec::new();
        if let Some(base) = base {
            names.push(format!("CPU ({})", base.encoder));
            names.extend(self.gpus.iter().map(|g| format!("{} ({})", g.label, g.encoder)));
        }
        let index = previous.and_then(|id| self.gpus.iter().position(|g| g.id == id)).map_or(0, |i| i + 1);
        st.set_encoder_labels(labels(names));
        st.set_encoder_index(index as i32);
    }

    // Tính lại gợi ý, cảnh báo và nút nào bấm được
    fn refresh(&self, window: &MainWindow) {
        let st = window.global::<ExportState>();
        let format = self.format(window);
        let mut warnings = Vec::new();
        if !self.caps.ffmpeg {
            warnings.push(crate::i18n::tr("ffmpeg was not found. Please install ffmpeg and make sure it can be started from a terminal.", "Không tìm thấy ffmpeg. Hãy cài ffmpeg và đảm bảo chạy được từ terminal.").to_string());
        }
        let mut hint = format.as_ref().map_or(String::new(), |f| crate::i18n::label(&f.hint).to_string());
        if format.as_ref().is_some_and(|f| f.gpu_label.is_some()) {
            hint.push_str(crate::i18n::tr("\nGPU encoding is much faster. At the same quality the file can be a little bigger than with the CPU.", "\nMã hóa bằng GPU nhanh hơn nhiều. Cùng chất lượng, tệp có thể lớn hơn một chút so với CPU."));
        }

        // Key Color chỉ có nghĩa với format không alpha
        let uses_key = !self.ctx.video_mode && format.as_ref().is_some_and(|f| !f.alpha);
        st.set_key_enabled(uses_key);
        let key = self.key(window);
        st.set_key_color(Color::from_rgb_u8(key.0, key.1, key.2));
        if uses_key {
            if let Some(c) = self.ctx.colors.iter().find(|c| distance(**c, key) < KEY_WARN_DISTANCE) {
                warnings.push(crate::trf!(
                    "The lyrics use #{:02x}{:02x}{:02x}, which is close to the Key Color. Those parts may disappear when you key the video. Try another Key Color.", "Lời dùng màu #{:02x}{:02x}{:02x}, gần với màu tách nền. Những phần đó có thể biến mất khi tách nền. Hãy thử màu khác.",
                    c.0, c.1, c.2
                ));
            }
        }
        if let Some(f) = &format {
            if f.needs_even && (self.ctx.width % 2 != 0 || self.ctx.height % 2 != 0) {
                warnings.push(crate::trf!(
                    "{} x {} has an odd side and this format needs even sizes. One extra empty row or column will be added.", "{} x {} có cạnh lẻ, còn định dạng này cần số chẵn. Sẽ thêm một hàng hoặc cột trống.",
                    self.ctx.width, self.ctx.height
                ));
            }
        }
        st.set_warning(warnings.join("\n").into());

        let note = if self.caps.nvenc_problem {
            Some((true, crate::i18n::tr("GPU encoding is unavailable: This version of FFmpeg cannot use your NVIDIA graphics card (the driver or the card is not supported by it). Try another FFmpeg version, or CPU export still works.", "Không mã hóa được bằng GPU: bản FFmpeg này không dùng được card NVIDIA của bạn (không hỗ trợ driver hoặc card). Hãy thử bản FFmpeg khác, hoặc xuất bằng CPU.")))
        } else if !self.caps.gpu.is_empty() {
            Some((false, crate::i18n::tr("GPU encoding is supported. This FFmpeg version is compatible with your graphics card's driver.", "Hỗ trợ mã hóa bằng GPU. Bản FFmpeg này tương thích với driver card đồ họa của bạn.")))
        } else {
            None
        };
        st.set_gpu_note(note.map_or("", |n| n.1).into());
        st.set_gpu_note_bad(note.is_some_and(|n| n.0));

        let can_export = self.caps.ffmpeg && format.is_some() && !st.get_loading();
        let audio_ok = format.as_ref().is_some_and(|f| formats::audio_args_for(f, &self.caps.encoders).is_some());
        st.set_can_export(can_export);
        if self.ctx.video_mode {
            st.set_audio_enabled(audio_ok);
        } else {
            st.set_can_export_audio(can_export && self.ctx.music.is_some() && audio_ok);
            let reason = if self.ctx.music.is_none() {
                Some(crate::i18n::tr("Export with Audio: open a music file first.", "Xuất kèm âm thanh: hãy mở tệp nhạc trước."))
            } else if format.as_ref().is_some_and(|f| !f.audio_possible()) {
                Some(crate::i18n::tr("Export with Audio: this format cannot include audio.", "Xuất kèm âm thanh: định dạng này không chứa được âm thanh."))
            } else if can_export && !audio_ok {
                Some(crate::i18n::tr("Export with Audio: no audio encoder for this format was found in ffmpeg.", "Xuất kèm âm thanh: ffmpeg không có bộ mã hóa âm thanh cho định dạng này."))
            } else {
                None
            };
            if let Some(reason) = reason {
                hint.push('\n');
                hint.push_str(reason);
            }
        }
        st.set_hint(hint.into());
    }
}

// ---------- Chạy ffmpeg ----------
struct Control {
    cancel: AtomicBool,
    pause: AtomicBool,
    child: Mutex<Option<Child>>,
}

struct Run {
    command: Vec<String>,
    total: u64,
    fps: f64,
    job: Job,
    cleanup: Option<PathBuf>, // file / thư mục phải xóa nếu xuất hỏng hoặc bị hủy
    shown: String,
    preview: bool,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

// ffmpeg gửi các hình PNG nhỏ nối đuôi nhau ra stdout: cắt từng tấm và hiện tấm mới nhất
fn read_previews(mut out: ChildStdout, weak: Weak<MainWindow>) {
    let (mut buffer, mut chunk) = (Vec::new(), [0u8; 65536]);
    loop {
        match out.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
        let mut newest = None;
        loop {
            let Some(start) = find(&buffer, PNG_START) else {
                buffer.clear();
                break;
            };
            let Some(end) = find(&buffer[start..], PNG_END).map(|e| start + e + PNG_END.len()) else {
                buffer.drain(..start);
                break;
            };
            newest = Some(buffer[start..end].to_vec());
            buffer.drain(..end);
        }
        if let Some(Ok(pixmap)) = newest.map(|png| tiny_skia::Pixmap::decode_png(&png)) {
            let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(pixmap.data(), pixmap.width(), pixmap.height());
            let _ = weak.upgrade_in_event_loop(move |w| w.global::<ExportState>().set_preview(Image::from_rgba8_premultiplied(pixels)));
        }
    }
}

fn status(weak: &Weak<MainWindow>, text: String, progress: f32) {
    let _ = weak.upgrade_in_event_loop(move |w| {
        let st = w.global::<ExportState>();
        st.set_status_text(text.into());
        st.set_progress(progress);
    });
}

fn clock(seconds: f64) -> String {
    format!("{}:{:02}", (seconds / 60.0) as u64, (seconds % 60.0) as u64)
}

// Vẽ từng khung rồi đẩy vào ffmpeg. Ok(()) cũng có thể là do người dùng hủy (xem control.cancel)
fn transfer(run: Run, control: &Arc<Control>, weak: &Weak<MainWindow>) -> Result<(), String> {
    let Run { command, total, fps, job, preview, .. } = run;
    let mut renderer = Renderer::new(job).ok_or(crate::i18n::tr("Cannot allocate the frame buffer. Is the video resolution too big?", "Không cấp phát được bộ đệm khung hình. Độ phân giải có quá lớn không?"))?;
    let mut child = crate::proc::command(&command[0])
        .args(&command[1..])
        .stdin(Stdio::piped())
        .stdout(if preview { Stdio::piped() } else { Stdio::null() })
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| crate::i18n::tr("ffmpeg could not be started.", "Không khởi chạy được ffmpeg.").to_string())?;
    let mut stdin = child.stdin.take().ok_or(crate::i18n::tr("ffmpeg could not be started.", "Không khởi chạy được ffmpeg."))?;
    let (stdout, mut stderr) = (child.stdout.take(), child.stderr.take());
    *control.child.lock().unwrap() = Some(child);

    let errors = Arc::new(Mutex::new(String::new()));
    if let Some(mut stderr) = stderr.take() {
        let errors = errors.clone();
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = stderr.read(&mut chunk) {
                let mut text = errors.lock().unwrap();
                text.push_str(&String::from_utf8_lossy(&chunk[..n]));
                let extra = text.chars().count().saturating_sub(3000);
                if extra > 0 {
                    *text = text.chars().skip(extra).collect();
                }
            }
        });
    }
    if let Some(out) = stdout {
        let weak = weak.clone();
        thread::spawn(move || read_previews(out, weak));
    }

    let started = Instant::now();
    let mut paused_for = Duration::ZERO;
    let mut last_report = started - Duration::from_secs(1);
    let mut sent = 0;
    let mut broken = false;
    for n in 0..total {
        if control.pause.load(Ordering::SeqCst) {
            let since = Instant::now();
            status(weak, crate::trf!("Frame {n} / {total}     (paused)", "Khung hình {n} / {total}     (tạm dừng)"), n as f32 / total as f32);
            while control.pause.load(Ordering::SeqCst) && !control.cancel.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(30));
            }
            paused_for += since.elapsed();
        }
        if control.cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        if stdin.write_all(renderer.frame(n as f32 / fps as f32)).is_err() {
            broken = true; // ffmpeg đã dừng giữa chừng
            break;
        }
        sent = n + 1;
        if last_report.elapsed() >= Duration::from_millis(100) {
            last_report = Instant::now();
            let mut text = crate::trf!("Frame {sent} / {total}", "Khung hình {sent} / {total}");
            if sent > 10 {
                let left = (started.elapsed() - paused_for).as_secs_f64() / sent as f64 * (total - sent) as f64;
                text.push_str(&crate::trf!("     about {} left", "     còn khoảng {}", clock(left)));
            }
            status(weak, text, sent as f32 / total as f32);
        }
    }
    drop(stdin); // báo cho ffmpeg biết hết khung
    if !broken {
        let _ = weak.upgrade_in_event_loop(|w| {
            let st = w.global::<ExportState>();
            st.set_finishing(true);
            st.set_status_text(crate::i18n::tr("Finishing...", "Đang hoàn tất...").into());
            st.set_progress(1.0);
        });
    }

    // Chờ ffmpeg đóng file
    let success = loop {
        let mut guard = control.child.lock().unwrap();
        let Some(child) = guard.as_mut() else { break false };
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {}
            Err(_) => break false,
        }
        drop(guard);
        thread::sleep(Duration::from_millis(20));
    };
    if success && sent >= total && !broken {
        Ok(())
    } else if control.cancel.load(Ordering::SeqCst) {
        Ok(())
    } else {
        let details = errors.lock().unwrap().trim().to_string();
        Err(crate::trf!("ffmpeg stopped before the export was finished.\n\n{}", "ffmpeg dừng trước khi xuất xong.\n\n{}", if details.is_empty() { crate::i18n::tr("No details.", "Không có chi tiết.") } else { &details }))
    }
}

fn work(run: Run, control: Arc<Control>, weak: Weak<MainWindow>) {
    let (cleanup, shown) = (run.cleanup.clone(), run.shown.clone());
    let result = transfer(run, &control, &weak);
    let cancelled = control.cancel.load(Ordering::SeqCst);
    if let Some(child) = control.child.lock().unwrap().take().as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    if cancelled || result.is_err() {
        if let Some(path) = cleanup {
            let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        }
    }
    let message = match (cancelled, result) {
        (true, _) => None,
        (false, Ok(())) => Some(crate::trf!("Export finished:\n{shown}", "Xuất xong:\n{shown}")),
        (false, Err(e)) => Some(e),
    };
    let _ = weak.upgrade_in_event_loop(move |w| {
        let st = w.global::<ExportState>();
        st.set_running(false);
        st.set_has_preview(false);
        st.set_preview(Image::default());
        if let Some(message) = message {
            show_message(&w, message);
        }
    });
}

// ---------- Nối vào giao diện ----------
pub fn setup(window: &MainWindow, timeline: Timeline, settings: Settings, media: Media) {
    let st = window.global::<ExportState>();
    let mut fps_labels: Vec<String> = FPS_PRESETS.iter().map(|p| p.0.to_string()).collect();
    fps_labels.push(crate::i18n::tr("Custom...", "Tùy chỉnh...").into());
    st.set_fps_labels(labels(fps_labels));

    let busy = Arc::new(AtomicBool::new(false)); // đang mở hộp thoại chọn file / đang dò ffmpeg
    let remembered: Rc<RefCell<String>> = Rc::default(); // tên ffmpeg đã chọn lần trước, lần sau mở lại vẫn chọn nó
    let loaded: Arc<Mutex<Option<(usize, Arc<Caps>)>>> = Arc::default(); // kết quả dò khi đổi ffmpeg
    let dialog: Rc<RefCell<Option<Dialog>>> = Rc::default();
    let staged: Rc<RefCell<Option<Context>>> = Rc::default();
    let inbox: Arc<Mutex<Option<Detected>>> = Arc::default();
    let pending: Rc<RefCell<Option<Pending>>> = Rc::default();
    let control: Rc<RefCell<Option<Arc<Control>>>> = Rc::default();

    // ===== .srt / .ass =====
    st.on_request_subtitle({
        let (weak, timeline, settings, busy) = (window.as_weak(), timeline.clone(), settings.clone(), busy.clone());
        move |kind| {
            let Some(window) = weak.upgrade() else { return };
            let (rows, blocks, units) = lyrics_of(&timeline, &settings);
            if blocks.is_empty() {
                return show_message(&window, crate::i18n::tr("Nothing to export yet. Record some lyrics first.", "Chưa có gì để xuất. Hãy ghi lời trước."));
            }
            // .lrc: hỏi kiểu trước, bấm chọn xong thì quay lại đây với "lrc-line" / "lrc-word"
            if kind == "lrc" {
                let lyrics: Vec<(String, String)> = rows.iter().map(|r| (r.line.to_string(), r.raw.to_string())).collect();
                let (line_rows, has_word) = lrc::modes(&lyrics, &units);
                let st = window.global::<ExportState>();
                st.set_lrc_has_word(has_word);
                st.set_lrc_mixed(has_word && !line_rows.is_empty());
                return st.set_lrc_open(true);
            }
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let project = window.get_project_name().to_string();
            let music = timeline.music_path();
            let name = match (project.is_empty(), &music) {
                (false, _) => stem(Path::new(&project)),
                (true, Some(m)) => stem(m),
                _ => "lyrics".into(),
            };
            let dir = music.and_then(|m| m.parent().map(Path::to_path_buf));
            let (weak, busy, kind) = (weak.clone(), busy.clone(), kind.to_string());
            thread::spawn(move || {
                let (label, ext) = match kind.as_str() {
                    "srt" => ("SubRip", "srt"),
                    "ass" => ("Advanced SubStation Alpha", "ass"),
                    _ => ("LRC", "lrc"),
                };
                let mut picker = rfd::FileDialog::new().set_title(if ext == "lrc" { crate::i18n::tr("Export LRC", "Xuất LRC") } else { crate::i18n::tr("Export subtitle", "Xuất phụ đề") }).add_filter(label, &[ext]).set_file_name(format!("{name}.{ext}"));
                if let Some(dir) = dir.filter(|d| d.is_dir()) {
                    picker = picker.set_directory(dir);
                }
                if let Some(path) = picker.save_file() {
                    let mut path = path.to_string_lossy().into_owned();
                    if !path.ends_with(&format!(".{ext}")) {
                        path.push_str(&format!(".{ext}"));
                    }
                    let _ = weak.upgrade_in_event_loop(move |w| w.global::<ExportState>().invoke_subtitle_picked(kind.into(), path.into()));
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });
    st.on_subtitle_picked({
        let (weak, timeline, settings) = (window.as_weak(), timeline.clone(), settings.clone());
        move |kind, path| {
            let Some(window) = weak.upgrade() else { return };
            let (rows, blocks, _) = lyrics_of(&timeline, &settings);
            let text = if kind.starts_with("lrc-") {
                let lyrics: Vec<(String, String)> = rows.iter().map(|r| (r.line.to_string(), r.raw.to_string())).collect();
                lrc::build(&lyrics, &blocks, kind == "lrc-word")
            } else if kind == "srt" {
                subtitles::build_srt(&rows, &blocks)
            } else {
                let (w, h) = settings.with_data(resolution);
                subtitles::build_ass(&rows, &blocks, w as i64, h as i64)
            };
            match std::fs::write(path.as_str(), text) {
                Ok(()) => show_message(&window, crate::trf!("Exported:\n{path}", "Đã xuất:\n{path}")),
                Err(e) => show_message(&window, crate::trf!("Cannot save {path}:\n{e}", "Không lưu được {path}:\n{e}")),
            }
        }
    });

    // ===== Export Video Overlay / Export Video: mở hộp thoại =====
    st.on_request({
        let (weak, timeline, settings, media) = (window.as_weak(), timeline.clone(), settings.clone(), media.clone());
        let (busy, staged, inbox, remembered) = (busy.clone(), staged.clone(), inbox.clone(), remembered.clone());
        move |video_mode| {
            let Some(window) = weak.upgrade() else { return };
            let state = window.global::<ExportState>();
            if state.get_running() || state.get_options_open() {
                return;
            }
            if window.get_recording() {
                return show_message(&window, crate::i18n::tr("Stop recording first.", "Hãy dừng ghi trước."));
            }
            let (_, blocks, _) = lyrics_of(&timeline, &settings);
            if blocks.is_empty() {
                return show_message(&window, crate::i18n::tr("Nothing to export yet. Record some lyrics first.", "Chưa có gì để xuất. Hãy ghi lời trước."));
            }
            let music = timeline.music_path().filter(|p| p.exists());
            let video = if video_mode {
                match media.state().video.filter(|p| p.exists()) {
                    Some(v) => Some(v),
                    None => return show_message(&window, crate::i18n::tr("Import a video file first.", "Hãy nhập tệp video trước.")),
                }
            } else {
                None
            };
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (width, height, step_out, fade_out, colors, key) = settings.with_data(|data| {
                let (w, h) = resolution(data);
                let step_out = pairs(data).iter().map(|d| d["basic"]["step_out"].as_i64().unwrap_or(1500)).max().unwrap_or(1500) as f64 / 1000.0;
                let key = data["basic"]["key_color"].as_str().and_then(parse_hex).unwrap_or((0, 255, 0));
                (w, h, step_out, pairs(data).iter().map(|d| crate::preview::line_fade(d) as f64).fold(0.0, f64::max), text_colors(data), key)
            });
            // Độ dài: bài hoặc tới lúc chữ cuối mờ hẳn, cái nào dài hơn. Export Video thì theo nhạc (nếu có) và không dài hơn video
            let lyrics_end = blocks.iter().map(|b| b.2 as f64).fold(0.0, f64::max) + step_out + fade_out + 0.5;
            let song = timeline.music_seconds() as f64;
            let mut duration = song.max(lyrics_end);
            if video_mode && music.is_some() && song > 0.0 {
                duration = song;
            }
            *staged.borrow_mut() = Some(Context { video_mode, width, height, duration, music, video: video.clone(), colors, settings_key: key });

            // Dò ffmpeg (và đọc video) ở thread phụ vì mất vài giây
            let (weak, busy, inbox, remembered) = (weak.clone(), busy.clone(), inbox.clone(), remembered.borrow().clone());
            thread::spawn(move || {
                let options = ffmpeg_options();
                let index = options.iter().position(|o| o.0 == remembered).unwrap_or(0);
                let ffmpeg = options.get(index).map(|o| o.1.clone());
                let caps = ffmpeg.as_deref().map_or_else(formats::no_caps, formats::detect);
                let path = video.map(|v| v.to_string_lossy().into_owned());
                let probe = |f: fn(&str, &str) -> Option<f64>| ffmpeg.as_deref().zip(path.as_deref()).and_then(|(e, p)| f(e, p));
                let (source_fps, video_duration) = (probe(formats::probe_fps), probe(formats::probe_duration));
                *inbox.lock().unwrap() = Some(Detected { options, index, caps, source_fps, video_duration });
                busy.store(false, Ordering::SeqCst);
                let _ = weak.upgrade_in_event_loop(|w| w.global::<ExportState>().invoke_caps_ready());
            });
        }
    });

    st.on_caps_ready({
        let (weak, dialog, staged, inbox, remembered) = (window.as_weak(), dialog.clone(), staged.clone(), inbox.clone(), remembered.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let (Some(mut ctx), Some(found)) = (staged.borrow_mut().take(), inbox.lock().unwrap().take()) else { return };
            let st = window.global::<ExportState>();
            if let Some(limit) = found.video_duration {
                ctx.duration = ctx.duration.min(limit);
            }
            let video_mode = ctx.video_mode;
            st.set_video_mode(video_mode);
            st.set_encoder_index(0);
            st.set_loading(false);
            st.set_include_audio(true);
            st.set_audio_text(crate::trf!("Include audio ({})", "Kèm âm thanh ({})", if ctx.music.is_some() { crate::i18n::tr("the loaded music", "nhạc đã mở") } else { crate::i18n::tr("the audio of the imported video", "âm thanh của video đã nhập") }).into());
            let suffix = if video_mode { crate::i18n::tr("  (from Settings; the video is fitted inside, with black bars if the shape is different)", "  (theo Cài đặt; video được thu vừa khung, thêm viền đen nếu khác tỉ lệ)") } else { crate::i18n::tr("  (from Settings)", "  (theo Cài đặt)") };
            st.set_resolution_text(format!("{} x {}{suffix}", ctx.width, ctx.height).into());
            st.set_info_text(match &ctx.video {
                Some(v) => crate::trf!("Video: {}\nLength to export: {}", "Video: {}\nĐộ dài sẽ xuất: {}", v.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), clock(ctx.duration.round())),
                None => String::new(),
            }.into());

            // FPS: Export Video bắt đầu từ frame rate của video nếu đọc được
            let mut fps_index = formats::DEFAULT_FPS_INDEX;
            if let Some(source) = found.source_fps {
                let diffs: Vec<f64> = FPS_PRESETS.iter().map(|p| (p.1 as f64 / p.2 as f64 - source).abs()).collect();
                let best = (0..diffs.len()).min_by(|&a, &b| diffs[a].total_cmp(&diffs[b])).unwrap_or(0);
                if diffs[best] < 0.02 {
                    fps_index = best;
                } else {
                    fps_index = FPS_PRESETS.len();
                    let text = format!("{:.3}", source.clamp(1.0, 240.0));
                    st.set_fps_custom(text.trim_end_matches('0').trim_end_matches('.').into());
                }
            }
            st.set_fps_index(fps_index as i32);

            let mut keys = vec![crate::trf!("Settings Key Color (#{:02x}{:02x}{:02x})", "Màu tách nền trong Cài đặt (#{:02x}{:02x}{:02x})", ctx.settings_key.0, ctx.settings_key.1, ctx.settings_key.2)];
            keys.extend(KEY_COLORS.iter().map(|k| k.0.to_string()));
            keys.push(crate::i18n::tr("Custom...", "Tùy chỉnh...").into());
            st.set_key_labels(labels(keys));
            st.set_key_index(0);

            let mut d = Dialog { ctx, options: found.options, index: found.index, caps: no_caps_arc(), formats: Vec::new(), gpus: Vec::new() };
            *remembered.borrow_mut() = d.options.get(d.index).map(|o| o.0.clone()).unwrap_or_default();
            st.set_ffmpeg_labels(labels(d.options.iter().map(|o| o.0.clone()).collect()));
            st.set_ffmpeg_index(d.index as i32);
            st.set_ffmpeg_removable(d.options.get(d.index).is_some_and(|o| o.0.starts_with(CUSTOM_PREFIX)));
            d.apply_caps(&window, found.caps);
            *dialog.borrow_mut() = Some(d);
            st.set_tab(0); // mở lại thì luôn về tab Export
            st.set_options_open(true);
        }
    });

    st.on_format_changed({
        let (weak, dialog) = (window.as_weak(), dialog.clone());
        move |_| {
            let Some(window) = weak.upgrade() else { return };
            if let Some(d) = dialog.borrow_mut().as_mut() {
                d.fill_encoders(&window);
                d.refresh(&window);
            }
        }
    });
    let refresh = {
        let (weak, dialog) = (window.as_weak(), dialog.clone());
        move || {
            if let (Some(window), Some(d)) = (weak.upgrade(), dialog.borrow().as_ref()) {
                d.refresh(&window);
            }
        }
    };
    st.on_encoder_changed({
        let refresh = refresh.clone();
        move |_| refresh()
    });
    st.on_options_changed(refresh);

    // ===== Chọn / thêm / bỏ ffmpeg =====
    // Dò lại encoder và GPU của ffmpeg đang chọn (ở thread phụ), xong thì caps-loaded
    let load: Rc<dyn Fn(&MainWindow)> = Rc::new({
        let (weak, dialog, loaded, remembered) = (window.as_weak(), dialog.clone(), loaded.clone(), remembered.clone());
        move |window| {
            let mut guard = dialog.borrow_mut();
            let Some(d) = guard.as_mut() else { return };
            let st = window.global::<ExportState>();
            st.set_ffmpeg_labels(labels(d.options.iter().map(|o| o.0.clone()).collect()));
            st.set_ffmpeg_index(d.index as i32);
            st.set_ffmpeg_removable(d.options.get(d.index).is_some_and(|o| o.0.starts_with(CUSTOM_PREFIX)));
            *remembered.borrow_mut() = d.options.get(d.index).map(|o| o.0.clone()).unwrap_or_default();
            st.set_loading(true);
            st.set_can_export(false);
            st.set_can_export_audio(false);
            st.set_hint(crate::i18n::tr("Checking this ffmpeg (testing GPU encoders can take a few seconds)...", "Đang kiểm tra ffmpeg (thử bộ mã hóa GPU có thể mất vài giây)...").into());
            let (weak, loaded, index, ffmpeg) = (weak.clone(), loaded.clone(), d.index, d.ffmpeg());
            thread::spawn(move || {
                let caps = ffmpeg.as_deref().map_or_else(formats::no_caps, formats::detect);
                *loaded.lock().unwrap() = Some((index, caps));
                let _ = weak.upgrade_in_event_loop(|w| w.global::<ExportState>().invoke_caps_loaded());
            });
        }
    });
    st.on_open_download(|| crate::open_url(FFMPEG_DOWNLOAD_URL));
    st.on_ffmpeg_selected({
        let (weak, dialog, load) = (window.as_weak(), dialog.clone(), load.clone());
        move |i| {
            let Some(window) = weak.upgrade() else { return };
            if let Some(d) = dialog.borrow_mut().as_mut() {
                d.index = (i.max(0) as usize).min(d.options.len().saturating_sub(1));
            }
            load(&window);
        }
    });
    st.on_caps_loaded({
        let (weak, dialog, loaded) = (window.as_weak(), dialog.clone(), loaded.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let Some((index, caps)) = loaded.lock().unwrap().take() else { return };
            let mut guard = dialog.borrow_mut();
            let Some(d) = guard.as_mut() else { return };
            if index != d.index {
                return; // người dùng đã đổi sang ffmpeg khác, kết quả của cái đó sẽ tới sau
            }
            window.global::<ExportState>().set_loading(false);
            d.apply_caps(&window, caps);
        }
    });
    st.on_ffmpeg_add({
        let (weak, busy) = (window.as_weak(), busy.clone());
        move || {
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, busy) = (weak.clone(), busy.clone());
            thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new().set_title(crate::i18n::tr("Choose an ffmpeg program", "Chọn chương trình ffmpeg")).pick_file() {
                    let path = path.to_string_lossy().into_owned();
                    let ok = formats::verify_ffmpeg(&path);
                    let _ = weak.upgrade_in_event_loop(move |w| w.global::<ExportState>().invoke_ffmpeg_added(path.into(), ok));
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });
    st.on_ffmpeg_added({
        let (weak, dialog, load) = (window.as_weak(), dialog.clone(), load.clone());
        move |path, ok| {
            let Some(window) = weak.upgrade() else { return };
            if !ok {
                return show_message(&window, crate::i18n::tr("That file does not look like a working ffmpeg program.", "Tệp này có vẻ không phải ffmpeg chạy được."));
            }
            let mut paths = custom_paths();
            if !paths.iter().any(|p| p == path.as_str()) {
                paths.push(path.to_string());
                save_custom_paths(&paths);
            }
            if let Some(d) = dialog.borrow_mut().as_mut() {
                d.options = ffmpeg_options();
                let label = format!("{CUSTOM_PREFIX}{path}");
                d.index = d.options.iter().position(|o| o.0 == label).unwrap_or(0);
            }
            load(&window);
        }
    });
    st.on_ffmpeg_remove({
        let (weak, dialog, load) = (window.as_weak(), dialog.clone(), load.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            if let Some(d) = dialog.borrow_mut().as_mut() {
                let Some(path) = d.options.get(d.index).and_then(|o| o.0.strip_prefix(CUSTOM_PREFIX)).map(String::from) else { return };
                save_custom_paths(&custom_paths().into_iter().filter(|p| *p != path).collect::<Vec<_>>());
                d.options = ffmpeg_options();
                d.index = 0;
            }
            load(&window);
        }
    });

    // ===== Bấm Export: chọn nơi lưu =====
    st.on_start({
        let (weak, dialog, pending, busy) = (window.as_weak(), dialog.clone(), pending.clone(), busy.clone());
        move |with_audio| {
            let Some(window) = weak.upgrade() else { return };
            let guard = dialog.borrow();
            let Some(d) = guard.as_ref() else { return };
            let Some(format) = d.format(&window) else { return };
            let Some(ffmpeg) = d.ffmpeg() else { return };
            let st = window.global::<ExportState>();
            if st.get_loading() {
                return;
            }
            let (num, den) = d.fps(&window);
            let video_mode = d.ctx.video_mode;
            let with_audio = if video_mode { st.get_include_audio() && st.get_audio_enabled() } else { with_audio };
            // Gợi ý tên: Export Video thì theo video, Overlay thì theo nhạc
            let source = if video_mode { d.ctx.video.clone() } else { d.ctx.music.clone() };
            let name = source.as_deref().map_or("overlay".into(), |p| format!("{}_{}", stem(p), if video_mode { "karaoke" } else { "overlay" }));
            let dir = source.and_then(|p| p.parent().map(Path::to_path_buf)).filter(|p| p.is_dir());
            *pending.borrow_mut() = Some(Pending {
                ctx: d.ctx.clone(),
                caps: d.caps.clone(),
                ffmpeg,
                format: format.clone(),
                fps_text: format!("{num}/{den}"),
                fps: num as f64 / den as f64,
                key: d.key(&window),
                with_audio,
            });
            st.set_options_open(false);
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, busy) = (weak.clone(), busy.clone());
            thread::spawn(move || {
                let mut picker = rfd::FileDialog::new();
                if let Some(dir) = dir {
                    picker = picker.set_directory(dir);
                }
                let ext = format.ext.trim_start_matches('.');
                let path = if format.sequence {
                    picker.set_title(crate::i18n::tr("Choose a folder for the PNG sequence", "Chọn thư mục cho chuỗi PNG")).pick_folder()
                } else {
                    picker.set_title(crate::i18n::tr("Export video", "Xuất video")).add_filter(format.label, &[ext]).set_file_name(format!("{name}{}", format.ext)).save_file()
                };
                if let Some(path) = path {
                    let path = path.to_string_lossy().into_owned();
                    let _ = weak.upgrade_in_event_loop(move |w| w.global::<ExportState>().invoke_file_picked(path.into()));
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });

    // ===== Đã chọn nơi lưu: bắt đầu xuất =====
    st.on_file_picked({
        let (weak, timeline, settings, media) = (window.as_weak(), timeline.clone(), settings.clone(), media.clone());
        let (pending, control) = (pending.clone(), control.clone());
        move |path| {
            let Some(window) = weak.upgrade() else { return };
            let Some(p) = pending.borrow_mut().take() else { return };
            let Pending { ctx, caps, ffmpeg, format, fps_text, fps, key, with_audio } = p;
            let mut path = PathBuf::from(path.as_str());

            // Nơi ghi: PNG sequence là một thư mục mới, còn lại là một file
            let (target, cleanup, shown) = if format.sequence {
                let base = ctx.music.as_deref().map_or("overlay".into(), stem);
                let folder = path.join(format!("{base}_frames"));
                let created = !folder.exists();
                if let Err(e) = std::fs::create_dir_all(&folder) {
                    return show_message(&window, crate::trf!("Cannot create {}:\n{e}", "Không tạo được {}:\n{e}", folder.display()));
                }
                (folder.join(format!("{base}_%06d.png")).to_string_lossy().into_owned(), created.then(|| folder.clone()), folder.display().to_string())
            } else {
                if !path.to_string_lossy().to_lowercase().ends_with(format.ext) {
                    path = PathBuf::from(format!("{}{}", path.display(), format.ext));
                }
                (path.to_string_lossy().into_owned(), Some(path.clone()), path.display().to_string())
            };
            if ctx.video_mode {
                let output = absolute(&path);
                if [&ctx.video, &ctx.music].into_iter().flatten().any(|input| absolute(input) == output) {
                    return show_message(&window, crate::i18n::tr("Please choose a different file name: the output cannot replace the video or music you are exporting from.", "Hãy chọn tên khác: tệp xuất không được ghi đè video hoặc nhạc nguồn."));
                }
            }

            let data = settings.with_data(Value::clone);
            let state = media.state();
            let exists = |p: Option<PathBuf>| p.filter(|p| p.exists());
            let job = Job {
                ffmpeg: ffmpeg.clone(),
                data: data.clone(),
                // Cặp chưa record chữ nào thì không vẽ vào video
                lines: preview::collect(&timeline).map(|lines| if lines.iter().all(|l| l.segments.is_empty()) { Vec::new() } else { lines }),
                width: ctx.width,
                height: ctx.height,
                image: exists(state.image),
                logo: exists(state.logo),
                background: (!ctx.video_mode && !format.alpha).then_some(key),
            };
            let audio_args = if with_audio { formats::audio_args_for(&format, &caps.encoders) } else { None };
            let music = ctx.music.as_ref().map(|m| m.to_string_lossy().into_owned());
            let command = if ctx.video_mode {
                let video = ctx.video.as_ref().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
                let source = match &music {
                    Some(m) => AudioSource::Music(m),
                    None => AudioSource::Video,
                };
                let layer = &data["layers"]["video"];
                let get = |k: &str, d: i64| layer[k].as_i64().unwrap_or(d);
                let layer = VideoLayer {
                    x: get("x", ctx.width as i64 / 2),
                    y: get("y", ctx.height as i64 / 2),
                    scale_x: get("scale_x", 100),
                    scale_y: get("scale_y", 100),
                    opacity: get("opacity", 100),
                };
                let audio = audio_args.as_deref().map(|args| (source, args));
                formats::build_video_command(&ffmpeg, &format, ctx.width, ctx.height, &fps_text, &video, &target, ctx.duration, audio, 0, Some(layer), Some((4, PREVIEW_WIDTH.min(ctx.width))))
            } else {
                let audio_path = audio_args.as_ref().and(music.as_deref());
                let key = (!format.alpha).then_some(key);
                formats::build_command(&ffmpeg, &format, ctx.width, ctx.height, &fps_text, &target, key, audio_path, audio_args.as_deref(), 0)
            };

            let run = Run {
                command,
                total: ((ctx.duration * fps).ceil() as u64).max(1),
                fps,
                job,
                cleanup,
                shown,
                preview: ctx.video_mode,
            };
            let st = window.global::<ExportState>();
            st.set_status_text(crate::i18n::tr("Starting...", "Đang bắt đầu...").into());
            st.set_progress(0.0);
            st.set_paused(false);
            st.set_finishing(false);
            st.set_preview(Image::default());
            st.set_has_preview(run.preview);
            st.set_running(true);
            let handle = Arc::new(Control { cancel: AtomicBool::new(false), pause: AtomicBool::new(false), child: Mutex::new(None) });
            *control.borrow_mut() = Some(handle.clone());
            let weak = window.as_weak();
            thread::spawn(move || work(run, handle, weak));
        }
    });

    // ===== Pause / Cancel =====
    st.on_toggle_pause({
        let (weak, control) = (window.as_weak(), control.clone());
        move || {
            let (Some(window), Some(c)) = (weak.upgrade(), control.borrow().clone()) else { return };
            let paused = !c.pause.load(Ordering::SeqCst);
            c.pause.store(paused, Ordering::SeqCst);
            window.global::<ExportState>().set_paused(paused);
        }
    });
    st.on_cancel({
        let control = control.clone();
        move || {
            let Some(c) = control.borrow().clone() else { return };
            c.cancel.store(true, Ordering::SeqCst);
            let mut guard = c.child.lock().unwrap();
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
            }
        }
    });
}

fn no_caps_arc() -> Arc<Caps> {
    formats::no_caps()
}
