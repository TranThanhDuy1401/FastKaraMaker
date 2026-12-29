// Menu File > Import: video, ảnh nền, logo. Đọc bằng ffmpeg giống phần nhạc
// (Import Music File dùng lại nút mở nhạc có sẵn bên timeline.rs)
use crate::timeline::Timeline;
use crate::MainWindow;
use resvg::tiny_skia;
use serde_json::Value;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_SIDE: u32 = 1280; // video trên preview được thu nhỏ tới cạnh dài nhất chừng này
const MAX_PICTURE: u32 = 2560; // ảnh nền / logo cũng vậy
const MAX_FPS: f32 = 30.0;
const QUEUE: usize = 6; // số khung ffmpeg được giải mã trước
const RESTART_GAP: Duration = Duration::from_millis(120); // tua liên tục thì không mở ffmpeg dày hơn mức này

type Buffer = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Image,
    Logo,
}

// Đường dẫn video / ảnh / logo của project (Save, Undo và Open dùng)
#[derive(Clone, Default, PartialEq)]
pub struct MediaState {
    pub video: Option<PathBuf>,
    pub image: Option<PathBuf>,
    pub logo: Option<PathBuf>,
}

impl MediaState {
    // Project cũ không có các key này thì coi như không có
    pub fn from_project(data: &Value) -> MediaState {
        let get = |key: &str| data[key].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
        MediaState { video: get("video"), image: get("image"), logo: get(crate::i18n::tr("logo", "logo")) }
    }
}

// ---------- Đọc file bằng ffmpeg ----------

// Thu nhỏ cho vừa khung max x max, không phóng to
fn scale_to(max: u32, even: bool) -> String {
    let even = if even { ":force_divisible_by=2" } else { "" };
    format!("scale='min({max},iw)':'min({max},ih)':force_original_aspect_ratio=decrease{even}")
}

// Đọc 1 hình (ảnh, hoặc khung đầu của video) thành ảnh đã nhân alpha
fn picture(path: &Path, filter: &str) -> Option<Buffer> {
    let out = crate::proc::command("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-an", "-vf", filter, "-f", "image2pipe", "-c:v", "png", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let p = tiny_skia::Pixmap::decode_png(&out.stdout).ok()?;
    Some(Buffer::clone_from_slice(p.data(), p.width(), p.height()))
}

#[derive(Clone)]
struct VideoInfo {
    width: u32, // kích thước khung hình sau khi thu nhỏ
    height: u32,
    fps: f32,
    has_audio: bool,
}

fn parse_rate(text: &str) -> Option<f32> {
    let (n, d) = text.split_once('/')?;
    let (n, d): (f32, f32) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

// None = không phải video / ffmpeg không đọc được
fn probe(path: &Path) -> Option<VideoInfo> {
    // Lấy luôn khung đầu để biết kích thước thật (đã tính cả video quay dọc)
    let first = picture(path, &scale_to(MAX_SIDE, true))?;
    let (mut fps, mut has_audio) = (30.0, true);
    let out = crate::proc::command("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,avg_frame_rate", "-of", "csv=p=0"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Some(out) = out.ok().filter(|o| o.status.success()) {
        has_audio = false;
        let mut found = false;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut part = line.trim().split(',');
            match (part.next(), part.next()) {
                (Some("audio"), _) => has_audio = true,
                (Some("video"), Some(rate)) if !found => {
                    fps = parse_rate(rate).unwrap_or(fps);
                    found = true;
                }
                _ => {}
            }
        }
    }
    Some(VideoInfo { width: first.width(), height: first.height(), fps: fps.clamp(1.0, MAX_FPS), has_audio })
}

// ---------- Phát video theo playhead ----------

// ffmpeg giải mã video từ giây `start` trở đi, thread phụ đưa từng khung vào hàng đợi
struct Decoder {
    child: Child,
    frames: Receiver<Buffer>,
    start: f32,  // giây của khung đầu tiên
    taken: i64,  // đã lấy bao nhiêu khung
    ended: bool, // ffmpeg hết hình
    kind: String, // cách giải mã đang dùng: "cpu", "cuda" hoặc "vaapi"
}

impl Decoder {
    fn open(path: &Path, info: &VideoInfo, start: f32, kind: &str) -> Option<Decoder> {
        let filter = format!("fps={},{}", info.fps, scale_to(MAX_SIDE, true));
        // Giải mã bằng GPU: khung hình vẫn được ffmpeg tải về RAM, nên phần lọc phía sau không đổi
        let hardware: &[&str] = match kind {
            "cuda" => &["-hwaccel", "cuda"],
            "vaapi" => &["-hwaccel", "vaapi"],
            _ => &[],
        };
        let mut child = crate::proc::command("ffmpeg")
            .args(["-v", "error"])
            .args(hardware)
            .args(["-ss", &format!("{start:.3}"), "-i"])
            .arg(path)
            .args(["-an", "-sn", "-vf", &filter, "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let (width, height) = (info.width, info.height);
        let (tx, frames) = sync_channel(QUEUE); // đầy thì thread chờ, ffmpeg không chạy trước quá xa
        thread::spawn(move || loop {
            let mut frame = Buffer::new(width, height);
            if out.read_exact(frame.make_mut_bytes()).is_err() || tx.send(frame).is_err() {
                break;
            }
        });
        Some(Decoder { child, frames, start, taken: 0, ended: false, kind: kind.to_string() })
    }
}

// Bỏ video cũ thì tắt luôn ffmpeg của nó
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Video {
    path: PathBuf,
    info: Option<VideoInfo>, // None = không mở được, chỉ giữ đường dẫn để Save không mất
    decoder: Option<Decoder>,
    opened: Option<Instant>, // lần mở ffmpeg gần nhất
    failed: bool,
    pref: String, // cách giải mã Preferences đã chọn lần trước
    hw_ok: bool, // false = GPU giải mã không được, tạm dùng CPU
}

#[derive(Default)]
struct State {
    video: Option<Video>,
    image: Option<PathBuf>,
    logo: Option<PathBuf>,
    cache: HashMap<PathBuf, Image>, // để Undo / Redo khỏi đọc lại ảnh
    pending: Option<(PathBuf, VideoInfo)>, // video vừa chọn, đang chờ người dùng chọn audio
}

impl State {
    fn set_video(&mut self, window: &MainWindow, path: PathBuf, info: Option<VideoInfo>) {
        self.video = Some(Video { path, info, decoder: None, opened: None, failed: false, pref: String::new(), hw_ok: true });
        window.set_video_frame(Image::default());
        window.set_has_video(true);
    }

    fn clear_video(&mut self, window: &MainWindow) {
        self.video = None;
        window.set_video_frame(Image::default());
        window.set_has_video(false);
    }

    fn set_picture(&mut self, window: &MainWindow, kind: Kind, path: Option<PathBuf>, image: Option<Image>) {
        if let (Some(p), Some(i)) = (&path, &image) {
            if self.cache.len() >= 8 {
                self.cache.clear();
            }
            self.cache.insert(p.clone(), i.clone());
        }
        let has = path.is_some();
        let shown = image.unwrap_or_default();
        match kind {
            Kind::Image => {
                self.image = path;
                window.set_still_image(shown);
                window.set_has_image(has);
            }
            Kind::Logo => {
                self.logo = path;
                window.set_logo_image(shown);
                window.set_has_logo(has);
            }
        }
    }

    // Đưa ảnh / logo về `wanted`. Trả về lời báo lỗi nếu không mở được
    fn restore_picture(&mut self, window: &MainWindow, kind: Kind, wanted: &Option<PathBuf>) -> Option<String> {
        let current = if kind == Kind::Image { &self.image } else { &self.logo };
        if current == wanted {
            return None;
        }
        let Some(path) = wanted else {
            self.set_picture(window, kind, None, None);
            return None;
        };
        let image = self
            .cache
            .get(path)
            .cloned()
            .or_else(|| picture(path, &scale_to(MAX_PICTURE, false)).map(Image::from_rgba8_premultiplied));
        let failed = image.is_none();
        self.set_picture(window, kind, Some(path.clone()), image);
        failed.then(|| {
            let what = if kind == Kind::Image { crate::i18n::tr("background", "nền") } else { crate::i18n::tr("logo", "logo") };
            crate::trf!("Can't open the {what} image:\n{}", "Không mở được ảnh {what}:\n{}", path.display())
        })
    }
}

// Mỗi nhịp: lấy khung video ứng với vị trí playhead
fn tick(window: &MainWindow, s: &mut State) {
    let Some(video) = &mut s.video else { return };
    let Some(info) = &video.info else { return };
    if video.failed {
        return;
    }
    // Preferences: đang record thì video đứng yên ở khung hiện tại
    if window.get_recording() && window.get_pause_video_recording() {
        return;
    }
    let now = window.get_position().max(0.0);
    let fps = info.fps;
    let want = |d: &Decoder| ((now - d.start) * fps).floor() as i64; // khung số mấy đang cần hiện

    // Đổi cách giải mã trong Preferences thì thử lại GPU từ đầu
    let pref = window.get_video_decoder().to_string();
    if video.pref != pref {
        video.pref = pref.clone();
        video.hw_ok = true;
    }
    let kind = if video.hw_ok { pref.as_str() } else { "cpu" };

    // Chưa mở, đổi cách giải mã, tua lùi, hoặc tua tới xa (quá 2 giây) thì mở ffmpeg mới từ chỗ playhead
    let restart = match &video.decoder {
        None => true,
        Some(d) => d.kind != kind || d.taken - 1 > want(d) || (!d.ended && want(d) - d.taken > (fps * 2.0) as i64),
    };
    if restart && video.opened.is_none_or(|t| t.elapsed() >= RESTART_GAP) {
        video.decoder = None; // tắt ffmpeg cũ trước
        video.opened = Some(Instant::now());
        video.decoder = Decoder::open(&video.path, info, now, kind);
        video.failed = video.decoder.is_none();
    }

    let Some(d) = &mut video.decoder else { return };
    let mut newest = None;
    let mut hardware_failed = false;
    while !d.ended && d.taken <= want(d) {
        match d.frames.try_recv() {
            Ok(frame) => {
                d.taken += 1;
                newest = Some(frame);
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                // GPU chưa ra được khung nào thì coi như GPU không giải mã được video này
                hardware_failed = d.taken == 0 && d.kind != "cpu";
                d.ended = true; // hết video: giữ khung cuối
            }
        }
    }
    if hardware_failed {
        video.hw_ok = false;
        video.decoder = None; // nhịp sau mở lại bằng CPU
        return;
    }
    if let Some(frame) = newest {
        window.set_video_frame(Image::from_rgba8(frame));
    }
}

// ---------- Hộp thoại chọn file chạy ở thread phụ ----------

enum Loaded {
    Video(PathBuf, Option<VideoInfo>),
    Picture(Kind, PathBuf, Option<Buffer>),
}

fn load_video(path: PathBuf) -> Loaded {
    let info = probe(&path);
    Loaded::Video(path, info)
}

fn load_image(path: PathBuf) -> Loaded {
    let buffer = picture(&path, &scale_to(MAX_PICTURE, false));
    Loaded::Picture(Kind::Image, path, buffer)
}

fn load_logo(path: PathBuf) -> Loaded {
    let buffer = picture(&path, &scale_to(MAX_PICTURE, false));
    Loaded::Picture(Kind::Logo, path, buffer)
}

fn pick(
    weak: &slint::Weak<MainWindow>,
    busy: &Arc<AtomicBool>,
    inbox: &Arc<Mutex<Vec<Loaded>>>,
    title: &'static str,
    (name, extensions): (&'static str, &'static [&'static str]),
    load: fn(PathBuf) -> Loaded,
) {
    if busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let (weak, busy, inbox) = (weak.clone(), busy.clone(), inbox.clone());
    thread::spawn(move || {
        let file = rfd::FileDialog::new().set_title(title).add_filter(name, extensions).pick_file();
        if let Some(path) = file {
            let item = load(path);
            inbox.lock().unwrap().push(item);
            let _ = weak.upgrade_in_event_loop(|w| w.invoke_media_ready());
        }
        busy.store(false, Ordering::SeqCst);
    });
}

fn show_error(window: &MainWindow, message: String) {
    window.set_error_message(message.into());
    window.set_error_dialog_open(true);
}

const VIDEO_FILES: (&str, &[&str]) =
    ("Video", &["mp4", "mkv", "mov", "avi", "webm", "m4v", "flv", "wmv", "ts", "mpg", "mpeg"]);
const IMAGE_FILES: (&str, &[&str]) = ("Images", &["png", "jpg", "jpeg", "bmp", "gif", "webp"]);

// ---------- Phần project.rs và history.rs được dùng ----------

#[derive(Clone)]
pub struct Media {
    state: Rc<RefCell<State>>,
    _timer: Rc<slint::Timer>,
}

impl Media {
    pub fn state(&self) -> MediaState {
        let s = self.state.borrow();
        MediaState { video: s.video.as_ref().map(|v| v.path.clone()), image: s.image.clone(), logo: s.logo.clone() }
    }

    // Đưa video, ảnh, logo về `wanted`. Trả về lời báo lỗi cho những file không mở được
    pub fn restore(&self, window: &MainWindow, wanted: &MediaState) -> Vec<String> {
        let s = &mut *self.state.borrow_mut();
        let mut errors = Vec::new();
        if s.video.as_ref().map(|v| &v.path) != wanted.video.as_ref() {
            match &wanted.video {
                None => s.clear_video(window),
                Some(path) => {
                    let info = probe(path);
                    if info.is_none() {
                        errors.push(crate::trf!("Can't play this video:\n{}", "Không phát được video này:\n{}", path.display()));
                    }
                    s.set_video(window, path.clone(), info);
                }
            }
        }
        errors.extend(s.restore_picture(window, Kind::Image, &wanted.image));
        errors.extend(s.restore_picture(window, Kind::Logo, &wanted.logo));
        errors
    }

    // New Project / Close Project / trước khi mở project khác
    pub fn clear(&self, window: &MainWindow) {
        let s = &mut *self.state.borrow_mut();
        s.pending = None;
        s.clear_video(window);
        s.set_picture(window, Kind::Image, None, None);
        s.set_picture(window, Kind::Logo, None, None);
    }
}

pub fn setup(window: &MainWindow, timeline: Timeline) -> Media {
    let state = Rc::new(RefCell::new(State::default()));
    let inbox: Arc<Mutex<Vec<Loaded>>> = Arc::default();
    let busy = Arc::new(AtomicBool::new(false)); // tránh mở 2 hộp thoại cùng lúc

    window.on_import_video({
        let (weak, busy, inbox) = (window.as_weak(), busy.clone(), inbox.clone());
        move || pick(&weak, &busy, &inbox, crate::i18n::tr("Import video file", "Nhập tệp video"), VIDEO_FILES, load_video)
    });
    window.on_import_image({
        let (weak, busy, inbox) = (window.as_weak(), busy.clone(), inbox.clone());
        move || pick(&weak, &busy, &inbox, crate::i18n::tr("Import background image file", "Nhập ảnh nền"), IMAGE_FILES, load_image)
    });
    window.on_import_logo({
        let (weak, busy, inbox) = (window.as_weak(), busy.clone(), inbox.clone());
        move || pick(&weak, &busy, &inbox, crate::i18n::tr("Import logo image file", "Nhập ảnh logo"), IMAGE_FILES, load_logo)
    });

    // File đã đọc xong ở thread phụ
    window.on_media_ready({
        let (weak, state, inbox) = (window.as_weak(), state.clone(), inbox.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let items = std::mem::take(&mut *inbox.lock().unwrap());
            for item in items {
                match item {
                    Loaded::Picture(kind, path, Some(buffer)) => {
                        {
                            let s = &mut *state.borrow_mut();
                            let current = if kind == Kind::Image { &s.image } else { &s.logo };
                            if current.as_ref() == Some(&path) {
                                continue; // cùng ảnh đang dùng thì thôi
                            }
                            s.set_picture(&window, kind, Some(path), Some(Image::from_rgba8_premultiplied(buffer)));
                        }
                        window.invoke_commit("".into());
                    }
                    Loaded::Picture(kind, ..) => {
                        let what = if kind == Kind::Image { crate::i18n::tr("background image", "ảnh nền") } else { crate::i18n::tr("logo image", "ảnh logo") };
                        show_error(&window, crate::trf!("Can't open this {what}.", "Không mở được {what} này."))
                    }
                    Loaded::Video(path, None) => {
                        show_error(&window, crate::trf!("Can't play this video:\n{}", "Không phát được video này:\n{}", path.display()))
                    }
                    Loaded::Video(path, Some(info)) => {
                        // Hỏi dùng audio nào rồi mới nạp video
                        state.borrow_mut().pending = Some((path, info));
                        window.set_audio_dialog_open(true);
                    }
                }
            }
        }
    });

    // Người dùng chọn audio cho video vừa import: 0 = giữ nhạc hiện tại, 1 = lấy từ video, 2 = chọn file khác, -1 = Cancel
    window.on_audio_chosen({
        let (weak, state, timeline) = (window.as_weak(), state.clone(), timeline.clone());
        move |choice| {
            let Some(window) = weak.upgrade() else { return };
            let pending = state.borrow_mut().pending.take();
            let Some((path, info)) = pending else { return };
            if choice < 0 {
                return; // Cancel = không import video luôn
            }
            let has_audio = info.has_audio;
            state.borrow_mut().set_video(&window, path.clone(), Some(info));
            match choice {
                1 if has_audio => timeline.open_music_file(&window, path), // nạp xong nhạc mới ghi 1 bước undo
                1 => {
                    show_error(&window, crate::i18n::tr("This video has no audio track.", "Video này không có âm thanh.").into());
                    window.invoke_commit("".into());
                }
                2 => {
                    window.invoke_commit("".into());
                    window.invoke_open_music();
                }
                _ => window.invoke_commit("".into()),
            }
        }
    });

    window.on_remove_video({
        let (weak, state, timeline) = (window.as_weak(), state.clone(), timeline.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let video = {
                let s = &mut *state.borrow_mut();
                let Some(path) = s.video.as_ref().map(|v| v.path.clone()) else { return };
                s.clear_video(&window);
                path
            };
            // Nhạc đang lấy từ chính video này thì gỡ luôn
            let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
            if timeline.music_path().is_some_and(|m| absolute(&m) == absolute(&video)) {
                window.invoke_remove_music(); // bỏ nhạc, giữ nguyên các khối
            }
            window.invoke_commit("".into());
        }
    });

    window.on_remove_image({
        let (weak, state) = (window.as_weak(), state.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            {
                let s = &mut *state.borrow_mut();
                if s.image.is_none() {
                    return;
                }
                s.set_picture(&window, Kind::Image, None, None);
            }
            window.invoke_commit("".into());
        }
    });

    window.on_remove_logo({
        let (weak, state) = (window.as_weak(), state.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            {
                let s = &mut *state.borrow_mut();
                if s.logo.is_none() {
                    return;
                }
                s.set_picture(&window, Kind::Logo, None, None);
            }
            window.invoke_commit("".into());
        }
    });

    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), {
        let (weak, state) = (window.as_weak(), state.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            tick(&window, &mut state.borrow_mut());
        }
    });

    Media { state, _timer: Rc::new(timer) }
}