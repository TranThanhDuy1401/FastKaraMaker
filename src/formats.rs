// Định dạng xuất video và cách ghép lệnh ffmpeg (giống overlay_formats.py bên Python)
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

// ---------- FPS: (nhãn, tử số, mẫu số) ----------
pub const FPS_PRESETS: [(&str, i64, i64); 8] = [
    ("23.976", 24000, 1001),
    ("24", 24, 1),
    ("25", 25, 1),
    ("29.97", 30000, 1001),
    ("30", 30, 1),
    ("50", 50, 1),
    ("59.94", 60000, 1001),
    ("60", 60, 1),
];
pub const DEFAULT_FPS_INDEX: usize = 4; // 30 fps

// ---------- Key Color: (nhãn, màu) ----------
pub const KEY_COLORS: [(&str, (u8, u8, u8)); 2] = [("Green", (0, 255, 0)), ("Pink", (255, 0, 255))];

// ---------- Audio: (encoder cần có, đối số ffmpeg), cái nào có trước thì dùng ----------
pub type Audio = &'static [(&'static str, &'static [&'static str])];
const AUDIO_PCM: Audio = &[("pcm_s16le", &["-c:a", "pcm_s16le"])];
const AUDIO_AAC: Audio = &[("aac", &["-c:a", "aac", "-b:a", "256k"])];
const AUDIO_WEBM: Audio = &[("libopus", &["-c:a", "libopus", "-b:a", "192k"]), ("libvorbis", &["-c:a", "libvorbis", "-q:a", "6"])];
const NO_AUDIO: Audio = &[];

// Gắn nhãn để editor đọc màu theo Rec.709 (chuẩn của video HD)
const BT709_TAGS: [&str; 8] = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];

// alpha: true = giữ trong suốt, false = nền là Key Color
// sequence: true = một thư mục ảnh PNG, false = một file video
// yuv: true = đổi RGB -> YUV theo Rec.709
// needs_even: true = chiều rộng và cao phải là số chẵn
#[derive(Clone)]
pub struct Format {
    pub id: &'static str,
    pub label: &'static str,
    pub alpha: bool,
    pub sequence: bool,
    pub ext: &'static str,
    pub encoder: String,
    pub args: Vec<String>,
    pub pix: String,
    pub yuv: bool,
    pub needs_even: bool,
    pub audio: Audio,
    pub hint: &'static str,
    pub hw_init: Vec<String>,
    pub hwupload: bool,
    pub gpu_label: Option<String>,
}

impl Format {
    // Format này có audio được không (PNG sequence thì không)
    pub fn audio_possible(&self) -> bool {
        !self.audio.is_empty()
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[allow(clippy::too_many_arguments)]
fn format(
    (id, label, alpha, sequence, ext): (&'static str, &'static str, bool, bool, &'static str),
    (encoder, args, pix): (&str, &[&str], &str),
    (yuv, needs_even): (bool, bool),
    audio: Audio,
    hint: &'static str,
) -> Format {
    Format {
        id,
        label,
        alpha,
        sequence,
        ext,
        encoder: encoder.into(),
        args: strings(args),
        pix: pix.into(),
        yuv,
        needs_even,
        audio,
        hint,
        hw_init: Vec::new(),
        hwupload: false,
        gpu_label: None,
    }
}

pub fn all_formats() -> Vec<Format> {
    vec![
        // ----- Có alpha -----
        format(
            ("vp9_alpha", "WebM VP9 (alpha)", true, false, ".webm"),
            ("libvpx-vp9", &["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "18", "-auto-alt-ref", "0", "-row-mt", "1", "-deadline", "good", "-cpu-used", "3"], "yuva420p"),
            (true, true),
            AUDIO_WEBM,
            "Small files. Best for Shotcut and Kdenlive. DaVinci Resolve (Linux free) cannot read it. Edges are a little softer because the color is stored at half resolution.",
        ),
        format(
            ("vp8_alpha", "WebM VP8 (alpha)", true, false, ".webm"),
            ("libvpx", &["-c:v", "libvpx", "-b:v", "20M", "-crf", "8", "-auto-alt-ref", "0"], "yuva420p"),
            (true, true),
            AUDIO_WEBM,
            "Older codec, kept as a fallback for Shotcut and Kdenlive.",
        ),
        format(
            ("prores4444", "ProRes 4444 (alpha)", true, false, ".mov"),
            ("prores_ks", &["-c:v", "prores_ks", "-profile:v", "4444", "-vendor", "apl0", "-qscale:v", "1"], "yuva444p10le"),
            (true, false),
            AUDIO_PCM,
            "Large files, cleanest edges. Use this for DaVinci Resolve. Also works in Shotcut and Kdenlive.",
        ),
        format(
            ("utvideo_alpha", "Ut Video (alpha, lossless)", true, false, ".avi"),
            ("utvideo", &["-c:v", "utvideo"], "gbrap"),
            (false, false),
            AUDIO_PCM,
            "Lossless and big. Opens in Shotcut and Kdenlive. DaVinci Resolve does not list it as supported.",
        ),
        format(
            ("qtrle_alpha", "QuickTime Animation (alpha, lossless)", true, false, ".mov"),
            ("qtrle", &["-c:v", "qtrle"], "argb"),
            (false, false),
            AUDIO_PCM,
            "Lossless and very large. DaVinci Resolve can read it.",
        ),
        format(
            ("png_seq", "PNG sequence (alpha)", true, true, ".png"),
            ("png", &["-c:v", "png"], "rgba"),
            (false, false),
            NO_AUDIO,
            "A folder with one PNG image per frame. The biggest and slowest option; use it only if nothing else works. No audio.",
        ),
        // ----- Không alpha (nền là Key Color) -----
        format(
            ("h264", "H.264 MP4", false, false, ".mp4"),
            ("libx264", &["-c:v", "libx264", "-preset", "medium", "-crf", "14", "-movflags", "+faststart"], "yuv420p"),
            (true, true),
            AUDIO_AAC,
            "Plays almost everywhere. DaVinci Resolve (Linux free) cannot read H.264.",
        ),
        format(
            ("h265", "H.265 MP4", false, false, ".mp4"),
            ("libx265", &["-c:v", "libx265", "-preset", "medium", "-crf", "16", "-tag:v", "hvc1", "-x265-params", "log-level=error", "-movflags", "+faststart"], "yuv420p"),
            (true, true),
            AUDIO_AAC,
            "Smaller than H.264 but slower to encode. DaVinci Resolve (Linux free) cannot read it.",
        ),
        format(
            ("vp9", "WebM VP9", false, false, ".webm"),
            ("libvpx-vp9", &["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "15", "-row-mt", "1", "-deadline", "good", "-cpu-used", "3"], "yuv420p"),
            (true, true),
            AUDIO_WEBM,
            "Small files. Good for Shotcut and Kdenlive.",
        ),
        format(
            ("prores422hq", "ProRes 422 HQ", false, false, ".mov"),
            ("prores_ks", &["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0"], "yuv422p10le"),
            (true, true),
            AUDIO_PCM,
            "High quality, large files. A good choice for DaVinci Resolve with a Key Color.",
        ),
        format(
            ("dnxhr_hq", "DNxHR HQ", false, false, ".mov"),
            ("dnxhd", &["-c:v", "dnxhd", "-profile:v", "dnxhr_hq"], "yuv422p"),
            (true, true),
            AUDIO_PCM,
            "Lighter than ProRes. DaVinci Resolve (Linux free) can read it.",
        ),
        format(
            ("dnxhr_hqx", "DNxHR HQX (10-bit)", false, false, ".mov"),
            ("dnxhd", &["-c:v", "dnxhd", "-profile:v", "dnxhr_hqx"], "yuv422p10le"),
            (true, true),
            AUDIO_PCM,
            "10-bit version of DNxHR HQ. DaVinci Resolve (Linux free) can read it.",
        ),
        format(
            ("utvideo", "Ut Video (lossless)", false, false, ".avi"),
            ("utvideo", &["-c:v", "utvideo"], "gbrp"),
            (false, false),
            AUDIO_PCM,
            "Lossless and big. Opens in Shotcut and Kdenlive. DaVinci Resolve does not list it as supported.",
        ),
    ]
}

// ---------- GPU encoder ----------
// Chỉ H.264 / H.265 (không alpha) mới có encoder GPU. Máy này chạy được cái nào thì thử bằng 3 khung hình nhỏ
#[derive(Clone)]
pub struct Gpu {
    pub id: &'static str,
    pub label: &'static str,
    pub encoder: String,
    pub pix: &'static str,
    pub args: Vec<String>,
    pub hw_init: Vec<String>,
    pub hwupload: bool,
}

fn gpu(id: &'static str, label: &'static str, encoder: String, pix: &'static str, args: &[&str], tag: bool, hw_init: Vec<String>, hwupload: bool) -> Gpu {
    let mut all = vec!["-c:v".to_string(), encoder.clone()];
    all.extend(strings(args));
    if tag {
        all.extend(strings(&["-tag:v", "hvc1"]));
    }
    all.extend(strings(&["-movflags", "+faststart"]));
    Gpu { id, label, encoder, pix, args: all, hw_init, hwupload }
}

fn vaapi_init() -> Option<Vec<String>> {
    let mut nodes: Vec<String> = fs::read_dir("/dev/dri")
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().to_string_lossy().into_owned())
        .filter(|p| p.rsplit('/').next().is_some_and(|n| n.starts_with("renderD")))
        .collect();
    nodes.sort();
    nodes.into_iter().next().map(|n| vec!["-vaapi_device".to_string(), n])
}

fn gpu_candidates() -> Vec<(&'static str, Gpu)> {
    let vaapi = vaapi_init();
    let mut list = Vec::new();
    for (id, prefix, tag, cq) in [("h264", "h264", false, "18"), ("h265", "hevc", true, "20")] {
        let q = if id == "h264" { "70" } else { "65" };
        list.push((id, gpu("nvenc", "NVIDIA GPU (NVENC)", format!("{prefix}_nvenc"), "yuv420p", &["-preset", "p5", "-rc", "vbr", "-cq", cq, "-b:v", "0"], tag, vec![], false)));
        list.push((id, gpu("qsv", "Intel GPU (Quick Sync)", format!("{prefix}_qsv"), "nv12", &["-preset", "medium", "-global_quality", cq], tag, vec![], false)));
        list.push((id, gpu("amf", "AMD GPU (AMF)", format!("{prefix}_amf"), "yuv420p", &["-quality", "quality", "-rc", "cqp", "-qp_i", cq, "-qp_p", cq], tag, vec![], false)));
        if let Some(init) = &vaapi {
            list.push((id, gpu("vaapi", "GPU (VAAPI)", format!("{prefix}_vaapi"), "nv12", &["-qp", cq], tag, init.clone(), true)));
        }
        list.push((id, gpu("videotoolbox", "Apple GPU (VideoToolbox)", format!("{prefix}_videotoolbox"), "yuv420p", &["-q:v", q], tag, vec![], false)));
    }
    list
}

// Chạy lệnh tối đa `secs` giây. Trả về (thành công, nội dung stderr). None = không chạy được
fn run_with_timeout(mut cmd: Command, secs: u64) -> Option<(bool, String)> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().ok()?;
    let mut err = child.stderr.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = err.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let deadline = Instant::now() + Duration::from_secs(secs);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    Some((ok, reader.join().unwrap_or_default()))
}

fn test_gpu(ffmpeg: &str, gpu: &Gpu) -> (bool, String) {
    let mut filters = vec![format!("format={}", gpu.pix)];
    if gpu.hwupload {
        filters.push("hwupload".into());
    }
    // -movflags chỉ là tùy chọn của file, không cần cho phép thử
    let mut args = gpu.args.clone();
    if let Some(i) = args.iter().position(|a| a == "-movflags") {
        args.drain(i..(i + 2).min(args.len()));
    }
    let mut cmd = crate::proc::command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(&gpu.hw_init)
        .args(["-f", "lavfi", "-i", "color=c=black:s=320x240:r=10:d=1", "-vf", &filters.join(","), "-frames:v", "3"])
        .args(&args)
        .args(["-f", "null", "-"]);
    run_with_timeout(cmd, 20).unwrap_or((false, String::new()))
}

// Máy này có gì: ffmpeg, các encoder, GPU encoder chạy được
pub struct Caps {
    pub ffmpeg: bool,
    pub encoders: HashSet<String>,
    pub gpu: HashMap<&'static str, Vec<Gpu>>,
    pub nvenc_problem: bool, // có NVENC nhưng ffmpeg này không dùng được với card NVIDIA của máy (driver lệch phiên bản, GPU không được hỗ trợ...)
}

fn list_encoders(ffmpeg: &str) -> Option<HashSet<String>> {
    let out = crate::proc::command(ffmpeg).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).output().ok()?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let mut names = HashSet::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(flags), Some(name)) = (parts.next(), parts.next()) else { continue };
        let mut chars = flags.chars();
        let ok = flags.len() == 6
            && matches!(chars.next(), Some('V' | 'A' | 'S'))
            && chars.all(|c| c == '.' || c.is_ascii_uppercase());
        if ok && name != "=" {
            names.insert(name.to_string());
        }
    }
    out.status.success().then_some(names)
}

static CAPS: Mutex<Option<HashMap<String, Arc<Caps>>>> = Mutex::new(None);

// Không có ffmpeg nào dùng được
pub fn no_caps() -> Arc<Caps> {
    Arc::new(Caps { ffmpeg: false, encoders: HashSet::new(), gpu: HashMap::new(), nvenc_problem: false })
}

// ffmpeg có trong PATH không (None = không có)
pub fn system_ffmpeg() -> Option<String> {
    verify_ffmpeg("ffmpeg").then(|| "ffmpeg".to_string())
}

// File này có đúng là một chương trình ffmpeg chạy được không
pub fn verify_ffmpeg(path: &str) -> bool {
    run_with_timeout_output(crate::proc::command(path).arg("-version"), 15).is_some_and(|(ok, out)| ok && out.to_lowercase().contains("ffmpeg"))
}

fn run_with_timeout_output(cmd: &mut Command, secs: u64) -> Option<(bool, String)> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let deadline = Instant::now() + Duration::from_secs(secs);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    Some((ok, reader.join().unwrap_or_default()))
}

// Dò một lần cho mỗi ffmpeg rồi nhớ. Chạy ở thread phụ vì thử GPU mất vài giây
pub fn detect(ffmpeg: &str) -> Arc<Caps> {
    if let Some(found) = CAPS.lock().unwrap().as_ref().and_then(|m| m.get(ffmpeg)).cloned() {
        return found;
    }
    let Some(encoders) = list_encoders(ffmpeg) else { return no_caps() };
    let todo: Vec<(&'static str, Gpu)> = gpu_candidates().into_iter().filter(|(_, g)| encoders.contains(&g.encoder)).collect();
    let handles: Vec<_> = todo.iter().map(|(_, g)| {
        let (g, ffmpeg) = (g.clone(), ffmpeg.to_string());
        thread::spawn(move || test_gpu(&ffmpeg, &g))
    }).collect();
    let mut found: HashMap<&'static str, Vec<Gpu>> = HashMap::new();
    let mut nvenc_problem = false;
    for ((id, g), handle) in todo.into_iter().zip(handles) {
        let (works, error) = handle.join().unwrap_or((false, String::new()));
        if works {
            found.entry(id).or_default().push(g);
        } else {
            // Có NVENC trong ffmpeg nhưng thử không chạy được (driver lệch phiên bản, GPU không được hỗ trợ...)
            if g.encoder.ends_with("_nvenc") {
                nvenc_problem = true;
            }
        }
    }
    let caps = Arc::new(Caps { ffmpeg: true, encoders, gpu: found, nvenc_problem });
    CAPS.lock().unwrap().get_or_insert_with(HashMap::new).insert(ffmpeg.to_string(), caps.clone());
    caps
}

// Bản sao của format dùng encoder GPU (None = giữ encoder CPU)
pub fn with_encoder(format: &Format, gpu: Option<&Gpu>) -> Format {
    let Some(gpu) = gpu else { return format.clone() };
    let mut new = format.clone();
    new.encoder = gpu.encoder.clone();
    new.args = gpu.args.clone();
    new.pix = gpu.pix.to_string();
    new.hw_init = gpu.hw_init.clone();
    new.hwupload = gpu.hwupload;
    new.gpu_label = Some(gpu.label.to_string());
    new
}

// Đối số audio của format này, None nếu không có audio được
pub fn audio_args_for(format: &Format, encoders: &HashSet<String>) -> Option<Vec<String>> {
    format.audio.iter().find(|(codec, _)| encoders.contains(*codec)).map(|(_, args)| strings(args))
}

fn hex_color((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

// ---------- Lệnh ffmpeg ----------

// Export Video Overlay: khung hình RGBA (alpha thẳng) đi vào stdin
// fps_text: "30" hoặc "30000/1001". out_target: file, hoặc mẫu "ten_%06d.png" cho PNG sequence
#[allow(clippy::too_many_arguments)]
pub fn build_command(
    ffmpeg: &str,
    format: &Format,
    width: u32,
    height: u32,
    fps_text: &str,
    out_target: &str,
    key: Option<(u8, u8, u8)>,
    audio_path: Option<&str>,
    audio_args: Option<&[String]>,
    audio_track: usize,
) -> Vec<String> {
    let mut cmd = strings(&[ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-y"]);
    cmd.extend(format.hw_init.clone());
    cmd.extend(strings(&["-f", "rawvideo", "-pixel_format", "rgba", "-video_size", &format!("{width}x{height}"), "-framerate", fps_text, "-i", "pipe:0"]));
    let audio = audio_path.zip(audio_args);
    if let Some((path, _)) = audio {
        cmd.extend(strings(&["-i", path]));
    }
    cmd.extend(strings(&["-map", "0:v:0"]));
    if audio.is_some() {
        cmd.extend(strings(&["-map", &format!("1:a:{audio_track}")]));
    }

    let mut filters = Vec::new();
    if format.needs_even && (width % 2 != 0 || height % 2 != 0) {
        // Thêm 1 hàng / cột cho thành số chẵn
        let pad = if format.alpha { "black@0".to_string() } else { hex_color(key.unwrap_or((0, 0, 0))) };
        filters.push(format!("pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color={pad}"));
    }
    if format.yuv {
        filters.push("scale=out_color_matrix=bt709:out_range=tv".to_string());
    }
    filters.push(format!("format={}", format.pix));
    if format.hwupload {
        filters.push("hwupload".to_string());
    }
    cmd.extend(strings(&["-vf", &filters.join(",")]));

    cmd.extend(format.args.clone());
    if format.yuv {
        cmd.extend(strings(&BT709_TAGS));
    }
    if let Some((_, args)) = audio {
        cmd.extend(args.iter().cloned());
    }
    if format.sequence {
        cmd.extend(strings(&["-start_number", "1"]));
    }
    cmd.push(out_target.to_string());
    cmd
}

// Vị trí, scale, độ mờ của video trong tab Video (đơn vị giống Settings)
#[derive(Clone, Copy, PartialEq)]
pub struct VideoLayer {
    pub x: i64,
    pub y: i64,
    pub scale_x: i64,
    pub scale_y: i64,
    pub opacity: i64,
}

pub enum AudioSource<'a> {
    Music(&'a str), // file nhạc của project
    Video,          // tiếng của chính file video
}

// Export Video: lyrics (khung RGBA trong suốt, đi vào stdin) được vẽ đè lên video có sẵn
// Video được đặt vừa khung width x height (viền đen nếu khác tỉ lệ), mọi thứ được trộn ở RGB để màu chữ y như preview
// preview: Some((số hình mỗi giây, bề rộng)) = ffmpeg gửi thêm hình PNG nhỏ của kết quả ra stdout để hiện tiến độ
#[allow(clippy::too_many_arguments)]
pub fn build_video_command(
    ffmpeg: &str,
    format: &Format,
    width: u32,
    height: u32,
    fps_text: &str,
    video_path: &str,
    out_target: &str,
    duration: f64,
    audio: Option<(AudioSource, &[String])>,
    audio_track: usize,
    layer: Option<VideoLayer>,
    preview: Option<(u32, u32)>,
) -> Vec<String> {
    let mut cmd = strings(&[ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-y"]);
    cmd.extend(format.hw_init.clone());
    cmd.extend(strings(&["-f", "rawvideo", "-pixel_format", "rgba", "-video_size", &format!("{width}x{height}"), "-framerate", fps_text, "-i", "pipe:0", "-i", video_path]));
    let music = match &audio {
        Some((AudioSource::Music(path), _)) => Some(*path),
        _ => None,
    };
    if let Some(path) = music {
        cmd.extend(strings(&["-i", path]));
    }

    let mut graph = format!(
        "[1:v]fps={fps_text},setpts=PTS-STARTPTS,scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black,format=rgba[bg];[bg][0:v]overlay=0:0:format=auto:shortest=1"
    );
    if let Some(t) = layer.filter(|t| *t != VideoLayer { x: (width / 2) as i64, y: (height / 2) as i64, scale_x: 100, scale_y: 100, opacity: 100 }) {
        graph = format!(
            "color=c=black:s={width}x{height}:r={fps_text},format=rgba[base];[1:v]fps={fps_text},setpts=PTS-STARTPTS,scale={width}:{height}:force_original_aspect_ratio=decrease,scale=w='max(1,round(iw*{}))':h='max(1,round(ih*{}))',format=rgba,colorchannelmixer=aa={}[vid];[base][vid]overlay=x={}-w/2:y={}-h/2:format=auto:shortest=1[bg];[bg][0:v]overlay=0:0:format=auto:shortest=1",
            t.scale_x as f64 / 100.0,
            t.scale_y as f64 / 100.0,
            t.opacity as f64 / 100.0,
            t.x,
            t.y
        );
    }
    // Những gì xảy ra với hình trước khi vào encoder
    let mut post = Vec::new();
    if format.needs_even && (width % 2 != 0 || height % 2 != 0) {
        post.push("pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color=black".to_string());
    }
    if format.yuv {
        post.push("scale=out_color_matrix=bt709:out_range=tv".to_string());
    }
    post.push(format!("format={}{}", format.pix, if format.hwupload { ",hwupload" } else { "" }));
    if let Some((fps, preview_width)) = preview {
        graph.push_str(&format!(",split=2[mainv][pv];[mainv]{}[v];", post.join(",")));
        graph.push_str(&format!("[pv]fps={fps},scale={preview_width}:-2:flags=fast_bilinear,format=rgb24[pvo]"));
    } else {
        graph.push_str(&format!(",{}[v]", post.join(",")));
    }
    cmd.extend(strings(&["-filter_complex", &graph]));
    if preview.is_some() {
        // Đầu ra thứ nhất: hình nhỏ -> stdout
        cmd.extend(strings(&["-map", "[pvo]", "-an", "-t", &format!("{duration:.3}"), "-c:v", "png", "-compression_level", "1", "-flush_packets", "1", "-f", "image2pipe", "pipe:1"]));
    }
    cmd.extend(strings(&["-map", "[v]"]));

    let with_audio = audio.as_ref().map(|(source, args)| (source, *args));
    if let Some((source, _)) = with_audio {
        match source {
            AudioSource::Music(_) => cmd.extend(strings(&["-map", &format!("2:a:{audio_track}")])),
            AudioSource::Video => cmd.extend(strings(&["-map", "1:a:0?"])),
        }
    }
    cmd.extend(strings(&["-t", &format!("{duration:.3}")]));
    cmd.extend(format.args.clone());
    if format.yuv {
        cmd.extend(strings(&BT709_TAGS));
    }
    if let Some((_, args)) = with_audio {
        cmd.extend(args.iter().cloned());
    }
    cmd.push(out_target.to_string());
    cmd
}

// Frame rate của video (23.976, 29.97...), None nếu không đọc được
pub fn probe_fps(ffmpeg: &str, path: &str) -> Option<f64> {
    let out = crate::proc::command(ffprobe_of(ffmpeg))
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=avg_frame_rate", "-of", "csv=p=0", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (num, den) = text.trim().split_once('/').unwrap_or((text.trim(), "1"));
    let value = num.parse::<f64>().ok()? / den.parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

// Độ dài của video (giây), None nếu không đọc được
pub fn probe_duration(ffmpeg: &str, path: &str) -> Option<f64> {
    let out = crate::proc::command(ffprobe_of(ffmpeg))
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let value = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

// ffprobe nằm cạnh ffmpeg thì lấy cái đó (ffmpeg do người dùng thêm), không thì tìm trong PATH
fn ffprobe_of(ffmpeg: &str) -> String {
    let dir = Path::new(ffmpeg).parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(dir) = dir {
        for name in ["ffprobe", "ffprobe.exe"] {
            let sibling = dir.join(name);
            if sibling.is_file() {
                return sibling.to_string_lossy().into_owned();
            }
        }
    }
    "ffprobe".to_string()
}
