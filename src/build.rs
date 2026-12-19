// Chỉ chạy khi build cho Windows: nhúng icon vào file .exe
// (để Explorer, bản portable và taskbar có icon)
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/windows/FastKaraMaker.ico");
        res.set("ProductName", "FastKaraMaker");
        res.set("FileDescription", "FastKaraMaker");
        if let Err(e) = res.compile() {
            panic!("Cannot embed the Windows icon: {e}");
        }
    }
    println!("cargo:rerun-if-changed=packaging/windows/FastKaraMaker.ico");
}
