// Đọc file .ass (chiều xuất nằm ở subtitles.rs). Kết quả trả về giống hệt lrc.rs
// để timeline nạp bằng chung một hàm
use crate::lrc::LrcLine;

// "0:01:23.45" -> 83.45
fn parse_time(text: &str) -> Option<f32> {
    let mut total = 0.0;
    for part in text.trim().split(':') {
        total = total * 60.0 + part.trim().parse::<f32>().ok()?;
    }
    Some(total)
}

// Thẻ karaoke trong một khối {...}: \k, \K, \kf, \ko (đơn vị 1/100 giây)
fn karaoke_length(tag: &str) -> Option<f32> {
    let rest = tag.strip_prefix('k').or_else(|| tag.strip_prefix('K'))?;
    let rest = rest.strip_prefix(['f', 'o']).unwrap_or(rest);
    Some(rest.trim().parse::<f32>().ok()? / 100.0)
}

// Cắt chữ của một dòng thành các âm tiết: (độ dài tính bằng giây nếu có thẻ \k, chữ)
fn syllables(text: &str) -> Vec<(Option<f32>, String)> {
    let mut parts = vec![(None, String::new())];
    let mut drawing = false; // {\p1}: phần sau là lệnh vẽ hình, không phải chữ
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // Khối thẻ {...}
        if let Some((block, after)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
            for tag in block.split('\\').skip(1) {
                if let Some(length) = karaoke_length(tag) {
                    parts.push((Some(length), String::new()));
                } else if let Some(level) = tag.strip_prefix('p').and_then(|n| n.trim().parse::<u32>().ok()) {
                    drawing = level > 0;
                }
            }
            rest = after;
            continue;
        }
        let mut used = c.len_utf8();
        let mut c = c;
        // \N, \n (xuống dòng) và \h (dấu cách cứng) đều coi là dấu cách
        if rest.starts_with("\\N") || rest.starts_with("\\n") || rest.starts_with("\\h") {
            (c, used) = (' ', 2);
        }
        if c == '/' {
            c = '∕'; // "/" thật trong file không được hiểu là dấu chia âm tiết
        }
        if !drawing {
            if let Some(last) = parts.last_mut() {
                last.1.push(c);
            }
        }
        rest = &rest[used..];
    }
    parts
}

// Một dòng Dialogue -> một dòng lời
fn parse_line(start: f32, end: f32, text: &str) -> Option<LrcLine> {
    let parts = syllables(text);
    let karaoke = parts.iter().any(|p| p.0.is_some());

    let mut line = String::new();
    let mut words = Vec::new();
    let mut cursor = start;
    let mut space = true; // trước chữ này có dấu cách hay không
    for (length, piece) in &parts {
        let length = length.unwrap_or(0.0);
        let found: Vec<&str> = piece.split_whitespace().collect();
        // Một thẻ \k chứa nhiều chữ thì chia đều thời gian
        let each = length / found.len().max(1) as f32;
        for (i, word) in found.iter().enumerate() {
            if !line.is_empty() {
                let apart = i > 0 || space || piece.starts_with(char::is_whitespace);
                line.push(if apart || !karaoke { ' ' } else { '/' });
            }
            line.push_str(word);
            let from = cursor + each * i as f32;
            words.push((from, from + each));
        }
        if !piece.is_empty() {
            space = piece.ends_with(char::is_whitespace);
        }
        cursor += length; // thẻ rỗng = khoảng lặng
    }

    if line.is_empty() {
        return None;
    }
    if !karaoke {
        words.clear(); // không có \k: cả câu là 1 khối
    }
    Some(LrcLine { start, end: end.max(start), text: line, words })
}

pub fn parse(content: &str) -> Vec<LrcLine> {
    let mut in_events = false;
    // Thứ tự cột mặc định; dòng "Format:" trong [Events] sẽ ghi đè
    let (mut columns, mut start_at, mut end_at) = (10, 1, 2);
    let mut lines: Vec<LrcLine> = Vec::new();

    for row in content.trim_start_matches('\u{feff}').lines() {
        let row = row.trim_start();
        if row.starts_with('[') {
            in_events = row.trim_end().eq_ignore_ascii_case("[Events]");
        } else if !in_events {
            continue;
        } else if let Some(format) = row.strip_prefix("Format:") {
            let names: Vec<&str> = format.split(',').map(str::trim).collect();
            columns = names.len();
            start_at = names.iter().position(|n| *n == "Start").unwrap_or(1);
            end_at = names.iter().position(|n| *n == "End").unwrap_or(2);
        } else if let Some(event) = row.strip_prefix("Dialogue:") {
            // Text là cột cuối và được phép chứa dấu phẩy
            let fields: Vec<&str> = event.splitn(columns, ',').collect();
            if fields.len() < columns {
                continue;
            }
            let time = |i: usize| fields.get(i).and_then(|f| parse_time(f));
            let (Some(start), Some(end)) = (time(start_at), time(end_at)) else { continue };
            if let Some(line) = parse_line(start, end, fields[columns - 1]) {
                lines.push(line);
            }
        }
    }

    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    // File có nhiều lớp (viền, bóng...) thường lặp y nguyên một câu: chỉ giữ 1
    let mut unique: Vec<LrcLine> = Vec::new();
    for line in lines {
        if !unique.iter().rev().take_while(|u| u.start == line.start).any(|u| u.end == line.end && u.text == line.text) {
            unique.push(line);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_karaoke_line() {
        let lines = parse("[Events]\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,{\\k50}Xin {\\k50}{\\kf50}beau{\\ko50}ti{\\K50}ful\n");
        assert_eq!(lines[0].text, "Xin beau/ti/ful");
        assert_eq!(lines[0].words, vec![(1.0, 1.5), (2.0, 2.5), (2.5, 3.0), (3.0, 3.5)]);
    }

    #[test]
    fn reads_plain_line_and_skips_comments() {
        let text = "\u{feff}[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\nComment: 0,0:00:00.00,0:00:01.00,D,,0,0,0,,bo qua\r\nDialogue: 0,0:01:00.00,0:01:05.00,D,,0,0,0,,{\\i1}mot, hai\\Nba\r\nDialogue: 1,0:01:00.00,0:01:05.00,D,,0,0,0,,mot, hai ba\r\n";
        let lines = parse(text);
        assert_eq!(lines, vec![LrcLine { start: 60.0, end: 65.0, text: "mot, hai ba".into(), words: vec![] }]);
    }
}
