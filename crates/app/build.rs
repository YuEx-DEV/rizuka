fn main() {
    println!("cargo:rerun-if-changed=../../assets/rizuka.ico");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        let ico_path = std::path::Path::new("../../assets/rizuka.ico");
        if ico_path.exists() {
            res.set_icon("../../assets/rizuka.ico");
        }
        res.set("ProductName", "Rizuka");
        res.set("FileDescription", "Rizuka — Mixer Audio, Voice Changer & Soundboard");
        res.set("CompanyName", "Rizu / Yuuka");
        res.set("LegalCopyright", "Copyright (c) 2026 Rizu / Yuuka");
        res.set("OriginalFilename", "Rizuka.exe");
        res.set("InternalName", "Rizuka");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Gagal menyematkan metadata/ikon Windows: {e}");
        }
    }
}
