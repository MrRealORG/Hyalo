//! Windows resources: the Danger OS icon (id 1, also used for the tray and windows) and the version block Windows shows in
//! Task Manager / Properties. Compiled with rc.exe (MSVC) or windres (GNU) through embed-resource.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/res/logo-suite.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = dir.join("../shared/res/logo-suite.ico");
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".into());
    let n: Vec<u32> = ver.split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    let commas = format!("{},{},{},0", n.first().unwrap_or(&0), n.get(1).unwrap_or(&0), n.get(2).unwrap_or(&0));
    let rc = format!(
        "1 ICON \"{}\"\n1 VERSIONINFO\nFILEVERSION {commas}\nPRODUCTVERSION {commas}\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"CompanyName\", \"Danger OS\"\n      VALUE \"FileDescription\", \"Danger OS Widgets\"\n      VALUE \"FileVersion\", \"{ver}\"\n      VALUE \"LegalCopyright\", \"MIT License\"\n      VALUE \"OriginalFilename\", \"DangerOS-Widgets.exe\"\n      VALUE \"ProductName\", \"Danger OS\"\n      VALUE \"ProductVersion\", \"{ver}\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x0409, 0x04B0\n  END\nEND\n",
        icon.display().to_string().replace('\\', "/")
    );
    let path = out.join("res.rc");
    std::fs::write(&path, rc).expect("write res.rc");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    match embed_resource::compile(&path, embed_resource::NONE).manifest_optional() {
        Ok(()) => {}
        // The Linux cross-check (cargo check, no windres) goes on without resources; a real Windows build must have them.
        Err(e) if !msvc => println!("cargo:warning=resources not compiled ({e}); the exe has no icon"),
        Err(e) => panic!("resources: {e}"),
    }
}
