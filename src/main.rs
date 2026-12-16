use slint::{Model, ModelRc, VecModel};
use std::rc::Rc;

slint::slint! {
    #[edition = "1.19"]
    import { Palette, ListView } from "std-widgets.slint";

    // Một dòng lyrics
    export struct LyricRow {
        has-signal: bool,
        character: string,
        line: string,
        selected: bool,
    }

    export component MainWindow inherits Window {
        title: "FastKaraMaker";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: Palette.background;

        // Kích thước các vùng (người dùng kéo đường chia để đổi)
        in-out property <length> lyrics-width: 280px;
        in-out property <length> settings-width: 400px;
        in-out property <length> timeline-height: 240px;

        // Resolution của project (sau này lấy từ Settings > Screen resolution)
        in-out property <int> video-res-width: 1920;
        in-out property <int> video-res-height: 1080;

        // Độ rộng các cột của danh sách lyrics (giống bản Python)
        property <length> signal-col: 50px;
        property <length> char-col: 80px;

        // Danh sách lyrics: dữ liệu do Rust cung cấp
        in-out property <[LyricRow]> lyrics;

        // Báo cho Rust biết người dùng vừa bấm vào dòng số mấy
        callback row-clicked(int);

        VerticalLayout {
            spacing: 0px;

            // Hàng trên: Lyrics | Video preview | Settings
            HorizontalLayout {
                vertical-stretch: 1;
                spacing: 0px;

                // ===== Vùng Lyrics =====
                Rectangle {
                    width: root.lyrics-width;
                    background: Palette.background;

                    VerticalLayout {
                        spacing: 0px;

                        // Hàng tiêu đề
                        Rectangle {
                            height: 28px;
                            HorizontalLayout {
                                spacing: 0px;
                                Text {
                                    width: root.signal-col;
                                    text: "Signal";
                                    font-weight: 700;
                                    color: Palette.foreground;
                                    horizontal-alignment: center;
                                    vertical-alignment: center;
                                }
                                Rectangle { width: 1px; background: Palette.border; }
                                Text {
                                    width: root.char-col;
                                    text: "Character";
                                    font-weight: 700;
                                    color: Palette.foreground;
                                    horizontal-alignment: center;
                                    vertical-alignment: center;
                                }
                                Rectangle { width: 1px; background: Palette.border; }
                                Text {
                                    text: "Lyrics";
                                    font-weight: 700;
                                    color: Palette.foreground;
                                    horizontal-alignment: center;
                                    vertical-alignment: center;
                                }
                            }
                        }

                        // Đường kẻ dưới tiêu đề
                        Rectangle { height: 1px; background: Palette.border; }

                        // Danh sách các dòng
                        ListView {
                            for item[i] in root.lyrics : Rectangle {
                                height: 28px;
                                background: item.selected ? Palette.selection-background : transparent;

                                HorizontalLayout {
                                    spacing: 0px;

                                    // Cột Signal: chấm đỏ nếu có
                                    Rectangle {
                                        width: root.signal-col;
                                        Rectangle {
                                            visible: item.has-signal;
                                            width: 8px;
                                            height: 8px;
                                            border-radius: 4px;
                                            background: #e63c3c;
                                            x: (parent.width - self.width) / 2;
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
                                            color: item.selected ? Palette.selection-foreground : Palette.foreground;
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
                                            color: item.selected ? Palette.selection-foreground : Palette.foreground;
                                            overflow: elide;
                                            vertical-alignment: center;
                                        }
                                    }
                                }

                                // Vùng bắt chuột phủ cả dòng: bấm vào thì chọn dòng này
                                TouchArea {
                                    clicked => {
                                        root.row-clicked(i);
                                    }
                                }
                            }
                        }
                    }
                }

                // Đường chia giữa Lyrics và Video preview
                Rectangle {
                    width: 10px;
                    background: lyrics-touch.has-hover || lyrics-touch.pressed ? Palette.accent-background : Palette.border;

                    lyrics-touch := TouchArea {
                        mouse-cursor: MouseCursor.col-resize;
                        moved => {
                            if (self.pressed) {
                                root.lyrics-width = clamp(
                                    root.lyrics-width + (self.mouse-x - self.pressed-x),
                                    100px,
                                    root.width - root.settings-width - 400px
                                );
                            }
                        }
                    }
                }

                // Vùng Video preview: chỉ là cái khung, cùng màu với các vùng khác
                Rectangle {
                    horizontal-stretch: 1;
                    background: Palette.background;

                    // Chừa lề quanh hộp video
                    property <length> margin: 12px;
                    // Hệ số thu phóng để hộp video vừa khít trong khung, giữ đúng tỉ lệ
                    property <float> fit-scale: max(0, min(
                        (self.width - 2 * self.margin) / (root.video-res-width * 1px),
                        (self.height - 2 * self.margin) / (root.video-res-height * 1px)
                    ));

                    // Hộp video thật: luôn nền đen, tỉ lệ theo resolution
                    Rectangle {
                        width: root.video-res-width * 1px * parent.fit-scale;
                        height: root.video-res-height * 1px * parent.fit-scale;
                        x: (parent.width - self.width) / 2;
                        y: (parent.height - self.height) / 2;
                        background: black;
                    }
                }

                // Đường chia giữa Video preview và Settings
                Rectangle {
                    width: 10px;
                    background: settings-touch.has-hover || settings-touch.pressed ? Palette.accent-background : Palette.border;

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
                    background: Palette.background;
                    Text {
                        text: "Settings";
                        color: Palette.foreground;
                        horizontal-alignment: center;
                        vertical-alignment: center;
                    }
                }
            }

            // Đường chia giữa hàng trên và Timeline (kéo lên xuống)
            Rectangle {
                height: 10px;
                background: timeline-touch.has-hover || timeline-touch.pressed ? Palette.accent-background : Palette.border;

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
            Rectangle {
                height: root.timeline-height;
                background: Palette.background;
                Text {
                    text: "Timeline";
                    color: Palette.foreground;
                    horizontal-alignment: center;
                    vertical-alignment: center;
                }
            }
        }
    }
}

// Tạo một dòng lyrics mới (chưa được chọn)
fn row(has_signal: bool, character: &str, line: &str) -> LyricRow {
    LyricRow {
        has_signal,
        character: character.into(),
        line: line.into(),
        selected: false,
    }
}

fn main() {
    let window = MainWindow::new().unwrap();

    // Dữ liệu mẫu (tạm): sau này sẽ thay bằng lyrics người dùng nhập
    let rows = Rc::new(VecModel::from(vec![
        row(true, "Duy", "Xin chào các bạn"),
        row(false, "Duy", "Hôm nay mình hát karaoke"),
        row(false, "Lan", "Cùng nhau ca vang lên nào"),
        row(true, "Lan", "Một hai ba bốn năm sáu bảy"),
        row(false, "Duy", "Giai điệu này thật quen thuộc"),
        row(false, "Cả hai", "Và chúng ta cùng hát vang"),
        row(false, "Duy", "Dòng này khá dài để thử xem chữ có bị cắt bớt khi cột lyrics quá hẹp hay không"),
        row(true, "Lan", "Tiếp tục hát nào"),
        row(false, "Duy", "Gần đến đoạn cuối rồi"),
        row(false, "Cả hai", "Kết thúc bài hát"),
    ]));
    window.set_lyrics(ModelRc::from(rows.clone()));

    // Khi người dùng bấm vào một dòng: chỉ dòng đó được chọn, các dòng khác bỏ chọn
    window.on_row_clicked({
        let rows = rows.clone();
        move |clicked| {
            for i in 0..rows.row_count() {
                let mut r = rows.row_data(i).unwrap();
                r.selected = i as i32 == clicked;
                rows.set_row_data(i, r);
            }
        }
    });

    window.run().unwrap();
}