fn main() {
    println!("cargo:rerun-if-changed=assets/AppIcon.png");
    #[cfg(target_os = "windows")]
    {
        let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
        let icon = output.join("AppIcon.ico");
        image::open("assets/AppIcon.png")
            .expect("app icon")
            .thumbnail_exact(256, 256)
            .save(&icon)
            .expect("encode .ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().expect("icon path"))
            .set("ProductName", "MiLoadly")
            .set("FileDescription", "MiLoadly desktop")
            .set("OriginalFilename", "MiLoadly.exe");
        res.compile().expect("Windows application resources");
    }
}
