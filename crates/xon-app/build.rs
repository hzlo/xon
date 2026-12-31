fn main() {
    #[cfg(windows)]
    {
        let icon_path = "assets/icon.ico";
        println!("cargo:rerun-if-changed={icon_path}");
        if std::path::Path::new(icon_path).exists() {
            let mut res = tauri_winres::WindowsResource::new();
            res.set_icon_with_id(icon_path, "1");
            if let Err(err) = res.compile() {
                panic!("failed to compile Windows icon resource: {err}");
            }
        }
    }
}
