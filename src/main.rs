slint::slint! {
    #[edition = "1.19"]
    import { Palette } from "std-widgets.slint";

    export component MainWindow inherits Window {
        title: "FastKaraMaker";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: Palette.background;

        // Kích thước các vùng (người dùng kéo đường chia để đổi)
        in-out property <length> lyrics-width: 280px;
        in-out property <length> settings-width: 400px;
        in-out property <length> timeline-height: 220px;

        VerticalLayout {
            spacing: 0px;

            // Hàng trên: Lyrics | Video preview | Settings
            HorizontalLayout {
                vertical-stretch: 1;
                spacing: 0px;

                Rectangle {
                    width: root.lyrics-width;
                    background: Palette.background;
                    Text {
                        text: "Lyrics";
                        color: Palette.foreground;
                        horizontal-alignment: center;
                        vertical-alignment: center;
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

                // Vùng Video preview: luôn nền đen, chữ trắng (dù theme nào)
                Rectangle {
                    horizontal-stretch: 1;
                    background: black;
                    Text {
                        text: "Video preview";
                        color: white;
                        horizontal-alignment: center;
                        vertical-alignment: center;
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

fn main() {
    let window = MainWindow::new().unwrap();
    window.run().unwrap();
}