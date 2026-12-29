// Logic của Timeline: đổi giây <-> pixel, zoom/cuộn, block lời, waveform
use crate::stretch::Stretched;
use crate::{LyricRow, MainWindow, RulerTick, TimelineBlock};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};
use std::{cell::RefCell, rc::Rc, thread};

const PEAKS_PER_SECOND: f32 = 100.0;
// Tiếng tới tai trễ hơn chừng này giây. Kim còn đi trước thì tăng, đi sau thì giảm
const LATENCY: f32 = 0.10;
const SPEEDS: [f32; 9] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
// pixel mỗi giây; 0 = vừa khít cả bài
const ZOOM_LEVELS: [f32; 12] = [0.0, 5.0, 10.0, 20.0, 30.0, 50.0, 75.0, 100.0, 150.0, 200.0, 300.0, 400.0];

#[derive(Default)]
struct State {
    view_start: f32,
    blocks: Rc<VecModel<TimelineBlock>>, // khối chữ đang hiện trên timeline
    block_ids: Vec<(i32, Option<usize>)>, // (id dòng, chữ thứ mấy; None = cả câu)
    rec_row: usize,                      // dòng đang chờ record
    holding: bool,                       // đang giữ Space
    by_word: bool,                       // kiểu Word by word
    unit: usize,                         // chữ thứ mấy trong dòng đang record
    live: bool,                          // khối cuối còn đang dài ra
    lit: Option<i32>,                    // id dòng đang được tô sáng theo nhạc
    rows: Rc<VecModel<LyricRow>>,        // các dòng bên khung Lyrics
    pair: usize,                         // cặp đang mở: 0 = Line 1 + 2, 1 = Line 3 + 4
    stash_rows: Vec<LyricRow>,           // lời của cặp KHÔNG mở, cất ở đây
    stash_blocks: Vec<BlockState>,       // block của cặp không mở
    zoom: usize, // đang ở mốc zoom thứ mấy
    pps: f32, // pixel mỗi giây
    position: f32,
    lyrics_end: f32,
    peaks: Vec<[f32; 2]>, // [trái, phải]
    audio: Option<Audio>,
    missing_music: Option<PathBuf>, // nhạc ghi trong project mà không tìm thấy
    inbox: Arc<Mutex<Option<(PathBuf, Vec<[f32; 2]>)>>>, // nhạc đọc xong ở thread phụ, chờ giao diện lấy
    wave_start: f32, // giây ở mép trái của ảnh waveform đang cache
    wave_key: [f32; 4], // pps, rộng, cao, scale lúc vẽ ảnh
    width: f32, // bề rộng vùng sóng âm (pixel)
    follow: Follow,
    dragging: bool,
    edge: Option<Edge>,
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
const RULER_HEIGHT: f32 = 52.0; // giống ruler-height bên Slint
const EDGE_GRAB: f32 = 6.0; // cách mép bao nhiêu pixel thì bắt được
const MIN_BLOCK: f32 = 0.02; // block ngắn nhất (giây)

// Mép đang được kéo
struct Edge {
    index: usize,
    is_start: bool,
    low: f32,  // giới hạn kéo (giây)
    high: f32,
}

impl State {
    fn duration(&self) -> f32 {
        let hidden_end = self.stash_blocks.iter().fold(0.0_f32, |m, b| m.max(b.end));
        (self.peaks.len() as f32 / PEAKS_PER_SECOND).max(self.lyrics_end).max(hidden_end).max(10.0)
    }

    fn visible(&self) -> f32 {
        self.width / self.pps
    }

    fn max_start(&self) -> f32 {
        (self.duration() - self.visible()).max(0.0)
    }

    // Mép block nằm dưới chuột: (khối số mấy, có phải mép trái). lane_h = chiều cao 1 hàng
    fn edge_at(&self, x: f32, y: f32, lane_h: f32) -> Option<(usize, bool)> {
        let mut best = None;
        let mut best_dist = EDGE_GRAB + 1.0;
        for (i, block) in self.blocks.iter().enumerate() {
            let top = RULER_HEIGHT + block.lane as f32 * lane_h;
            if y < top || y >= top + lane_h {
                continue;
            }
            for (is_start, time) in [(true, block.start), (false, block.end)] {
                let edge_x = (time - self.view_start) * self.pps;
                if edge_x < 0.0 {
                    continue;
                }
                let mut dist = (x - edge_x).abs();
                // 2 mép dính nhau thì ưu tiên block mà chuột đang nằm bên trong
                if (is_start && x < edge_x) || (!is_start && x > edge_x) {
                    dist += 0.5;
                }
                if dist <= best_dist {
                    best = Some((i, is_start));
                    best_dist = dist;
                }
            }
        }
        best
    }

    // Không cho kéo đè lên block khác cùng hàng
    fn edge_limits(&self, index: usize, is_start: bool) -> Edge {
        let block = self.blocks.row_data(index).unwrap();
        let mut prev_end = 0.0_f32;
        let mut next_start = self.duration();
        for (i, other) in self.blocks.iter().enumerate() {
            if i == index || other.lane != block.lane {
                continue;
            }
            if other.end <= block.start {
                prev_end = prev_end.max(other.end);
            } else if other.start >= block.end {
                next_start = next_start.min(other.start);
            }
        }
        let (low, high) = if is_start {
            (prev_end, block.end - MIN_BLOCK)
        } else {
            (block.start + MIN_BLOCK, next_start)
        };
        Edge { index, is_start, low, high }
    }

    // Kéo mép đang giữ tới vị trí x
    fn move_edge(&mut self, x: f32) {
        let Some(edge) = &self.edge else { return };
        let Some(mut block) = self.blocks.row_data(edge.index) else { return };
        // Không dùng clamp(): block quá ngắn làm low > high sẽ bị panic
        let time = (self.view_start + x / self.pps).max(edge.low).min(edge.high);
        if edge.is_start {
            block.start = time;
        } else {
            block.end = time;
            self.lyrics_end = self.lyrics_end.max(time);
        }
        self.blocks.set_row_data(edge.index, block);
    }

    // Chọn các khối chạm vào vùng (x0, y0)-(x1, y1) (pixel trong timeline), bỏ chọn các khối còn lại
    fn select_area(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, lane_h: f32) {
        let (left, right) = (x0.min(x1), x0.max(x1));
        let (top, bottom) = (y0.min(y1), y0.max(y1));
        let from = self.view_start + left / self.pps;
        let to = self.view_start + right / self.pps;
        for i in 0..self.blocks.row_count() {
            let mut block = self.blocks.row_data(i).unwrap();
            let lane_top = RULER_HEIGHT + block.lane as f32 * lane_h;
            let hit = block.start <= to && block.end >= from && lane_top <= bottom && lane_top + lane_h >= top;
            if block.selected != hit {
                block.selected = hit;
                self.blocks.set_row_data(i, block);
            }
        }
    }

    // Bấm chuột phải tại (x, y): trúng block chưa chọn thì chọn block đó. Trả về true nếu trúng block
    fn right_click(&mut self, x: f32, y: f32, lane_h: f32) -> bool {
        let time = self.view_start + x / self.pps;
        let hit = self.blocks.iter().position(|b| {
            let top = RULER_HEIGHT + b.lane as f32 * lane_h;
            y >= top && y < top + lane_h && b.start <= time && time <= b.end
        });
        let Some(index) = hit else { return false };
        if !self.blocks.row_data(index).unwrap().selected {
            self.select_area(x, y, x, y, lane_h);
        }
        true
    }

    // Bỏ chọn tất cả
    fn clear_selection(&mut self) {
        for i in 0..self.blocks.row_count() {
            let mut block = self.blocks.row_data(i).unwrap();
            if block.selected {
                block.selected = false;
                self.blocks.set_row_data(i, block);
            }
        }
    }

    // Xóa các khối đang chọn
    fn delete_selected(&mut self) {
        // Từ cuối lên đầu, để xóa không làm lệch thứ tự
        for i in (0..self.blocks.row_count()).rev() {
            if self.blocks.row_data(i).is_some_and(|b| b.selected) {
                self.blocks.remove(i);
                self.block_ids.remove(i);
            }
        }
        self.lyrics_end = self.blocks.iter().fold(0.0, |m, b| m.max(b.end));
    }

    // Tính khoảng trống giữa các chữ liền nhau của cùng 1 dòng
    fn update_gaps(&self) {
        let mut order: Vec<(i32, f32, usize)> = self
            .blocks
            .iter()
            .zip(&self.block_ids)
            .enumerate()
            .map(|(i, (block, &(id, _)))| (id, block.start, i))
            .collect();
        order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (n, &(id, _, i)) in order.iter().enumerate() {
            let mut block = self.blocks.row_data(i).unwrap();
            let next = order.get(n + 1).filter(|next| next.0 == id);
            let gap = next.map_or(0.0, |next| (next.1 - block.end).max(0.0));
            if block.gap != gap {
                block.gap = gap;
                self.blocks.set_row_data(i, block);
            }
        }
    }

    // Chụp các block của cặp đang mở
    fn states(&self) -> Vec<BlockState> {
        self.blocks
            .iter()
            .zip(&self.block_ids)
            .map(|(b, &(id, unit))| BlockState { id, unit, text: b.text.to_string(), start: b.start, end: b.end, lane: b.lane })
            .collect()
    }

    // Đưa 1 bộ block lên timeline
    fn show_states(&mut self, blocks: &[BlockState]) {
        let list: Vec<TimelineBlock> = blocks
            .iter()
            .map(|b| TimelineBlock { text: b.text.as_str().into(), start: b.start, end: b.end, lane: b.lane, gap: 0.0, selected: false })
            .collect();
        self.blocks.set_vec(list);
        self.block_ids = blocks.iter().map(|b| (b.id, b.unit)).collect();
        self.lyrics_end = blocks.iter().fold(0.0, |m, b| m.max(b.end));
        self.edge = None;
        self.holding = false;
        self.live = false;
    }

    // Đổi mốc zoom, giữ nguyên thời điểm nằm ở vị trí x
    fn set_zoom(&mut self, index: i32, x: f32) {
        let anchor = self.view_start + x / self.pps;
        self.zoom = index.clamp(0, ZOOM_LEVELS.len() as i32 - 1) as usize;
        self.pps = ZOOM_LEVELS[self.zoom].max(self.width / self.duration()).min(1000.0);
        self.view_start = anchor - x / self.pps;
        self.follow = Follow::ApproachCenter;
    }

    // Dòng hiện tại = dòng của khối bắt đầu gần nhất trước playhead
    fn current_id(&self) -> Option<i32> {
        self.blocks
            .iter()
            .zip(&self.block_ids)
            .filter(|(block, _)| block.start <= self.position)
            .max_by(|a, b| a.0.start.total_cmp(&b.0.start))
            .map(|(_, &(id, _))| id)
    }

    // Kéo dài khối đang record tới playhead
    fn grow_block(&mut self) {
        let last = self.blocks.row_count() - 1;
        let mut block = self.blocks.row_data(last).unwrap();
        block.end = self.position.max(block.start);
        self.lyrics_end = self.lyrics_end.max(block.end);
        self.blocks.set_row_data(last, block);
    }

    // Độ dài bài nhạc (giây), 0 nếu chưa có nhạc
    fn music_end(&self) -> f32 {
        self.peaks.len() as f32 / PEAKS_PER_SECOND
    }

    // Người dùng đặt playhead tại giây `time` (kéo seek bar)
    fn seek_to_time(&mut self, time: f32) {
        self.position = time.clamp(0.0, self.music_end());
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
    let out = crate::proc::command("ffmpeg")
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

// Các phần sẽ record của 1 dòng: cả câu, hoặc từng chữ / âm tiết (tách theo "/")
fn units_of(row: &LyricRow, by_word: bool) -> Vec<String> {
    let words: Vec<String> = row
        .raw
        .split(|c: char| c == '/' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    if by_word && !words.is_empty() {
        words
    } else {
        vec![row.line.to_string()]
    }
}

// Đổi block từ dạng trong file .fkp (chữ, bắt đầu, kết thúc, dòng số mấy) sang dạng của timeline
fn states_from(rows: &[LyricRow], mut blocks: Vec<(String, f32, f32, usize)>) -> Vec<BlockState> {
    blocks.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Đếm số khối của mỗi dòng để biết dòng đó record kiểu nào
    let mut count = vec![0; rows.len()];
    for b in &blocks {
        if let Some(n) = count.get_mut(b.3) {
            *n += 1;
        }
    }
    let mut next = vec![0; rows.len()];
    let mut states = Vec::new();
    for (text, start, end, row) in blocks {
        let Some(line) = rows.get(row) else { continue };
        // 1 khối mang cả câu = Line by line, còn lại là từng chữ
        let unit = (count[row] > 1 || text != line.line.as_str()).then_some(next[row]);
        next[row] += 1;
        states.push(BlockState { id: line.id, unit, text, start, end, lane: (row % 2) as i32 });
    }
    states
}

// Đổi ngược lại: (chữ, bắt đầu, kết thúc, dòng số mấy)
pub fn blocks_of(rows: &[LyricRow], states: &[BlockState]) -> Vec<(String, f32, f32, usize)> {
    states
        .iter()
        .filter_map(|b| Some((b.text.clone(), b.start, b.end, rows.iter().position(|r| r.id == b.id)?)))
        .collect()
}

// Tô sáng dòng đang record bên khung Lyrics
fn select_row(rows: &VecModel<LyricRow>, index: usize) {
    for i in 0..rows.row_count() {
        let mut row = rows.row_data(i).unwrap();
        row.selected = i == index;
        rows.set_row_data(i, row);
    }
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

// Giây -> "01:05" (hoặc "01:02:03" từ 1 giờ trở lên). Luôn đủ 2 chữ số, chỉ hiện giờ khi cần
fn clock(seconds: f32) -> String {
    let total = seconds.max(0.0) as u32;
    if total >= 3600 {
        format!("{:02}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

// Cập nhật thước, waveform và vị trí mỗi khi zoom, cuộn, đổi kích thước
fn redraw(window: &MainWindow, s: &mut State) {
    window.set_other_lyrics(!s.stash_rows.is_empty());
    let width = window.get_wave_width().max(1.0);
    s.width = width;
    let duration = s.duration();
    s.pps = ZOOM_LEVELS[s.zoom].max(width / duration).min(1000.0);
    window.set_zoom_value(s.zoom as f32);
    s.view_start = s.view_start.clamp(0.0, (duration - width / s.pps).max(0.0));
    s.position = s.position.clamp(0.0, duration);

    if window.get_recording() {
        window.set_follow_row(s.rec_row as i32);
    }

    // Playhead tới câu nào thì tô sáng câu đó (đang record thì không giành)
    let current = s.current_id();
    if current != s.lit {
        s.lit = current;
        if !window.get_recording() {
            if let Some(row) = s.rows.iter().position(|r| Some(r.id) == current) {
                select_row(&s.rows, row);
                window.set_follow_row(row as i32);
            }
        }
    }

    s.update_gaps();
    window.set_view_start(s.view_start);
    window.set_pps(s.pps);
    window.set_position(s.position);

    // Seek bar: giờ hiện tại và tổng thời gian
    let total = s.music_end();
    window.set_music_seconds(total);
    window.set_position_text(clock(s.position.min(total)).into());
    window.set_duration_text(clock(total).into());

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

    // Chọn bước thước sao cho các vạch lớn cách nhau ít nhất 70px; mỗi bước chia thành `minor` đoạn nhỏ
    let (step, minor) = [
        (0.5, 5),
        (1.0, 10),
        (2.0, 4),
        (5.0, 5),
        (10.0, 10),
        (15.0, 5),
        (30.0, 6),
        (60.0, 6),
        (120.0, 4),
        (300.0, 5),
        (600.0, 10),
    ]
    .into_iter()
    .find(|(step, _)| step * s.pps >= 70.0)
    .unwrap_or((1800.0_f32, 6));
    let first = (s.wave_start / step).floor() as i32 * minor;
    let last = ((s.wave_start + 3.0 * visible) / step).ceil() as i32 * minor;
    let ticks: Vec<RulerTick> = (first..=last)
        .map(|n| {
            let time = n as f32 * step / minor as f32;
            let major = n % minor == 0;
            let label = if major { format!("{}:{:04.1}", (time / 60.0) as i32, time % 60.0) } else { String::new() };
            RulerTick { time, label: label.into(), major }
        })
        .collect();

    window.set_ticks(ModelRc::new(VecModel::from(ticks)));
    window.set_wave_start(s.wave_start);
    window.set_waveform(draw_waveform(s, 3.0 * width, height, scale));
}

// 1 khối được chụp lại cho Undo (không cần gap vì tính lại được)
#[derive(Clone, PartialEq)]
pub struct BlockState {
    pub id: i32,
    pub unit: Option<usize>,
    text: String,
    start: f32,
    end: f32,
    lane: i32,
}

// Phần của Timeline mà project.rs và history.rs được dùng
#[derive(Clone)]
pub struct Timeline(Rc<RefCell<State>>);

impl Timeline {
    // Cho preview biết đang record tới đâu: (dòng đang record, chữ đang record trong dòng, có phải Word by word)
    pub fn record_view(&self) -> (usize, Option<usize>, bool) {
        let s = self.0.borrow();
        let current = (s.unit + s.holding as usize).checked_sub(1);
        (s.rec_row, current, s.by_word)
    }

    pub fn music_path(&self) -> Option<PathBuf> {
        let s = self.0.borrow();
        let path = s.audio.as_ref().map(|a| a.path.clone()).or_else(|| s.missing_music.clone())?;
        // Lưu đường dẫn đầy đủ, mở từ thư mục khác vẫn tìm ra
        Some(std::path::absolute(&path).unwrap_or(path))
    }

    // Độ dài bài nhạc (giây), 0 nếu chưa có nhạc. Export dùng để biết xuất bao lâu
    pub fn music_seconds(&self) -> f32 {
        self.0.borrow().peaks.len() as f32 / PEAKS_PER_SECOND
    }

    // Cặp đang mở: 0 = Line 1 + 2, 1 = Line 3 + 4
    pub fn pair(&self) -> usize {
        self.0.borrow().pair
    }

    // Đổi cặp: cất lời + block đang mở, lấy của cặp kia ra
    pub fn set_pair(&self, window: &MainWindow, pair: usize) {
        let s = &mut *self.0.borrow_mut();
        if pair == s.pair {
            return;
        }
        let rows: Vec<LyricRow> = s.rows.iter().collect();
        let blocks = s.states();
        s.rows.set_vec(std::mem::replace(&mut s.stash_rows, rows));
        let other = std::mem::replace(&mut s.stash_blocks, blocks);
        s.show_states(&other);
        s.pair = pair;
        s.lit = s.current_id();
        window.set_follow_row(-1);
        window.set_lyrics_pair(pair as i32);
        redraw(window, s);
    }

    // Lời và block của CẢ 2 cặp, luôn theo thứ tự [Line 1 + 2, Line 3 + 4] dù đang mở cặp nào
    pub fn parts(&self) -> [(Vec<LyricRow>, Vec<BlockState>); 2] {
        let s = self.0.borrow();
        let shown = (s.rows.iter().collect(), s.states());
        let hidden = (s.stash_rows.clone(), s.stash_blocks.clone());
        if s.pair == 0 { [shown, hidden] } else { [hidden, shown] }
    }

    // Dùng khi xuất phụ đề: gộp 2 cặp rồi xếp các dòng theo lúc bắt đầu hát
    pub fn merged(&self, second: bool) -> (Vec<LyricRow>, Vec<BlockState>) {
        let [(mut rows, mut blocks), (rows2, blocks2)] = self.parts();
        if !second || blocks2.is_empty() {
            return (rows, blocks);
        }
        rows.extend(rows2);
        blocks.extend(blocks2);
        let start = |id: i32| blocks.iter().filter(|b| b.id == id).map(|b| b.start).fold(f32::INFINITY, f32::min);
        rows.sort_by(|a, b| start(a.id).total_cmp(&start(b.id)));
        (rows, blocks)
    }

    // Chép timing của Line 1 + 2 sang Line 3 + 4 (dòng thứ mấy lấy của dòng thứ đó).
    // Trả về các dòng không chép được: (vị trí dòng, số âm tiết bên 1+2, số âm tiết bên 3+4)
    pub fn copy_timing(&self, window: &MainWindow) -> (usize, Vec<(usize, usize, usize)>) {
        let s = &mut *self.0.borrow_mut();
        let (mut copied, mut wrong) = (0, Vec::new());
        if s.pair != 1 {
            return (copied, wrong); // nút chỉ có ở tab Line 3 + 4: stash đang giữ Line 1 + 2
        }
        let mut blocks = s.states();
        for (i, (from, to)) in s.stash_rows.iter().zip(s.rows.iter()).enumerate() {
            let source: Vec<&BlockState> = s.stash_blocks.iter().filter(|b| b.id == from.id).collect();
            if source.is_empty() {
                continue; // dòng bên 1+2 chưa record
            }
            let by_word = source.iter().any(|b| b.unit.is_some());
            let units = units_of(&to, by_word);
            // Record từng chữ thì 2 dòng phải cùng số âm tiết (tính cả dấu "/")
            let need = units_of(from, by_word).len();
            if by_word && units.len() != need {
                wrong.push((i, need, units.len()));
                continue;
            }
            blocks.retain(|b| b.id != to.id); // bỏ timing cũ của dòng này
            for b in source {
                let unit = b.unit.filter(|_| by_word);
                let Some(text) = units.get(unit.unwrap_or(0)) else { continue };
                blocks.push(BlockState { id: to.id, unit, text: text.clone(), start: b.start, end: b.end, lane: (i % 2) as i32 });
            }
            copied += 1;
        }
        blocks.sort_by(|a, b| a.start.total_cmp(&b.start));
        s.show_states(&blocks);
        redraw(window, s);
        (copied, wrong)
    }

    // Đổi tên (hoặc xóa) character trong các dòng của 1 cặp
    pub fn rename_character(&self, pair: usize, old: &str, new: &str) {
        let s = &mut *self.0.borrow_mut();
        if pair == s.pair {
            for i in 0..s.rows.row_count() {
                let mut row = s.rows.row_data(i).unwrap();
                if row.character.as_str() == old {
                    row.character = new.into();
                    s.rows.set_row_data(i, row);
                }
            }
        } else {
            for row in s.stash_rows.iter_mut().filter(|r| r.character.as_str() == old) {
                row.character = new.into();
            }
        }
    }

    // Đưa lời, khối và nhạc về như lúc chụp
    pub fn restore(&self, window: &MainWindow, parts: [(Vec<LyricRow>, Vec<BlockState>); 2], music: Option<PathBuf>) {
        let music_changed = self.music_path() != music;
        let s = &mut *self.0.borrow_mut();
        let [first, second] = parts;
        let ((rows, blocks), (stash_rows, stash_blocks)) = if s.pair == 0 { (first, second) } else { (second, first) };
        s.rows.set_vec(rows);
        s.stash_rows = stash_rows;
        s.stash_blocks = stash_blocks;
        s.show_states(&blocks);
        s.lit = s.current_id(); // không giành dòng đang chọn
        if music_changed {
            s.audio = None;
            s.missing_music = None;
            s.peaks.clear();
            s.clock = None;
            window.set_playing(false);
            if let Some(path) = music {
                let peaks = load_peaks(&path);
                if !peaks.is_empty() {
                    s.audio = Audio::open(path.clone(), SPEEDS[window.get_speed_value().round() as usize]);
                    s.peaks = peaks;
                }
                if s.audio.is_none() {
                    s.missing_music = Some(path);
                }
            }
            s.wave_key = [0.0; 4];
            window.set_has_music(s.audio.is_some());
        }
        redraw(window, s);
    }

    // Nạp nhạc và khối của project vừa mở (gọi sau clear). Trả về false nếu không mở được nhạc
    pub fn load(
        &self,
        window: &MainWindow,
        rows: &VecModel<LyricRow>,
        blocks: Vec<(String, f32, f32, usize)>,
        music: Option<PathBuf>,
    ) -> bool {
        let s = &mut *self.0.borrow_mut();
        let lines: Vec<LyricRow> = rows.iter().collect();
        let states = states_from(&lines, blocks);
        s.show_states(&states);
        let mut ok = true;
        if let Some(path) = music {
            let peaks = load_peaks(&path);
            if !peaks.is_empty() {
                let rate = SPEEDS[window.get_speed_value().round() as usize];
                s.audio = Audio::open(path.clone(), rate);
                s.peaks = peaks;
            }
            if s.audio.is_none() {
                s.missing_music = Some(path); // Save vẫn giữ đường dẫn cũ
                ok = false;
            }
        }
        s.wave_key = [0.0; 4];
        window.set_has_music(s.audio.is_some());
        redraw(window, s);
        ok
    }

    // Lời + block của Line 3 + 4 trong project vừa mở (cất sẵn, chưa hiện)
    pub fn load_second(&self, window: &MainWindow, rows: Vec<LyricRow>, blocks: Vec<(String, f32, f32, usize)>) {
        let s = &mut *self.0.borrow_mut();
        s.stash_blocks = states_from(&rows, blocks);
        s.stash_rows = rows;
        redraw(window, s);
    }

    // Nạp nhạc từ 1 đường dẫn có sẵn (vd. audio của video): đọc ở thread phụ, xong thì báo giao diện
    pub fn open_music_file(&self, window: &MainWindow, path: PathBuf) {
        let inbox = self.0.borrow().inbox.clone();
        let weak = window.as_weak();
        thread::spawn(move || {
            let peaks = load_peaks(&path);
            // Đọc lỗi thì giữ nguyên nhạc cũ
            if !peaks.is_empty() {
                *inbox.lock().unwrap() = Some((path, peaks));
            }
            let _ = weak.upgrade_in_event_loop(|window| {
                window.invoke_music_loaded();
                window.invoke_commit("".into());
            });
        });
    }

    // Thay toàn bộ khối bằng lời từ file .lrc (giữ nguyên nhạc)
    pub fn load_lrc(&self, window: &MainWindow, rows: &VecModel<LyricRow>, lines: &[crate::lrc::LrcLine]) {
        let s = &mut *self.0.borrow_mut();
        let mut blocks = Vec::new();
        s.block_ids.clear();
        for (i, (line, row)) in lines.iter().zip(rows.iter()).enumerate() {
            let lane = (i % 2) as i32; // Line 1 / Line 2 xen kẽ
            let block = |text: &str, start, end| TimelineBlock { text: text.into(), start, end, lane, gap: 0.0, selected: false };
            if line.words.is_empty() {
                // Giờ theo dòng: cả câu là 1 khối (Line by line)
                blocks.push(block(&row.line, line.start, line.end));
                s.block_ids.push((row.id, None));
            } else {
                // Giờ từng chữ: mỗi chữ / âm tiết 1 khối (Word by word)
                let units = row.raw.split_whitespace().flat_map(|w| w.split('/')).filter(|u| !u.is_empty());
                for (n, (unit, &(start, end))) in units.zip(&line.words).enumerate() {
                    blocks.push(block(unit, start, end));
                    s.block_ids.push((row.id, Some(n)));
                }
            }
        }
        s.blocks.set_vec(blocks);
        s.lyrics_end = lines.iter().fold(0.0, |m, l| m.max(l.end));
        s.edge = None;
        s.lit = None;
        redraw(window, s);
    }

    // Bỏ nhạc và toàn bộ khối
    pub fn clear(&self, window: &MainWindow) {
        let s = &mut *self.0.borrow_mut();
        s.audio = None;
        s.missing_music = None;
        s.peaks.clear();
        s.blocks.set_vec(Vec::new());
        s.block_ids.clear();
        s.stash_rows.clear();
        s.stash_blocks.clear();
        s.pair = 0;
        window.set_lyrics_pair(0);
        window.set_other_lyrics(false);
        s.edge = None;
        s.lyrics_end = 0.0;
        s.position = 0.0;
        s.view_start = 0.0;
        s.holding = false;
        s.live = false;
        s.lit = None;
        s.clock = None;
        s.follow = Follow::ApproachCenter;
        s.wave_key = [0.0; 4]; // vẽ lại waveform trống
        window.set_has_music(false);
        window.set_playing(false);
        redraw(window, s);
    }
}

pub fn setup(window: &MainWindow, rows: Rc<VecModel<LyricRow>>, audio: Option<String>) -> Timeline {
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
        s.lit = None; // người dùng vừa tua: tô lại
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
    // Kéo seek bar: giống on_seek nhưng theo giây
    on!(on_seek_to, |s, time| {
        s.lit = None;
        if !s.dragging {
            if let Some(audio) = &s.audio {
                s.resume = !audio.player.is_paused();
                audio.player.pause();
            }
        }
        s.dragging = true;
        s.mouse_x = s.width / 2.0; // chuột không sát mép timeline nên timeline không tự cuộn
        s.seek_to_time(time);
        s.follow = Follow::ApproachCenter;
        s.follow_playhead();
    });
    // Giữ chuột vào 1 dòng lyrics: tua tới chỗ bắt đầu của dòng đó
    on!(on_row_held, |s, id| {
        // Tìm trong các block thuộc dòng này, lấy thời điểm bắt đầu nhỏ nhất
        let start = s
            .blocks
            .iter()
            .zip(&s.block_ids)
            .filter(|(_, ids)| ids.0 == id)
            .map(|(block, _)| block.start)
            .min_by(f32::total_cmp);
        // Dòng chưa record thì không có block nào: thôi
        let Some(start) = start else { return };
        s.lit = None; // người dùng vừa tua: tô lại
        s.position = start;
        if let Some(audio) = &mut s.audio {
            audio.seek(start); // đang phát thì phát tiếp, đang dừng thì vẫn dừng
        }
        s.clock = None;
        s.follow = Follow::ApproachCenter;
        s.follow_playhead(); // cuộn timeline cho thấy playhead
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
        s.edge = None;
        s.clock = None;
    });
    // Kéo mép block (không cho kéo khi đang record)
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_edge_at(move |x, y| {
        let Some(window) = weak.upgrade() else { return false };
        !window.get_recording() && shared.borrow().edge_at(x, y, window.get_wave_height()).is_some()
    });
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_edge_grab(move |x, y| {
        let Some(window) = weak.upgrade() else { return false };
        if window.get_recording() {
            return false;
        }
        let s = &mut *shared.borrow_mut();
        let hit = s.edge_at(x, y, window.get_wave_height());
        s.edge = hit.map(|(index, is_start)| s.edge_limits(index, is_start));
        s.edge.is_some()
    });
    on!(on_edge_move, |s, x| {
        s.move_edge(x);
    });
    // Kéo vùng chọn trong Line 1 / Line 2
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_select_area(move |x0, y0, x1, y1| {
        let Some(window) = weak.upgrade() else { return };
        if window.get_recording() {
            return;
        }
        shared.borrow_mut().select_area(x0, y0, x1, y1, window.get_wave_height());
    });
    // Bấm chuột phải: trả về true thì hiện menu Delete
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_menu_at(move |x, y| {
        let Some(window) = weak.upgrade() else { return false };
        !window.get_recording() && shared.borrow_mut().right_click(x, y, window.get_wave_height())
    });
    on!(on_delete_blocks, |s| {
        s.delete_selected();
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
        s.lit = None;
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
    state.borrow_mut().inbox = inbox.clone();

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
                    .set_title(crate::i18n::tr("Open music file", "Mở tệp nhạc"))
                    .add_filter("Audio", &["mp3", "wav", "flac", "ogg", "m4a"])
                    .pick_file();
                if let Some(path) = file {
                    let peaks = load_peaks(&path);
                    // Đọc lỗi thì giữ nguyên nhạc cũ
                    if !peaks.is_empty() {
                        *inbox.lock().unwrap() = Some((path, peaks));
                        let _ = weak.upgrade_in_event_loop(|window| {
                            window.invoke_music_loaded();
                            window.invoke_commit("".into());
                        });
                    }
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });

    window.set_blocks(ModelRc::from(state.borrow().blocks.clone()));
    state.borrow_mut().rows = rows.clone();

    // Lời thay đổi: cập nhật chữ trong các khối
    let lines = rows.clone();
    on!(on_lyrics_changed, |s| {
        // Từ cuối lên đầu, để xóa không làm lệch thứ tự
        for i in (0..s.block_ids.len()).rev() {
            // Tìm xem dòng của khối này giờ đang nằm ở đâu
            let (id, unit) = s.block_ids[i];
            let found = lines.iter().enumerate().find(|(_, r)| r.id == id);
            let text = found.as_ref().and_then(|(_, r)| match unit {
                Some(k) => units_of(r, true).get(k).cloned(),
                None => Some(r.line.to_string()),
            });
            match found.zip(text) {
                Some(((row, _), text)) => {
                    let mut block = s.blocks.row_data(i).unwrap();
                    block.text = text.into();
                    block.lane = (row % 2) as i32;
                    s.blocks.set_row_data(i, block);
                }
                None => {
                    s.block_ids.remove(i);
                    s.blocks.remove(i);
                }
            }
        }
    });

    // Bắt đầu record: từ dòng đang chọn, không chọn thì từ dòng đầu
    let lines = rows.clone();
    on!(on_record_started, |s, by_word| {
        s.by_word = by_word;
        s.unit = 0;
        s.live = false;
        s.holding = false;
        s.edge = None;
        s.clear_selection();
        s.rec_row = lines.iter().position(|r| r.selected).unwrap_or(0);
        select_row(&lines, s.rec_row);
    });

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_record_key(move |down| {
        let Some(window) = weak.upgrade() else { return false };
        let mut finished = false;
        let mut line_done = false;
        {
            let s = &mut *shared.borrow_mut();
            if down && !s.holding && s.rec_row < rows.row_count() {
                let line = rows.row_data(s.rec_row).unwrap();
                let units = units_of(&line, s.by_word);
                let k = s.unit.min(units.len() - 1);
                // Chốt khối của chữ trước tại đây
                if s.live {
                    s.grow_block();
                }
                // Chữ đầu dòng: xóa khối cũ của cả dòng
                if k == 0 {
                    for i in (0..s.block_ids.len()).rev() {
                        if s.block_ids[i].0 == line.id {
                            s.block_ids.remove(i);
                            s.blocks.remove(i);
                        }
                    }
                }
                s.blocks.push(TimelineBlock {
                    text: units[k].as_str().into(),
                    start: s.position,
                    end: s.position,
                    lane: (s.rec_row % 2) as i32, // xen kẽ Line 1 / Line 2
                    gap: 0.0,
                    selected: false,
                });
                s.block_ids.push((line.id, s.by_word.then_some(k)));
                s.holding = true;
                s.live = true;
            } else if !down && s.holding {
                s.holding = false;
                let count = units_of(&rows.row_data(s.rec_row).unwrap(), s.by_word).len();
                if s.unit + 1 < count {
                    // Chưa hết dòng: khối vẫn dài ra tới lần nhấn sau
                    s.unit += 1;
                } else {
                    s.grow_block();
                    s.live = false;
                    s.unit = 0;
                    s.rec_row += 1;
                    line_done = true;
                    if s.rec_row < rows.row_count() {
                        select_row(&rows, s.rec_row);
                    } else {
                        finished = true;
                    }
                }
            }
        }
        // Gọi sau khi đã trả lại state, vì nó sẽ gọi ngược vào Rust
        if finished {
            window.invoke_toggle_record();
        }
        line_done
    });

    // Remove Music File: bỏ nhạc nhưng giữ nguyên các khối lời
    let weak = window.as_weak();
    let shared = state.clone();
    window.on_remove_music(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *shared.borrow_mut();
        s.audio = None; // bỏ player là tắt tiếng luôn
        s.missing_music = None;
        s.peaks.clear(); // xóa dữ liệu sóng âm
        s.clock = None;
        s.position = 0.0;
        s.view_start = 0.0;
        s.follow = Follow::ApproachCenter;
        s.wave_key = [0.0; 4]; // vẽ lại waveform trống
        window.set_has_music(false);
        window.set_playing(false);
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
            s.missing_music = None;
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
    let handle = Timeline(state.clone());
    window.on_frame(move || {
        let Some(window) = weak.upgrade() else { return };
        let s = &mut *state.borrow_mut();
        // Thoát record khi đang giữ Space thì chốt khối ở đó
        if !window.get_recording() {
            s.holding = false;
            s.live = false;
        }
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
        if s.live {
            s.grow_block();
        }
        s.follow_playhead();
        redraw(&window, s);
    });

    handle
}