// Đọc file .lrc (bản cơ bản: mỗi dòng 1 mốc thời gian)

#[derive(Debug, PartialEq)]
pub struct LrcLine {
    pub start: f32, // giây
    pub end: f32,   // giây
    pub text: String,         // có "/" giữa các âm tiết, giống ô Edit lyrics
    pub words: Vec<(f32, f32)>, // (bắt đầu, kết thúc) từng chữ; rỗng = file chỉ có giờ theo dòng
}

const SECONDS_PER_WORD: f32 = 1.0; // giới hạn để dòng không bị kéo lê

// "01:23.45" -> 83.45 ; không phải giờ thì trả None
fn parse_time(tag: &str) -> Option<f32> {
    let (min, sec) = tag.split_once(':')?;
    let min: u32 = min.trim().parse().ok()?;
    let sec: f32 = sec.trim().parse().ok()?;
    Some(min as f32 * 60.0 + sec)
}

// Tách "<00:01.00>Xin <00:01.50>chào <00:02.00>" thành chữ + giờ bắt đầu,
// và mốc kết thúc (mốc cuối không có chữ theo sau)
fn split_words(rest: &str, line_start: f32) -> (String, Vec<f32>, Option<f32>) {
    let mut text = String::new();
    let mut starts = Vec::new();
    let mut time = line_start;
    let mut tagged = false;
    let mut piece = String::new(); // chữ đang gom cho mốc hiện tại
    let mut glue = false;          // chữ trước dính liền chữ sau (âm tiết)
    let mut add = |piece: &mut String, time: f32| {
        for (i, word) in piece.split_whitespace().enumerate() {
            if !text.is_empty() {
                text.push(if i == 0 && glue && !piece.starts_with(char::is_whitespace) { '/' } else { ' ' });
            }
            text.push_str(word);
            starts.push(time);
        }
        if !piece.is_empty() {
            glue = !piece.ends_with(char::is_whitespace);
        }
        piece.clear();
    };
    let mut rest = rest;
    while let Some(c) = rest.chars().next() {
        let tag = rest.strip_prefix('<').and_then(|r| r.split_once('>'));
        match tag.and_then(|(t, after)| Some((parse_time(t)?, after))) {
            Some((next, after)) => {
                add(&mut piece, time);
                time = next;
                tagged = true;
                rest = after;
            }
            None => {
                piece.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    let end = (tagged && piece.trim().is_empty()).then_some(time);
    add(&mut piece, time);
    if !tagged {
        starts.clear(); // không có mốc từng chữ
    }
    (text, starts, end)
}

pub fn parse(content: &str) -> Vec<LrcLine> {
    let mut offset = 0.0;
    let mut marks: Vec<(f32, String, Vec<f32>, Option<f32>)> = Vec::new();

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
        let Some(&first) = times.first() else { continue };
        let (text, starts, end) = split_words(rest, first);
        for time in times {
            // Câu lặp lại (điệp khúc) thì dời giờ từng chữ theo
            let shift = time - first;
            marks.push((time, text.clone(), starts.iter().map(|s| s + shift).collect(), end.map(|e| e + shift)));
        }
    }

    marks.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut lines = Vec::new();
    for (i, (time, text, starts, word_end)) in marks.iter().enumerate() {
        if text.is_empty() {
            continue; // dòng trống chỉ dùng để báo chỗ kết thúc
        }
        let limit = match starts.last() {
            Some(last) => last + SECONDS_PER_WORD, // chữ cuối dài tối đa 1 giây
            None => time + text.split(' ').count() as f32 * SECONDS_PER_WORD,
        };
        // Dòng kế tiếp (có giờ lớn hơn)
        let next = marks[i + 1..].iter().find(|m| m.0 > *time);
        let end = match next {
            Some((t, s, ..)) if s.is_empty() => *t, // file ghi rõ chỗ nghỉ
            Some((t, ..)) => t.min(limit),
            None => limit,
        };
        let end = word_end.unwrap_or(end); // mốc sau chữ cuối được ưu tiên
        // offset dương = lời hiện sớm hơn
        let start = (time - offset).max(0.0);
        let end = (end - offset).max(start);
        let starts: Vec<f32> = starts.iter().map(|s| (s - offset).max(0.0)).collect();
        // Chữ này kết thúc khi chữ sau bắt đầu
        let words = starts.iter().enumerate().map(|(n, &s)| (s, starts.get(n + 1).copied().unwrap_or(end).max(s))).collect();
        lines.push(LrcLine { start, end, text: text.clone(), words });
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
        assert_eq!(lines[0], LrcLine { start: 10.0, end: 15.0, text: "mot hai".into(), words: vec![] });
        assert_eq!(lines[1].end, 33.0);
        assert_eq!(lines[2].start, 60.0);
    }

    #[test]
    fn reads_word_times() {
        let lines = parse("[00:01.00]<00:01.00>Xin <00:01.50>beau<00:02.00>ti<00:02.20>ful <00:03.00>\n");
        assert_eq!(lines[0].text, "Xin beau/ti/ful");
        assert_eq!(lines[0].words, vec![(1.0, 1.5), (1.5, 2.0), (2.0, 2.2), (2.2, 3.0)]);
    }
}