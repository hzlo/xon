fn main() {
    #[cfg(windows)]
    {
        let icon_path = "../../src-tauri/icons/icon.ico";
        println!("cargo:rerun-if-changed={icon_path}");
        if std::path::Path::new(icon_path).exists() {
            let mut res = tauri_winres::WindowsResource::new();
            res.set_icon(icon_path);
            if let Err(err) = res.compile() {
                panic!("failed to compile Windows icon resource: {err}");
            }
        }
    }
}
