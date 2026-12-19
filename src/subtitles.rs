// Export .srt và .ass: giống build_srt / build_ass bên main.py
use crate::LyricRow;
use slint::{Model, VecModel};
use std::collections::BTreeMap;

// Header .ass theo đúng file mặc định của Aegisub: chỉ có 1 style "Default", {w}/{h} là độ phân giải video
const ASS_HEADER: &str = "[Script Info]
Title: Default Aegisub file
ScriptType: v4.00+
WrapStyle: 0
ScaledBorderAndShadow: yes
YCbCr Matrix: None
PlayResX: {w}
PlayResY: {h}

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text";

// Một khối trên timeline: (chữ, bắt đầu, kết thúc, dòng số mấy)
pub type Block = (String, f32, f32, usize);

// Làm tròn kiểu Python (.5 thì về số chẵn) để file ra giống hệt bản cũ
fn round(x: f32) -> i64 {
    (x as f64).round_ties_even() as i64
}

fn srt_time(seconds: f32) -> String {
    let total = round(seconds * 1000.0).max(0);
    let (hours, rest) = (total / 3_600_000, total % 3_600_000);
    let (minutes, rest) = (rest / 60_000, rest % 60_000);
    format!("{hours:02}:{minutes:02}:{:02},{:03}", rest / 1000, rest % 1000)
}

fn ass_time(seconds: f32) -> String {
    let total = round(seconds * 100.0).max(0);
    let (hours, rest) = (total / 360_000, total % 360_000);
    let (minutes, rest) = (rest / 6000, rest % 6000);
    format!("{hours}:{minutes:02}:{:02}.{:02}", rest / 100, rest % 100)
}

// Các khối của từng dòng, xếp theo thời gian bắt đầu
fn group(blocks: &[Block], rows: usize) -> BTreeMap<usize, Vec<&Block>> {
    let mut by_row: BTreeMap<usize, Vec<&Block>> = BTreeMap::new();
    for block in blocks.iter().filter(|b| b.3 < rows) {
        by_row.entry(block.3).or_default().push(block);
    }
    for list in by_row.values_mut() {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    by_row
}

// Mỗi dòng lời là một cue: bắt đầu ở khối sớm nhất, kết thúc ở khối muộn nhất
pub fn build_srt(rows: &VecModel<LyricRow>, blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for (n, (row, list)) in group(blocks, rows.row_count()).into_iter().enumerate() {
        let start = list.iter().map(|b| b.1).fold(f32::INFINITY, f32::min);
        let end = list.iter().map(|b| b.2).fold(f32::NEG_INFINITY, f32::max);
        let text = rows.row_data(row).map(|r| r.line.to_string()).unwrap_or_default();
        parts.push(format!("{}\n{} --> {}\n{}\n", n + 1, srt_time(start), srt_time(end), text));
    }
    parts.join("\n")
}

// Chữ của một dòng .ass: mỗi khối là một thẻ {\k..} (đơn vị 1/100 giây), khoảng lặng giữa 2 khối là một thẻ {\k..} rỗng
fn ass_line_text(raw: &str, list: &[&Block]) -> String {
    let line_start = list[0].1;
    // Chữ nào là chữ cuối của một từ (phía sau có dấu cách). Số âm tiết không khớp số khối thì coi khối nào cũng là một từ
    let ends: Vec<bool> = raw
        .split_whitespace()
        .flat_map(|word| {
            let parts = word.split('/').filter(|p| !p.is_empty()).count();
            (0..parts).map(move |k| k + 1 == parts)
        })
        .collect();
    let matches = ends.len() == list.len();

    let mut text = String::new();
    let mut cursor = 0_i64;
    for (i, block) in list.iter().enumerate() {
        let start = round((block.1 - line_start) * 100.0);
        let end = round((block.2 - line_start) * 100.0);
        if start > cursor {
            text.push_str(&format!("{{\\k{}}}", start - cursor));
            cursor = start;
        }
        let duration = (end - cursor).max(0);
        text.push_str(&format!("{{\\k{duration}}}{}", block.0));
        cursor += duration;
        if (!matches || ends[i]) && i + 1 < list.len() {
            text.push(' ');
        }
    }
    text
}

pub fn build_ass(rows: &VecModel<LyricRow>, blocks: &[Block], width: i64, height: i64) -> String {
    let mut lines = vec![ASS_HEADER.replace("{w}", &width.to_string()).replace("{h}", &height.to_string())];
    for (row, list) in group(blocks, rows.row_count()) {
        let start = list[0].1;
        let end = list.iter().map(|b| b.2).fold(f32::NEG_INFINITY, f32::max);
        let raw = rows.row_data(row).map(|r| r.raw.to_string()).unwrap_or_default();
        lines.push(format!("Dialogue: 0,{},{},Default,,0,0,0,,{}", ass_time(start), ass_time(end), ass_line_text(&raw, &list)));
    }
    lines.join("\n")
}
