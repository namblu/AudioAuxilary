fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=src/web");

    #[cfg(target_os = "windows")]
    {
        if std::path::Path::new("assets/icon.ico").exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/icon.ico");
            res.set("ProductName", "Audio Auxilary");
            res.set("FileDescription", "Audio Auxilary - LAN audio streaming");
            res.set("CompanyName", "Audio Auxilary");
            res.set("LegalCopyright", "MIT License");
            let _ = res.compile();
        }
    }
}
