// Đọc file .lrc (bản cơ bản: mỗi dòng 1 mốc thời gian)

#[derive(Debug, PartialEq)]
pub struct LrcLine {
    pub start: f32, // giây
    pub end: f32,   // giây
    pub text: String,
}

const SECONDS_PER_WORD: f32 = 1.0; // giới hạn để dòng không bị kéo lê

// "01:23.45" -> 83.45 ; không phải giờ thì trả None
fn parse_time(tag: &str) -> Option<f32> {
    let (min, sec) = tag.split_once(':')?;
    let min: u32 = min.trim().parse().ok()?;
    let sec: f32 = sec.trim().parse().ok()?;
    Some(min as f32 * 60.0 + sec)
}

// Bỏ các mốc từng chữ <00:12.50> (bước 3 mới đọc tới)
fn strip_word_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(len) = rest[open..].find('>') else { break };
        out.push_str(&rest[..open]);
        if parse_time(&rest[open + 1..open + len]).is_none() {
            out.push_str(&rest[open..=open + len]); // không phải giờ thì giữ lại
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(content: &str) -> Vec<LrcLine> {
    let mut offset = 0.0;
    let mut marks: Vec<(f32, String)> = Vec::new();

    for line in content.trim_start_matches('\u{feff}').lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        // Gỡ hết các [..] ở đầu dòng
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(time) = parse_time(tag) {
                times.push(time);
            } else if let Some(ms) = tag.strip_prefix("offset:") {
                offset = ms.trim().parse::<f32>().unwrap_or(0.0) / 1000.0;
            }
            rest = after;
        }
        let text = strip_word_tags(rest);
        for time in times {
            marks.push((time, text.clone()));
        }
    }

    marks.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut lines = Vec::new();
    for (i, (time, text)) in marks.iter().enumerate() {
        if text.is_empty() {
            continue; // dòng trống chỉ dùng để báo chỗ kết thúc
        }
        let limit = time + text.split(' ').count() as f32 * SECONDS_PER_WORD;
        // Dòng kế tiếp (có giờ lớn hơn)
        let next = marks[i + 1..].iter().find(|m| m.0 > *time);
        let end = match next {
            Some((t, s)) if s.is_empty() => *t, // file ghi rõ chỗ nghỉ
            Some((t, _)) => t.min(limit),
            None => limit,
        };
        // offset dương = lời hiện sớm hơn
        let start = (time - offset).max(0.0);
        lines.push(LrcLine { start, end: (end - offset).max(start), text: text.clone() });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_basic_file() {
        let lines = parse("[ti:Thu]\n[00:10.00]mot hai\n[00:15.00]\n[00:30.00][01:00.00]ba bon nam\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], LrcLine { start: 10.0, end: 15.0, text: "mot hai".into() });
        assert_eq!(lines[1].end, 33.0);
        assert_eq!(lines[2].start, 60.0);
    }
}
