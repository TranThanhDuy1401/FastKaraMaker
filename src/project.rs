// Menu File: New, Open, Close, Save, Save as. File .fkp cùng định dạng với bản Python
use crate::media::{Media, MediaState};
use crate::settings::Settings;
use crate::timeline::{blocks_of, Timeline};
use crate::{LyricRow, MainWindow};
use serde_json::{json, Value};
use slint::{ComponentHandle, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::{fs, thread};

// Gom toàn bộ project thành JSON
// `opened` là nội dung file đã mở: phần nào bản Rust chưa hỗ trợ thì giữ nguyên
fn to_json(timeline: &Timeline, opened: &Opened, settings: &Settings, media: &MediaState) -> Value {
    let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    // Mỗi cặp dòng: (lời, thông tin từng dòng, block)
    let [first, second] = timeline.parts().map(|(rows, states)| {
        let lyrics: Vec<String> = rows.iter().map(|r| r.raw.to_string()).collect();
        let meta: Vec<Value> = rows
            .iter()
            .map(|r| {
                let mut m = opened.meta.get(&r.id).cloned().unwrap_or_else(|| json!({}));
                m["char"] = r.character.as_str().into();
                m["signal"] = r.has_signal.into();
                m["indicator"] = r.has_indicator.into();
                m
            })
            .collect();
        (lyrics, meta, blocks_of(&rows, &states))
    });
    let mut data = opened.data.clone();
    let new = json!({
        "version": 1,
        "music": timeline.music_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        "video": path(&media.video), // "" = project không có video
        "image": path(&media.image), // "" = không có ảnh nền
        "logo": path(&media.logo),
        "lyrics": first.0,
        "line_meta": first.1,
        "blocks": first.2, // mỗi khối: [chữ, bắt đầu, kết thúc, dòng số mấy]
        "lyrics2": second.0, // Line 3 + 4
        "line_meta2": second.1,
        "blocks2": second.2,
    });
    for (key, value) in new.as_object().unwrap() {
        data[key.as_str()] = value.clone();
    }
    if let Some(map) = data.as_object_mut() {
        map.remove("pair2"); // chỉ lưu khi settings hiện tại còn có
    }
    settings.save_into(&mut data);
    data
}

#[derive(Default, Clone)]
pub struct Opened {
    data: Value,
    meta: HashMap<i32, Value>, // line_meta gốc, theo id dòng
}

// Đọc và kiểm tra file .fkp
fn read(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if !data["lyrics"].is_array() || !data["blocks"].is_array() {
        return Err(crate::i18n::tr("Not a FastKaraMaker project", "Không phải dự án FastKaraMaker").into());
    }
    Ok(data)
}

fn show_error(window: &MainWindow, message: String) {
    window.set_error_message(message.into());
    window.set_error_dialog_open(true);
}

// Ghi ra file tạm rồi đổi tên, lỡ lỗi giữa chừng thì file cũ vẫn còn nguyên
fn write(path: &Path, data: &Value) -> std::io::Result<()> {
    let tmp = path.with_extension("fkp.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(data)?)?;
    fs::rename(&tmp, path)
}

// Đường dẫn file .fkp đang làm việc (None = chưa lưu lần nào)
type Current = Rc<RefCell<Option<PathBuf>>>;

fn set_current(window: &MainWindow, current: &Current, path: Option<PathBuf>) {
    let name = path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    window.set_project_name(name.unwrap_or_default().into());
    *current.borrow_mut() = path;
}

// Cho history.rs chụp và khôi phục file đang làm việc
pub struct Doc {
    current: Current,
    opened: Rc<RefCell<Opened>>,
}

impl Doc {
    pub fn get(&self) -> (Option<PathBuf>, Opened) {
        (self.current.borrow().clone(), self.opened.borrow().clone())
    }

    pub fn set(&self, window: &MainWindow, (path, opened): (Option<PathBuf>, Opened)) {
        *self.opened.borrow_mut() = opened;
        set_current(window, &self.current, path);
    }
}

pub fn setup(window: &MainWindow, rows: Rc<VecModel<LyricRow>>, timeline: Timeline, settings: Settings, media: Media) -> Doc {
    let current: Current = Rc::default();
    let opened: Rc<RefCell<Opened>> = Rc::default();

    // Lưu vào đúng đường dẫn này, lỗi thì báo lên màn hình
    let save_to: Rc<dyn Fn(&MainWindow, PathBuf)> = Rc::new({
        let (timeline, current) = (timeline.clone(), current.clone());
        let opened = opened.clone();
        let settings = settings.clone();
        let media = media.clone();
        move |window, path| match write(&path, &to_json(&timeline, &opened.borrow(), &settings, &media.state())) {
            Ok(()) => set_current(window, &current, Some(path)),
            Err(e) => show_error(window, crate::trf!("Cannot save {}:\n{e}", "Không lưu được {}:\n{e}", path.display())),
        }
    });

    window.on_save_as_picked({
        let weak = window.as_weak();
        let save_to = save_to.clone();
        move |path| {
            if let Some(window) = weak.upgrade() {
                save_to(&window, PathBuf::from(path.as_str()));
            }
        }
    });

    // Hộp thoại chọn file chạy ở thread phụ, giống lúc mở nhạc
    let busy = Arc::new(AtomicBool::new(false));
    let busy_open = busy.clone(); // Open và Save as không mở cùng lúc
    window.on_save_project_as({
        let weak = window.as_weak();
        move || {
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, busy) = (weak.clone(), busy.clone());
            thread::spawn(move || {
                let file = rfd::FileDialog::new()
                    .set_title(crate::i18n::tr("Save project as", "Lưu dự án thành"))
                    .add_filter(crate::i18n::tr("FastKaraMaker Project", "Dự án FastKaraMaker"), &["fkp"])
                    .save_file();
                if let Some(path) = file {
                    let mut path = path.to_string_lossy().into_owned();
                    if !path.ends_with(".fkp") {
                        path.push_str(".fkp");
                    }
                    let _ = weak.upgrade_in_event_loop(move |w| w.invoke_save_as_picked(path.into()));
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });

    window.on_save_project({
        let weak = window.as_weak();
        let current = current.clone();
        move || {
            let Some(window) = weak.upgrade() else { return };
            let path = current.borrow().clone();
            match path {
                Some(path) => save_to(&window, path),
                None => window.invoke_save_project_as(),
            }
        }
    });

    window.on_open_project({
        let weak = window.as_weak();
        let busy = busy_open;
        move || {
            if busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, busy) = (weak.clone(), busy.clone());
            thread::spawn(move || {
                let file = rfd::FileDialog::new()
                    .set_title(crate::i18n::tr("Open project", "Mở dự án"))
                    .add_filter(crate::i18n::tr("FastKaraMaker Project", "Dự án FastKaraMaker"), &["fkp"])
                    .pick_file();
                if let Some(path) = file {
                    let path = path.to_string_lossy().into_owned();
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        if w.invoke_open_picked(path.into()) {
                            w.invoke_reset_history();
                        }
                    });
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
    });

    window.on_open_picked({
        let weak = window.as_weak();
        let (rows, timeline) = (rows.clone(), timeline.clone());
        let (current, opened) = (current.clone(), opened.clone());
        let settings = settings.clone();
        let media = media.clone();
        move |path| {
            let Some(window) = weak.upgrade() else { return false };
            let path = PathBuf::from(path.as_str());
            // Đọc được rồi mới dọn project cũ
            let data = match read(&path) {
                Ok(data) => data,
                Err(e) => {
                    show_error(&window, crate::trf!("Cannot open {}:\n{e}", "Không mở được {}:\n{e}", path.display()));
                    return false;
                }
            };
            window.invoke_clear_project();

            let mut meta = HashMap::new();
            // Đọc lời của 1 cặp dòng
            let mut read_rows = |lyrics: &str, info: &str| -> Vec<LyricRow> {
                let mut list = Vec::new();
                for (i, line) in data[lyrics].as_array().into_iter().flatten().enumerate() {
                    let mut row = crate::make_row(line.as_str().unwrap_or_default());
                    let m = &data[info][i];
                    row.character = m["char"].as_str().unwrap_or_default().into();
                    row.has_signal = m["signal"].as_bool().unwrap_or(false);
                    row.has_indicator = m["indicator"].as_bool().unwrap_or(false);
                    if m.is_object() {
                        meta.insert(row.id, m.clone());
                    }
                    list.push(row);
                }
                list
            };
            for row in read_rows("lyrics", "line_meta") {
                rows.push(row);
            }
            let second = read_rows("lyrics2", "line_meta2");
            let blocks = serde_json::from_value(data["blocks"].clone()).unwrap_or_default();
            let music = data["music"].as_str().filter(|m| !m.is_empty()).map(PathBuf::from);
            let mut errors = Vec::new();
            if !timeline.load(&window, &rows, blocks, music.clone()) {
                let name = music.unwrap_or_default();
                errors.push(crate::trf!("Cannot open the music file:\n{}\nClick the note icon to choose it again.", "Không mở được tệp nhạc:\n{}\nBấm biểu tượng nốt nhạc để chọn lại.", name.display()));
            }
            timeline.load_second(&window, second, serde_json::from_value(data["blocks2"].clone()).unwrap_or_default());
            errors.extend(media.restore(&window, &MediaState::from_project(&data)));
            if !errors.is_empty() {
                show_error(&window, errors.join("\n\n"));
            }
            settings.load(&window, &data);
            *opened.borrow_mut() = Opened { data, meta };
            set_current(&window, &current, Some(path));
            true
        }
    });
    let doc = Doc { current: current.clone(), opened: opened.clone() };

    // New Project và Close Project: dọn về trạng thái trống
    window.on_clear_project({
        let weak = window.as_weak();
        move || {
            let Some(window) = weak.upgrade() else { return };
            window.set_recording(false);
            rows.set_vec(Vec::new());
            timeline.clear(&window);
            media.clear(&window);
            settings.load(&window, &Value::Null);
            set_current(&window, &current, None);
            *opened.borrow_mut() = Opened::default();
        }
    });
    doc
}