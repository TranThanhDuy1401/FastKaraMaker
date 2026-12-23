// Auto-generate lyrics: danh sách model, kiểm tra và tải model
use crate::MainWindow;
use sha2::{Digest, Sha256};
use slint::ComponentHandle;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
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

// Thứ tự phải khớp với gen-models bên giao diện
fn selected_model(window: &MainWindow) -> &'static Model {
    match (window.get_gen_language(), window.get_gen_model()) {
        (0, 0) => &VIETLYRICS,
        (0, _) | (_, 0) => &TURBO,
        _ => &LARGE_V3,
    }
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
    let found = models_dir().join(model.file).is_file();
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
fn download(model: &Model, progress: impl Fn(u64)) -> Result<(), String> {
    let dir = models_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{}.part", model.file));

    let result = (|| {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .build()
            .into();
        let response = agent
            .get(model.url)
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
        if hash != model.sha256 {
            return Err(crate::i18n::tr("The downloaded file is damaged, please try again", "File tải về bị lỗi, hãy thử lại").to_string());
        }
        fs::rename(&part, dir.join(model.file)).map_err(|e| e.to_string())
    })();

    // Lỗi hoặc hủy thì xóa file tải dở
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

pub fn setup(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_check_model(move || {
        let Some(window) = weak.upgrade() else { return };
        show_status(&window);
    });

    let weak = window.as_weak();
    window.on_download_model(move || {
        let Some(window) = weak.upgrade() else { return };
        // swap trả về giá trị cũ: true nghĩa là đang tải rồi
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
            let result = download(model, |percent| {
                let _ = weak.upgrade_in_event_loop(move |window| {
                    window.set_gen_progress(percent as f32 / 100.0);
                    window.set_gen_model_status(format!("{percent}% / {}", selected_model(&window).size).into());
                });
            });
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

    window.on_cancel_download(|| CANCEL.store(true, Ordering::Relaxed));
}
