// Đọc file .srt. File .srt chỉ có giờ theo câu nên mỗi câu là 1 khối (Line by line)
use crate::lrc::LrcLine;

// "00:01:23,450" -> 83.45
fn parse_time(text: &str) -> Option<f32> {
    let mut total = 0.0;
    for part in text.trim().replace(',', ".").split(':') {
        total = total * 60.0 + part.parse::<f32>().ok()?;
    }
    Some(total)
}

// Bỏ các thẻ định dạng như <i>, <font ...>, {\an8}
fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let close = match c {
            '<' => Some('>'),
            '{' => Some('}'),
            _ => None,
        };
        if let Some(end) = close.and_then(|close| rest.find(close)) {
            rest = &rest[end + 1..];
            continue;
        }
        // "/" thật trong file không được hiểu là dấu chia âm tiết
        out.push(if c == '/' { '∕' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub fn parse(content: &str) -> Vec<LrcLine> {
    let mut lines = Vec::new();
    let mut rows = content.trim_start_matches('\u{feff}').lines();
    while let Some(row) = rows.next() {
        // Tìm dòng giờ "bắt đầu --> kết thúc" (số thứ tự phía trên thì bỏ qua)
        let Some((from, to)) = row.split_once("-->") else { continue };
        let to = to.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (parse_time(from), parse_time(to)) else { continue };
        // Chữ là các dòng tiếp theo cho tới dòng trống; câu 2 hàng thì nối thành 1
        let mut words = Vec::new();
        for text in rows.by_ref() {
            if text.trim().is_empty() {
                break;
            }
            words.extend(strip_tags(text).split_whitespace().map(str::to_string));
        }
        if !words.is_empty() {
            lines.push(LrcLine { start, end: end.max(start), text: words.join(" "), words: vec![] });
        }
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_srt() {
        let lines = parse("\u{feff}1\r\n00:00:01,000 --> 00:00:04,500\r\n<i>mot hai</i>\r\nba\r\n\r\n2\r\n01:00:05.250 --> 01:00:06,000 X1:1\r\n{\\an8}bon\r\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], LrcLine { start: 1.0, end: 4.5, text: "mot hai ba".into(), words: vec![] });
        assert_eq!((lines[1].start, lines[1].text.as_str()), (3605.25, "bon"));
    }
}
