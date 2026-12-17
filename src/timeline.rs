// Logic của Timeline: đổi giây <-> pixel, zoom/cuộn, block lời, waveform
use crate::stretch::Stretched;
use crate::{LyricRow, MainWindow, RulerTick, TimelineBlock};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};
use std::{cell::RefCell, process::Command, rc::Rc, thread};

const PEAKS_PER_SECOND: f32 = 100.0;
// Tiếng tới tai trễ hơn chừng này giây. Kim còn đi trước thì tăng, đi sau thì giảm
const LATENCY: f32 = 0.10;
const SPEEDS: [f32; 9] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
// pixel mỗi giây; 0 = vừa khít cả bài
const ZOOM_LEVELS: [f32; 12] = [0.0, 5.0, 10.0, 20.0, 30.0, 50.0, 75.0, 100.0, 150.0, 200.0, 300.0, 400.0];

#[derive(Default)]
struct State {
    view_start: f32,
    zoom: usize, // đang ở mốc zoom thứ mấy
    pps: f32, // pixel mỗi giây
    position: f32,
    lyrics_end: f32,
    peaks: Vec<[f32; 2]>, // [trái, phải]
    audio: Option<Audio>,
    wave_start: f32, // giây ở mép trái của ảnh waveform đang cache
    wave_key: [f32; 4], // pps, rộng, cao, scale lúc vẽ ảnh
    width: f32, // bề rộng vùng sóng âm (pixel)
    follow: Follow,
    dragging: bool,
    mouse_x: f32,
    resume: bool, // thả chuột thì phát tiếp
    clock: Option<(std::time::Instant, f32)>, // đồng hồ để playhead chạy mượt
}

// Cách timeline bám theo playhead (giống follow_mode bên Python)
#[derive(Default, Clone, Copy, PartialEq)]
enum Follow {
    #[default]
    ApproachCenter, // playhead đi tới giữa rồi chuyển sang Center
    FreeRight,      // đi tới hết trang rồi mới lật
    Center,         // playhead đứng giữa, timeline trôi
}

const EDGE_ZONE: f32 = 60.0;

impl State {
    fn duration(&self) -> f32 {
        (self.peaks.len() as f32 / PEAKS_PER_SECOND).max(self.lyrics_end).max(10.0)
    }

    fn visible(&self) -> f32 {
        self.width / self.pps
    }

    fn max_start(&self) -> f32 {
        (self.duration() - self.visible()).max(0.0)
    }

    // Đổi mốc zoom, giữ nguyên thời điểm nằm ở vị trí x
    fn set_zoom(&mut self, index: i32, x: f32) {
        let anchor = self.view_start + x / self.pps;
        self.zoom = index.clamp(0, ZOOM_LEVELS.len() as i32 - 1) as usize;
        self.pps = ZOOM_LEVELS[self.zoom].max(self.width / self.duration()).min(1000.0);
        self.view_start = anchor - x / self.pps;
        self.follow = Follow::ApproachCenter;
    }

    // Người dùng đặt playhead tại vị trí x
    fn seek_to_x(&mut self, x: f32) {
        let x = x.clamp(0.0, self.width);
        self.position = (self.view_start + x / self.pps).clamp(0.0, self.duration());
    }

    // Gọi liên tục khi đang phát
    fn follow_playhead(&mut self) {
        let visible = self.visible();
        let ahead = self.position - self.view_start;
        // Playhead bị khuất (do người dùng cuộn đi chỗ khác) thì đưa về giữa
        if ahead < 0.0 || (ahead > visible && self.follow != Follow::FreeRight) {
            self.follow = Follow::Center;
        } else if self.follow == Follow::FreeRight && ahead >= visible {
            self.view_start = self.position;
            self.follow = Follow::ApproachCenter;
        } else if self.follow == Follow::ApproachCenter && ahead >= visible / 2.0 {
            self.follow = Follow::Center;
        }
        if self.follow == Follow::Center {
            self.view_start = self.position - visible / 2.0;
        }
        self.view_start = self.view_start.clamp(0.0, self.max_start());
    }

    // Kéo playhead sát mép thì timeline tự cuộn. Trả về true nếu có cuộn
    fn auto_scroll(&mut self) -> bool {
        let right = self.width - EDGE_ZONE;
        let depth = if self.mouse_x < EDGE_ZONE {
            (self.mouse_x - EDGE_ZONE) / EDGE_ZONE
        } else if self.mouse_x > right {
            (self.mouse_x - right) / EDGE_ZONE
        } else {
            return false;
        };
        let shift = depth.clamp(-2.0, 2.0) * 16.0 / self.pps;
        let start = (self.view_start + shift).clamp(0.0, self.max_start());
        if start == self.view_start {
            return false;
        }
        self.view_start = start;
        self.seek_to_x(self.mouse_x);
        true
    }
}

struct Audio {
    path: PathBuf,
    player: rodio::Player,
    device: rodio::MixerDeviceSink, // phải giữ thì mới có tiếng
    rate: f32,  // tốc độ đang phát
    start: f32, // giây trong bài mà player hiện tại bắt đầu
}

impl Audio {
    fn open(path: PathBuf, rate: f32) -> Option<Audio> {
        let device = rodio::DeviceSinkBuilder::open_default_sink().ok()?;
        let player = rodio::Player::connect_new(device.mixer());
        player.pause();
        let mut audio = Audio { path, player, device, rate, start: 0.0 };
        audio.seek(0.0).then_some(audio)
    }

    // Vị trí trong bài hát
    fn pos(&self) -> f32 {
        self.start + self.player.get_pos().as_secs_f32() * self.rate
    }

    // Tua = mở ffmpeg mới từ chỗ đó, giữ nguyên đang phát hay đang dừng
    fn seek(&mut self, seconds: f32) -> bool {
        let start = seconds.max(0.0);
        let Some(source) = Stretched::open(&self.path, start, self.rate) else {
            eprintln!("Không chạy được ffmpeg");
            return false;
        };
        let player = rodio::Player::connect_new(self.device.mixer());
        if self.player.is_paused() {
            player.pause();
        }
        player.append(source);
        self.player = player;
        self.start = start;
        true
    }
}

// Dùng ffmpeg giải mã ra PCM stereo 8 kHz, mỗi 80 mẫu lấy 1 đỉnh
fn load_peaks(path: &Path) -> Vec<[f32; 2]> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "2", "-ar", "8000", "-f", "f32le", "-"])
        .output();
    let out = match out {
        Ok(o) if o.status.success() => o,
        _ => {
            eprintln!("Không đọc được audio: {}", path.display());
            return Vec::new();
        }
    };
    out.stdout
        .chunks(80 * 8)
        .map(|chunk| {
            let mut peak = [0.0_f32; 2];
            for frame in chunk.chunks_exact(8) {
                for c in 0..2 {
                    let b = &frame[c * 4..c * 4 + 4];
                    let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    peak[c] = peak[c].max(v.abs().min(1.0));
                }
            }
            peak
        })
        .collect()
}

// TẠM THỜI: chưa có chức năng record nên chia giờ giả, mỗi dòng 3 giây
fn demo_blocks(rows: &VecModel<LyricRow>) -> Vec<TimelineBlock> {
    let mut blocks = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let words: Vec<&str> = row.raw.split(|c: char| c == '/' || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .collect();
        let step = 2.5 / words.len().max(1) as f32;
        for (j, word) in words.iter().enumerate() {
            let start = 1.0 + i as f32 * 3.0 + j as f32 * step;
            blocks.push(TimelineBlock {
                text: (*word).into(),
                start,
                end: start + step,
                lane: (i % 2) as i32, // xen kẽ Line 1 / Line 2
            });
        }
    }
    blocks
}

fn draw_waveform(s: &State, width: f32, height: f32, scale: f32) -> Image {
    let w = (width * scale).max(1.0) as u32;
    let h = (height * scale).max(4.0) as u32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let pixels = buf.make_mut_slice();
    let color = Rgba8Pixel { r: 58, g: 154, b: 217, a: 255 };
    let first = (s.wave_start * s.pps * scale).round();
    let index = |x: u32| ((first + x as f32) / scale / s.pps * PEAKS_PER_SECOND) as usize;

    for x in 0..w {
        let from = index(x);
        if from >= s.peaks.len() {
            break;
        }
        let to = index(x + 1).clamp(from + 1, s.peaks.len());
        for c in 0..2 {
            let peak = s.peaks[from..to].iter().fold(0.0_f32, |m, p| m.max(p[c]));
            let mid = h / 4 + c as u32 * h / 2;
            let half = (peak * (h as f32 / 4.0 - 2.0)).max(0.0) as u32;
            for y in mid.saturating_sub(half)..=(mid + half).min(h - 1) {
                pixels[(y * w + x) as usize] = color;
            }
        }
    }
    Image::from_rgba8(buf)
}

// Cập nhật thước, waveform và vị trí mỗi khi zoom, cuộn, đổi kích thước
fn redraw(window: &MainWindow, s: &mut State) {
    let width = window.get_wave_width().max(1.0);
    s.width = width;
    let duration = s.duration();
    s.pps = ZOOM_LEVELS[s.zoom].max(width / duration).min(1000.0);
    window.set_zoom_value(s.zoom as f32);
    s.view_start = s.view_start.clamp(0.0, (duration - width / s.pps).max(0.0));
    s.position = s.position.clamp(0.0, duration);

    window.set_view_start(s.view_start);
    window.set_pps(s.pps);
    window.set_position(s.position);

    // Chỉ vẽ lại ảnh và thước khi zoom, đổi kích thước hoặc trôi quá ảnh đã cache
    let height = window.get_wave_height();
    let scale = window.window().scale_factor();
    let key = [s.pps, width, height, scale];
    let visible = width / s.pps;
    if key == s.wave_key && s.view_start >= s.wave_start && s.view_start <= s.wave_start + 2.0 * visible {
        return;
    }
    s.wave_key = key;
    s.wave_start = ((s.view_start - visible).max(0.0) * s.pps * scale).floor() / (s.pps * scale);

    // Chọn bước thước sao cho các vạch cách nhau ít nhất 70px
    let step = [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
        .into_iter()
        .find(|step| step * s.pps >= 70.0)
        .unwrap_or(1800.0_f32);
    let first = (s.wave_start / step).floor() as i32;
    let last = ((s.wave_start + 3.0 * visible) / step).ceil() as i32;
    let ticks: Vec<RulerTick> = (first..=last)
        .map(|i| {
            let time = i as f32 * step;
            let label = format!("{}:{:04.1}", (time / 60.0) as i32, time % 60.0);
            RulerTick { time, label: label.into() }
        })
        .collect();

    window.set_ticks(ModelRc::new(VecModel::from(ticks)));
    window.set_wave_start(s.wave_start);
    window.set_waveform(draw_waveform(s, 3.0 * width, height, scale));
}

pub fn setup(window: &MainWindow, rows: Rc<VecModel<LyricRow>>, audio: Option<String>) {
    let state = Rc::new(RefCell::new(State {
        pps: 100.0,
        zoom: 7, // mốc 100
                ..Default::default()
    }));

    // Tạo closure cho callback: sửa state rồi vẽ lại
    macro_rules! on {
        ($setter:ident, |$s:ident $(, $arg:ident)*| $body:block) => {{
            let weak = window.as_weak();
            let state = state.clone();
            window.$setter(move |$($arg),*| {
                let Some(window) = weak.upgrade() else { return };
                let $s = &mut *state.borrow_mut();
                $body
                redraw(&window, $s);
            });
        }};
    }

    on!(on_view_changed, |s| {});
    on!(on_seek, |s, x| {
        if !s.dragging {
            if let Some(audio) = &s.audio {
                s.resume = !audio.player.is_paused();
                audio.player.pause();
            }
        }
        s.dragging = true;
        s.mouse_x = x;
        s.follow = if x > s.width / 2.0 { Follow::FreeRight } else { Follow::ApproachCenter };
        s.seek_to_x(x);
    });
    on!(on_drag_ended, |s| {
        if s.dragging {
            if let Some(audio) = &mut s.audio {
                audio.seek(s.position);
                if s.resume {
                    audio.player.play();
                }
            }
        }
        s.dragging = false;
        s.clock = None;
    });
    on!(on_scrolled, |s, delta| {
        s.view_start -= delta / s.pps;
    });
    on!(on_zoomed, |s, factor, x| {
        // Ctrl + lăn chuột: nhảy 1 mốc, giữ thời điểm dưới con trỏ
        let step = if factor > 1.0 { 1 } else { -1 };
        s.set_zoom(s.zoom as i32 + step, x);
    });
    on!(on_zoom_changed, |s, index| {
        // Kéo thanh Zoom: giữ playhead đứng yên (nếu đang khuất thì giữ giữa màn hình)
        let mut x = (s.position - s.view_start) * s.pps;
        if x < 0.0 || x > s.width {
            x = s.width / 2.0;
        }
        s.set_zoom(index, x);
    });
    on!(on_speed_changed, |s, index| {
        if let Some(audio) = &mut s.audio {
            audio.rate = SPEEDS[index as usize];
            audio.seek(s.position);
        }
        s.clock = None;
    });
    on!(on_jump, |s, to_end| {
        // Cuối nhạc; chưa mở nhạc thì là cuối timeline
        let end = if s.peaks.is_empty() { s.duration() } else { s.peaks.len() as f32 / PEAKS_PER_SECOND };
        s.position = if to_end { end } else { 0.0 };
        s.view_start = if to_end { end - s.visible() } else { 0.0 };
        s.follow = if to_end { Follow::FreeRight } else { Follow::ApproachCenter };
        if let Some(audio) = &mut s.audio {
            audio.seek(s.position);
        }
        s.clock = None;
    });
    // Thread phụ để dữ liệu vào "hộp thư" này, giao diện lấy ra sau
    let inbox = Arc::new(Mutex::new(None::<(PathBuf, Vec<[f32; 2]>)>));

    let first = inbox.clone();
    let busy = Arc::new(AtomicBool::new(false)); // tránh mở 2 hộp thoại cùng lúc
    let weak = window.as_weak();
    window.on_open_music({
        let inbox = inbox.clone();
        move || {
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, inbox, busy) = (weak.clone(), inbox.clone(), busy.clone());
            thread::spawn(move || {
                let file = rfd::FileDialog::new()
                    .set_title("Open music file")
                    .add_filter("Audio", &["mp3", "wav", "flac", "ogg", "m4a"])
                    .pick_file();
                if let Some(path) = file {
                    let peaks = load_peaks(&path);
                    // Đọc lỗi thì giữ nguyên nhạc cũ
                    if !peaks.is_empty() {
                        *inbox.lock().unwrap() = Some((path, peaks));
                        let _ = weak.upgrade_in_event_loop(|window| window.invoke_music_loaded());
                    }
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });

    // Viết riêng (không dùng on!) vì cần gọi set_blocks trên window lấy từ weak
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_lyrics_changed(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *shared.borrow_mut();
        let blocks = demo_blocks(&rows);
        s.lyrics_end = blocks.iter().fold(0.0, |m, b| m.max(b.end));
        window.set_blocks(ModelRc::new(VecModel::from(blocks)));
        redraw(&window, s);
    });

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_music_loaded(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *shared.borrow_mut();
        if let Some((path, peaks)) = inbox.lock().unwrap().take() {
            s.peaks = peaks;
            s.wave_key = [0.0; 4]; // nhạc mới thì vẽ lại
            s.audio = None; // dừng bài cũ trước
            let rate = SPEEDS[window.get_speed_value().round() as usize];
            s.audio = Audio::open(path, rate);
            window.set_has_music(s.audio.is_some());
            window.set_playing(false);
            s.view_start = 0.0;
            s.position = 0.0;
            s.follow = Follow::ApproachCenter;
        }
        redraw(&window, s);
    });

    // File truyền từ dòng lệnh cũng đi chung đường với hộp thoại
    if let Some(path) = audio {
        let path = PathBuf::from(path);
        let peaks = load_peaks(&path);
        *first.lock().unwrap() = Some((path, peaks));
        window.invoke_music_loaded();
    }

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_toggle_play(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *shared.borrow_mut();
        let Some(audio) = &mut s.audio else { return };
        if window.get_playing() {
            audio.player.pause();
            window.set_playing(false);
            return;
        }
        // Đang ở cuối bài thì phát lại từ đầu
        if s.position >= s.peaks.len() as f32 / PEAKS_PER_SECOND - 0.05 {
            s.position = 0.0;
        }
        if !audio.seek(s.position) {
            return;
        }
        audio.player.play();
        window.set_playing(true);
    });

    // Mỗi khung hình: kéo playhead chạy theo nhạc
    let weak = window.as_weak();
    window.on_frame(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *state.borrow_mut();
        // Đang kéo playhead thì nhạc không được giành quyền điều khiển
        if s.dragging {
            if s.auto_scroll() {
                redraw(&window, s);
            }
            return;
        }
        if !window.get_playing() {
            s.clock = None;
            return;
        }
        let Some(audio) = &s.audio else { return };
        if audio.player.empty() {
            s.position = s.peaks.len() as f32 / PEAKS_PER_SECOND;
            audio.player.pause();
            window.set_playing(false);
        } else {
            let real = audio.pos();
            if real <= audio.start {
                return; // ffmpeg chưa đưa tiếng ra, kim đứng chờ
            }
            let (since, base) = *s.clock.get_or_insert((std::time::Instant::now(), real));
            let smooth = base + since.elapsed().as_secs_f32() * audio.rate;
            if (smooth - real).abs() > 0.2 {
                s.clock = None; // lệch nhiều quá thì đồng bộ lại
                s.position = real;
            } else {
                s.position = smooth;
            }
            s.position = (s.position - LATENCY * audio.rate).max(audio.start);
        }
        s.follow_playhead();
        redraw(&window, s);
    });
}