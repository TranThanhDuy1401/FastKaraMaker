// Nhạc đi qua ffmpeg: đổi tốc độ (atempo) mà giữ nguyên cao độ
use rodio::{ChannelCount, SampleRate, Source};
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

pub struct Stretched {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Stretched {
    pub fn open(path: &Path, start: f32, mut rate: f32) -> Option<Stretched> {
        // atempo chỉ nhận từ 0.5 trở lên, chậm hơn thì nối nhiều bộ lọc
        let mut filter = String::new();
        while rate < 0.5 {
            filter.push_str("atempo=0.5,");
            rate /= 0.5;
        }
        filter.push_str(&format!("atempo={rate}"));
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", &start.to_string(), "-i"])
            .arg(path)
            .args(["-vn", "-af", &filter, "-ac", "2", "-ar", "48000", "-f", "f32le", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let out = BufReader::new(child.stdout.take()?);
        Some(Stretched { child, out })
    }
}

// Mỗi lần gọi trả về 1 mẫu âm thanh
impl Iterator for Stretched {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let mut b = [0; 4];
        self.out.read_exact(&mut b).ok()?;
        Some(f32::from_le_bytes(b))
    }
}

// Cho rodio biết định dạng âm thanh
impl Source for Stretched {
    fn current_span_len(&self) -> Option<usize> { None }
    fn channels(&self) -> ChannelCount { ChannelCount::new(2).unwrap() }
    fn sample_rate(&self) -> SampleRate { SampleRate::new(48000).unwrap() }
    fn total_duration(&self) -> Option<Duration> { None }
}

// Bỏ nguồn nhạc cũ thì tắt luôn ffmpeg của nó
impl Drop for Stretched {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
