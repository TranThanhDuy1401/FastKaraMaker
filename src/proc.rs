// Tạo lệnh chạy chương trình ngoài (ffmpeg, ffprobe...).
// Trên Windows, app không có cửa sổ console nên mỗi lần chạy chương trình con
// Windows sẽ tự mở một cửa sổ đen nháy lên. Cờ CREATE_NO_WINDOW chặn việc đó.
use std::ffi::OsStr;
use std::process::Command;

pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)] // chỉ Windows mới cần mut (đặt cờ ẩn cửa sổ console)
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
