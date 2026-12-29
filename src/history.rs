// Undo / Redo: chụp lại trạng thái project sau mỗi thao tác (giống take_snapshot bên Python)
use crate::media::{Media, MediaState};
use crate::project::{Doc, Opened};
use crate::settings::Settings;
use crate::timeline::{BlockState, Timeline};
use crate::{LyricRow, MainWindow};
use serde_json::Value;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const LIMIT: usize = 100;
const MERGE: Duration = Duration::from_secs(1); // chỉnh liên tục 1 ô thì gộp làm 1 bước

#[derive(Clone)]
struct Snapshot {
    rows: [Vec<(i32, String, String, bool, bool)>; 2], // (id, lời gốc, character, signal, indicator) của từng cặp
    blocks: [Vec<BlockState>; 2],
    music: Option<PathBuf>,
    settings: Value,
    project: (Option<PathBuf>, Opened), // file .fkp đang làm việc
    media: MediaState, // video, ảnh nền, logo
}

impl Snapshot {
    // Đổi file .fkp hoặc đổi character đang xem thì không tính là 1 bước
    fn same(&self, other: &Snapshot) -> bool {
        let content = |v: &Value| {
            let mut v = v.clone();
            v["current_character"] = Value::Null;
            if v["pair2"].is_object() {
                v["pair2"]["current_character"] = Value::Null;
            }
            v
        };
        self.rows == other.rows
            && self.blocks == other.blocks
            && self.music == other.music
            && self.media == other.media
            && content(&self.settings) == content(&other.settings)
    }
}

struct App {
    timeline: Timeline,
    settings: Settings,
    doc: Doc,
    media: Media,
}

impl App {
    fn take(&self) -> Snapshot {
        let [first, second] = self.timeline.parts();
        let pack = |rows: &[LyricRow]| rows.iter().map(|r| (r.id, r.raw.to_string(), r.character.to_string(), r.has_signal, r.has_indicator)).collect();
        Snapshot {
            rows: [pack(&first.0), pack(&second.0)],
            blocks: [first.1, second.1],
            music: self.timeline.music_path(),
            settings: self.settings.with_data(Value::clone),
            project: self.doc.get(),
            media: self.media.state(),
        }
    }

    fn restore(&self, window: &MainWindow, snap: &Snapshot) {
        // Giữ nguyên các dòng đang chọn
        let selected: Vec<i32> = self.timeline.parts().iter().flat_map(|p| p.0.iter()).filter(|r| r.selected).map(|r| r.id).collect();
        let parts = [0, 1].map(|n| {
            let rows: Vec<LyricRow> = snap.rows[n]
                .iter()
                .map(|(id, raw, character, signal, indicator)| LyricRow {
                    id: *id,
                    raw: raw.as_str().into(),
                    line: raw.replace('/', "").into(),
                    character: character.as_str().into(),
                    has_signal: *signal,
                    has_indicator: *indicator,
                    selected: selected.contains(id),
                })
                .collect();
            (rows, snap.blocks[n].clone())
        });
        self.settings.restore(window, snap.settings.clone());
        self.timeline.restore(window, parts, snap.music.clone());
        self.doc.set(window, snap.project.clone());
        let _ = self.media.restore(window, &snap.media);
    }
}

struct History {
    last: Snapshot, // trạng thái hiện tại
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    merge: Option<(String, Instant)>,
}

impl History {
    fn commit(&mut self, now: Snapshot, key: &str) {
        if now.same(&self.last) {
            self.last = now;
            return;
        }
        let merge = !key.is_empty() && self.merge.as_ref().is_some_and(|(k, t)| k == key && t.elapsed() < MERGE);
        let previous = std::mem::replace(&mut self.last, now);
        if !merge {
            self.undo.push(previous);
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.merge = Some((key.to_string(), Instant::now()));
    }

    // back = true là Undo, false là Redo
    fn step(&mut self, back: bool) -> Option<Snapshot> {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let target = from.pop()?;
        to.push(std::mem::replace(&mut self.last, target));
        self.merge = None;
        Some(self.last.clone())
    }

    // Cho menu biết nút nào bấm được
    fn show(&self, window: &MainWindow) {
        window.set_can_undo(!self.undo.is_empty());
        window.set_can_redo(!self.redo.is_empty());
    }
}

pub fn setup(window: &MainWindow, timeline: Timeline, settings: Settings, doc: Doc, media: Media) {
    let app = Rc::new(App { timeline, settings, doc, media });
    let history = Rc::new(RefCell::new(History { last: app.take(), undo: Vec::new(), redo: Vec::new(), merge: None }));

    window.on_commit({
        let (weak, app, history) = (window.as_weak(), app.clone(), history.clone());
        move |key| {
            let Some(window) = weak.upgrade() else { return };
            let h = &mut *history.borrow_mut();
            h.commit(app.take(), &key);
            h.show(&window);
        }
    });

    // Mở project khác thì bắt đầu lịch sử mới
    window.on_reset_history({
        let (weak, app, history) = (window.as_weak(), app.clone(), history.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let h = &mut *history.borrow_mut();
            h.last = app.take();
            h.undo.clear();
            h.redo.clear();
            h.merge = None;
            h.show(&window);
        }
    });

    let step = {
        let weak = window.as_weak();
        move |back: bool| {
            let Some(window) = weak.upgrade() else { return };
            if window.get_recording() {
                return;
            }
            // Ghi nhận những gì chưa commit rồi mới lùi
            history.borrow_mut().commit(app.take(), "");
            let target = history.borrow_mut().step(back);
            if let Some(snap) = target {
                app.restore(&window, &snap);
                // Chụp lại cho khớp với những gì thực sự khôi phục được
                history.borrow_mut().last = app.take();
            }
            history.borrow().show(&window);
        }
    };
    window.on_undo({
        let step = step.clone();
        move || step(true)
    });
    window.on_redo(move || step(false));
}