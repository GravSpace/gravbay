//! Build script embedding Windows icon and version metadata into `gravbay.exe`.

fn main() {
    #[cfg(windows)]
    {
        if let Err(err) = embed_windows_resources() {
            eprintln!("cargo:warning=failed to embed Windows resources: {err}");
        }
    }
}

#[cfg(windows)]
fn embed_windows_resources() -> Result<(), std::io::Error> {
    let icon = "../../assets/icons/gravbay.ico";
    println!("cargo:rerun-if-changed={icon}");
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon)
        .set("ProductName", "Gravbay")
        .set(
            "FileDescription",
            "Native cross-platform file transfer client",
        )
        .set("CompanyName", "Gravbay Contributors")
        .set("LegalCopyright", "Copyright 2026 Gravbay Contributors")
        .set("OriginalFilename", "gravbay.exe");
    res.compile()
}
