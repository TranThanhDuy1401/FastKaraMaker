// Edit > Preferences: đọc / ghi settings.json (cùng file với bản Python)
use crate::{MainWindow, Tr};
use slint::ComponentHandle;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

// ~/.config/FastKaraMaker/settings.json, giống settings_path() bên Python
fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    base.join("FastKaraMaker").join("settings.json")
}

// Chưa có file hoặc file hỏng thì dùng cài đặt mặc định
pub(crate) fn read() -> Value {
    fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

pub(crate) fn write(data: &Value) -> std::io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, serde_json::to_string_pretty(data)?)
}

// Tên hiển thị trên nút chọn phím
fn key_name(key: &str) -> String {
    match key {
        " " => "Space".into(),
        "\t" => "Tab".into(),
        "\n" | "\r" => "Return".into(),
        "\u{8}" => "Backspace".into(),
        "\u{7f}" => "Delete".into(),
        "\u{f700}" => "Up".into(),
        "\u{f701}" => "Down".into(),
        "\u{f702}" => "Left".into(),
        "\u{f703}" => "Right".into(),
        "\u{f729}" => "Home".into(),
        "\u{f72b}" => "End".into(),
        "\u{f72c}" => "Page Up".into(),
        "\u{f72d}" => "Page Down".into(),
        k if k.chars().count() == 1 && !k.chars().all(char::is_control) => k.to_uppercase(),
        _ => "Unknown key".into(),
    }
}

// Có card NVIDIA đang chạy driver không (giống HAS_NVIDIA bên Python). Hệ điều hành khác thì cứ cho thử,
// GPU giải mã không được thì media.rs tự quay về CPU
fn has_nvidia() -> bool {
    cfg!(not(target_os = "linux")) || std::path::Path::new("/dev/nvidiactl").exists()
}

pub fn setup(window: &MainWindow) {
    // Nạp cài đặt đã lưu
    let data = read();
    let key = data["record_key"].as_str().filter(|k| !k.is_empty()).unwrap_or(" ");
    window.set_record_button_key(key.into());
    window.set_pause_video_recording(data["pause_video_when_recording"].as_bool().unwrap_or(false));
    window.set_flash_record_button(data["flash_record_button"].as_bool().unwrap_or(true));
    window.set_auto_check_updates(data["auto_check_updates"].as_bool().unwrap_or(false));
    // Chưa từng trả lời (hoặc đã chọn "Ask me later") thì hỏi người dùng khi mở app
    window.set_update_question_open(!data["update_question_asked"].as_bool().unwrap_or(false));
    // Theme: 0 = Automatic (theo hệ điều hành), 1 = Light, 2 = Dark
    window.set_theme(match data["theme"].as_str() {
        Some("light") => 1,
        Some("dark") => 2,
        _ => 0,
    });

    // Ngôn ngữ: 0 = English, 1 = Tiếng Việt
    crate::i18n::set_vi(data["language"].as_str() == Some("vi"));
    // Đặt thẳng cho giao diện: lúc này chưa chạy event loop nên "changed language" không được gọi
    window.global::<Tr>().set_vi(data["language"].as_str() == Some("vi"));
    window.set_language(if data["language"].as_str() == Some("vi") { 1 } else { 0 });

    // Giá trị lạ, hoặc chọn cuda mà máy không có NVIDIA thì về CPU
    let nvidia = has_nvidia();
    window.set_has_nvidia(nvidia);
    let decoder = match data["video_decoder"].as_str() {
        Some("vaapi") => "vaapi",
        Some("cuda") if nvidia => "cuda",
        _ => "cpu",
    };
    window.set_video_decoder(decoder.into());

    window.on_key_name(|key| key_name(&key).into());

    // Trả lời câu hỏi lần đầu: 0 = Yes, 1 = No, 2 = Ask me later, 3 = Don't ask again
    window.on_update_question_answered({
        let weak = window.as_weak();
        move |answer| {
            if answer != 2 {
                // Ask me later thì không ghi gì, lần sau mở app sẽ hỏi lại
                let mut data = read();
                if answer <= 1 {
                    data["auto_check_updates"] = (answer == 0).into(); // Yes = bật, No = tắt
                }
                data["update_question_asked"] = true.into(); // Don't ask again: giữ nguyên mặc định (tắt), chỉ nhớ là đã hỏi
                let _ = write(&data);
            }
            let Some(window) = weak.upgrade() else { return };
            if answer <= 1 {
                window.set_auto_check_updates(answer == 0); // nút trong Preferences bật / tắt theo
            }
            if answer == 0 {
                crate::silent_update_check(weak.clone()); // Yes thì kiểm tra luôn lần này
            }
        }
    });

    // Bấm Apply thì ghi ra file (giữ nguyên các mục khác trong file)
    window.on_prefs_apply(|key, pause, flash, decoder, update, theme, language| {
        let mut data = read();
        data["record_key"] = key.as_str().into();
        data["pause_video_when_recording"] = pause.into();
        data["flash_record_button"] = flash.into();
        data["video_decoder"] = decoder.as_str().into();
        data["theme"] = match theme {
            1 => "light",
            2 => "dark",
            _ => "automatic",
        }
        .into();
        crate::i18n::set_vi(language == 1);
        data["language"] = if language == 1 { "vi" } else { "en" }.into();
        // Đổi so với đã lưu thì ghi, và đánh dấu đã hỏi lần đầu (giống bản Python)
        if update != data["auto_check_updates"].as_bool().unwrap_or(false) {
            data["auto_check_updates"] = update.into();
            data["update_question_asked"] = true.into();
        }
        let _ = write(&data);
    });
}