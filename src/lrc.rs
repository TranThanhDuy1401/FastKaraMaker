// Đọc và xuất file .lrc: Line by line (LRC chuẩn) và Word by word (Enhanced LRC)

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
fn split_words(rest: &str, line_start: f32) -> (String, Vec<f32>, Vec<(usize, f32)>, Option<f32>) {
    let mut text = String::new();
    let mut starts = Vec::new();
    let mut time = line_start;
    let mut tagged = false;
    let mut pauses = Vec::new(); // (chữ số mấy, giờ kết thúc) khi sau chữ đó có khoảng nghỉ
    let mut words = 0; // số chữ đứng trước mốc đang xét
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
                // Hai mốc liền nhau: mốc trước là chỗ chữ trước đó kết thúc
                let count = piece.split_whitespace().count();
                if count == 0 && tagged && words > 0 {
                    pauses.push((words - 1, time));
                }
                words += count;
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
    (text, starts, pauses, end)
}

pub fn parse(content: &str) -> Vec<LrcLine> {
    let mut offset = 0.0;
    let mut marks: Vec<(f32, String, Vec<f32>, Vec<(usize, f32)>, Option<f32>)> = Vec::new();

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
        let (text, starts, pauses, end) = split_words(rest, first);
        for time in times {
            // Câu lặp lại (điệp khúc) thì dời giờ từng chữ theo
            let shift = time - first;
            marks.push((time, text.clone(), starts.iter().map(|s| s + shift).collect(), pauses.iter().map(|&(n, t)| (n, t + shift)).collect(), end.map(|e| e + shift)));
        }
    }

    marks.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut lines = Vec::new();
    for (i, (time, text, starts, pauses, word_end)) in marks.iter().enumerate() {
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
        let mut words: Vec<(f32, f32)> = starts.iter().enumerate().map(|(n, &s)| (s, starts.get(n + 1).copied().unwrap_or(end).max(s))).collect();
        // Trừ khi file ghi rõ chữ đó kết thúc sớm hơn
        for &(n, t) in pauses {
            if let Some(word) = words.get_mut(n) {
                word.1 = (t - offset).max(word.0);
            }
        }
        lines.push(LrcLine { start, end, text: text.clone(), words });
    }
    lines
}

// 83.45 -> "01:23.45"
fn format_time(centis: i64) -> String {
    format!("{:02}:{:02}.{:02}", centis / 6000, centis / 100 % 60, centis % 100)
}

fn centis(seconds: f32) -> i64 {
    ((seconds as f64 * 100.0).round() as i64).max(0)
}

// Số chữ / âm tiết của một lời gốc
fn unit_count(raw: &str) -> usize {
    raw.split_whitespace().flat_map(|w| w.split('/')).filter(|u| !u.is_empty()).count()
}

// Kiểu record của project. blocks: (dòng số mấy, chữ thứ mấy; None = cả câu là 1 khối)
// Trả về (những dòng record Line by line, project có dòng Word by word hay không)
// Dòng chỉ có 1 chữ thì kiểu nào cũng như nhau nên không tính
pub fn modes(rows: &[(String, String)], blocks: &[(usize, Option<usize>)]) -> (Vec<usize>, bool) {
    let mut line_rows = Vec::new();
    let mut has_word = false;
    for &(row, unit) in blocks {
        if rows.get(row).is_some_and(|r| unit_count(&r.1) > 1) {
            match unit {
                Some(_) => has_word = true,
                None => line_rows.push(row),
            }
        }
    }
    (line_rows, has_word)
}

// Tạo nội dung file .lrc
// rows: (chữ hiển thị, lời gốc còn dấu "/") ; blocks: (chữ, bắt đầu, kết thúc, dòng số mấy)
pub fn build(rows: &[(String, String)], blocks: &[(String, f32, f32, usize)], word_by_word: bool) -> String {
    let mut by_row = vec![Vec::new(); rows.len()];
    for block in blocks {
        if let Some(list) = by_row.get_mut(block.3) {
            list.push(block);
        }
    }
    // Mỗi dòng đã có giờ: (bắt đầu, kết thúc, dòng số mấy), xếp theo thời gian
    let mut timed = Vec::new();
    for (row, list) in by_row.iter_mut().enumerate() {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(first) = list.first() {
            let end = list.iter().map(|b| centis(b.2)).max().unwrap_or(0);
            timed.push((centis(first.1), end, row));
        }
    }
    timed.sort();

    let mut out = String::new();
    for (i, &(start, end, row)) in timed.iter().enumerate() {
        let (line, raw) = &rows[row];
        let list = &by_row[row];
        // Chữ nào là chữ cuối của một từ (phía sau có dấu cách)
        let word_ends: Vec<bool> = raw
            .split_whitespace()
            .flat_map(|word| {
                let parts = word.split('/').filter(|p| !p.is_empty()).count();
                (0..parts).map(move |k| k + 1 == parts)
            })
            .collect();
        // Dòng record Line by line (cả câu 1 khối) không có giờ từng chữ: ghi như LRC chuẩn
        let tagged = word_by_word && !(list.len() == 1 && list[0].0 == *line && word_ends.len() > 1);

        out.push_str(&format!("[{}]", format_time(start)));
        if tagged {
            let matches = word_ends.len() == list.len();
            for (n, block) in list.iter().enumerate() {
                out.push_str(&format!("<{}>{}", format_time(centis(block.1)), block.0));
                let Some(next) = list.get(n + 1) else { break };
                if !matches || word_ends[n] {
                    out.push(' ');
                }
                if centis(block.2) < centis(next.1) {
                    out.push_str(&format!("<{}>", format_time(centis(block.2)))); // khoảng nghỉ
                }
            }
            out.push_str(&format!("<{}>\n", format_time(end)));
        } else {
            out.push_str(line);
            out.push('\n');
            // Dòng trống báo chỗ câu kết thúc (câu sau chồng lên thì không ghi được)
            if timed.get(i + 1).map_or(true, |next| end <= next.0) {
                out.push_str(&format!("[{}]\n", format_time(end)));
            }
        }
    }
    out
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

    #[test]
    fn export_then_import() {
        let rows = vec![("Xin beautiful".to_string(), "Xin beau/ti/ful".to_string()), ("mot hai".to_string(), "mot hai".to_string())];
        let b = |t: &str, s, e, r| (t.to_string(), s, e, r);
        let blocks = vec![b("Xin", 1.0, 1.25, 0), b("beau", 1.5, 2.0, 0), b("ti", 2.0, 2.5, 0), b("ful", 3.0, 3.5, 0), b("mot", 61.0, 62.0, 1), b("hai", 62.0, 70.0, 1)];

        let lines = parse(&build(&rows, &blocks, true));
        assert_eq!(lines[0].text, "Xin beau/ti/ful");
        assert_eq!(lines[0].words, vec![(1.0, 1.25), (1.5, 2.0), (2.0, 2.5), (3.0, 3.5)]);
        assert_eq!(lines[1].words, vec![(61.0, 62.0), (62.0, 70.0)]);

        let text = build(&rows, &blocks, false);
        assert_eq!(text, "[00:01.00]Xin beautiful\n[00:03.50]\n[01:01.00]mot hai\n[01:10.00]\n");
        assert_eq!(parse(&text)[1].end, 70.0);
    }

    #[test]
    fn detects_record_modes() {
        let row = |t: &str| (t.to_string(), t.to_string());
        let rows = vec![row("mot hai"), row("ba bon"), row("nam")];
        assert_eq!(modes(&rows, &[(0, None), (2, None)]), (vec![0], false));
        assert_eq!(modes(&rows, &[(1, Some(0)), (1, Some(1)), (2, None)]), (vec![], true));
        assert_eq!(modes(&rows, &[(0, None), (1, Some(0))]), (vec![0], true));
    }

    #[test]
    fn whole_line_block_stays_a_plain_line() {
        let rows = vec![("mot hai".to_string(), "mot hai".to_string())];
        let blocks = vec![("mot hai".to_string(), 5.0, 9.0, 0)];
        assert_eq!(build(&rows, &blocks, true), "[00:05.00]mot hai\n[00:09.00]\n");
    }
}
