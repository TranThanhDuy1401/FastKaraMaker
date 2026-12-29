#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

use slint::{Model, ModelRc, SharedString, VecModel};
use std::cell::Cell;
use std::rc::Rc;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION"); // lấy từ Cargo.toml, đổi version ở một chỗ duy nhất

// Mở link bằng trình duyệt mặc định của hệ điều hành
fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = crate::proc::command("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

mod ass;
mod export;
mod formats;
mod history;
mod i18n;
mod lrc;
mod media;
mod preferences;
mod preview;
mod proc;
mod project;
mod render;
#[cfg(test)]
mod selftest;
mod settings;
mod srt;
mod stretch;
mod subtitles;
mod timeline;
mod update;
mod whisper;

slint::slint! {
    #[edition = "1.19"]
    import { Tr } from "tr.slint";
    import { Palette, ListView, Button, TextEdit, LineEdit, CheckBox, ComboBox, ScrollView, ProgressIndicator } from "std-widgets.slint";
    import { SettingsPanel, Setting, SkySlider } from "settings.slint";
    import { Theme } from "theme.slint";
    import { ColorPicker } from "color_picker.slint";
    import { ExportState, ExportDialogs } from "export.slint";
    export { Setting, ExportState, Tr }

    // Một dòng chữ trên preview (số đo tính theo pixel của video)
    export struct LineView {
        unsung: image,
        sung: image,
        x: float,
        y: float,
        width: float,
        height: float,
        clip-x: float,
        clip-width: float,
        alpha: float,
    }

    // Một hình nhỏ trên preview: character indicator hoặc một chấm countdown (số đo tính theo pixel của video)
    export struct MarkView {
        source: image,
        x: float,
        y: float,
        width: float,
        height: float,
        alpha: float,
    }

    // Một dòng lyrics
    export struct LyricRow {
        id: int, // số riêng của dòng, không đổi khi dòng bị dời chỗ
        has-signal: bool,
        has-indicator: bool,
        character: string,
        line: string,
        raw: string,
        selected: bool,
    }

    // Hộp thoại dùng chung: lớp phủ tối + khung giữa màn hình, có hiệu ứng fade và zoom
    component ModalDialog inherits Rectangle {
        in property <bool> open;
        in property <length> dialog-width: 520px;
        in property <length> dialog-height: 360px;

        // t chạy mượt từ 0 (đóng) đến 1 (mở), dùng chung cho cả fade lẫn zoom
        property <float> t: root.open ? 1.0 : 0.0;
        animate t {
            duration: 220ms;
            easing: ease-out;
        }

        visible: self.t > 0;
        opacity: self.t;
        background: #00000080;

        // Chặn click xuyên xuống phía dưới
        TouchArea { }

        Rectangle {
            width: min(root.dialog-width, root.width - 40px);
            height: min(root.dialog-height, root.height - 40px);
            x: (parent.width - self.width) / 2;
            y: (parent.height - self.height) / 2;
            background: Theme.background;
            border-width: 1px;
            border-color: Palette.border;
            border-radius: 8px;
            transform-scale: 0.9 + 0.1 * root.t;

            // Nội dung của từng hộp thoại được đặt vào đây
            @children
        }
    }

    // Ô chọn ngôn ngữ: cờ + tên. current: 0 = English, 1 = Tiếng Việt
    component LanguageBox inherits Rectangle {
        in-out property <int> current;
        property <[image]> flags: [@image-url("../assets/flags/en.svg"), @image-url("../assets/flags/vn.svg")];
        property <[string]> names: ["English", "Tiếng Việt"];

        width: 160px;
        height: 32px;
        border-width: 1px;
        border-color: Palette.border;
        border-radius: 4px;
        // Nền giống nút bấm, sáng lên khi rê chuột
        background: box.has-hover ? Palette.control-background.brighter(10%) : Palette.control-background;

        // Ô đang đóng: cờ, tên, mũi tên
        HorizontalLayout {
            padding-left: 12px;
            padding-right: 12px;
            spacing: 8px;
            Image { source: root.flags[root.current]; width: 22px; image-fit: contain; }
            Text {
                text: root.names[root.current];
                color: Palette.control-foreground;
                vertical-alignment: center;
                horizontal-stretch: 1;
            }
            // Mũi tên chữ V vẽ bằng nét
            Path {
                width: 10px;
                height: 6px;
                y: (parent.height - self.height) / 2;
                viewbox-width: 10;
                viewbox-height: 6;
                commands: "M 0 0 L 5 5 L 10 0";
                stroke: Palette.control-foreground;
                stroke-width: 1.2px;
            }
        }

        box := TouchArea { clicked => { menu.show(); } }

        // Danh sách xổ xuống
        menu := PopupWindow {
            y: root.height + 2px;
            width: root.width;
            height: 74px;
            Rectangle {
                background: Palette.alternate-background;
                border-width: 1px;
                border-color: Palette.border;
                border-radius: 6px;
                VerticalLayout {
                    padding: 4px;
                    spacing: 2px;
                    for name[i] in root.names : Rectangle {
                        height: 32px;
                        border-radius: 4px;
                        // Dòng đang chọn hoặc đang rê chuột thì có nền
                        background: row.has-hover || root.current == i ? Palette.foreground.with-alpha(0.08) : transparent;

                        // Vạch màu nhấn bên trái dòng đang chọn
                        Rectangle {
                            visible: root.current == i;
                            x: 0px;
                            width: 3px;
                            height: 16px;
                            border-radius: 1.5px;
                            background: Palette.accent-background;
                        }
                        HorizontalLayout {
                            padding-left: 8px;
                            spacing: 8px;
                            Image { source: root.flags[i]; width: 22px; image-fit: contain; }
                            Text { text: name; color: Palette.foreground; vertical-alignment: center; }
                        }
                        row := TouchArea { clicked => { root.current = i; } }
                    }
                }
            }
        }
    }

    // gap: khoảng trống (giây) tới chữ kế tiếp trong cùng dòng
    export struct TimelineBlock { text: string, start: float, end: float, lane: int, gap: float, selected: bool }
    export struct RulerTick { time: float, label: string, major: bool }

    // Vị trí (tâm), scale (%) và độ mờ (%) của video / ảnh / logo, số đo tính theo pixel của video
    export struct Layer { x: int, y: int, scale-x: int, scale-y: int, opacity: int }

    // Hình vừa khung (giữ tỉ lệ) rồi mới áp scale X/Y và vị trí, giống draw_layer bên Python
    component LayerImage inherits Image {
        in property <length> box-width;
        in property <length> box-height;
        in property <length> unit; // 1 pixel của video bằng bao nhiêu pixel trên màn hình
        in property <Layer> layer;
        property <float> fit: self.source.width > 0 && self.source.height > 0
            ? min(self.box-width / (self.source.width * 1px), self.box-height / (self.source.height * 1px))
            : 0;
        image-fit: fill;
        width: self.source.width * 1px * self.fit * self.layer.scale-x / 100;
        height: self.source.height * 1px * self.fit * self.layer.scale-y / 100;
        x: self.layer.x * self.unit - self.width / 2;
        y: self.layer.y * self.unit - self.height / 2;
        opacity: self.layer.opacity / 100;
    }

    // Thanh tua nhạc: kéo hoặc bấm để đổi vị trí (đơn vị giây)
    component SeekBar inherits Rectangle {
        in property <float> position;
        in property <float> total;
        in property <bool> active: true;
        callback seek(float);
        callback released();

        property <length> knob: 14px;
        property <float> ratio: root.total > 0 ? clamp(root.position / root.total, 0, 1) : 0;

        // Đổi vị trí chuột thành giây
        function time-at(x: length) -> float {
            return clamp((x - root.knob / 2) / max(1px, root.width - root.knob), 0, 1) * root.total;
        }

        // Rãnh nền (phần chưa phát)
        Rectangle {
            x: root.knob / 2;
            y: (parent.height - self.height) / 2;
            width: parent.width - root.knob;
            height: 4px;
            border-radius: 2px;
            background: Palette.border;
        }
        // Phần đã phát
        Rectangle {
            x: root.knob / 2;
            y: (parent.height - self.height) / 2;
            width: (parent.width - root.knob) * root.ratio;
            height: 4px;
            border-radius: 2px;
            background: #87ceeb;
        }
        // Núm tròn chạy theo nhạc
        Rectangle {
            x: (parent.width - root.knob) * root.ratio;
            y: (parent.height - self.height) / 2;
            width: root.knob;
            height: root.knob;
            border-radius: root.knob / 2;
            background: #87ceeb;
            border-width: 1px;
            border-color: Palette.border;
        }

        TouchArea {
            enabled: root.active;
            pointer-event(e) => {
                if (e.button == PointerEventButton.left && e.kind == PointerEventKind.down) {
                    root.seek(root.time-at(self.mouse-x));
                } else if (e.kind == PointerEventKind.up || e.kind == PointerEventKind.cancel) {
                    root.released();
                }
            }
            moved => {
                if (self.pressed) {
                    root.seek(root.time-at(self.mouse-x));
                }
            }
        }
    }

    component Timeline inherits Rectangle {
        in property <[TimelineBlock]> blocks;
        in property <[RulerTick]> ticks;
        in property <image> waveform;
        in property <float> view-start;
        in property <float> wave-start;
        in property <float> pps;
        in property <float> position;
        in property <int> pair; // 0 = Line 1 + 2, 1 = Line 3 + 4

        property <length> label-width: 176px;
        property <length> ruler-height: 52px;
        // Làm tròn xuống số pixel nguyên để các đường kẻ 1px không bị nhòe thành 2px
        property <length> lane-height: max(0px, Math.floor((self.height - self.ruler-height) / 3px) * 1px);
        out property <length> wave-width: max(0px, self.width - self.label-width);
        out property <length> wave-height: self.lane-height;

        callback seek(float);
        callback drag-ended();
        callback edited();
        // Kéo mép block: tọa độ chuột -> có trúng mép không
        callback edge-at(float, float) -> bool;
        callback edge-grab(float, float) -> bool;
        callback edge-move(float);
        property <bool> over-edge;
        property <bool> resizing;
        // Chọn block: kéo chuột trong Line 1 / Line 2 thì có vùng chọn màu xanh
        in property <bool> recording;
        callback select-area(float, float, float, float);
        callback menu-at(float, float) -> bool;
        callback delete-blocks();
        property <bool> selecting;
        property <length> sel-x0;
        property <length> sel-y0;
        // Chuột đang nằm trong 2 hàng Line 1 / Line 2 không
        function in-lanes(y: length) -> bool {
            return y >= root.ruler-height && y < root.ruler-height + 2 * root.lane-height;
        }
        // Màu khoảng trống: phủ đen lên nền, dark mode phải phủ đậm hơn mới thấy rõ
        property <color> gap-color: Palette.background.red < 128 ? #00000099 : #00000038;
        callback scrolled(float);
        callback zoomed(float, float);
        callback view-changed();
        callback open-music();
        out property <bool> pressed <=> drag-touch.pressed;

        // Vị trí 2 thanh trượt (số thứ tự của mốc)
        in-out property <float> speed-value: 4;
        in-out property <float> zoom-value: 7;
        callback speed-changed(int);
        callback zoom-changed(int);
        property <[string]> speed-names: ["0.1x", "0.25x", "0.5x", "0.75x", "1x", "1.25x", "1.5x", "1.75x", "2x"];

        // Hộp bo tròn chứa Speed và Zoom
        Rectangle {
            x: 4px; y: 2px;
            width: root.label-width - 8px;
            height: root.ruler-height - 4px;
            background: Theme.box;
            border-width: 1px;
            border-color: Palette.border;
            border-radius: 8px;
        }

        // Hàng trên: Speed
        Text {
            x: 10px; y: 4px; width: 74px; height: 22px;
            text: Tr.t("Speed: ", "Tốc độ: ") + root.speed-names[Math.round(root.speed-value)];
            font-size: 11px;
            color: Palette.foreground;
            vertical-alignment: center;
        }
        SkySlider {
            x: 84px; y: 4px; width: root.label-width - 94px; height: 22px;
            minimum: 0; maximum: 8;
            value <=> root.speed-value;
            changed(v) => { root.speed-changed(Math.round(v)); }
        }

        // Hàng dưới: Zoom
        Text {
            x: 10px; y: 26px; width: 74px; height: 22px;
            text: Tr.t("Zoom", "Thu phóng");
            font-size: 11px;
            color: Palette.foreground;
            vertical-alignment: center;
        }
        SkySlider {
            x: 84px; y: 26px; width: root.label-width - 94px; height: 22px;
            minimum: 0; maximum: 11;
            value <=> root.zoom-value;
            changed(v) => { root.zoom-changed(Math.round(v)); }
        }
        changed wave-width => { self.view-changed(); }
        changed wave-height => { self.view-changed(); }

        // Nhận phím Delete khi người dùng vừa bấm vào timeline
        block-scope := FocusScope {
            key-pressed(event) => {
                if (event.text == Key.Delete) {
                    root.delete-blocks();
                    root.edited();
                    return accept;
                }
                return reject;
            }
        }

        // Nền 3 hàng và nhãn bên trái
        for name[i] in [root.pair == 0 ? Tr.t("Line 1", "Dòng 1") : Tr.t("Line 3", "Dòng 3"), root.pair == 0 ? Tr.t("Line 2", "Dòng 2") : Tr.t("Line 4", "Dòng 4"), ""]: Rectangle {
            y: root.ruler-height + i * root.lane-height;
            height: root.lane-height;
            background: Theme.background;
            Text {
                x: 0;
                width: root.label-width;
                text: name;
                font-size: 13px;
                color: Palette.foreground;
                horizontal-alignment: center;
                vertical-alignment: center;
            }
        }

        // Ô nốt nhạc: hover thì đảo màu, bấm thì mở file nhạc
        Rectangle {
            x: 0;
            y: root.ruler-height + 2 * root.lane-height;
            width: root.label-width;
            height: root.lane-height;
            background: music-touch.has-hover ? Palette.foreground : transparent;

            music-touch := TouchArea {
                mouse-cursor: MouseCursor.pointer;
                clicked => { root.open-music(); }
            }
        }

        // Icon nốt nhạc: 8thNote.svg của PianistHere, CC BY-SA 4.0 (đã đổi màu theo theme)
        Path {
            x: (root.label-width - self.width) / 2;
            y: root.ruler-height + 2 * root.lane-height + (root.lane-height - self.height) / 2;
            width: 32px;
            height: 32px;
            viewbox-width: 90;
            viewbox-height: 90;
            fill: music-touch.has-hover ? Theme.background : Palette.foreground;
            commands: "M 23.7,87.9 C 18.1,82.8 21.2,74.7 30.4,69.9 C 33.5,68.4 35.8,67.7 39.8,67.8 C 42.3,67.9 45.1,69.3 45.1,69.3 C 45.1,51.2 45.0,17.0 45.0,0.2 C 46.0,0.2 46.7,0.1 48.1,0.1 C 48.1,1.1 48.1,1.9 48.1,2.7 C 48.1,3.6 48.1,4.1 48.2,4.7 C 49.2,11.0 50.6,13.5 57.6,21.2 C 66.5,31.1 69.1,37.0 69.1,44.9 C 69.0,52.3 62.5,68.1 61.1,67.5 C 63.1,61.9 65.9,55.9 66.6,50.9 C 67.5,44.8 65.0,36.2 61.0,31.7 C 57.8,27.9 50.2,24.6 48.1,24.6 C 48.1,24.6 48.0,61.0 48.0,74.8 C 48.0,77.1 45.9,81.2 44.7,82.6 C 39.2,89.2 28.5,92.2 23.7,87.9 z";
        }

        // Gạch đen phân cách Ruler / Line 1 / Line 2 / waveform
        for i in 3: Rectangle {
            y: root.ruler-height + i * root.lane-height;
            height: 1px;
            background: Theme.line;
        }

        // Phần chạy theo thời gian
        Rectangle {
            x: root.label-width;
            width: root.wave-width;
            clip: true;

            Image {
                x: (root.wave-start - root.view-start) * root.pps * 1px;
                y: root.ruler-height + 2 * root.lane-height;
                width: 3 * parent.width;
                height: root.lane-height;
                source: root.waveform;
                image-fit: fill;
            }

            for tick in root.ticks: Rectangle {
                x: (tick.time - root.view-start) * root.pps * 1px;
                y: 0px;
                width: 1px;
                height: tick.major ? root.ruler-height : 10px;
                background: tick.time > 0 ? Palette.border : transparent;
                if tick.major: Text {
                    x: 4px;
                    y: 14px;
                    text: tick.label;
                    font-size: 11px;
                    color: Palette.foreground;
                }
            }

            // Khoảng trống giữa 2 chữ của cùng 1 dòng
            for block in root.blocks: Rectangle {
                visible: block.gap > 0;
                x: (block.end - root.view-start) * root.pps * 1px;
                y: root.ruler-height + block.lane * root.lane-height + 1px;
                width: block.gap * root.pps * 1px;
                height: max(0px, root.lane-height - 1px);
                background: root.gap-color;
            }

            // Nền + chữ của block (không có viền)
            // left / right làm tròn thành pixel nguyên; block cao từ đường kẻ trên đến đúng đường kẻ dưới
            for block in root.blocks: Rectangle {
                property <length> left: Math.round((block.start - root.view-start) * root.pps) * 1px;
                property <length> right: Math.round((block.end - root.view-start) * root.pps) * 1px;
                x: self.left;
                y: root.ruler-height + block.lane * root.lane-height;
                width: max(2px, self.right - self.left);
                height: root.lane-height + 1px;
                background: block.selected ? #2f80ed : Theme.dark ? #2a6f97 : #87ceeb; // dark mode: xanh đậm hơn để chữ trắng đọc được
                clip: true;
                Text {
                    width: parent.width;
                    height: parent.height;
                    text: block.text;
                    color: block.selected || Palette.background.red < 128 ? #ffffff : #102a3a;
                    horizontal-alignment: center;
                    vertical-alignment: center;
                }
            }

            // Viền của block, vẽ riêng ở lớp trên, dày 1px bằng đúng đường kẻ.
            // Viền trên / dưới nằm chồng khít lên đường kẻ, 2 block sát nhau thì dùng chung 1 nét dọc
            for block in root.blocks: Rectangle {
                property <length> left: Math.round((block.start - root.view-start) * root.pps) * 1px;
                property <length> right: Math.round((block.end - root.view-start) * root.pps) * 1px;
                x: self.left;
                y: root.ruler-height + block.lane * root.lane-height;
                width: max(2px, self.right - self.left) + 1px;
                height: root.lane-height + 1px;
                background: transparent;
                border-width: 1px;
                // Viền: dark mode đỏ sẫm, light mode đen
                border-color: Theme.dark ? #9b0000 : #000000;
            }

            // Playhead
            Rectangle {
                x: min((root.position - root.view-start) * root.pps * 1px, parent.width - self.width);
                width: 2px;
                background: #e5484d;

                // Tam giác chĩa xuống ở đỉnh kim
                Path {
                    x: (parent.width - self.width) / 2;
                    y: 0px;
                    width: 12px;
                    height: 10px;
                    viewbox-width: 12;
                    viewbox-height: 10;
                    commands: "M 0 0 L 12 0 L 6 10 Z";
                    fill: #e5484d;
                }
            }

            // Vùng chọn màu xanh khi đang kéo chuột trong Line 1 / Line 2
            if root.selecting: Rectangle {
                x: min(root.sel-x0, drag-touch.mouse-x);
                y: min(root.sel-y0, drag-touch.mouse-y);
                width: Math.abs(drag-touch.mouse-x - root.sel-x0);
                height: Math.abs(drag-touch.mouse-y - root.sel-y0);
                background: #2f80ed40;
                border-width: 1px;
                border-color: #2f80ed;
            }

            // Menu chuột phải của block (không có kích thước, chỉ để gọi show() đúng chỗ)
            block-menu := ContextMenuArea {
                x: 0px;
                y: 0px;
                width: 0px;
                height: 0px;
                Menu {
                    MenuItem {
                        title: Tr.t("Delete", "Xóa");
                        activated => {
                            root.delete-blocks();
                            root.edited();
                        }
                    }
                }
            }

            drag-touch := TouchArea {
                mouse-cursor: root.resizing || root.over-edge ? MouseCursor.ew-resize : MouseCursor.default;
                pointer-event(e) => {
                    if (e.kind == PointerEventKind.down) {
                        block-scope.focus();
                    }
                    if (e.button == PointerEventButton.right && e.kind == PointerEventKind.down) {
                        if (root.in-lanes(self.mouse-y) && !root.recording) {
                            if (root.menu-at(self.mouse-x / 1px, self.mouse-y / 1px)) {
                                block-menu.show({ x: self.mouse-x, y: self.mouse-y });
                            }
                        }
                    } else if (e.button == PointerEventButton.left && e.kind == PointerEventKind.down) {
                        // Trúng mép block thì kéo mép
                        root.resizing = root.edge-grab(self.mouse-x / 1px, self.mouse-y / 1px);
                        if (!root.resizing) {
                            if (root.in-lanes(self.mouse-y) && !root.recording) {
                                // Trong Line 1 / Line 2: bắt đầu kéo vùng chọn
                                root.selecting = true;
                                root.sel-x0 = self.mouse-x;
                                root.sel-y0 = self.mouse-y;
                                root.select-area(self.mouse-x / 1px, self.mouse-y / 1px, self.mouse-x / 1px, self.mouse-y / 1px);
                            } else {
                                // Thước và hàng nhạc: tua như cũ
                                root.seek(self.mouse-x / 1px);
                            }
                        }
                    } else if (e.kind == PointerEventKind.up || e.kind == PointerEventKind.cancel) {
                        root.resizing = false;
                        root.selecting = false;
                        root.drag-ended();
                        root.edited();
                    } else if (e.kind == PointerEventKind.move && !self.pressed) {
                        root.over-edge = root.edge-at(self.mouse-x / 1px, self.mouse-y / 1px);
                    }
                }
                moved => {
                    if (root.resizing) {
                        root.edge-move(self.mouse-x / 1px);
                    } else if (root.selecting) {
                        root.select-area(root.sel-x0 / 1px, root.sel-y0 / 1px, self.mouse-x / 1px, self.mouse-y / 1px);
                    } else {
                        root.seek(self.mouse-x / 1px);
                    }
                }
                scroll-event(e) => {
                    if (e.modifiers.control) {
                        root.zoomed(e.delta-y > 0px ? 1.25 : 0.8, self.mouse-x / 1px);
                    } else {
                        root.scrolled((e.delta-x + e.delta-y) / 1px);
                    }
                    accept
                }
            }
        }

        // Nét kẻ dọc ngăn cột nhãn với phần timeline
        Rectangle {
            x: root.label-width - 1px;
            width: 1px;
            background: Palette.border;
        }
    }

    export component MainWindow inherits Window {
        callback language-changed();
        changed language => { Tr.vi = root.language == 1; root.language-changed(); }
        icon: @image-url("../packaging/io.github.TranThanhDuy1401.FastKaraMaker.png");
        title: root.project-name == "" ? "FastKaraMaker" : root.project-name + " - FastKaraMaker";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: Theme.background;

        // Kích thước các vùng (người dùng kéo đường chia để đổi)
        in-out property <length> lyrics-width: 280px;
        in-out property <length> settings-width: 400px;
        in-out property <length> timeline-height: 240px;

        // Resolution của project (sau này lấy từ Settings > Screen resolution)
        in-out property <int> video-res-width: 1920;
        in-out property <int> video-res-height: 1080;

        in-out property <[TimelineBlock]> blocks;
        in-out property <[RulerTick]> ticks;
        in-out property <image> waveform;
        in-out property <float> view-start;
        in-out property <float> wave-start;
        in-out property <float> pps: 100;
        in-out property <float> position;
        out property <length> wave-width <=> timeline.wave-width;
        out property <length> wave-height <=> timeline.wave-height;
        callback seek <=> timeline.seek;
        callback drag-ended <=> timeline.drag-ended;
        callback edge-at <=> timeline.edge-at;
        callback edge-grab <=> timeline.edge-grab;
        callback edge-move <=> timeline.edge-move;
        callback select-area <=> timeline.select-area;
        callback menu-at <=> timeline.menu-at;
        callback delete-blocks <=> timeline.delete-blocks;
        // Seek bar: giờ hiện tại, tổng thời gian, và tua tới 1 giây bất kỳ
        in property <string> position-text: "00:00";
        in property <string> duration-text: "00:00";
        in property <float> music-seconds;
        callback seek-to(float);
        callback scrolled <=> timeline.scrolled;
        callback zoomed <=> timeline.zoomed;
        callback view-changed <=> timeline.view-changed;
        callback lyrics-changed();

        // Undo / Redo. commit(khóa): ghi 1 bước; cùng khóa liên tiếp thì gộp
        callback commit(string);
        callback undo();
        callback redo();
        callback reset-history();
        in property <bool> can-undo;
        in property <bool> can-redo;
        function do-undo() { root.undo(); keys.focus(); }
        function do-redo() { root.redo(); keys.focus(); }
        callback open-music <=> timeline.open-music;
        callback music-loaded();
        callback remove-music();
        callback import-lyrics(string); // "lrc", "ass" hoặc "srt": mở hộp thoại chọn file
        callback lyrics-loaded(); // đọc file xong
        in-out property <bool> has-music;
        in-out property <bool> playing;
        callback toggle-play();
        callback jump(bool); // false = Home, true = End
        in-out property <float> speed-value <=> timeline.speed-value;
        in-out property <float> zoom-value <=> timeline.zoom-value;
        callback speed-changed <=> timeline.speed-changed;
        callback zoom-changed <=> timeline.zoom-changed;

        // Project: lưu, tạo mới, đóng
        // Settings
        in property <[Setting]> settings-items;
        in property <[string]> characters;
        in property <int> current-character;
        in property <int> settings-tab;
        // Line 3 + 4
        in property <int> lyrics-pair: 0; // tab đang mở bên Lyrics
        in property <bool> pair2-enabled;
        callback pick-pair(int);
        callback set-pair2(bool);
        callback copy-timing();
        in property <bool> other-lyrics; // cặp đang KHÔNG mở có lời không
        // Đang ở tab Line 3 + 4 mà nó đang tắt: không cho thêm lời / record
        property <bool> lines-locked: root.lyrics-pair == 1 && !root.pair2-enabled;
        in property <color> preview-bg; // Background Preview: nằm sau mọi thứ (trong suốt = thấy nền caro)
        in property <color> preview-key; // Key Color preview: nằm trước video, ảnh nền, logo; chỉ dưới chữ (trong suốt = tắt)
        in property <[LineView]> line-views;
        in property <[MarkView]> mark-views;
        out property <length> preview-width: video-box.width; // bề rộng khung video trên màn hình
        callback setting-changed(int, int);
        callback setting-pressed(int);
        callback image-picked(int, string);
        callback tab-picked(int);
        callback character-picked(int);
        callback character-action(int);
        callback rename-character(string);
        callback color-picked();
        in property <[string]> font-list;
        in property <string> font-current;
        in-out property <bool> font-dialog-open;
        callback font-search(string);
        callback font-picked(string);
        callback refresh-fonts();
        changed font-dialog-open => {
            if (root.font-dialog-open) {
                font-box.text = "";
                font-box.focus();
            } else {
                keys.focus();
            }
        }
        pure callback parse-color(string, color) -> color;
        pure callback color-hex(color) -> string;
        in-out property <bool> color-dialog-open;
        in-out property <bool> name-dialog-open;
        in-out property <bool> delete-character-dialog-open;
        in property <string> delete-character-message;
        changed delete-character-dialog-open => { if (!root.delete-character-dialog-open) { keys.focus(); } }
        in-out property <string> new-name;
        in-out property <bool> adding-character; // hộp tên đang dùng để thêm (true) hay đổi tên (false)
        in-out property <int> pick-index;
        in-out property <float> pick-r;
        in-out property <float> pick-g;
        in-out property <float> pick-b;
        changed color-dialog-open => {
            if (root.color-dialog-open) {
                picker.set(rgb(root.pick-r, root.pick-g, root.pick-b));
            } else {
                keys.focus();
            }
        }
        changed name-dialog-open => {
            if (root.name-dialog-open) {
                name-box.focus();
            } else {
                keys.focus();
            }
        }

        in property <image> checker; // ảnh caro 2x2 ô, Rust vẽ sẵn
        in property <string> project-name;
        callback save-project();
        callback save-project-as();
        callback save-as-picked(string);
        callback clear-project();
        callback open-project();
        callback open-picked(string) -> bool;

        // Import: video, ảnh nền, logo (Rust đưa hình vào các property này)
        in property <image> video-frame;
        in property <image> still-image;
        in property <image> logo-image;
        in property <bool> has-video;
        in property <bool> has-image;
        in property <bool> has-logo;
        in property <[Layer]> layers;
        // Hết file thì tab của lớp đó tắt, đang đứng ở tab đó thì về Basic
        changed has-video => { if (!root.has-video && root.settings-tab == 3) { root.tab-picked(0); } }
        changed has-image => { if (!root.has-image && root.settings-tab == 4) { root.tab-picked(0); } }
        changed has-logo => { if (!root.has-logo && root.settings-tab == 5) { root.tab-picked(0); } }
        callback import-video();
        callback import-image();
        callback import-logo();
        callback remove-video();
        callback remove-image();
        callback remove-logo();
        callback media-ready(); // thread phụ đã đọc xong 1 file
        // Import video xong thì hỏi dùng audio nào: 0 = giữ nhạc hiện tại, 1 = từ video, 2 = file khác, -1 = Cancel
        in-out property <bool> audio-dialog-open: false;
        callback audio-chosen(int);
        changed audio-dialog-open => { if (!root.audio-dialog-open) { keys.focus(); } }
        property <bool> confirm-open; // đang hỏi cho Open (true) hay New / Close (false)
        in-out property <bool> confirm-dialog-open: false;
        property <string> confirm-title;
        in-out property <bool> error-dialog-open: false;
        in property <string> error-message;
        in-out property <bool> about-dialog-open: false;
        // Check for updates: hộp thoại báo kết quả
        in-out property <bool> update-dialog-open: false;
        in-out property <string> update-message; // nội dung đang hiện trong hộp thoại
        in-out property <string> update-url; // link trang tải ("" = không có bản mới, ẩn nút Download)
        // Câu hỏi lần đầu mở app: có tự kiểm tra bản mới không
        in-out property <bool> update-question-open: false;
        callback update-question-answered(int); // 0 = Yes, 1 = No, 2 = Ask me later, 3 = Don't ask again (Rust lưu ra file)
        callback check-updates(); // Rust đi hỏi GitHub ở thread phụ
        // Preferences: giá trị đang dùng (Rust đọc từ settings.json lúc mở app)
        in-out property <bool> prefs-dialog-open: false;
        in-out property <string> record-button-key: " "; // phím giữ để record lyrics
        in-out property <bool> pause-video-recording: false; // video đứng yên khi đang record
        in-out property <bool> flash-record-button: true; // nút record nhấp nháy khi đang record
        in-out property <string> video-decoder: "cpu"; // cách giải mã video preview: "cpu", "cuda", "vaapi"
        in property <bool> has-nvidia; // máy có card NVIDIA không
        in-out property <bool> auto-check-updates: false; // chỉ lưu, chức năng kiểm tra bản mới chưa làm
        in-out property <int> theme: 0; // giao diện: 0 = Automatic (theo hệ điều hành), 1 = Light, 2 = Dark
        changed theme => {
            Palette.color-scheme = root.theme == 1 ? ColorScheme.light : root.theme == 2 ? ColorScheme.dark : ColorScheme.unknown;
        }
        in-out property <int> language: 0; // 0 = English, 1 = Tiếng Việt
        // Giá trị đang sửa trong hộp Preferences, chỉ áp dụng khi bấm Apply
        property <string> draft-key;
        property <bool> draft-pause;
        property <bool> draft-flash;
        property <int> draft-decoder; // 0 = CPU, 1 = CUDA, 2 = VAAPI
        property <bool> draft-update;
        property <int> draft-theme;
        property <int> draft-language;
        property <bool> key-waiting; // đang chờ người dùng bấm phím mới
        pure callback key-name(string) -> string; // phím -> tên hiển thị (Rust làm)
        callback prefs-apply(string, bool, bool, string, bool, int, int); // phím, pause video, nhấp nháy, decoder, auto update, theme, ngôn ngữ: Rust lưu ra file
        in property <string> app-version;
        callback open-link(string);

        // Có hộp thoại nào đang mở không (để khóa phím tắt và menu)
        property <bool> dialog-open: root.add-dialog-open || root.generate-dialog-open || root.edit-dialog-open || root.delete-dialog-open || root.record-dialog-open || root.confirm-dialog-open || root.error-dialog-open || root.color-dialog-open || root.name-dialog-open || root.font-dialog-open || root.delete-character-dialog-open || root.audio-dialog-open || root.about-dialog-open || root.update-dialog-open || root.update-question-open || root.prefs-dialog-open || ExportState.options-open || ExportState.lrc-open || ExportState.lrc-warning-open || ExportState.running;
        changed confirm-dialog-open => { if (!root.confirm-dialog-open) { keys.focus(); } }
        changed error-dialog-open => { if (!root.error-dialog-open) { keys.focus(); } }
        changed about-dialog-open => {
            if (root.about-dialog-open) { about_scroll.viewport-y = 0px; } // mở lại thì cuộn về đầu
            else { keys.focus(); }
        }
        changed update-dialog-open => { if (!root.update-dialog-open) { keys.focus(); } }
        changed update-question-open => { if (!root.update-question-open) { keys.focus(); } }
        changed prefs-dialog-open => { if (!root.prefs-dialog-open) { keys.focus(); } }
        property <bool> export-open: ExportState.options-open || ExportState.lrc-open || ExportState.lrc-warning-open || ExportState.running;
        changed export-open => { if (!root.export-open) { keys.focus(); } }

        function ask-open() {
            // Đang trống thì khỏi hỏi
            if (root.lyrics.length == 0 && !root.other-lyrics && !root.has-music) {
                root.open-project();
            } else {
                root.confirm-open = true;
                root.confirm-title = Tr.t("Open project", "Mở dự án");
                root.confirm-dialog-open = true;
            }
        }
        function ask-clear(title: string) {
            root.confirm-open = false;
            root.confirm-title = title;
            root.confirm-dialog-open = true;
        }

        MenuBar {
            Menu {
                title: Tr.t("File", "Tệp");
                MenuItem {
                    title: Tr.t("New Project", "Dự án mới");
                    shortcut: @keys(Control + N);
                    enabled: !root.dialog-open;
                    activated => { root.ask-clear(Tr.t("New project", "Dự án mới")); }
                }
                MenuItem {
                    title: Tr.t("Open Project", "Mở dự án");
                    shortcut: @keys(Control + O);
                    enabled: !root.dialog-open;
                    activated => { root.ask-open(); }
                }
                MenuItem {
                    title: Tr.t("Close Project", "Đóng dự án");
                    shortcut: @keys(Control + W);
                    enabled: !root.dialog-open;
                    activated => { root.ask-clear(Tr.t("Close project", "Đóng dự án")); }
                }
                MenuSeparator { }
                MenuItem {
                    title: Tr.t("Save", "Lưu");
                    shortcut: @keys(Control + S);
                    enabled: !root.dialog-open;
                    activated => { root.save-project(); }
                }
                MenuItem {
                    title: Tr.t("Save as", "Lưu thành");
                    shortcut: @keys(Control + Shift + S);
                    enabled: !root.dialog-open;
                    activated => { root.save-project-as(); }
                }
                MenuSeparator { }
                Menu {
                    title: Tr.t("Import/Remove", "Nhập/Gỡ");
                    MenuItem {
                        title: Tr.t("Media", "Đa phương tiện");
                        enabled: false;
                    }
                    MenuItem {
                        title: root.has-music ? Tr.t("Remove Music File", "Gỡ tệp nhạc") : Tr.t("Import Music File", "Nhập tệp nhạc");
                        enabled: !root.dialog-open && !root.recording;
                        icon: root.has-music ? @image-url("../assets/icons/menu/music-off.svg") : @image-url("../assets/icons/menu/music.svg");
                        activated => { if (root.has-music) { root.remove-music(); root.commit(""); } else { root.open-music(); } }
                    }
                    MenuItem {
                        title: root.has-video ? Tr.t("Remove Video File", "Gỡ tệp video") : Tr.t("Import Video File", "Nhập tệp video");
                        icon: root.has-video ? @image-url("../assets/icons/menu/video-off.svg") : @image-url("../assets/icons/menu/video.svg");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { if (root.has-video) { root.remove-video(); } else { root.import-video(); } }
                    }
                    MenuItem {
                        title: root.has-image ? Tr.t("Remove Background Image File", "Gỡ ảnh nền") : Tr.t("Import Background Image File", "Nhập ảnh nền");
                        icon: root.has-image ? @image-url("../assets/icons/menu/image-off.svg") : @image-url("../assets/icons/menu/image.svg");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { if (root.has-image) { root.remove-image(); } else { root.import-image(); } }
                    }
                    MenuItem {
                        title: root.has-logo ? Tr.t("Remove Logo Image File", "Gỡ ảnh logo") : Tr.t("Import Logo Image File", "Nhập ảnh logo");
                        icon: root.has-logo ? @image-url("../assets/icons/menu/logo-off.svg") : @image-url("../assets/icons/menu/logo.svg");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { if (root.has-logo) { root.remove-logo(); } else { root.import-logo(); } }
                    }
                    MenuSeparator { }
                    MenuItem {
                        title: Tr.t("Lyrics - Subtitles", "Lời bài hát - Phụ đề");
                        enabled: false;
                    }
                    MenuItem {
                        title: Tr.t("Import .ass", "Nhập .ass");
                        enabled: !root.dialog-open && !root.recording && !root.lines-locked;
                        activated => { root.import-lyrics("ass"); }
                    }
                    MenuItem {
                        title: Tr.t("Import .srt", "Nhập .srt");
                        enabled: !root.dialog-open && !root.recording && !root.lines-locked;
                        activated => { root.import-lyrics("srt"); }
                    }
                    MenuItem {
                        title: Tr.t("Import .lrc", "Nhập .lrc");
                        enabled: !root.dialog-open && !root.recording && !root.lines-locked;
                        activated => { root.import-lyrics("lrc"); }
                    }
                }
                Menu {
                    title: Tr.t("Export", "Xuất");
                    MenuItem {
                        title: Tr.t("Export Video Overlay", "Xuất video lớp phủ");
                        enabled: !root.has-video && !root.dialog-open && !root.recording;
                        activated => { ExportState.request(false); }
                    }
                    MenuItem {
                        title: Tr.t("Export Video", "Xuất video");
                        enabled: root.has-video && !root.dialog-open && !root.recording;
                        activated => { ExportState.request(true); }
                    }
                    MenuSeparator { }
                    MenuItem {
                        title: Tr.t("Export .ass", "Xuất .ass");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { ExportState.request-subtitle("ass"); }
                    }
                    MenuItem {
                        title: Tr.t("Export .srt", "Xuất .srt");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { ExportState.request-subtitle("srt"); }
                    }
                    MenuItem {
                        title: Tr.t("Export .lrc", "Xuất .lrc");
                        enabled: !root.dialog-open && !root.recording;
                        activated => { ExportState.request-subtitle("lrc"); }
                    }
                }
            }
            Menu {
                title: Tr.t("Edit", "Chỉnh sửa");
                MenuItem {
                    title: Tr.t("Undo", "Hoàn tác");
                    shortcut: @keys(Control + Z);
                    enabled: root.can-undo && !root.dialog-open && !root.recording;
                    activated => { root.do-undo(); }
                }
                MenuItem {
                    title: Tr.t("Redo", "Làm lại");
                    shortcut: @keys(Control + Y);
                    enabled: root.can-redo && !root.dialog-open && !root.recording;
                    activated => { root.do-redo(); }
                }
                MenuSeparator { }
                MenuItem {
                    title: Tr.t("Preferences", "Tùy chọn");
                    enabled: !root.dialog-open && !root.recording;
                    activated => {
                        root.draft-key = root.record-button-key;
                        root.draft-pause = root.pause-video-recording;
                        root.draft-flash = root.flash-record-button;
                        root.draft-decoder = root.video-decoder == "cuda" ? 1 : root.video-decoder == "vaapi" ? 2 : 0;
                        root.draft-update = root.auto-check-updates;
                        root.draft-theme = root.theme;
                        root.draft-language = root.language;
                        root.key-waiting = false;
                        root.prefs-dialog-open = true;
                    }
                }
            }
            Menu {
                title: Tr.t("About", "Giới thiệu");
                MenuItem {
                    title: Tr.t("Check for updates", "Kiểm tra cập nhật");
                    enabled: !root.dialog-open && !root.recording;
                    activated => {
                        root.update-message = Tr.t("Checking for updates...", "Đang kiểm tra cập nhật...");
                        root.update-url = "";
                        root.update-dialog-open = true;
                        root.check-updates();
                    }
                }
                MenuItem {
                    title: Tr.t("About FastKaraMaker", "Về FastKaraMaker");
                    enabled: !root.dialog-open && !root.recording;
                    activated => { root.about-dialog-open = true; }
                }
            }
        }

        // Nhịp khung hình: chỉ chạy khi đang phát hoặc đang kéo playhead
        callback frame();
        property <duration> tick: root.playing || timeline.pressed ? animation-tick() : 0ms;
        changed tick => { root.frame(); }

        // Độ rộng các cột của danh sách lyrics (giống bản Python)
        property <length> signal-col: 70px;
        property <length> char-col: 80px;

        // Danh sách lyrics: dữ liệu do Rust cung cấp
        in-out property <[LyricRow]> lyrics;

        // Báo cho Rust: bấm vào dòng số mấy, có giữ Ctrl không, có giữ Shift không
        callback row-clicked(int, bool, bool);

        // Giữ chuột 0,5 giây trên 1 dòng: tua tới chỗ bắt đầu của dòng đó (gửi số id của dòng)
        callback row-held(int);

        // Hộp thoại Add lyrics: đang mở hay đóng
        in-out property <bool> add-dialog-open: false;

        // Báo cho Rust: người dùng bấm OK với đoạn lyrics này
        callback add-lyrics(string);

        // Hộp thoại Auto-generate lyrics
        in-out property <bool> generate-dialog-open: false;
        in-out property <int> gen-language: 0; // 0 = Tiếng Việt
        in-out property <int> gen-model: 0;    // 0 = model được khuyên dùng
        in-out property <string> gen-model-status; // "Downloaded (1.1 GB)"...
        callback check-model(); // nhờ Rust xem model đang chọn đã có trên máy chưa
        in-out property <bool> gen-downloaded;
        in-out property <bool> gen-downloading;
        in-out property <float> gen-progress; // 0 đến 1
        callback download-model();
        callback cancel-job(); // dừng tải hoặc dừng nhận lời
        in-out property <bool> gen-generating;
        callback generate-lyrics();
        callback load-generated(string); // JSON do AI tạo
        property <[string]> gen-languages: ["Tiếng Việt", "English", "中文", "日本語", "한국어", "ไทย", "Français", "Español"];
        // Danh sách model đổi theo ngôn ngữ, model khuyên dùng luôn đứng đầu
        property <[string]> gen-models: root.gen-language == 0
            ? ["VietLyrics large-v2", "Whisper large-v3-turbo"]
            : ["Whisper large-v3-turbo", "Whisper large-v3"];

        // Bấm chuột phải vào dòng số mấy (để chọn dòng đó nếu nó chưa được chọn)
        callback row-right-clicked(int);
        callback set-character(string);
        callback toggle-indicator();
        callback toggle-signal();

        // Xóa dòng: yêu cầu xóa (Rust kiểm tra rồi mở hộp thoại) và xác nhận xóa
        callback request-delete();
        callback confirm-delete();
        in-out property <bool> delete-dialog-open: false;
        in-out property <string> delete-message;

        // Sửa lời: yêu cầu sửa (Rust mở hộp thoại kèm lời gốc) và xác nhận sửa
        callback request-edit();
        callback confirm-edit(string);
        in-out property <bool> edit-dialog-open: false;
        in-out property <string> edit-text;

        // Đang ở chế độ record hay không
        in-out property <bool> recording;

        // Bật / tắt record
        callback record-started(bool); // true = Word by word
        in-out property <bool> record-dialog-open: false;
        in-out property <int> follow-row: -1; // dòng mà khung Lyrics cần cuộn tới
        callback record-key(bool) -> bool; // true = nhấn Space, false = nhả. Trả về true khi xong 1 dòng
        changed recording => { if (!root.recording) { root.commit(""); } }
        public function toggle-record() {
            if (root.recording) {
                root.recording = false;
                if (root.playing) {
                    root.toggle-play();
                }
            } else if root.has-music && !root.lines-locked {
                root.record-dialog-open = true; // hỏi kiểu record trước
            }
        }
        // Đã chọn kiểu record: bắt đầu
        function start-record(by-word: bool) {
            root.record-dialog-open = false;
            if (!root.playing) {
                root.toggle-play();
            }
            root.recording = root.playing;
            keys.focus(); // để chắc chắn phím Space tới đúng chỗ
            if (root.recording) {
                root.record-started(by-word);
            }
        }
        changed record-dialog-open => { if (!root.record-dialog-open) { keys.focus(); } }

        // Đóng hộp thoại thì trả bàn phím về cho "keys"
        changed add-dialog-open => { if (!root.add-dialog-open) { keys.focus(); } }
        changed edit-dialog-open => { if (!root.edit-dialog-open) { keys.focus(); } }
        changed delete-dialog-open => { if (!root.delete-dialog-open) { keys.focus(); } }

        // Hết nhạc thì tự thoát record
        changed playing => {
            if (!root.playing) {
                root.recording = false;
            }
        }

        // Cho bộ bắt phím giữ focus ngay khi mở app
        forward-focus: keys;

        // Bọc toàn bộ giao diện để bắt phím Space ở mọi nơi
        keys := FocusScope {
            capture-key-pressed(event) => {
                // Hộp Preferences đang chờ phím mới: bỏ qua Shift/Ctrl/Alt, Esc là hủy
                if (root.key-waiting) {
                    if (event.text == Key.Shift || event.text == Key.Control || event.text == Key.Alt || event.text == Key.Meta) {
                        return accept;
                    }
                    if (event.text != Key.Escape) {
                        root.draft-key = event.text;
                    }
                    root.key-waiting = false;
                    return accept;
                }
                if (event.modifiers.control && event.modifiers.shift && (event.text == "z" || event.text == "Z") && !root.dialog-open && !root.recording) {
                    root.do-redo();
                    return accept;
                }
                if (event.text == root.record-button-key && !root.dialog-open) {
                    if (root.recording) {
                        root.record-key(true);
                    } else if (root.has-music) {
                        root.toggle-play();
                    }
                    return accept;
                }
                if ((event.text == Key.Home || event.text == Key.End) && !root.recording && !root.dialog-open) {
                    root.jump(event.text == Key.End);
                    return accept;
                }
                if ((event.text == "r" || event.text == "R") && !root.dialog-open) {
                    root.toggle-record();
                    return accept;
                }
                return reject;
            }

            capture-key-released(event) => {
                if (event.text == root.record-button-key && root.recording) {
                    if (root.record-key(false)) {
                        root.commit("");
                    }
                    return accept;
                }
                return reject;
            }

        VerticalLayout {
            spacing: 0px;

            // Hàng trên: Lyrics | Video preview | Settings
            HorizontalLayout {
                vertical-stretch: 1;
                spacing: 0px;

                // ===== Vùng Lyrics =====
                Rectangle {
                    width: root.lyrics-width;
                    background: Theme.background;

                    // Hộp bo tròn chứa danh sách: kéo dài hết ô, có nút Add thì ngắn lại để chừa chỗ
                    Rectangle {
                        x: 6px;
                        y: 6px;
                        width: parent.width - 12px;
                        height: parent.height - 12px - (root.lyrics.length == 0 ? add-buttons.height + 16px : 0px);
                        background: Theme.box;
                        border-width: 1px;
                        border-color: Palette.border;
                        border-radius: 8px;
                        clip: true;

                        VerticalLayout {
                            spacing: 0px;

                            // 2 tab: Line 1 + 2 và Line 3 + 4
                            HorizontalLayout {
                                padding: 4px;
                                spacing: 4px;
                                for name[i] in [Tr.t("Line 1 + 2", "Dòng 1 + 2"), Tr.t("Line 3 + 4", "Dòng 3 + 4")]: Button {
                                    horizontal-stretch: 1;
                                    text: name;
                                    primary: root.lyrics-pair == i;
                                    enabled: !root.recording;
                                    clicked => { root.pick-pair(i); }
                                }
                            }
                            if root.lyrics-pair == 1: VerticalLayout {
                                padding-left: 8px;
                                padding-right: 8px;
                                padding-bottom: 4px;
                                spacing: 4px;
                                CheckBox {
                                    // Undo / Redo đổi giá trị thì ô tick đổi theo
                                    property <bool> target: root.pair2-enabled;
                                    changed target => { self.checked = self.target; }
                                    checked: root.pair2-enabled;
                                    enabled: !root.recording;
                                    text: Tr.t("Enable Line 3 + 4", "Bật dòng 3 + 4");
                                    toggled => { root.set-pair2(self.checked); root.commit(""); }
                                }
                                Button {
                                    text: Tr.t("Use same timing with Line 1 + 2", "Dùng timing giống Dòng 1 + 2");
                                    enabled: root.pair2-enabled && !root.recording;
                                    clicked => { root.copy-timing(); root.commit(""); }
                                }
                            }
                            Rectangle { height: 1px; background: Palette.border; }

                            // Hàng tiêu đề
                            Rectangle {
                                height: 28px;
                                HorizontalLayout {
                                    spacing: 0px;
                                    Text {
                                        width: root.signal-col;
                                        text: Tr.t("Signal", "Tín hiệu");
                                        font-weight: 700;
                                        color: Palette.foreground;
                                        horizontal-alignment: center;
                                        vertical-alignment: center;
                                    }
                                    Rectangle { width: 1px; background: Palette.border; }
                                    Text {
                                        width: root.char-col;
                                        text: Tr.t("Character", "Nhân vật");
                                        font-weight: 700;
                                        color: Palette.foreground;
                                        horizontal-alignment: center;
                                        vertical-alignment: center;
                                    }
                                    Rectangle { width: 1px; background: Palette.border; }
                                    Text {
                                        text: Tr.t("Lyrics", "Lời");
                                        font-weight: 700;
                                        color: Palette.foreground;
                                        horizontal-alignment: center;
                                        vertical-alignment: center;
                                    }
                                }
                            }

                            // Đường kẻ dưới tiêu đề
                            Rectangle { height: 1px; background: Palette.border; }

                            // Danh sách các dòng (bọc trong FocusScope để nhận phím)
                            list-scope := FocusScope {
                                key-pressed(event) => {
                                    if (event.text == Key.F2) {
                                        root.request-edit();
                                        return accept;
                                    }
                                    if (event.text == Key.Delete) {
                                        root.request-delete();
                                        return accept;
                                    }
                                    return reject;
                                }

                                ListView {
                                    property <int> follow: root.follow-row;
                                    changed follow => {
                                        // Mỗi dòng cao 28px. Chỉ cuộn khi dòng đó đang bị khuất
                                        if (self.follow >= 0 && (self.follow * 28px + self.content-y < 0px || (self.follow + 1) * 28px + self.content-y > self.visible-height)) {
                                            self.content-y = -max(0px, min(self.follow * 28px - self.visible-height / 3, self.content-height - self.visible-height));
                                        }
                                    }
                                    for item[i] in root.lyrics : Rectangle {
                                        height: 28px;
                                        background: item.selected ? #87ceeb : transparent;

                                        HorizontalLayout {
                                            spacing: 0px;

                                            // Cột Signal: đồng hồ = countdown, hình người = character indicator
                                            // Có cả hai thì đồng hồ nằm bên trái, hình người bên phải
                                            Rectangle {
                                                width: root.signal-col;
                                                Image {
                                                    visible: item.has-signal;
                                                    source: @image-url("../assets/icons/countdown_indicator.svg");
                                                    // colorize: đổi màu icon theo màu chữ, nên sáng/tối đều đúng
                                                    colorize: item.selected ? #102a3a : Palette.foreground;
                                                    width: 16px;
                                                    height: 16px;
                                                    x: (item.has-indicator ? 14px : parent.width / 2) - self.width / 2;
                                                    y: (parent.height - self.height) / 2;
                                                }
                                                Image {
                                                    visible: item.has-indicator;
                                                    source: @image-url("../assets/icons/character_indicator.svg");
                                                    colorize: item.selected ? #102a3a : Palette.foreground;
                                                    width: 16px;
                                                    height: 16px;
                                                    x: (item.has-signal ? 36px : parent.width / 2) - self.width / 2;
                                                    y: (parent.height - self.height) / 2;
                                                }
                                            }
                                            Rectangle { width: 1px; background: Palette.border; }

                                            // Cột Character
                                            Rectangle {
                                                width: root.char-col;
                                                Text {
                                                    x: 6px;
                                                    width: parent.width - 12px;
                                                    text: item.character;
                                                    color: item.selected ? #102a3a : Palette.foreground;
                                                    overflow: elide;
                                                    horizontal-alignment: center;
                                                    vertical-alignment: center;
                                                }
                                            }
                                            Rectangle { width: 1px; background: Palette.border; }

                                            // Cột Lyrics: lấy phần còn lại
                                            Rectangle {
                                                horizontal-stretch: 1;
                                                Text {
                                                    x: 6px;
                                                    width: parent.width - 6px;
                                                    text: item.line;
                                                    color: item.selected ? #102a3a : Palette.foreground;
                                                    overflow: elide;
                                                    vertical-alignment: center;
                                                }
                                            }
                                        }

                                        // Menu chuột phải của dòng này: không có kích thước, đặt ở góc trên-trái
                                        // của dòng, chỉ để gọi show() đúng chỗ con trỏ
                                        row-menu := ContextMenuArea {
                                            x: 0px;
                                            y: 0px;
                                            width: 0px;
                                            height: 0px;
                                            Menu {
                                                MenuItem {
                                                    title: Tr.t("Edit", "Chỉnh sửa");
                                                    activated => {
                                                        root.request-edit();
                                                    }
                                                }
                                                Menu {
                                                    title: Tr.t("Set character", "Chọn nhân vật");
                                                    MenuItem {
                                                        title: Tr.t("No character", "Không có nhân vật");
                                                        activated => { root.set-character(""); root.commit(""); }
                                                    }
                                                    MenuSeparator { }
                                                    for name in root.characters: MenuItem {
                                                        title: name;
                                                        activated => { root.set-character(name); root.commit(""); }
                                                    }
                                                }
                                                MenuItem {
                                                    title: item.has-indicator ? Tr.t("Remove character indicator", "Bỏ chỉ báo nhân vật") : Tr.t("Set character indicator", "Thêm chỉ báo nhân vật");
                                                    activated => { root.toggle-indicator(); root.commit(""); }
                                                }
                                                MenuItem {
                                                    title: item.has-signal ? Tr.t("Remove countdown indicator", "Bỏ chỉ báo đếm ngược") : Tr.t("Set countdown indicator", "Thêm chỉ báo đếm ngược");
                                                    activated => { root.toggle-signal(); root.commit(""); }
                                                }
                                                MenuItem {
                                                    title: Tr.t("Delete", "Xóa");
                                                    activated => {
                                                        root.request-delete();
                                                    }
                                                }
                                            }
                                        }

                                        // Vùng bắt chuột phủ cả dòng: bấm vào thì chọn dòng này
                                        row-touch := TouchArea {
                                            // Đang đếm giờ giữ chuột hay không
                                            property <bool> holding: false;

                                            // Chuột di quá 8px khi đang giữ (kéo danh sách) thì hủy
                                            moved => {
                                                if (abs((self.mouse-x - self.pressed-x) / 1px) > 8 || abs((self.mouse-y - self.pressed-y) / 1px) > 8) {
                                                    self.holding = false;
                                                }
                                            }

                                            double-clicked => {
                                                root.request-edit();
                                            }

                                            pointer-event(event) => {
                                                if (event.kind == PointerEventKind.down) {
                                                    list-scope.focus();
                                                    if (event.button == PointerEventButton.left) {
                                                        root.row-clicked(i, event.modifiers.control, event.modifiers.shift);
                                                        // Bắt đầu đếm, trừ khi giữ Ctrl / Shift hoặc đang record
                                                        self.holding = !event.modifiers.control && !event.modifiers.shift && !root.recording;
                                                    } else if (event.button == PointerEventButton.right) {
                                                        root.row-right-clicked(i);
                                                        row-menu.show({ x: self.mouse-x, y: self.mouse-y });
                                                    }
                                                } else if (event.kind == PointerEventKind.up || event.kind == PointerEventKind.cancel) {
                                                    // Thả chuột sớm: thôi đếm
                                                    self.holding = false;
                                                }
                                            }
                                        }

                                        // Đồng hồ 0,5 giây, chỉ chạy khi holding = true
                                        Timer {
                                            interval: 500ms;
                                            running: row-touch.holding;
                                            triggered => {
                                                row-touch.holding = false; // chỉ tua 1 lần
                                                root.row-held(item.id);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Hai nút Add lyrics và Auto-generate: chỉ hiện khi danh sách đang trống
                    add-buttons := HorizontalLayout {
                        visible: root.lyrics.length == 0;
                        spacing: 8px;
                        x: (parent.width - self.width) / 2;
                        y: parent.height - self.height - 16px;
                        width: self.preferred-width;
                        height: self.preferred-height;

                        Button {
                            text: Tr.t("(+) Add lyrics", "(+) Thêm lời");
                            enabled: !root.lines-locked;
                            clicked => {
                                root.add-dialog-open = true;
                            }
                        }

                        Button {
                            text: Tr.t("Auto-generate", "Tự tạo lời");
                            enabled: !root.lines-locked;
                            clicked => {
                                root.check-model();
                                root.generate-dialog-open = true;
                            }
                        }
                    }
                }

                // Đường chia giữa Lyrics và Video preview
                Rectangle {
                    width: 8px;
                    background: lyrics-touch.has-hover || lyrics-touch.pressed ? #87ceeb : Palette.border;

                    lyrics-touch := TouchArea {
                        mouse-cursor: MouseCursor.col-resize;
                        moved => {
                            if (self.pressed) {
                                root.lyrics-width = clamp(
                                    root.lyrics-width + (self.mouse-x - self.pressed-x),
                                    250px,
                                    root.width - root.settings-width - 400px
                                );
                            }
                        }
                    }
                }

                // Vùng Video preview: chỉ là cái khung, cùng màu với các vùng khác
                Rectangle {
                    horizontal-stretch: 1;
                    background: Theme.background;

                    // Chừa lề quanh hộp video
                    property <length> margin: 12px;
                    // Chỗ chừa phía dưới cho hàng nút Play / Record và seek bar
                    property <length> controls: 85px;
                    // Hệ số thu phóng để hộp video vừa khít trong khung, giữ đúng tỉ lệ
                    property <float> fit-scale: max(0, min(
                        (self.width - 2 * self.margin) / (root.video-res-width * 1px),
                        (self.height - 2 * self.margin - self.controls) / (root.video-res-height * 1px)
                    ));

                    // Hộp video thật: nền caro (transparent), tỉ lệ theo resolution
                    video-box := Rectangle {
                        width: root.video-res-width * 1px * parent.fit-scale;
                        height: root.video-res-height * 1px * parent.fit-scale;
                        x: (parent.width - self.width) / 2;
                        y: (parent.height - parent.controls - self.height) / 2;
                        clip: true;

                        // Lặp lại ảnh caro cho kín hộp, ô không to nhỏ theo cửa sổ
                        Image {
                            width: parent.width;
                            height: parent.height;
                            source: root.checker;
                            horizontal-tiling: repeat;
                            vertical-tiling: repeat;
                            horizontal-alignment: left;
                            vertical-alignment: top;
                            image-rendering: pixelated;
                        }
                        Rectangle { background: root.preview-bg; }
                        // Thứ tự lớp giống bản Python: nền preview -> video -> ảnh nền -> logo -> Key Color -> chữ
                        LayerImage {
                            box-width: parent.width;
                            box-height: parent.height;
                            unit: video-box.width / root.video-res-width;
                            layer: root.layers[0];
                            source: root.video-frame;
                            visible: root.has-video;
                        }
                        LayerImage {
                            box-width: parent.width;
                            box-height: parent.height;
                            unit: video-box.width / root.video-res-width;
                            layer: root.layers[1];
                            source: root.still-image;
                            visible: root.has-image;
                        }
                        LayerImage {
                            box-width: parent.width;
                            box-height: parent.height;
                            unit: video-box.width / root.video-res-width;
                            layer: root.layers[2];
                            source: root.logo-image;
                            visible: root.has-logo;
                        }
                        // Key Color: che hết video, ảnh nền và logo, chỉ chữ nằm trên nó
                        Rectangle { background: root.preview-key; }
                        // Lớp chữ: Rust vẽ sẵn ảnh, ở đây chỉ đặt chỗ, cắt và làm mờ
                        for line in root.line-views: Rectangle {
                            property <length> px: video-box.width / root.video-res-width;
                            x: 0;
                            y: 0;
                            width: video-box.width;
                            height: video-box.height;
                            opacity: line.alpha;

                            Image {
                                x: line.x * parent.px;
                                y: line.y * parent.px;
                                width: line.width * parent.px;
                                height: line.height * parent.px;
                                source: line.unsung;
                            }
                            // Khung cắt: rộng dần theo lời hát
                            Rectangle {
                                x: (line.x + line.clip-x) * parent.px;
                                y: line.y * parent.px;
                                width: line.clip-width * parent.px;
                                height: line.height * parent.px;
                                clip: true;
                                Image {
                                    x: -line.clip-x * video-box.width / root.video-res-width;
                                    y: 0;
                                    width: line.width * video-box.width / root.video-res-width;
                                    height: parent.height;
                                    source: line.sung;
                                }
                            }
                        }
                        // Character indicator và chấm countdown: vẽ sau chữ nên nằm phía trên
                        for mark in root.mark-views: Image {
                            x: mark.x * video-box.width / root.video-res-width;
                            y: mark.y * video-box.width / root.video-res-width;
                            width: mark.width * video-box.width / root.video-res-width;
                            height: mark.height * video-box.width / root.video-res-width;
                            source: mark.source;
                            image-fit: contain;
                            opacity: mark.alpha;
                        }
                    }

                    // Nút phát / tạm dừng (mờ đi khi chưa có nhạc)
                    Rectangle {
                        width: 36px;
                        height: 36px;
                        x: (parent.width - self.width) / 2;
                        y: parent.height - self.height - 47px;
                        border-radius: 18px;
                        border-width: 1px;
                        border-color: Palette.border;
                        background: play-touch.has-hover ? Theme.box : transparent;
                        opacity: root.has-music ? 1 : 0.4;

                        play-touch := TouchArea {
                            enabled: root.has-music;
                            clicked => { root.toggle-play(); }
                        }
                        Path {
                            width: 14px;
                            height: 14px;
                            x: (parent.width - self.width) / 2;
                            y: (parent.height - self.height) / 2;
                            viewbox-width: 14;
                            viewbox-height: 14;
                            fill: Palette.foreground;
                            commands: root.playing ? "M 2 1 H 5 V 13 H 2 Z M 9 1 H 12 V 13 H 9 Z" : "M 3 1 L 13 7 L 3 13 Z";
                        }
                    }

                    // Nút Record, góc trái dưới của khung Video Preview
                    Rectangle {
                        width: rec-text.preferred-width + 46px;
                        height: 36px;
                        x: 6px;
                        y: parent.height - self.height - 47px;
                        border-radius: 18px;
                        border-width: 1px;
                        border-color: Palette.border;
                        background: rec-touch.has-hover ? Theme.box : transparent;
                        opacity: root.has-music ? 1 : 0.4;

                        rec-touch := TouchArea {
                            enabled: root.has-music;
                            clicked => { root.toggle-record(); }
                        }
                        // Chấm đỏ, nhấp nháy khi đang record
                        Rectangle {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            width: 14px;
                            height: 14px;
                            border-radius: 7px;
                            background: #ff0000;
                            opacity: root.recording && root.flash-record-button && Math.mod(animation-tick(), 1s) > 500ms ? 0 : 1;
                        }
                        rec-text := Text {
                            x: 32px;
                            height: parent.height;
                            vertical-alignment: center;
                            color: Palette.foreground;
                            text: root.recording ? Tr.t("Recording", "Đang ghi") : Tr.t("Record", "Ghi");
                        }
                    }

                    // Hàng seek bar: giờ hiện tại | thanh tua | tổng thời gian
                    Text {
                        x: 12px;
                        y: parent.height - 32px;
                        width: 64px;
                        height: 24px;
                        text: root.position-text;
                        color: Palette.foreground;
                        vertical-alignment: center;
                        opacity: root.has-music ? 1 : 0.4;
                    }
                    SeekBar {
                        x: 80px;
                        y: parent.height - 32px;
                        width: max(0px, parent.width - 160px);
                        height: 24px;
                        position: root.position;
                        total: root.music-seconds;
                        active: root.has-music && !root.recording;
                        opacity: root.has-music ? 1 : 0.4;
                        seek(t) => { root.seek-to(t); }
                        released => { root.drag-ended(); }
                    }
                    Text {
                        x: parent.width - 76px;
                        y: parent.height - 32px;
                        width: 64px;
                        height: 24px;
                        text: root.duration-text;
                        color: Palette.foreground;
                        horizontal-alignment: right;
                        vertical-alignment: center;
                        opacity: root.has-music ? 1 : 0.4;
                    }
                }

                // Đường chia giữa Video preview và Settings
                Rectangle {
                    width: 8px;
                    background: settings-touch.has-hover || settings-touch.pressed ? #87ceeb : Palette.border;

                    settings-touch := TouchArea {
                        mouse-cursor: MouseCursor.col-resize;
                        moved => {
                            if (self.pressed) {
                                root.settings-width = clamp(
                                    root.settings-width - (self.mouse-x - self.pressed-x),
                                    300px,
                                    root.width - root.lyrics-width - 400px
                                );
                            }
                        }
                    }
                }

                Rectangle {
                    width: root.settings-width;
                    background: Theme.background;
                    SettingsPanel {
                        items: root.settings-items;
                        characters: root.characters;
                        current-character: root.current-character;
                        tab: root.settings-tab;
                        pair: root.lyrics-pair;
                        recording: root.recording;
                        pair-picked(p) => { root.pick-pair(p); }
                        has-video: root.has-video;
                        has-image: root.has-image;
                        has-logo: root.has-logo;
                        changed(i, v) => { root.setting-changed(i, v); root.commit("setting " + root.lyrics-pair + " " + root.settings-tab + " " + i); }
                        pressed(i) => { root.setting-pressed(i); }
                        tab-picked(t) => { root.tab-picked(t); }
                        character-picked(i) => { root.character-picked(i); root.commit(""); }
                        character-action(a) => { root.character-action(a); }
                    }
                }
            }

            // Đường chia giữa hàng trên và Timeline (kéo lên xuống)
            Rectangle {
                height: 8px;
                background: timeline-touch.has-hover || timeline-touch.pressed ? #87ceeb : Palette.border;

                timeline-touch := TouchArea {
                    mouse-cursor: MouseCursor.row-resize;
                    moved => {
                        if (self.pressed) {
                            root.timeline-height = clamp(
                                root.timeline-height - (self.mouse-y - self.pressed-y),
                                120px,
                                root.height - 300px
                            );
                        }
                    }
                }
            }

            // Hàng dưới: Timeline
            timeline := Timeline {
                height: root.timeline-height;
                background: Theme.background;
                blocks: root.blocks;
                ticks: root.ticks;
                waveform: root.waveform;
                view-start: root.view-start;
                wave-start: root.wave-start;
                pps: root.pps;
                position: root.position;
                recording: root.recording;
                pair: root.lyrics-pair;
                edited => { root.commit(""); } // kéo mép block / xóa block xong thì ghi 1 bước
            }
        }

        // ===== Hộp thoại Add lyrics =====
        ModalDialog {
            open: root.add-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 520px;
            dialog-height: 360px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Add lyrics", "Thêm lời");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }

                Text {
                    text: Tr.t("Enter the song lyrics here. Each line will be separated.\nUse '/' to separate the syllables of a word.", "Nhập lời bài hát ở đây. Mỗi dòng sẽ được tách riêng.\nDùng '/' để tách các âm tiết của một từ.");
                    color: Palette.foreground;
                    wrap: word-wrap;
                }

                editor := TextEdit {
                    vertical-stretch: 1;
                }

                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;

                    Button {
                        text: Tr.t("Cancel", "Hủy");
                        clicked => {
                            editor.text = "";
                            root.add-dialog-open = false;
                        }
                    }

                    Button {
                        text: "OK";
                        primary: true;
                        clicked => {
                            root.add-lyrics(editor.text); root.lyrics-changed(); root.commit("");
                            editor.text = "";
                            root.add-dialog-open = false;
                        }
                    }
                }
            }
        }

        // ===== Hộp thoại Auto-generate lyrics =====
        ModalDialog {
            open: root.generate-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 460px;
            dialog-height: 330px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Auto-generate lyrics", "Tự tạo lời");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }

                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Target language:", "Ngôn ngữ bài hát:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    ComboBox {
                        width: 230px;
                        model: root.gen-languages;
                        current-index <=> root.gen-language;
                        enabled: !root.gen-downloading && !root.gen-generating;
                        // Đổi ngôn ngữ thì quay về model khuyên dùng
                        selected => { root.gen-model = 0; root.check-model(); }
                    }
                }

                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: "Model:";
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    ComboBox {
                        width: 230px;
                        model: root.gen-models;
                        current-index <=> root.gen-model;
                        enabled: !root.gen-downloading && !root.gen-generating;
                        selected => { root.check-model(); }
                    }
                }

                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: root.gen-model-status;
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                        wrap: word-wrap;
                    }
                    // Chưa có model thì hiện Download, đang tải thì đổi thành nút hủy
                    if !root.gen-downloaded && !root.gen-downloading && !root.gen-generating : Button {
                        text: Tr.t("Download", "Tải về");
                        clicked => { root.download-model(); }
                    }
                    if root.gen-downloading || root.gen-generating : Button {
                        text: Tr.t("Stop", "Dừng");
                        clicked => { root.cancel-job(); }
                    }
                }

                if root.gen-downloading || root.gen-generating : ProgressIndicator {
                    progress: root.gen-progress;
                }

                Text {
                    text: Tr.t("Recommended model for ", "Model khuyên dùng cho ")
                        + root.gen-languages[root.gen-language] + ": " + root.gen-models[0];
                    color: Palette.foreground;
                    wrap: word-wrap;
                }

                // Đẩy hàng nút xuống đáy hộp thoại
                Rectangle { vertical-stretch: 1; }

                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;

                    Button {
                        text: Tr.t("Cancel", "Hủy");
                        clicked => {
                            root.cancel-job();
                            root.generate-dialog-open = false;
                        }
                    }

                    Button {
                        text: Tr.t("Generate", "Tạo lời");
                        primary: true;
                        enabled: root.gen-downloaded && !root.gen-downloading && !root.gen-generating;
                        clicked => { root.generate-lyrics(); }
                    }
                }
            }
        }

        // ===== Hộp thoại sửa lời =====
        ModalDialog {
            open: root.edit-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 520px;
            dialog-height: 360px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Edit lyrics", "Sửa lời");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }

                Text {
                    text: Tr.t("Edit the song lyrics here. Each line will be separated.\nUse '/' to separate the syllables of a word.", "Sửa lời bài hát ở đây. Mỗi dòng sẽ được tách riêng.\nDùng '/' để tách các âm tiết của một từ.");
                    color: Palette.foreground;
                    wrap: word-wrap;
                }

                TextEdit {
                    vertical-stretch: 1;
                    text <=> root.edit-text;
                }

                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;

                    Button {
                        text: Tr.t("Cancel", "Hủy");
                        clicked => {
                            root.edit-dialog-open = false;
                        }
                    }

                    Button {
                        text: "OK";
                        primary: true;
                        clicked => {
                            root.confirm-edit(root.edit-text); root.lyrics-changed(); root.commit("");
                            root.edit-dialog-open = false;
                        }
                    }
                }
            }
        }

        // ===== Hộp thoại xác nhận xóa =====
        ModalDialog {
            open: root.delete-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 400px;
            dialog-height: 170px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Confirm Delete", "Xác nhận xóa");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }

                Text {
                    text: root.delete-message;
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }

                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;

                    Button {
                        text: Tr.t("No", "Không");
                        clicked => {
                            root.delete-dialog-open = false;
                        }
                    }

                    Button {
                        text: Tr.t("Yes", "Có");
                        primary: true;
                        clicked => {
                            root.confirm-delete(); root.lyrics-changed(); root.commit("");
                            root.delete-dialog-open = false;
                        }
                    }
                }
            }
        }
        // Hộp thoại chọn kiểu record
        ModalDialog {
            open: root.record-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 400px;
            dialog-height: 150px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Record mode (Hold ", "Chế độ ghi (Giữ ") + root.key-name(root.record-button-key) + Tr.t(" to time lyrics)", " để canh nhịp lời)");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }

                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;

                    Button {
                        text: Tr.t("Cancel", "Hủy");
                        clicked => { root.record-dialog-open = false; }
                    }
                    Button {
                        text: Tr.t("Line by line", "Từng dòng");
                        primary: true;
                        clicked => { root.start-record(false); }
                    }
                    Button {
                        text: Tr.t("Word by word", "Từng từ");
                        primary: true;
                        clicked => { root.start-record(true); }
                    }
                }
            }
        }
        // ===== Hỏi trước khi New / Close =====
        ModalDialog {
            open: root.confirm-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 400px;
            dialog-height: 170px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: root.confirm-title;
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }
                Text {
                    text: Tr.t("Unsaved changes will be lost. Continue?", "Thay đổi chưa lưu sẽ bị mất. Tiếp tục?");
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;
                    Button {
                        text: Tr.t("No", "Không");
                        clicked => { root.confirm-dialog-open = false; }
                    }
                    Button {
                        text: Tr.t("Yes", "Có");
                        primary: true;
                        clicked => {
                            root.confirm-dialog-open = false;
                            if (root.confirm-open) {
                                root.open-project();
                            } else {
                                root.commit(""); // nhớ đường dẫn file hiện tại
                                root.clear-project();
                                root.commit("");
                            }
                        }
                    }
                }
            }
        }

        // ===== Import video: dùng audio nào? =====
        ModalDialog {
            open: root.audio-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 380px;
            dialog-height: 270px;

            VerticalLayout {
                padding: 16px;
                spacing: 8px;

                Text {
                    text: Tr.t("Import video", "Nhập video");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }
                Text {
                    text: Tr.t("Which audio do you want to use for this project?", "Bạn muốn dùng âm thanh nào cho dự án này?");
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                Button {
                    text: Tr.t("Use current audio track", "Dùng âm thanh hiện tại");
                    enabled: root.has-music; // chưa có nhạc thì không có gì để giữ
                    clicked => { root.audio-dialog-open = false; root.audio-chosen(0); }
                }
                Button {
                    text: Tr.t("Use audio track from video", "Dùng âm thanh từ video");
                    primary: !root.has-music;
                    clicked => { root.audio-dialog-open = false; root.audio-chosen(1); }
                }
                Button {
                    text: Tr.t("Use another audio track file", "Dùng tệp âm thanh khác");
                    clicked => { root.audio-dialog-open = false; root.audio-chosen(2); }
                }
                Button {
                    text: Tr.t("Cancel", "Hủy");
                    clicked => { root.audio-dialog-open = false; root.audio-chosen(-1); }
                }
            }
        }

        // ===== Preferences =====
        ModalDialog {
            open: root.prefs-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 520px;
            dialog-height: 434px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Language:", "Ngôn ngữ:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    LanguageBox { current <=> root.draft-language; }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Theme:", "Giao diện:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    ComboBox {
                        model: [Tr.t("Automatic", "Tự động"), Tr.t("Light", "Sáng"), Tr.t("Dark", "Tối")];
                        current-index <=> root.draft-theme;
                    }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Record lyrics button:", "Phím ghi lời:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    Button {
                        text: root.key-waiting ? Tr.t("Press a key...", "Nhấn một phím...") : root.key-name(root.draft-key);
                        clicked => {
                            root.key-waiting = true;
                            keys.focus();
                        }
                    }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Pause the imported video while recording:", "Tạm dừng video khi đang ghi lời:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    CheckBox { checked <=> root.draft-pause; }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Flashing recording button while recording:", "Cho nút ghi nhấp nháy khi đang ghi lời:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    CheckBox { checked <=> root.draft-flash; }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Video preview decoder:", "Bộ giải mã xem trước video:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    ComboBox {
                        model: [
                            Tr.t("CPU (default, most stable)", "CPU (mặc định, ổn định nhất)"),
                            root.has-nvidia ? "NVIDIA GPU (CUDA)" : Tr.t("NVIDIA GPU (CUDA) - no NVIDIA GPU found", "NVIDIA GPU (CUDA) - không tìm thấy GPU NVIDIA"),
                            "VAAPI (AMD/Intel GPU)"
                        ];
                        current-index <=> root.draft-decoder;
                        selected => {
                            // Không có card NVIDIA thì không cho chọn CUDA
                            if (root.draft-decoder == 1 && !root.has-nvidia) {
                                root.draft-decoder = 0;
                            }
                        }
                    }
                }
                HorizontalLayout {
                    spacing: 8px;
                    Text {
                        text: Tr.t("Automatically check for updates on startup:", "Tự động kiểm tra cập nhật khi khởi động:");
                        color: Palette.foreground;
                        vertical-alignment: center;
                        horizontal-stretch: 1;
                    }
                    CheckBox { checked <=> root.draft-update; }
                }
                Rectangle { vertical-stretch: 1; }
                HorizontalLayout {
                    alignment: end;
                    spacing: 8px;
                    Button {
                        text: Tr.t("Apply", "Áp dụng");
                        primary: true;
                        clicked => {
                            root.record-button-key = root.draft-key;
                            root.pause-video-recording = root.draft-pause;
                            root.flash-record-button = root.draft-flash;
                            root.video-decoder = root.draft-decoder == 1 ? "cuda" : root.draft-decoder == 2 ? "vaapi" : "cpu";
                            root.auto-check-updates = root.draft-update;
                            root.theme = root.draft-theme;
                            root.language = root.draft-language;
                            root.key-waiting = false;
                            root.prefs-dialog-open = false;
                            root.prefs-apply(root.draft-key, root.draft-pause, root.draft-flash, root.video-decoder, root.auto-check-updates, root.theme, root.language);
                        }
                    }
                    Button {
                        text: Tr.t("Cancel", "Hủy");
                        clicked => {
                            root.key-waiting = false;
                            root.prefs-dialog-open = false;
                        }
                    }
                }
            }
        }
        // ===== About =====
        ModalDialog {
            open: root.about-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 460px;
            dialog-height: 640px;

            VerticalLayout {
                padding: 16px;
                spacing: 6px;

                // Phần nội dung cuộn được, nút OK nằm ngoài nên luôn thấy
                about_scroll := ScrollView {
                    vertical-stretch: 1;
                    VerticalLayout {
                        width: about_scroll.visible-width;
                        alignment: start;
                        spacing: 6px;
                        Image {
                            source: @image-url("../assets/about-logo.png");
                            image-fit: contain;
                            height: 96px;
                        }
                        Text {
                            text: "FastKaraMaker";
                            font-size: 24px;
                            font-weight: 700;
                            color: Palette.foreground;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("Version ", "Phiên bản ") + root.app-version;
                            color: Palette.foreground;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("A tool for making karaoke lyrics timing and subtitle files", "Công cụ canh nhịp lời karaoke và tạo tệp phụ đề");
                            color: Palette.foreground;
                            wrap: word-wrap;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("License: GPL-3.0-or-later", "Giấy phép: GPL-3.0-or-later");
                            color: Palette.foreground;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("Author: Trần Thanh Duy", "Tác giả: Trần Thanh Duy");
                            color: Palette.foreground;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("Logo Designer: Nguyễn Tr*** **", "Thiết kế logo: Nguyễn Tr*** **");
                            color: Palette.foreground;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("(He told me not to reveal his full name)", "(Bạn ấy dặn đừng tiết lộ họ tên đầy đủ)");
                            font-size: 12px;
                            font-italic: true;
                            color: Palette.foreground;
                            opacity: 0.7;
                            horizontal-alignment: center;
                        }
                        Rectangle { height: 16px; } // chừa khoảng trống trước phần third party
                        Text {
                            text: Tr.t("Uses FFmpeg (ffmpeg.org), licensed under the GPL", "Dùng FFmpeg (ffmpeg.org), theo giấy phép GPL");
                            color: Palette.foreground;
                            wrap: word-wrap;
                            horizontal-alignment: center;
                        }
                        Text {
                            text: Tr.t("Music note icon by PianistHere, CC BY-SA 4.0, recolored.", "Biểu tượng nốt nhạc của PianistHere, CC BY-SA 4.0, đã đổi màu.");
                            color: Palette.foreground;
                            wrap: word-wrap;
                            horizontal-alignment: center;
                        }
                        HorizontalLayout {
                            alignment: center;
                            spacing: 6px;
                            Button {
                                text: Tr.t("License", "Giấy phép");
                                clicked => { root.open-link("https://creativecommons.org/licenses/by-sa/4.0/"); }
                            }
                            Button {
                                text: Tr.t("Source", "Nguồn");
                                clicked => { root.open-link("https://commons.wikimedia.org/wiki/File:8thNote.svg"); }
                            }
                        }
                        Text {
                            text: Tr.t("Person and Timer icons from Google Material Symbols, Apache License 2.0.", "Biểu tượng Person và Timer từ Google Material Symbols, Apache License 2.0.");
                            color: Palette.foreground;
                            wrap: word-wrap;
                            horizontal-alignment: center;
                        }
                        HorizontalLayout {
                            alignment: center;
                            spacing: 6px;
                            Button {
                                text: Tr.t("License", "Giấy phép");
                                clicked => { root.open-link("https://www.apache.org/licenses/LICENSE-2.0"); }
                            }
                            Button {
                                text: Tr.t("Source", "Nguồn");
                                clicked => { root.open-link("https://fonts.google.com/icons"); }
                            }
                        }
                        Text {
                            text: Tr.t("Video, image and logo icons from Lucide, ISC License. Copyright (c) Lucide Icons and Contributors.", "Biểu tượng Video, Ảnh nền và Logo từ Lucide, giấy phép ISC. Copyright (c) Lucide Icons and Contributors.");
                            color: Palette.foreground;
                            wrap: word-wrap;
                            horizontal-alignment: center;
                        }
                        HorizontalLayout {
                            alignment: center;
                            spacing: 6px;
                            Button {
                                text: Tr.t("License", "Giấy phép");
                                clicked => { root.open-link("https://lucide.dev/license"); }
                            }
                            Button {
                                text: Tr.t("Source", "Nguồn");
                                clicked => { root.open-link("https://lucide.dev"); }
                            }
                        }
                    }
                }
                HorizontalLayout {
                    alignment: end;
                    Button {
                        text: "OK";
                        primary: true;
                        clicked => { root.about-dialog-open = false; }
                    }
                }
            }
        }
        // ===== Check for updates =====
        ModalDialog {
            open: root.update-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 420px;
            dialog-height: 190px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: root.update-message;
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                HorizontalLayout {
                    alignment: end;
                    spacing: 6px;
                    if root.update-url != "": Button {
                        text: Tr.t("Download", "Tải về");
                        clicked => {
                            root.open-link(root.language == 1 ? "https://fastkaramaker.github.io/vi/" : "https://fastkaramaker.github.io/");
                            root.update-dialog-open = false;
                        }
                    }
                    Button {
                        text: "OK";
                        primary: true;
                        clicked => { root.update-dialog-open = false; }
                    }
                }
            }
        }
        // ===== Hỏi có tự kiểm tra bản mới khi mở app không (chỉ hỏi lần đầu) =====
        ModalDialog {
            open: root.update-question-open;
            width: root.width;
            height: root.height;
            dialog-width: 520px;
            dialog-height: 190px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: Tr.t("Check for updates", "Kiểm tra cập nhật");
                    font-size: 16px;
                    font-weight: 700;
                    color: Palette.foreground;
                }
                Text {
                    text: Tr.t("Do you want FastKaraMaker to check for updates on startup?\nYou can change this later in Edit > Preferences.", "Bạn có muốn FastKaraMaker kiểm tra cập nhật khi khởi động không?\nBạn có thể đổi sau trong Chỉnh sửa > Tùy chọn.");
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                HorizontalLayout {
                    alignment: end;
                    spacing: 6px;
                    Button {
                        text: Tr.t("Yes", "Có");
                        primary: true;
                        clicked => {
                            root.update-question-open = false;
                            root.update-question-answered(0);
                        }
                    }
                    Button {
                        text: Tr.t("No", "Không");
                        clicked => {
                            root.update-question-open = false;
                            root.update-question-answered(1);
                        }
                    }
                    Button {
                        text: Tr.t("Ask me later", "Hỏi lại sau");
                        clicked => {
                            root.update-question-open = false;
                            root.update-question-answered(2);
                        }
                    }
                    Button {
                        text: Tr.t("Don't ask again", "Đừng hỏi lại");
                        clicked => {
                            root.update-question-open = false;
                            root.update-question-answered(3);
                        }
                    }
                }
            }
        }
        // ===== Báo lỗi =====
        ModalDialog {
            open: root.error-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 420px;
            dialog-height: 190px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: root.error-message;
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                HorizontalLayout {
                    alignment: end;
                    Button {
                        text: "OK";
                        primary: true;
                        clicked => { root.error-dialog-open = false; }
                    }
                }
            }
        }
        // ===== Chọn màu =====
        ModalDialog {
            open: root.color-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 360px;
            dialog-height: 404px;

            VerticalLayout {
                padding: 16px;
                spacing: 8px;
                picker := ColorPicker {
                    parse(t, old) => { root.parse-color(t, old) }
                    to-hex(c) => { root.color-hex(c) }
                }
                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;
                    Button { text: Tr.t("Cancel", "Hủy"); clicked => { root.color-dialog-open = false; } }
                    Button {
                        text: "OK";
                        primary: true;
                        clicked => {
                            root.pick-r = picker.picked.red;
                            root.pick-g = picker.picked.green;
                            root.pick-b = picker.picked.blue;
                            root.color-picked();
                            root.commit("");
                            root.color-dialog-open = false;
                        }
                    }
                }
            }
        }

        // ===== Chọn font =====
        ModalDialog {
            open: root.font-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 360px;
            dialog-height: 420px;

            VerticalLayout {
                padding: 16px;
                spacing: 8px;
                HorizontalLayout {
                    spacing: 6px;
                    font-box := LineEdit {
                        horizontal-stretch: 1;
                        placeholder-text: Tr.t("Search font...", "Tìm phông chữ...");
                        edited(t) => { root.font-search(t); }
                    }
                    // Nút refresh: quét lại font vừa cài (icon "refresh" của Material Symbols)
                    Rectangle {
                        horizontal-stretch: 0; // nút rộng vừa đủ, phần còn lại nhường cho ô tìm
                        height: 32px;
                        border-width: 1px;
                        border-color: Palette.border;
                        border-radius: 4px;
                        background: refresh-touch.pressed ? Palette.border : refresh-touch.has-hover ? Theme.box : transparent;
                        // Icon và chữ xếp ngang, nằm chung trong 1 khung
                        HorizontalLayout {
                            padding-left: 8px;
                            padding-right: 10px;
                            spacing: 6px;
                            Rectangle {
                                width: 18px;
                                Path {
                                    width: 18px;
                                    height: 18px;
                                    y: (parent.height - self.height) / 2;
                                    viewbox-width: 24;
                                    viewbox-height: 24;
                                    commands: "M17.65 6.35A7.958 7.958 0 0 0 12 4c-4.42 0-7.99 3.58-7.99 8s3.57 8 7.99 8c3.73 0 6.84-2.55 7.73-6h-2.08A5.99 5.99 0 0 1 12 18c-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z";
                                    fill: Palette.foreground;
                                }
                            }
                            Text {
                                text: Tr.t("Refresh", "Làm mới");
                                vertical-alignment: center;
                                color: Palette.foreground;
                            }
                        }
                        refresh-touch := TouchArea {
                            mouse-cursor: MouseCursor.pointer;
                            clicked => {
                                root.refresh-fonts();
                                // Danh sách vừa nạp lại đầy đủ, lọc lại theo chữ đang gõ trong ô tìm
                                root.font-search(font-box.text);
                            }
                        }
                    }
                }
                ListView {
                    vertical-stretch: 1;
                    for name in root.font-list: Rectangle {
                        height: 28px;
                        background: name == root.font-current ? #87ceeb : font-touch.has-hover ? Theme.box : transparent;
                        Text {
                            x: 6px;
                            width: parent.width - 12px;
                            height: parent.height;
                            text: name;
                            color: name == root.font-current ? #102a3a : Palette.foreground;
                            vertical-alignment: center;
                            overflow: elide;
                        }
                        font-touch := TouchArea {
                            clicked => {
                                root.font-picked(name);
                                root.commit("");
                                root.font-dialog-open = false;
                            }
                        }
                    }
                }
                HorizontalLayout {
                    alignment: end;
                    Button { text: Tr.t("Cancel", "Hủy"); clicked => { root.font-dialog-open = false; } }
                }
            }
        }

        // ===== Hỏi trước khi xoá character =====
        ModalDialog {
            open: root.delete-character-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 400px;
            dialog-height: 170px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;
                Text { text: Tr.t("Confirm Delete", "Xác nhận xóa"); font-size: 16px; font-weight: 700; color: Palette.foreground; }
                Text {
                    text: root.delete-character-message;
                    color: Palette.foreground;
                    wrap: word-wrap;
                    vertical-stretch: 1;
                }
                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;
                    Button { text: Tr.t("No", "Không"); clicked => { root.delete-character-dialog-open = false; } }
                    Button {
                        text: Tr.t("Yes", "Có");
                        primary: true;
                        clicked => {
                            root.character-action(3);
                            root.commit("");
                            root.delete-character-dialog-open = false;
                        }
                    }
                }
            }
        }

        // ===== Đổi tên character =====
        ModalDialog {
            open: root.name-dialog-open;
            width: root.width;
            height: root.height;
            dialog-width: 360px;
            dialog-height: 150px;

            VerticalLayout {
                padding: 16px;
                spacing: 12px;
                Text { text: root.adding-character ? Tr.t("New character", "Nhân vật mới") : Tr.t("Rename character", "Đổi tên nhân vật"); font-weight: 700; color: Palette.foreground; }
                name-box := LineEdit { placeholder-text: Tr.t("Character name", "Tên nhân vật"); text <=> root.new-name; }
                HorizontalLayout {
                    spacing: 8px;
                    alignment: end;
                    Button { text: Tr.t("Cancel", "Hủy"); clicked => { root.name-dialog-open = false; } }
                    Button { text: "OK"; primary: true; clicked => { root.rename-character(root.new-name); root.commit(""); root.name-dialog-open = false; } }
                }
            }
        }
        ExportDialogs {
            width: root.width;
            height: root.height;
        }
        } // hết FocusScope "keys"
    }
}

// Tạo một dòng lyrics từ lời gốc (còn dấu "/" tách âm tiết)
fn make_row(raw: &str) -> LyricRow {
    // Mỗi dòng mới lấy một số tăng dần
    static NEXT_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    LyricRow {
        id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        has_signal: false,
        has_indicator: false,
        character: "".into(),
        line: raw.replace("/", "").into(),
        raw: raw.into(),
        selected: false,
    }
}

// Nền caro giống bản Python: ô 16px, hai màu xám. Chỉ cần vẽ 2x2 ô rồi lặp lại
fn checker_image() -> slint::Image {
    const TILE: usize = 16;
    let size = 2 * TILE;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(size as u32, size as u32);
    for (i, pixel) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % size, i / size);
        let gray = if (x / TILE + y / TILE) % 2 == 0 { 130 } else { 95 };
        *pixel = slint::Rgb8Pixel { r: gray, g: gray, b: gray };
    }
    slint::Image::from_rgb8(buf)
}

// Chỉ chọn dòng `index`, bỏ chọn tất cả các dòng khác
fn select_only(rows: &VecModel<LyricRow>, index: i32) {
    for i in 0..rows.row_count() {
        let mut r = rows.row_data(i).unwrap();
        r.selected = i as i32 == index;
        rows.set_row_data(i, r);
    }
}

// Tự kiểm tra bản mới (không hiện gì nếu đang dùng bản mới nhất hoặc không có mạng):
// chỉ khi CÓ bản mới mới bật hộp thoại báo
fn silent_update_check(weak: slint::Weak<MainWindow>) {
    std::thread::spawn(move || {
        if let Ok(Some(release)) = update::check(APP_VERSION) {
            let _ = weak.upgrade_in_event_loop(move |w| {
                w.set_update_message(format!("A new version is available: {}\nYou are using {}.", release.version, APP_VERSION).into());
                w.set_update_url(release.url.into());
                w.set_update_dialog_open(true);
            });
        }
    });
}

// macOS: ffmpeg/ffprobe nằm cạnh file chạy trong .app, nên thêm thư mục đó vào đầu PATH
#[cfg(target_os = "macos")]
fn add_app_dir_to_path() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![dir.to_path_buf()];
    paths.extend(std::env::split_paths(&old));
    if let Ok(new) = std::env::join_paths(paths) {
        // An toàn vì được gọi đầu tiên trong main, chưa có thread nào khác
        unsafe { std::env::set_var("PATH", new) };
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    add_app_dir_to_path();

    // Wayland / X11: tên này trùng tên file .desktop thì thanh tiêu đề mới lấy đúng icon
    // Phải khởi tạo nền tảng (backend) mặc định trước, không thì set_xdg_app_id báo "No default Slint platform"
    if let Err(e) = slint::BackendSelector::new().select() {
        eprintln!("select backend failed: {e}");
    }
    if let Err(e) = slint::set_xdg_app_id("io.github.TranThanhDuy1401.FastKaraMaker") {
        eprintln!("set_xdg_app_id failed: {e}");
    }
    let window = MainWindow::new().unwrap();
    window.set_app_version(APP_VERSION.into());
    preferences::setup(&window);
    window.on_open_link(|url| open_url(&url));
    // Đã bật tự kiểm tra thì kiểm tra ngay. Lần đầu (đang hỏi) thì đợi người dùng trả lời đã
    if window.get_auto_check_updates() && !window.get_update_question_open() {
        silent_update_check(window.as_weak());
    }

    // About > Check for updates: hỏi GitHub ở thread phụ để cửa sổ không bị đứng
    window.on_check_updates({
        let weak = window.as_weak();
        move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = update::check(APP_VERSION);
                let _ = weak.upgrade_in_event_loop(move |w| match result {
                    Ok(Some(release)) => {
                        w.set_update_message(crate::trf!("A new version is available: {}\nYou are using {}.", "Có phiên bản mới: {}\nBạn đang dùng {}.", release.version, APP_VERSION).into());
                        w.set_update_url(release.url.into());
                    }
                    Ok(None) => w.set_update_message(crate::trf!("You are using the latest version ({}).", "Bạn đang dùng phiên bản mới nhất ({}).", APP_VERSION).into()),
                    Err(e) => w.set_update_message(crate::trf!("Cannot check for updates:\n{e}", "Không kiểm tra được cập nhật:\n{e}").into()),
                });
            });
        }
    });
    window.set_checker(checker_image());

    // Danh sách lyrics, ban đầu trống
    let rows = Rc::new(VecModel::<LyricRow>::default());
    window.set_lyrics(ModelRc::from(rows.clone()));

    // Khi người dùng bấm vào một dòng (có thể kèm Ctrl hoặc Shift)
    window.on_row_clicked({
        let rows = rows.clone();
        // Dòng "mốc": nơi bắt đầu khi chọn một đoạn bằng Shift (-1 = chưa có)
        let anchor = Cell::new(-1_i32);

        move |clicked, ctrl, shift| {
            if shift {
                // Shift: chọn cả đoạn từ dòng mốc tới dòng vừa bấm
                if anchor.get() < 0 {
                    anchor.set(clicked);
                }
                let from = anchor.get().min(clicked);
                let to = anchor.get().max(clicked);
                for i in 0..rows.row_count() {
                    let mut r = rows.row_data(i).unwrap();
                    let in_range = (i as i32) >= from && (i as i32) <= to;
                    // Ctrl+Shift: giữ các dòng đã chọn trước đó; chỉ Shift: bỏ chọn dòng ngoài đoạn
                    r.selected = in_range || (ctrl && r.selected);
                    rows.set_row_data(i, r);
                }
            } else if ctrl {
                // Ctrl: bật/tắt riêng dòng vừa bấm, giữ nguyên các dòng khác
                let i = clicked as usize;
                let mut r = rows.row_data(i).unwrap();
                r.selected = !r.selected;
                rows.set_row_data(i, r);
                anchor.set(clicked);
            } else {
                // Bấm thường: chỉ chọn dòng này
                select_only(&rows, clicked);
                anchor.set(clicked);
            }
        }
    });

    // Khi người dùng bấm OK trong hộp thoại Add lyrics
    window.on_add_lyrics({
        let rows = rows.clone();
        move |text| {
            for line in text.lines() {
                if !line.trim().is_empty() {
                    rows.push(make_row(line));
                }
            }
        }
    });

    // Bấm chuột phải vào một dòng: nếu dòng đó chưa được chọn thì chọn riêng nó
    window.on_row_right_clicked({
        let rows = rows.clone();
        move |clicked| {
            let already_selected = rows.row_data(clicked as usize).unwrap().selected;
            if !already_selected {
                select_only(&rows, clicked);
            }
        }
    });

    // Set character: gán cho dòng đầu tiên đang chọn, các dòng sau tự theo
    window.on_set_character({
        let rows = rows.clone();
        move |name| {
            if let Some(i) = (0..rows.row_count()).find(|&i| rows.row_data(i).unwrap().selected) {
                let mut r = rows.row_data(i).unwrap();
                r.character = name;
                rows.set_row_data(i, r);
            }
        }
    });

    // Bật / tắt character indicator: lấy theo dòng đầu tiên đang chọn rồi áp cho tất cả các dòng đang chọn
    window.on_toggle_indicator({
        let rows = rows.clone();
        move || {
            let selected: Vec<usize> = (0..rows.row_count()).filter(|&i| rows.row_data(i).unwrap().selected).collect();
            let Some(&first) = selected.first() else { return };
            let value = !rows.row_data(first).unwrap().has_indicator;
            for i in selected {
                let mut r = rows.row_data(i).unwrap();
                r.has_indicator = value;
                rows.set_row_data(i, r);
            }
        }
    });

    // Bật / tắt countdown cho dòng đầu tiên đang chọn
    window.on_toggle_signal({
        let rows = rows.clone();
        move || {
            if let Some(i) = (0..rows.row_count()).find(|&i| rows.row_data(i).unwrap().selected) {
                let mut r = rows.row_data(i).unwrap();
                r.has_signal = !r.has_signal;
                rows.set_row_data(i, r);
            }
        }
    });

    // Yêu cầu xóa: chỉ mở hộp thoại xác nhận khi có dòng đang được chọn
    window.on_request_delete({
        let rows = rows.clone();
        let weak = window.as_weak();
        move || {
            let count = (0..rows.row_count())
                .filter(|&i| rows.row_data(i).unwrap().selected)
                .count();
            if count > 0 {
                let window = weak.upgrade().unwrap();
                window.set_delete_message(crate::trf!("Delete {} selected lines?", "Xóa {} dòng đã chọn?", count).into());
                window.set_delete_dialog_open(true);
            }
        }
    });

    // Người dùng bấm Yes: xóa các dòng đang được chọn
    window.on_confirm_delete({
        let rows = rows.clone();
        move || {
            // Xóa từ cuối lên đầu để số thứ tự các dòng còn lại không bị lệch
            for i in (0..rows.row_count()).rev() {
                if rows.row_data(i).unwrap().selected {
                    rows.remove(i);
                }
            }
        }
    });

    // Yêu cầu sửa: đưa lời gốc của các dòng đang chọn vào hộp thoại
    window.on_request_edit({
        let rows = rows.clone();
        let weak = window.as_weak();
        move || {
            let raws: Vec<String> = (0..rows.row_count())
                .map(|i| rows.row_data(i).unwrap())
                .filter(|r| r.selected)
                .map(|r| r.raw.to_string())
                .collect();
            if !raws.is_empty() {
                let window = weak.upgrade().unwrap();
                window.set_edit_text(raws.join("\n").into());
                window.set_edit_dialog_open(true);
            }
        }
    });

    // Người dùng bấm OK trong hộp sửa lời: thay các dòng đang chọn bằng lời mới
    window.on_confirm_edit({
        let rows = rows.clone();
        move |text| {
            // Vị trí các dòng đang được chọn
            let selected: Vec<usize> = (0..rows.row_count())
                .filter(|&i| rows.row_data(i).unwrap().selected)
                .collect();
            if selected.is_empty() {
                return;
            }
            let first = selected[0];

            // Các dòng mới (bỏ dòng trống)
            let new_lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();

            // Số dòng không đổi thì giữ nguyên Signal và Character của các dòng cũ
            let keep_meta = new_lines.len() == selected.len();
            let old_meta: Vec<(bool, bool, SharedString, i32)> = selected
                .iter()
                .map(|&i| {
                    let r = rows.row_data(i).unwrap();
                    (r.has_signal, r.has_indicator, r.character, r.id)
                })
                .collect();

            // Xóa các dòng cũ (từ cuối lên đầu)
            for &i in selected.iter().rev() {
                rows.remove(i);
            }

            // Chèn các dòng mới vào đúng chỗ của dòng đầu tiên cũ
            for (n, line) in new_lines.iter().enumerate() {
                let mut r = make_row(line);
                // Sửa lời thì dòng vẫn giữ số cũ, nên khối đã record đi theo
                if n < old_meta.len() {
                    r.id = old_meta[n].3;
                }
                if keep_meta {
                    r.has_signal = old_meta[n].0;
                    r.has_indicator = old_meta[n].1;
                    r.character = old_meta[n].2.clone();
                }
                rows.insert(first + n, r);
            }
        }
    });

    let timeline = timeline::setup(&window, rows.clone(), std::env::args().nth(1));
    let settings = settings::setup(&window, timeline.clone());
    let _preview = preview::setup(&window, rows.clone(), timeline.clone(), settings.clone());
    let media = media::setup(&window, timeline.clone());
    whisper::setup(&window, timeline.clone());
    let doc = project::setup(&window, rows.clone(), timeline.clone(), settings.clone(), media.clone());
    export::setup(&window, timeline.clone(), settings.clone(), media.clone());
    // Import .lrc / .ass / .srt: chọn file ở thread phụ, đọc xong thì thay hết lời
    let lyrics_inbox = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    window.on_import_lyrics({
        let (weak, inbox) = (window.as_weak(), lyrics_inbox.clone());
        move |kind| {
            let (weak, inbox) = (weak.clone(), inbox.clone());
            std::thread::spawn(move || {
                // Mỗi loại: tiêu đề hộp thoại, tên bộ lọc, đuôi file, hàm đọc
                let (title, label, ext, parse): (_, _, _, fn(&str) -> Vec<lrc::LrcLine>) = match kind.as_str() {
                    "ass" => (crate::i18n::tr("Open ASS file", "Mở tệp ASS"), "ASS", "ass", ass::parse),
                    "srt" => (crate::i18n::tr("Open SRT file", "Mở tệp SRT"), "SRT", "srt", srt::parse),
                    _ => (crate::i18n::tr("Open LRC file", "Mở tệp LRC"), "LRC", "lrc", lrc::parse),
                };
                let file = rfd::FileDialog::new().set_title(title).add_filter(label, &[ext]).pick_file();
                let Some(path) = file else { return };
                let bytes = std::fs::read(path).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes);
                *inbox.lock().unwrap() = parse(&text);
                let _ = weak.upgrade_in_event_loop(|window| window.invoke_lyrics_loaded());
            });
        }
    });
    window.on_lyrics_loaded({
        let (weak, rows, timeline) = (window.as_weak(), rows.clone(), timeline.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let lines = std::mem::take(&mut *lyrics_inbox.lock().unwrap());
            if lines.is_empty() {
                // File không có dòng nào thì giữ nguyên lời cũ
                window.set_error_message(crate::i18n::tr("No timed lyrics found in this file.", "Không tìm thấy lời có mốc thời gian trong tệp này.").into());
                window.set_error_dialog_open(true);
                return;
            }
            rows.set_vec(lines.iter().map(|l| make_row(&l.text)).collect::<Vec<_>>());
            timeline.load_lrc(&window, &rows, &lines);
            window.invoke_commit("".into()); // 1 bước Undo
        }
    });

    // Lời do AI tạo: lấy giờ từng chữ rồi đưa vào danh sách và timeline (Word by word)
    window.on_load_generated({
        let (weak, rows, timeline) = (window.as_weak(), rows.clone(), timeline.clone());
        move |text| {
            let Some(window) = weak.upgrade() else { return };
            let lines = whisper::parse_words(&text);
            if lines.is_empty() {
                window.set_error_message(crate::i18n::tr("No lyrics were recognized.", "Không nhận ra được lời nào.").into());
                window.set_error_dialog_open(true);
                return;
            }
            rows.set_vec(lines.iter().map(|l| make_row(&l.text)).collect::<Vec<_>>());
            timeline.load_lrc(&window, &rows, &lines);
            window.invoke_lyrics_changed();
            window.invoke_commit("".into()); // 1 bước Undo
        }
    });

    history::setup(&window, timeline, settings, doc, media);
    window.run().unwrap();
}