// Bảng Settings. Giá trị được giữ ở dạng JSON, cùng tên khóa với bản Python
use crate::timeline::Timeline;
use crate::{Layer, MainWindow, Setting};
use serde_json::{json, Value};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc, thread};

// Mỗi mục: "nhóm.khóa|Nhãn|loại|mặc định|min|max" (loại 3 thì cột min là các lựa chọn, cách nhau dấu ;)
const BASIC: &str = "
|Screen resolution|0
basic.res_w|Width|1|1920|100|10000
basic.res_h|Height|1|1080|100|10000
|Layout|0
basic.rtl|Right to left reading order|2|false
basic.line1_x|Line 1 X|1|100|0|10000
basic.line1_y|Line 1 Y|1|891|0|10000
basic.line2_x|Line 2 X|1|1820|0|10000
basic.line2_y|Line 2 Y|1|1020|0|10000
basic.align_mode|Text alignment|3|1|Both Center;Line 1 Left - Line 2 Right
|Time|0
basic.step_in|Step in|1|1500|0|10000
basic.step_out|Step out|1|1500|0|10000
|Key Color|0
basic.key_color_preview|Preview|2|false
basic.key_color|Key color|4|\"#00ff00\"
|Background preview|0
basic.bg_preview_type|Type|3|0|Transparent;Black;Custom Color
basic.bg_preview_color|Color|4|\"#ffffff\"";

const TEXT: &str = "
|Font|0
char.font|Font name|6|\"Noto Sans\"
char.bold|Bold|2|true
char.italic|Italic|2|false
char.aspect|Aspect|1|100|0|300
char.size|Size|1|80|0|10000
|Unsung lyrics|0
char.unsung_fill|Fill|4|\"#ffffff\"
char.unsung_stroke|Stroke|4|\"#000000\"
stroke_fx.unsung_w|Stroke width|1|6|0|100
stroke_fx.unsung_enabled|Advanced stroke|2|true
stroke_fx.unsung_angle|Stroke angle|1|-1|-1|359
stroke_fx.unsung_x|X|1|3|-200|200
stroke_fx.unsung_y|Y|1|4|-200|200
|Sung lyrics|0
char.sung_fill|Fill|4|\"#ff0000\"
char.sung_stroke|Stroke|4|\"#ffffff\"
stroke_fx.sung_w|Stroke width|1|8|0|100
stroke_fx.sung_enabled|Advanced stroke|2|false
stroke_fx.sung_angle|Stroke angle|1|-1|-1|359
stroke_fx.sung_x|X|1|0|-200|200
stroke_fx.sung_y|Y|1|0|-200|200
|Transition|0
advanced.transition_duration|Duration|1|500|0|5000
advanced.transition_type|Type|3|1|None;Fade";

// Countdown của 2 line giống nhau, chỉ khác tiền tố và X/Y
const COUNTDOWN: &str = "
advanced.@_duration|Duration|1|3000|0|10000
advanced.@_count|Number of signals|1|3|3|5
advanced.@_direction|Direction|3|0|Left to Right;Right to Left
advanced.@_type|Type|3|0|Default;Custom Image;Countdown Numbers;Countdown Numbers (Line)
advanced.@_image|Image|5|\"\"
advanced.@_font|Font (Numbers)|6|\"Noto Sans\"
advanced.@_font_size|Size (Numbers)|1|44|1|10000
advanced.@_bold|Bold|2|true
advanced.@_italic|Italic|2|false
advanced.@_size|Size (circle)|1|50|1|1000
advanced.@_color_mode|Color|3|1|Custom color;Same as character
advanced.@_fill|Custom color|4|\"#ffffff\"
advanced.@_stroke|Stroke color|4|\"#ffffff\"
advanced.@_stroke_w|Stroke width|1|6|0|50
advanced.@_transition|Transition|3|1|None;Fade";

const OTHER: &str = "
|Character Indicator|0
char.ci_size|Size|1|40|1|1000
char.ci_stroke|Stroke|1|5|0|50
char.ci_type|Type|3|0|Default;Custom Image
char.ci_align|Alignment|3|0|Left;Right
char.ci_image|Image|5|\"\"";

// Tab Video / Image / Logo Image: 3 lớp dùng chung bảng này (@ = tên lớp). Dòng "lock.@" chỉ là nút tạm, không lưu vào project
const LAYER: &str = "
|Position|0
layers.@.x|X|1|960|-10000|10000
layers.@.y|Y|1|540|-10000|10000
|Scale|0
layers.@.scale_x|Scale X (%)|1|100|1|500
layers.@.scale_y|Scale Y (%)|1|100|1|500
lock.@|Lock ratio|2|false
|Transparency|0
layers.@.opacity|Transparency (%)|7|100|0|100";

const LAYERS: [&str; 3] = ["video", "image", "logo"];

// Những mục dùng chung cho cả 2 cặp dòng (thuộc về cả video)
const SHARED: [&str; 6] = ["basic.res_w", "basic.res_h", "basic.key_color_preview", "basic.key_color", "basic.bg_preview_type", "basic.bg_preview_color"];

// 2 cặp dòng có đủ bộ settings riêng gồm các nhóm này
const PAIR_KEYS: [&str; 5] = ["basic", "advanced", "stroke_fx", "characters", "current_character"];

// Đi theo đường "a.b" trong JSON, thiếu thì tạo
fn walk<'a>(mut v: &'a mut Value, path: &str) -> &'a mut Value {
    for key in path.split('.') {
        v = &mut v[key];
    }
    v
}

fn specs(tab: i32) -> Vec<Vec<String>> {
    let text = match tab {
        0 => BASIC.to_string(),
        1 => TEXT.to_string(),
        2 => format!(
            "\n|Countdown Signal - Line 1|0\nadvanced.cd_pos|Position|3|0|Based on the line;Custom\nadvanced.cd_x|X|1|130|0|10000\nadvanced.cd_y|Y|1|770|0|10000{}\n|Countdown Signal - Line 2|0\nadvanced.cd2_x|X offset|1|30|-5000|5000\nadvanced.cd2_y|Y offset|1|0|-5000|5000{}{OTHER}",
            COUNTDOWN.replace('@', "cd"),
            COUNTDOWN.replace('@', "cd2")
        ),
        n => LAYER.replace('@', LAYERS[(n - 3).clamp(0, 2) as usize]),
    };
    text.lines().filter(|l| !l.is_empty()).map(|l| l.split('|').map(String::from).collect()).collect()
}

fn default_of(spec: &[String]) -> Value {
    serde_json::from_str(&spec[3]).unwrap_or(Value::Null)
}

// Điền giá trị mặc định cho những khóa còn thiếu
fn fill_defaults(data: &mut Value) {
    if data["characters"].as_array().is_none_or(|c| c.is_empty()) {
        data["characters"] = json!([{ "name": "Default", "settings": {} }]);
        data["current_character"] = "Default".into();
    }
    for spec in (0..6).flat_map(specs).filter(|s| s[2] != "0" && !s[0].starts_with("lock.")) {
        let (group, key) = spec[0].split_once('.').unwrap();
        let mut default = default_of(&spec);
        // Giá trị mặc định của countdown Line 1 và Line 2 khác nhau vài chỗ
        match spec[0].as_str() {
            "advanced.cd_count" => default = 5.into(),
            "advanced.cd_direction" => default = 1.into(),
            "advanced.cd2_type" => default = 3.into(),
            _ => {}
        }
        if group == "layers" {
            // X / Y mặc định nằm giữa khung theo độ phân giải
            let res = |k: &str, d: i64| data["basic"][k].as_i64().unwrap_or(d);
            if key.ends_with(".x") {
                default = (res("res_w", 1920) / 2).into();
            } else if key.ends_with(".y") {
                default = (res("res_h", 1080) / 2).into();
            }
        }
        let targets: Vec<&mut Value> = if group == "char" {
            data["characters"].as_array_mut().unwrap().iter_mut().map(|c| &mut c["settings"]).collect()
        } else {
            vec![&mut data[group]]
        };
        for t in targets {
            let t = walk(t, key);
            if t.is_null() {
                *t = default.clone();
            }
        }
    }
}

fn color_of(v: &Value) -> Color {
    let n = u32::from_str_radix(v.as_str().unwrap_or("#000000").trim_start_matches('#'), 16).unwrap_or(0);
    Color::from_argb_encoded(0xff00_0000 | n)
}

struct State {
    data: Value,
    tab: i32,
    fonts: Vec<SharedString>,
    items: Rc<VecModel<Setting>>,
    pair: usize,      // tab đang mở: 0 = Line 1 + 2, 1 = Line 3 + 4
    timeline: Timeline,
    lock: [bool; 3],  // ô "Lock ratio" của từng lớp (không lưu vào project)
    ratio: [f64; 3],  // scale Y / scale X lúc khóa
    font_gen: u32,    // tăng mỗi lần bấm Refresh font, để preview biết mà nạp lại font
}

impl State {
    // Settings đang sửa là của cặp nào (Line 3 + 4 chưa bật lần nào thì chưa có settings riêng)
    fn own(&self) -> usize {
        (self.pair == 1 && self.data["pair2"].is_object()) as usize
    }

    fn scope(&self) -> &Value {
        if self.own() == 1 { &self.data["pair2"] } else { &self.data }
    }

    fn scope_mut(&mut self) -> &mut Value {
        if self.own() == 1 { &mut self.data["pair2"] } else { &mut self.data }
    }

    fn current(&self) -> usize {
        let data = self.scope();
        let list = data["characters"].as_array().unwrap();
        list.iter().position(|c| c["name"] == data["current_character"]).unwrap_or(0)
    }

    // Bật / tắt Line 3 + 4
    fn enable(&mut self, on: bool) {
        if on && !self.data["pair2"].is_object() {
            // Lần đầu: chép settings của Line 1 + 2, chỉ đổi vị trí
            let mut pair = json!({});
            for key in PAIR_KEYS {
                pair[key] = self.data[key].clone();
            }
            let height = self.data["basic"]["res_h"].as_i64().unwrap_or(1080);
            pair["basic"]["line1_y"] = (570 * height / 1080).into();
            pair["basic"]["line2_y"] = (700 * height / 1080).into();
            pair["advanced"]["cd_y"] = (450 * height / 1080).into();
            self.data["pair2"] = pair;
        }
        if self.data["pair2"].is_object() {
            self.data["pair2"]["enabled"] = on.into();
        }
    }

    // Chỗ cất giá trị của một khóa "nhóm.khóa"
    fn slot(&mut self, path: &str) -> &mut Value {
        let (group, key) = path.split_once('.').unwrap();
        if group == "char" {
            let i = self.current();
            walk(&mut self.scope_mut()["characters"][i]["settings"], key)
        } else if group == "layers" || SHARED.contains(&path) {
            walk(&mut self.data[group], key)
        } else {
            walk(&mut self.scope_mut()[group], key)
        }
    }

    // Nhớ tỉ lệ scale của lớp n (dùng khi Lock ratio đang bật)
    fn remember(&mut self, n: usize) {
        let l = &self.data["layers"][LAYERS[n]];
        let (x, y) = (l["scale_x"].as_f64().unwrap_or(100.0), l["scale_y"].as_f64().unwrap_or(100.0));
        self.ratio[n] = y / x.max(1.0);
    }

    fn item(&mut self, spec: &[String]) -> Setting {
        // Đang sửa Line 3 + 4 thì nhãn "Line 1 / 2" đổi thành "Line 3 / 4"
        let second = self.own() == 1;
        let name = |en: &str| {
            let text = crate::i18n::label(en).to_string();
            if !second {
                return SharedString::from(text);
            }
            text.replace("Line 1", "Line 3").replace("Line 2", "Line 4").replace("Dòng 1", "Dòng 3").replace("Dòng 2", "Dòng 4").into()
        };
        let mut item = Setting { label: name(&spec[1]), kind: spec[2].parse().unwrap(), enabled: true, ..Default::default() };
        if item.kind == 0 {
            return item;
        }
        let v = match spec[0].strip_prefix("lock.") {
            Some(name) => Value::Bool(self.lock[LAYERS.iter().position(|l| *l == name).unwrap()]),
            None => self.slot(&spec[0]).clone(),
        };
        item.value = v.as_i64().unwrap_or(v.as_bool().unwrap_or(false) as i64) as i32;
        match item.kind {
            1 | 7 => (item.min, item.max) = (spec[4].parse().unwrap(), spec[5].parse().unwrap()),
            3 => item.options = ModelRc::new(VecModel::from(spec[4].split(';').map(name).collect::<Vec<_>>())),
            4 => item.color = color_of(&v),
            5 => item.text = v.as_str().and_then(|p| p.rsplit('/').next()).unwrap_or_default().into(),
            6 => item.text = v.as_str().unwrap_or("Arial").into(),
            _ => {}
        }
        // Nhãn X / Y của các dòng: cầm kéo được
        item.drag = spec[0].starts_with("basic.line");
        // Countdown "Based on the line" thì app tự tính, khóa ô X / Y
        if spec[0] == "advanced.cd_x" || spec[0] == "advanced.cd_y" {
            item.enabled = *self.slot("advanced.cd_pos") == 1;
        }
        // Các ô stroke nâng cao chỉ mở khi đã tick
        for side in ["unsung", "sung"] {
            if ["angle", "x", "y"].iter().any(|p| spec[0] == format!("stroke_fx.{side}_{p}")) {
                item.enabled = self.scope()["stroke_fx"][format!("{side}_enabled")] == true;
            }
        }
        item
    }

    // Những thứ settings làm thay đổi ngay trên màn hình
    fn apply(&self, window: &MainWindow) {
        let b = &self.data["basic"];
        window.set_video_res_width(b["res_w"].as_i64().unwrap_or(1920) as i32);
        window.set_video_res_height(b["res_h"].as_i64().unwrap_or(1080) as i32);
        // Background Preview: lớp dưới cùng, sau mọi thứ
        let background = match b["bg_preview_type"].as_i64() {
            Some(1) => Color::from_rgb_u8(0, 0, 0),
            Some(2) => color_of(&b["bg_preview_color"]),
            _ => Color::default(), // trong suốt: thấy nền caro
        };
        window.set_preview_bg(background);
        // Key Color: lớp nằm trước video, ảnh nền và logo (chỉ chữ nằm trên nó). Tắt thì trong suốt
        let key = if b["key_color_preview"] == true { color_of(&b["key_color"]) } else { Color::default() };
        window.set_preview_key(key);
        // Vị trí, kích thước, độ mờ của video / ảnh / logo trên preview
        let layers: Vec<Layer> = LAYERS
            .iter()
            .map(|name| {
                let l = &self.data["layers"][*name];
                let get = |k: &str, d: i64| l[k].as_i64().unwrap_or(d) as i32;
                Layer { x: get("x", 960), y: get("y", 540), scale_x: get("scale_x", 100), scale_y: get("scale_y", 100), opacity: get("opacity", 100) }
            })
            .collect();
        window.set_layers(ModelRc::new(VecModel::from(layers)));
    }

    // Dựng lại cả bảng (đổi tab, đổi character, mở project)
    fn rebuild(&mut self, window: &MainWindow) {
        // Ở tab Line 3 + 4 mà chưa bật lần nào: chưa có settings để hiện
        let empty = self.tab < 3 && self.pair == 1 && self.own() == 0;
        let items: Vec<Setting> = if empty { Vec::new() } else { specs(self.tab).iter().map(|s| self.item(s)).collect() };
        self.items.set_vec(items);
        window.set_pair2_enabled(self.data["pair2"]["enabled"] == true);
        let names: Vec<SharedString> = self.scope()["characters"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap_or_default().into()).collect();
        window.set_characters(ModelRc::new(VecModel::from(names)));
        window.set_current_character(self.current() as i32);
        window.set_settings_tab(self.tab);
        self.apply(window);
    }

    fn set(&mut self, window: &MainWindow, index: usize, value: Value) {
        let spec = specs(self.tab).swap_remove(index);
        if let Some(name) = spec[0].strip_prefix("lock.") {
            let n = LAYERS.iter().position(|l| *l == name).unwrap();
            self.lock[n] = value == true;
            self.remember(n);
            let item = self.item(&spec);
            self.items.set_row_data(index, item);
            return;
        }
        let before = self.slot(&spec[0]).clone();
        *self.slot(&spec[0]) = value;
        // Đổi độ phân giải: lớp nào đang nằm giữa thì vẫn nằm giữa
        for (path, axis) in [("basic.res_w", "x"), ("basic.res_h", "y")] {
            if spec[0] == path {
                let old = before.as_i64().unwrap_or(0);
                let new = self.data["basic"][&path[6..]].as_i64().unwrap_or(0);
                for name in LAYERS {
                    let t = &mut self.data["layers"][name][axis];
                    if t.as_i64() == Some(old / 2) {
                        *t = (new / 2).into();
                    }
                }
            }
        }
        // Lock ratio đang bật: đổi 1 ô scale thì ô kia đổi theo
        if let Some((name, key)) = spec[0].strip_prefix("layers.").and_then(|r| r.split_once('.')) {
            let n = LAYERS.iter().position(|l| *l == name).unwrap();
            if self.lock[n] && (key == "scale_x" || key == "scale_y") {
                let (from, to, factor) = if key == "scale_x" { ("scale_x", "scale_y", self.ratio[n]) } else { ("scale_y", "scale_x", 1.0 / self.ratio[n]) };
                let v = self.data["layers"][name][from].as_f64().unwrap_or(100.0);
                let keep = v.min(500.0 / factor).round().max(1.0);
                let other = (v * factor).round().clamp(1.0, 500.0);
                self.data["layers"][name][from] = (keep as i64).into();
                self.data["layers"][name][to] = (other as i64).into();
            }
        }
        // Đổi kiểu căn lề thì đặt lại X của 2 line, giống main.py
        if spec[0] == "basic.align_mode" {
            let width = self.data["basic"]["res_w"].as_i64().unwrap_or(1920);
            let (x1, x2) = if *self.slot("basic.align_mode") == 0 {
                (width / 2, width / 2) // Both Center: cả 2 ở giữa
            } else {
                (100, width - 100) // cách mép trái / phải 100 px
            };
            *self.slot("basic.line1_x") = x1.into();
            *self.slot("basic.line2_x") = x2.into();
            return self.rebuild(window); // vẽ lại bảng để ô X hiện số mới
        }
        for (i, spec) in specs(self.tab).iter().enumerate() {
            let new = self.item(spec);
            let old = self.items.row_data(i).unwrap();
            // Chỉ cập nhật dòng vừa đổi, để ô đang gõ không bị mất focus
            if i == index || old.enabled != new.enabled || old.value != new.value {
                self.items.set_row_data(i, new);
            }
        }
        self.apply(window);
    }
}

#[derive(Clone)]
pub struct Settings(Rc<RefCell<State>>);

impl Settings {
    pub fn save_into(&self, data: &mut Value) {
        for (key, value) in self.0.borrow().data.as_object().unwrap() {
            data[key.as_str()] = value.clone();
        }
    }

    // Số lần đã refresh font (preview so với lần trước để biết có cần nạp lại font không)
    pub fn font_generation(&self) -> u32 {
        self.0.borrow().font_gen
    }

    // Cho phần preview đọc settings
    pub fn with_data<T>(&self, f: impl FnOnce(&Value) -> T) -> T {
        f(&self.0.borrow().data)
    }

    // Trả settings về như lúc chụp (Undo / Redo)
    pub fn restore(&self, window: &MainWindow, data: Value) {
        let s = &mut *self.0.borrow_mut();
        if s.data != data {
            s.data = data;
            (0..3).for_each(|n| s.remember(n));
            s.rebuild(window);
        }
    }

    // Nạp từ project (Value::Null = về mặc định)
    pub fn load(&self, window: &MainWindow, project: &Value) {
        let s = &mut *self.0.borrow_mut();
        s.data = json!({});
        for key in PAIR_KEYS.into_iter().chain(["layers"]) {
            s.data[key] = project[key].clone();
        }
        if project["pair2"].is_object() {
            s.data["pair2"] = project["pair2"].clone();
        }
        // Project cũ đã có sẵn X / Y của countdown thì giữ đúng chỗ đó
        if project["advanced"]["cd_x"].is_number() && project["advanced"]["cd_pos"].is_null() {
            s.data["advanced"]["cd_pos"] = 1.into();
        }
        fill_defaults(&mut s.data);
        s.pair = 0;
        (0..3).for_each(|n| s.remember(n));
        s.rebuild(window);
    }
}

// Tên font từ chính thư viện font của resvg: chạy được trên cả Windows lẫn Linux
fn system_fonts() -> Vec<SharedString> {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    let mut fonts: Vec<SharedString> = db.faces().filter_map(|face| face.families.first()).map(|(name, _)| SharedString::from(name.as_str())).collect();
    fonts.sort();
    fonts.dedup();
    fonts
}

pub fn setup(window: &MainWindow, timeline: Timeline) -> Settings {
    let fonts = system_fonts();

    let items = Rc::new(VecModel::default());
    window.set_settings_items(ModelRc::from(items.clone()));
    let settings = Settings(Rc::new(RefCell::new(State { data: Value::Null, tab: 0, fonts, items, lock: [false; 3], ratio: [1.0; 3], font_gen: 0, pair: 0, timeline })));
    settings.load(window, &Value::Null);

    window.on_color_hex(|c| format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue()).into());
    // Mã hex gõ dở hoặc sai thì giữ màu cũ
    window.on_parse_color(|text, old| {
        // Dạng RGB: "255, 128, 0" hoặc "rgb(255, 128, 0)"
        let inner = text.trim().trim_start_matches("rgb(").trim_end_matches(')');
        let parts: Vec<&str> = inner.split([',', ' ']).filter(|p| !p.is_empty()).collect();
        if parts.len() == 3 {
            let n: Vec<u8> = parts.iter().filter_map(|p| p.parse().ok()).collect();
            return if n.len() == 3 { Color::from_rgb_u8(n[0], n[1], n[2]) } else { old };
        }
        let hex = text.trim().trim_start_matches('#');
        let valid = hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit());
        if valid { color_of(&hex.into()) } else { old }
    });

    macro_rules! on {
        ($setter:ident, |$w:ident, $s:ident $(, $arg:ident)*| $body:block) => {{
            let weak = window.as_weak();
            let state = settings.0.clone();
            window.$setter(move |$($arg),*| {
                let Some($w) = weak.upgrade() else { return };
                let $s = &mut *state.borrow_mut();
                $body
            });
        }};
    }
    on!(on_language_changed, |w, s| {
        s.rebuild(&w);
    });
    // Đổi tab Line 1 + 2 / Line 3 + 4 (bên Lyrics hoặc dropdown trong Settings)
    on!(on_pick_pair, |w, s, pair| {
        if w.get_recording() {
            return;
        }
        s.pair = pair as usize;
        s.timeline.set_pair(&w, s.pair);
        s.rebuild(&w);
    });
    on!(on_copy_timing, |w, s| {
        if w.get_recording() {
            return;
        }
        let (copied, wrong) = s.timeline.copy_timing(&w);
        let mut message = String::new();
        if !wrong.is_empty() {
            let list: Vec<String> = wrong
                .iter()
                .take(8)
                .map(|&(row, need, have)| {
                    // dòng 0, 2, 4... của cặp 3+4 nằm ở Line 3, còn lại ở Line 4
                    let n = row + 1;
                    crate::trf!("Row {n}: {need} syllables in Line 1 + 2, {have} in Line 3 + 4", "Hàng {n}: Dòng 1 + 2 có {need} âm tiết, Dòng 3 + 4 có {have}")
                })
                .collect();
            let count = wrong.len();
            message = crate::trf!("{count} row(s) were not copied because the syllable counts differ:", "{count} hàng không chép được vì số âm tiết khác nhau:");
            message = format!("{message}\n{}", list.join("\n"));
        } else if copied == 0 {
            message = crate::i18n::tr("Nothing to copy: add lyrics here and record Line 1 + 2 first.", "Chưa có gì để chép: thêm lời ở đây và record Dòng 1 + 2 trước.").into();
        }
        if !message.is_empty() {
            w.set_error_message(message.into());
            w.set_error_dialog_open(true);
        }
    });
    on!(on_set_pair2, |w, s, on| {
        s.enable(on);
        s.rebuild(&w);
    });
    on!(on_tab_picked, |w, s, tab| {
        s.tab = tab;
        s.rebuild(&w);
    });
    on!(on_setting_changed, |w, s, i, v| {
        let spec = specs(s.tab).swap_remove(i as usize);
        let value = match spec[2].as_str() {
            "2" => Value::Bool(v == 1),
            _ => v.into(),
        };
        s.set(&w, i as usize, value);
    });
    // Bấm ô màu hoặc nút chọn ảnh
    on!(on_setting_pressed, |w, s, i| {
        let item = s.items.row_data(i as usize).unwrap();
        if item.kind == 4 {
            let c = item.color;
            w.set_pick_index(i);
            w.set_pick_r(c.red() as f32);
            w.set_pick_g(c.green() as f32);
            w.set_pick_b(c.blue() as f32);
            w.set_color_dialog_open(true);
        } else if item.kind == 6 {
            w.set_pick_index(i);
            w.set_font_current(item.text);
            w.set_font_list(ModelRc::new(VecModel::from(s.fonts.clone())));
            w.set_font_dialog_open(true);
        } else {
            let weak = w.as_weak();
            thread::spawn(move || {
                let file = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp", "bmp", "svg"]).pick_file();
                if let Some(path) = file {
                    let path = path.to_string_lossy().into_owned();
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        w.invoke_image_picked(i, path.into());
                        w.invoke_commit("".into());
                    });
                }
            });
        }
    });
    // Nút refresh cạnh ô chọn font: quét lại font của hệ điều hành (người dùng vừa cài font mới)
    on!(on_refresh_fonts, |w, s| {
        s.fonts = system_fonts();
        s.font_gen = s.font_gen.wrapping_add(1);
        w.set_font_list(ModelRc::new(VecModel::from(s.fonts.clone())));
    });
    on!(on_font_search, |w, s, text| {
        let key = text.to_lowercase();
        let found: Vec<SharedString> = s.fonts.iter().filter(|f| f.to_lowercase().contains(&key)).cloned().collect();
        w.set_font_list(ModelRc::new(VecModel::from(found)));
    });
    on!(on_font_picked, |w, s, name| {
        s.set(&w, w.get_pick_index() as usize, name.as_str().into());
    });
    on!(on_image_picked, |w, s, i, path| {
        s.set(&w, i as usize, path.as_str().into());
    });
    on!(on_color_picked, |w, s| {
        let hex = format!("#{:02x}{:02x}{:02x}", w.get_pick_r() as u8, w.get_pick_g() as u8, w.get_pick_b() as u8);
        s.set(&w, w.get_pick_index() as usize, hex.into());
    });
    on!(on_character_picked, |w, s, i| {
        let name = s.scope()["characters"][i as usize]["name"].clone();
        s.scope_mut()["current_character"] = name;
        s.rebuild(&w);
    });
    on!(on_character_action, |w, s, action| {
        let current = s.current();
        let name = s.scope()["current_character"].clone();
        let own = s.own();
        let timeline = s.timeline.clone();
        let data = s.scope_mut();
        let list = data["characters"].as_array_mut().unwrap();
        match action {
            0 => {
                // Chưa thêm vội: mở hộp thoại hỏi tên trước
                w.set_adding_character(true);
                w.set_new_name("".into());
                w.set_name_dialog_open(true);
            }
            1 => {
                w.set_adding_character(false);
                w.set_new_name(name.as_str().unwrap_or_default().into());
                w.set_name_dialog_open(true);
            }
            2 if list.len() > 1 => {
                // Chưa xoá vội: hỏi lại trước
                w.set_delete_character_message(crate::trf!("Delete character \"{}\"?", "Xóa nhân vật \"{}\"?", name.as_str().unwrap_or_default()).into());
                w.set_delete_character_dialog_open(true);
            }
            3 if list.len() > 1 => {
                list.remove(current);
                data["current_character"] = list[0]["name"].clone();
                timeline.rename_character(own, name.as_str().unwrap_or_default(), "");
            }
            _ => {}
        }
        s.rebuild(&w);
    });
    on!(on_rename_character, |w, s, new| {
        let new = new.trim();
        let taken = s.scope()["characters"].as_array().unwrap().iter().any(|c| c["name"] == new);
        if taken && w.get_adding_character() {
            w.set_error_message(crate::trf!("Character \"{new}\" already exists.", "Nhân vật \"{new}\" đã tồn tại.").into());
            w.set_error_dialog_open(true);
        } else if !new.is_empty() && !taken && w.get_adding_character() {
            // Character mới chép style của character đang chọn
            let i = s.current();
            let settings = s.scope()["characters"][i]["settings"].clone();
            let data = s.scope_mut();
            data["characters"].as_array_mut().unwrap().push(json!({ "name": new, "settings": settings }));
            data["current_character"] = new.into();
            s.rebuild(&w);
        } else if !new.is_empty() && !taken {
            let i = s.current();
            let old = s.scope()["current_character"].as_str().unwrap_or_default().to_string();
            let data = s.scope_mut();
            data["characters"][i]["name"] = new.into();
            data["current_character"] = new.into();
            s.timeline.rename_character(s.own(), &old, new);
            s.rebuild(&w);
        }
    });
    settings
}
