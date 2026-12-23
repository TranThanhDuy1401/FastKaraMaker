// Auto-generate lyrics: tải whisper-cli + model, rồi nhận lời từ file nhạc
use crate::lrc::LrcLine;
use crate::timeline::Timeline;
use crate::MainWindow;
use sha2::{Digest, Sha256};
use slint::ComponentHandle;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static BUSY: AtomicBool = AtomicBool::new(false); // đang có 1 lượt tải
static CANCEL: AtomicBool = AtomicBool::new(false); // người dùng bấm hủy

struct Model {
    file: &'static str,
    size: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const VIETLYRICS: Model = Model {
    file: "ggml-vietlyrics-large-q5.bin",
    size: "1.1 GB",
    url: "https://huggingface.co/TranThanhDuy2007/fastkaramaker-models/resolve/main/ggml-vietlyrics-large-q5.bin",
    sha256: "baa0e749c34be1408c65c7c7c6c051b583b1ba01c0fa61d90a87d73017b315de",
};

const TURBO: Model = Model {
    file: "ggml-large-v3-turbo.bin",
    size: "1.6 GB",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo.bin",
    sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
};

const LARGE_V3: Model = Model {
    file: "ggml-large-v3.bin",
    size: "3.1 GB",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3.bin",
    sha256: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
};

// Phiên bản whisper.cpp đã test. Đổi số này thì phải đổi cả 3 mã SHA-256 bên dưới
const WHISPER_VERSION: &str = "b5454";
// Thứ tự phải khớp với gen-languages bên giao diện
const LANGUAGES: [&str; 8] = ["vi", "en", "zh", "ja", "ko", "th", "fr", "es"];

// (tên file, SHA-256) của bản whisper-cli hợp với máy này. None = chưa hỗ trợ
fn engine_file() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(("whisper-bin-ubuntu-x64.tar.gz", "a72becf15d7917f990f6313867a52638b82b7f9ef237fb0c980dac56a135781c")),
        ("linux", "aarch64") => Some(("whisper-bin-ubuntu-arm64.tar.gz", "6b95ebfc60447df48e70ef00a73bdc3f41679ed2d01ef465827206a2ff325149")),
        ("windows", "x86_64") => Some(("whisper-bin-x64.zip", "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb")),
        _ => None,
    }
}

// Thứ tự phải khớp với gen-models bên giao diện
fn selected_model(window: &MainWindow) -> &'static Model {
    match (window.get_gen_language(), window.get_gen_model()) {
        (0, 0) => &VIETLYRICS,
        (0, _) | (_, 0) => &TURBO,
        _ => &LARGE_V3,
    }
}

fn engine_dir() -> PathBuf {
    models_dir().with_file_name("whisper").join(WHISPER_VERSION)
}

// Tìm whisper-cli trong thư mục đã giải nén (kể cả thư mục con)
fn find_engine(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(target_os = "windows") { "whisper-cli.exe" } else { "whisper-cli" };
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_engine(&path) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

// Thư mục chứa model: ~/.local/share/FastKaraMaker/models (Windows: %LOCALAPPDATA%)
fn models_dir() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.unwrap_or_default().join("FastKaraMaker").join("models")
}

fn show_status(window: &MainWindow) {
    let model = selected_model(window);
    let found = models_dir().join(model.file).is_file() && find_engine(&engine_dir()).is_some();
    let status = if found {
        crate::i18n::tr("Downloaded", "Đã tải")
    } else {
        crate::i18n::tr("Not downloaded", "Chưa tải")
    };
    window.set_gen_downloaded(found);
    window.set_gen_model_status(format!("{status} ({})", model.size).into());
}

// Tải vào file .part, đúng mã SHA-256 mới đổi sang tên thật.
// progress nhận số phần trăm 0..100
fn download(url: &str, sha256: &str, target: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = PathBuf::from(format!("{}.part", target.display()));

    let result = (|| {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .build()
            .into();
        let response = agent
            .get(url)
            .header("User-Agent", "FastKaraMaker")
            .call()
            .map_err(|e| e.to_string())?;
        let total = response.body().content_length().unwrap_or(0);
        let mut reader = response.into_body().into_reader();
        let mut file = fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let (mut done, mut last) = (0u64, 0u64);

        loop {
            if CANCEL.load(Ordering::Relaxed) {
                return Err(crate::i18n::tr("Download cancelled", "Đã hủy tải").to_string());
            }
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            hasher.update(&buffer[..n]);
            done += n as u64;
            if total > 0 && done * 100 / total != last {
                last = done * 100 / total;
                progress(last);
            }
        }

        let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if hash != sha256 {
            return Err(crate::i18n::tr("The downloaded file is damaged, please try again", "File tải về bị lỗi, hãy thử lại").to_string());
        }
        fs::rename(&part, target).map_err(|e| e.to_string())
    })();

    // Lỗi hoặc hủy thì xóa file tải dở
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

// Tải whisper-cli rồi giải nén bằng lệnh tar (Linux và Windows 10+ đều có sẵn)
fn install_engine(progress: impl Fn(u64)) -> Result<(), String> {
    let (name, sha256) = engine_file().ok_or_else(|| crate::i18n::tr("This computer is not supported yet", "Máy này chưa được hỗ trợ").to_string())?;
    let dir = engine_dir();
    let temp = dir.with_extension("new");
    let archive = temp.join(name);
    let _ = fs::remove_dir_all(&temp);
    let url = format!("https://github.com/ggml-org/whisper.cpp/releases/download/{WHISPER_VERSION}/{name}");
    download(&url, sha256, &archive, progress)?;

    let mut tar = crate::proc::command("tar");
    tar.arg("-xf").arg(name).current_dir(&temp);
    run(tar.spawn().map_err(|e| e.to_string())?)?;
    let _ = fs::remove_file(&archive);
    let _ = fs::remove_dir_all(&dir);
    fs::rename(&temp, &dir).map_err(|e| e.to_string())
}

// Chờ chương trình chạy xong, người dùng bấm dừng thì tắt nó
fn run(mut child: Child) -> Result<(), String> {
    loop {
        if CANCEL.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(crate::i18n::tr("Stopped", "Đã dừng").to_string());
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("{} ({status})", crate::i18n::tr("The program failed", "Chương trình chạy bị lỗi"))),
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

// ffmpeg đổi nhạc sang WAV, whisper-cli nghe file WAV đó, trả về nội dung file JSON
fn transcribe(model: &Model, language: &str, music: &Path, progress: impl Fn(u64) + Send + 'static) -> Result<String, String> {
    let engine = find_engine(&engine_dir()).ok_or_else(|| "whisper-cli not found".to_string())?;
    // Chạy ngay trong thư mục model để chỉ cần dùng tên file
    let dir = models_dir();
    let (wav, json) = (dir.join("job.wav"), dir.join("job.json"));

    let result = (|| {
        let mut ffmpeg = crate::proc::command("ffmpeg");
        ffmpeg.args(["-y", "-nostdin", "-loglevel", "error", "-i"]).arg(music);
        ffmpeg.args(["-vn", "-ar", "16000", "-ac", "1"]).arg(&wav);
        run(ffmpeg.spawn().map_err(|e| format!("ffmpeg: {e}"))?)?;

        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).to_string();
        let mut child = crate::proc::command(engine)
            .current_dir(&dir)
            .args(["-m", model.file, "-f", "job.wav", "-l", language, "-mc", "0"])
            .args(["-t", threads.as_str(), "-pp", "-ojf", "-of", "job"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;

        // Đọc dòng "progress = 35%" ở luồng riêng, không thì whisper bị kẹt khi đầy ống
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if let Some((_, rest)) = line.split_once("progress =") {
                    if let Ok(percent) = rest.trim().trim_end_matches('%').parse() {
                        progress(percent);
                    }
                }
            }
        });
        run(child)?;

        // Chữ có dấu có thể bị xẻ đôi giữa 2 mảnh, nên tạm coi mỗi byte là 1 ký tự,
        // ghép đủ chữ rồi mới đổi lại thành UTF-8 (hàm decode)
        let bytes = fs::read(&json).map_err(|e| e.to_string())?;
        Ok(bytes.iter().map(|&b| b as char).collect::<String>())
    })();

    let _ = fs::remove_file(&wav);
    let _ = fs::remove_file(&json);
    result
}

const MIN_WORD: f32 = 0.15; // chữ ngắn nhất (giây)
const MAX_LAST_WORD: f32 = 2.0; // chữ cuối câu không kéo lê qua đoạn nhạc dạo

fn decode(raw: &str) -> String {
    let bytes: Vec<u8> = raw.chars().map(|c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

// JSON của whisper -> từng câu, mỗi câu có giờ từng chữ
pub fn parse_words(json: &str) -> Vec<LrcLine> {
    let data: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut lines = Vec::new();

    for sentence in data["transcription"].as_array().into_iter().flatten() {
        // Ghép mảnh thành chữ: mảnh bắt đầu bằng khoảng trắng là chữ mới
        let mut words: Vec<(String, f32)> = Vec::new(); // (chữ, giờ bắt đầu)
        for token in sentence["tokens"].as_array().into_iter().flatten() {
            let text = token["text"].as_str().unwrap_or("");
            if text.starts_with("[_") {
                continue; // mảnh đặc biệt, không phải lời
            }
            let start = token["offsets"]["from"].as_f64().unwrap_or(0.0) as f32 / 1000.0;
            match words.last_mut() {
                Some(word) if !text.starts_with(' ') => word.0.push_str(text),
                _ => words.push((text.trim().to_string(), start)),
            }
        }
        words.retain(|w| !w.0.is_empty());
        let count = words.len();
        if count == 0 {
            continue;
        }

        let from = sentence["offsets"]["from"].as_f64().unwrap_or(0.0) as f32 / 1000.0;
        let to = sentence["offsets"]["to"].as_f64().unwrap_or(0.0) as f32 / 1000.0;
        // Câu quá ngắn so với số chữ thì thu nhỏ mức tối thiểu lại
        let min = MIN_WORD.min((to - from).max(0.0) / count as f32);

        // Sửa giờ vô lý: đi tới, mỗi chữ phải cách chữ trước ít nhất min
        let mut starts: Vec<f32> = words.iter().map(|w| w.1).collect();
        let mut earliest = from;
        for s in starts.iter_mut() {
            *s = s.max(earliest);
            earliest = *s + min;
        }
        // Rồi đi lùi, chừa đủ chỗ cho các chữ phía sau
        let mut latest = to - min;
        for s in starts.iter_mut().rev() {
            *s = s.min(latest);
            latest = *s - min;
        }

        // Các chữ sát nhau: chữ này kết thúc đúng lúc chữ sau bắt đầu
        let last = starts[count - 1];
        let end = to.min(last + MAX_LAST_WORD).max(last + min);
        let times: Vec<(f32, f32)> = (0..count)
            .map(|i| (starts[i], if i + 1 < count { starts[i + 1] } else { end }))
            .collect();

        // "/" trong app là dấu chia âm tiết, đổi đi để không bị hiểu nhầm
        let text: Vec<String> = words.iter().map(|w| decode(&w.0).replace('/', "∕")).collect();
        lines.push(LrcLine { start: times[0].0, end, text: text.join(" "), words: times });
    }
    lines
}

pub fn setup(window: &MainWindow, timeline: Timeline) {
    let weak = window.as_weak();
    window.on_check_model(move || {
        let Some(window) = weak.upgrade() else { return };
        show_status(&window);
    });

    let weak = window.as_weak();
    window.on_download_model(move || {
        let Some(window) = weak.upgrade() else { return };
        // swap trả về giá trị cũ: true nghĩa là đang bận rồi
        if BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        CANCEL.store(false, Ordering::Relaxed);
        let model = selected_model(&window);
        window.set_gen_downloading(true);
        window.set_gen_progress(0.0);
        window.set_gen_model_status(crate::i18n::tr("Downloading...", "Đang tải...").into());

        // Tải ở luồng riêng để giao diện không bị đơ
        let weak = weak.clone();
        std::thread::spawn(move || {
            let show = |percent: u64| {
                let _ = weak.upgrade_in_event_loop(move |window| {
                    window.set_gen_progress(percent as f32 / 100.0);
                    window.set_gen_model_status(format!("{} {percent}%", crate::i18n::tr("Downloading...", "Đang tải...")).into());
                });
            };
            // Thiếu cái nào tải cái đó: whisper-cli (nhỏ) trước, model sau
            let result = (|| {
                if find_engine(&engine_dir()).is_none() {
                    install_engine(&show)?;
                }
                let target = models_dir().join(model.file);
                if !target.is_file() {
                    download(model.url, model.sha256, &target, &show)?;
                }
                Ok::<(), String>(())
            })();
            let _ = weak.upgrade_in_event_loop(move |window| {
                BUSY.store(false, Ordering::Relaxed);
                window.set_gen_downloading(false);
                show_status(&window);
                if let Err(message) = result {
                    window.set_gen_model_status(message.into());
                }
            });
        });
    });

    let weak = window.as_weak();
    window.on_generate_lyrics(move || {
        let Some(window) = weak.upgrade() else { return };
        let Some(music) = timeline.music_path().filter(|p| p.is_file()) else {
            window.set_gen_model_status(crate::i18n::tr("Import a music file first", "Hãy nhập file nhạc trước").into());
            return;
        };
        if BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        CANCEL.store(false, Ordering::Relaxed);
        let model = selected_model(&window);
        let language = LANGUAGES.get(window.get_gen_language() as usize).copied().unwrap_or("auto");
        window.set_gen_generating(true);
        window.set_gen_progress(0.0);
        window.set_gen_model_status(crate::i18n::tr("Preparing...", "Đang chuẩn bị...").into());

        let weak = weak.clone();
        std::thread::spawn(move || {
            let progress_weak = weak.clone();
            let result = transcribe(model, language, &music, move |percent| {
                let _ = progress_weak.upgrade_in_event_loop(move |window| {
                    window.set_gen_progress(percent as f32 / 100.0);
                    window.set_gen_model_status(format!("{} {percent}%", crate::i18n::tr("Listening...", "Đang nghe...")).into());
                });
            });
            let _ = weak.upgrade_in_event_loop(move |window| {
                BUSY.store(false, Ordering::Relaxed);
                window.set_gen_generating(false);
                show_status(&window);
                match result {
                    // Đưa lời kèm mốc giờ vào danh sách và timeline
                    Ok(text) if !CANCEL.load(Ordering::Relaxed) => {
                        window.set_generate_dialog_open(false);
                        window.invoke_load_generated(text.into());
                    }
                    Ok(_) => {}
                    Err(message) => window.set_gen_model_status(message.into()),
                }
            });
        });
    });

    window.on_cancel_job(|| CANCEL.store(true, Ordering::Relaxed));
}
