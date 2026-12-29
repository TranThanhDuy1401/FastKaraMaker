// Chuỗi song ngữ cho phần Rust (phần giao diện dùng Tr trong tr.slint)
use std::sync::atomic::{AtomicBool, Ordering};

static VI: AtomicBool = AtomicBool::new(false);

pub fn set_vi(on: bool) {
    VI.store(on, Ordering::Relaxed);
}

pub fn vi() -> bool {
    VI.load(Ordering::Relaxed)
}

pub fn tr(en: &'static str, vi_text: &'static str) -> &'static str {
    if vi() { vi_text } else { en }
}

// Giống format! nhưng chọn mẫu theo ngôn ngữ
#[macro_export]
macro_rules! trf {
    ($en:literal, $vi:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::vi() { format!($vi $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

// Nhãn lấy từ bảng cài đặt và mô tả định dạng: tra theo chuỗi tiếng Anh
pub fn label(en: &str) -> &str {
    if !vi() {
        return en;
    }
    match en {
        "Based on the line" => "Theo dòng chữ",
        "Custom" => "Tùy chỉnh",
        "Line 1 X" => "Dòng 1 X",
        "Line 1 Y" => "Dòng 1 Y",
        "Line 2 X" => "Dòng 2 X",
        "Line 2 Y" => "Dòng 2 Y",
        "Text alignment" => "Căn chữ",
        "Both Center" => "Cả hai ở giữa",
        "Line 1 Left - Line 2 Right" => "Dòng 1 trái - Dòng 2 phải",
        "Time" => "Thời gian",
        "Step in" => "Thời gian xuất hiện",
        "Step out" => "Thời gian biến mất",
        "Key Color" => "Màu tách nền",
        "Preview" => "Xem trước",
        "Key color" => "Màu tách nền",
        "Background preview" => "Xem trước nền",
        "Type" => "Kiểu",
        "Transparent" => "Trong suốt",
        "Black" => "Đen",
        "Custom Color" => "Màu tùy chỉnh",
        "Color" => "Màu",
        "Font" => "Phông chữ",
        "Font name" => "Tên phông chữ",
        "Bold" => "Đậm",
        "Italic" => "Nghiêng",
        "Aspect" => "Tỉ lệ ngang",
        "Size" => "Kích cỡ",
        "Unsung lyrics" => "Lời chưa hát",
        "Sung lyrics" => "Lời đã hát",
        "Fill" => "Màu chữ",
        "Stroke" => "Viền",
        "Stroke width" => "Độ dày viền",
        "Advanced stroke" => "Viền nâng cao",
        "Stroke angle" => "Góc viền",
        "Duration" => "Thời lượng",
        "Number of signals" => "Số lượng tín hiệu",
        "Direction" => "Hướng chạy",
        "Left to Right" => "Trái sang phải",
        "Right to Left" => "Phải sang trái",
        "Default" => "Mặc định",
        "Custom Image" => "Ảnh tùy chỉnh",
        "Countdown Numbers" => "Số đếm ngược",
        "Countdown Numbers (Line)" => "Số đếm ngược (theo dòng)",
        "Image" => "Ảnh",
        "Font (Numbers)" => "Phông (của số)",
        "Size (Numbers)" => "Kích cỡ (của số)",
        "Size (circle)" => "Kích cỡ (hình tròn)",
        "Custom color" => "Màu tùy chỉnh",
        "Same as character" => "Theo nhân vật",
        "Stroke color" => "Màu viền",
        "Transition" => "Hiệu ứng chuyển tiếp",
        "None" => "Không",
        "Fade" => "Mờ dần",
        "Countdown Signal - Line 1" => "Đếm ngược - Dòng 1",
        "Countdown Signal - Line 2" => "Đếm ngược - Dòng 2",
        "X offset" => "Độ lệch X",
        "Y offset" => "Độ lệch Y",
        "Character Indicator" => "Chỉ báo nhân vật",
        "Alignment" => "Căn lề",
        "Left" => "Trái",
        "Right" => "Phải",
        "Position" => "Vị trí",
        "Scale" => "Thu phóng",
        "Scale X (%)" => "Tỉ lệ X (%)",
        "Scale Y (%)" => "Tỉ lệ Y (%)",
        "Lock ratio" => "Khóa tỉ lệ",
        "Transparency" => "Độ trong suốt",
        "Transparency (%)" => "Độ trong suốt (%)",
        "Small files. Best for Shotcut and Kdenlive. DaVinci Resolve (Linux free) cannot read it. Edges are a little softer because the color is stored at half resolution." => "Tệp nhỏ. Hợp nhất với Shotcut và Kdenlive. DaVinci Resolve (Linux miễn phí) không đọc được. Viền hơi mềm vì màu lưu ở nửa độ phân giải.",
        "Older codec, kept as a fallback for Shotcut and Kdenlive." => "Codec cũ, giữ để dự phòng cho Shotcut và Kdenlive.",
        "Large files, cleanest edges. Use this for DaVinci Resolve. Also works in Shotcut and Kdenlive." => "Tệp lớn, viền sạch nhất. Dùng cho DaVinci Resolve, cũng chạy trong Shotcut và Kdenlive.",
        "Lossless and big. Opens in Shotcut and Kdenlive. DaVinci Resolve does not list it as supported." => "Không mất chất lượng, tệp lớn. Mở được trong Shotcut và Kdenlive. DaVinci Resolve không ghi là hỗ trợ.",
        "Lossless and very large. DaVinci Resolve can read it." => "Không mất chất lượng, tệp rất lớn. DaVinci Resolve đọc được.",
        "A folder with one PNG image per frame. The biggest and slowest option; use it only if nothing else works. No audio." => "Thư mục chứa mỗi khung hình một ảnh PNG. Nặng và chậm nhất; chỉ dùng khi các cách khác không được. Không có âm thanh.",
        "Plays almost everywhere. DaVinci Resolve (Linux free) cannot read H.264." => "Phát được hầu như mọi nơi. DaVinci Resolve (Linux miễn phí) không đọc được H.264.",
        "Smaller than H.264 but slower to encode. DaVinci Resolve (Linux free) cannot read it." => "Nhỏ hơn H.264 nhưng mã hóa chậm hơn. DaVinci Resolve (Linux miễn phí) không đọc được.",
        "Small files. Good for Shotcut and Kdenlive." => "Tệp nhỏ. Tốt cho Shotcut và Kdenlive.",
        "High quality, large files. A good choice for DaVinci Resolve with a Key Color." => "Chất lượng cao, tệp lớn. Hợp với DaVinci Resolve khi dùng màu tách nền.",
        "Lighter than ProRes. DaVinci Resolve (Linux free) can read it." => "Nhẹ hơn ProRes. DaVinci Resolve (Linux miễn phí) đọc được.",
        "10-bit version of DNxHR HQ. DaVinci Resolve (Linux free) can read it." => "Bản 10-bit của DNxHR HQ. DaVinci Resolve (Linux miễn phí) đọc được.",
        "Screen resolution" => "Độ phân giải màn hình",
        "Width" => "Rộng",
        "Height" => "Cao",
        "Layout" => "Bố cục",
        "Right to left reading order" => "Đọc từ phải sang trái",
        _ => en,
    }
}
