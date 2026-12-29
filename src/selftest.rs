// Kiểm tra tự động cho phần export (chạy bằng `cargo test`)
use crate::formats::{self, AudioSource, VideoLayer};
use crate::preview::Line;
use crate::render::{Job, Renderer};
use crate::{subtitles, LyricRow};
use serde_json::json;
use slint::VecModel;
use std::io::Write;
use std::process::{Command, Stdio};

fn row(raw: &str) -> LyricRow {
    LyricRow { id: 0, has_signal: false, has_indicator: false, character: "".into(), line: raw.replace('/', "").into(), raw: raw.into(), selected: false }
}

#[test]
fn subtitles() {
    let rows = VecModel::from(vec![row("Hel/lo world"), row("Bye")]);
    let blocks = vec![
        ("Hel".to_string(), 1.0, 1.5, 0),
        ("lo".to_string(), 1.5, 2.0, 0),
        ("world".to_string(), 2.5, 3.0, 0),
        ("Bye".to_string(), 5.0, 6.25, 1),
    ];
    let srt = subtitles::build_srt(&rows, &blocks);
    println!("{srt}");
    assert_eq!(srt, "1\n00:00:01,000 --> 00:00:03,000\nHello world\n\n2\n00:00:05,000 --> 00:00:06,250\nBye\n");
    let ass = subtitles::build_ass(&rows, &blocks, 1920, 1080);
    println!("{ass}");
    assert!(ass.contains("PlayResX: 1920"));
    assert!(ass.ends_with("Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\k50}Hel{\\k50}lo {\\k50}{\\k50}world\nDialogue: 0,0:00:05.00,0:00:06.25,Default,,0,0,0,,{\\k125}Bye"));
}

fn job(width: u32, height: u32, image: Option<std::path::PathBuf>) -> Job {
    let data = json!({
        "basic": {"res_w": width, "res_h": height, "line1_x": width / 2, "line1_y": height - 180, "line2_x": width / 2, "line2_y": height - 80, "align_mode": 0, "step_in": 1500, "step_out": 1500},
        "advanced": {"cd_count": 3, "cd_duration": 3000, "cd2_count": 3, "cd2_duration": 3000, "cd_x": 130, "cd_y": height - 300, "cd_size": 50, "cd_stroke_w": 2, "cd_fill": "#ffffff", "cd_stroke": "#000000", "cd_color_mode": 0},
        "stroke_fx": {"unsung_w": 6, "sung_w": 6},
        "layers": {"image": {"x": width / 2, "y": height / 2, "scale_x": 100, "scale_y": 100, "opacity": 100}, "logo": {}, "video": {}},
        "characters": [{"name": "Default", "settings": {"font": "Noto Sans", "size": 64, "bold": true, "aspect": 100, "unsung_fill": "#ffffff", "unsung_stroke": "#000000", "sung_fill": "#ffff00", "sung_stroke": "#000000", "ci_size": 40, "ci_stroke": 2}}],
    });
    let seg = |p: &str, t: &str, a: f32, b: f32| (p.to_string(), t.to_string(), a, b);
    let lines = vec![
        Line { text: "Hello world".into(), character: "Default".into(), signal: true, indicator: true, segments: vec![seg("", "Hello", 5.0, 6.0), seg("Hello ", "world", 6.0, 7.0)] },
        Line { text: "Second line".into(), character: "Default".into(), signal: false, indicator: false, segments: vec![seg("", "Second", 7.5, 8.5), seg("Second ", "line", 8.5, 9.5)] },
    ];
    Job { ffmpeg: "ffmpeg".into(), data, lines: [lines, Vec::new()], width, height, image, logo: None, background: None }
}

#[test]
fn render_and_encode() {
    let dir = std::env::temp_dir().join("fkm_test");
    std::fs::create_dir_all(&dir).unwrap();
    // ảnh nền thử
    let bg = dir.join("bg.png");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360", "-frames:v", "1"]).arg(&bg).status().unwrap().success());

    let (w, h) = (640u32, 360u32);
    let mut r = Renderer::new(job(w, h, Some(bg.clone()))).unwrap();
    // lưu một khung giữa lúc hát để xem bằng mắt
    for (name, t) in [("early", 3.0f32), ("mid", 6.5), ("late", 8.7)] {
        let frame = r.frame(t).to_vec();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in frame.chunks_exact(4) {
            let a = px[3] as u32;
            // đặt lên nền xám để thấy trong suốt
            for c in 0..3 {
                ppm.push(((px[c] as u32 * a + 90 * (255 - a)) / 255) as u8);
            }
        }
        std::fs::write(dir.join(format!("{name}.ppm")), ppm).unwrap();
    }
    assert_eq!(r.frame(0.0).len(), (w * h * 4) as usize);

    // Mã hóa thật bằng ffmpeg: alpha (VP9) và không alpha (H.264 + Key Color)
    let caps = formats::detect("ffmpeg");
    println!("ffmpeg={} gpu={:?} nvenc_problem={}", caps.ffmpeg, caps.gpu.keys().collect::<Vec<_>>(), caps.nvenc_problem);
    assert!(caps.ffmpeg);
    for id in ["vp9_alpha", "h264", "prores4444", "png_seq"] {
        let Some(format) = formats::all_formats().into_iter().find(|f| f.id == id) else { continue };
        if !caps.encoders.contains(&format.encoder) {
            println!("skip {id}: no encoder");
            continue;
        }
        let out = if format.sequence { dir.join("seq_%06d.png") } else { dir.join(format!("out_{id}{}", format.ext)) };
        let key = (!format.alpha).then_some((0, 255, 0));
        let cmd = formats::build_command("ffmpeg", &format, w, h, "30/1", out.to_str().unwrap(), key, None, None, 0);
        println!("{}", cmd.join(" "));
        let mut renderer = Renderer::new(Job { background: key, ..job(w, h, Some(bg.clone())) }).unwrap();
        let mut child = Command::new(&cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for n in 0..(10 * 30) {
            stdin.write_all(renderer.frame(n as f32 / 30.0)).unwrap();
        }
        drop(stdin);
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success(), "{id}: {}", String::from_utf8_lossy(&result.stderr));
        println!("{id}: ok");
    }
}

#[test]
fn export_video() {
    let dir = std::env::temp_dir().join("fkm_test");
    std::fs::create_dir_all(&dir).unwrap();
    let video = dir.join("src.mp4");
    let music = dir.join("music.wav");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=1280x720:r=25:d=12", "-f", "lavfi", "-i", "sine=d=12", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]).arg(&video).status().unwrap().success());
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=330:d=12"]).arg(&music).status().unwrap().success());
    assert!(formats::probe_fps("ffmpeg", video.to_str().unwrap()).unwrap() > 24.9);
    assert!(formats::probe_duration("ffmpeg", video.to_str().unwrap()).unwrap() > 11.0);

    let caps = formats::detect("ffmpeg");
    let format = formats::all_formats().into_iter().find(|f| f.id == "h264").unwrap();
    let audio = formats::audio_args_for(&format, &caps.encoders).unwrap();
    let (w, h) = (640u32, 360u32);
    for (name, layer, source) in [
        ("plain", None, AudioSource::Video),
        ("layer", Some(VideoLayer { x: 200, y: 180, scale_x: 50, scale_y: 50, opacity: 80 }), AudioSource::Music(music.to_str().unwrap())),
    ] {
        let out = dir.join(format!("video_{name}.mp4"));
        let cmd = formats::build_video_command("ffmpeg", &format, w, h, "30/1", video.to_str().unwrap(), out.to_str().unwrap(), 10.0, Some((source, &audio)), 0, layer, Some((4, 320)));
        println!("{}", cmd.join(" "));
        let mut renderer = Renderer::new(job(w, h, None)).unwrap();
        let mut child = Command::new(&cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let writer = std::thread::spawn(move || {
            for n in 0..(10 * 30) {
                stdin.write_all(renderer.frame(n as f32 / 30.0)).unwrap();
            }
        });
        let result = child.wait_with_output().unwrap();
        writer.join().unwrap();
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        let pngs = result.stdout.windows(8).filter(|w| *w == b"IEND\xaeB`\x82").count();
        println!("{name}: ok, {pngs} preview pictures");
        assert!(pngs >= 20);
    }
}

#[test]
fn custom_ffmpeg() {
    assert_eq!(formats::system_ffmpeg().as_deref(), Some("ffmpeg"));
    assert!(!formats::verify_ffmpeg("/nonexistent/ffmpeg"));
    assert!(!formats::verify_ffmpeg("/bin/ls"));
    // một ffmpeg do người dùng thêm (ở đây là bản sao) dò và dùng được như bình thường
    let real = String::from_utf8(Command::new("which").arg("ffmpeg").output().unwrap().stdout).unwrap();
    let copy = std::env::temp_dir().join("fkm_custom").join("my-ffmpeg");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(real.trim(), &copy).unwrap();
    let path = copy.to_str().unwrap();
    assert!(formats::verify_ffmpeg(path));
    let caps = formats::detect(path);
    assert!(caps.ffmpeg && caps.encoders.contains("libx264"));
    assert!(!formats::detect("/nonexistent/ffmpeg").ffmpeg);
}
