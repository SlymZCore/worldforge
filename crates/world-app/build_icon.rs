/// Gives the exe the icon of the page. Without `windres` the program is built all the same, with no icon.
/// For `build.rs`: `include!("build_icon.rs");` then `embed_icon();` in `main`.
fn embed_icon() {
    use std::path::Path;

    let icon = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../static/favicon.ico");
    println!("cargo:rerun-if-changed=build_icon.rs");
    println!("cargo:rerun-if-changed={}", icon.display());
    let target = std::env::var("TARGET").unwrap();
    if !target.contains("windows-gnu") {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap();
    let (script, object) = (Path::new(&out).join("icon.rc"), Path::new(&out).join("icon.o"));
    // Copied first: the script then names no path, whose spaces and accents could be misread.
    std::fs::copy(&icon, Path::new(&out).join("icon.ico")).unwrap();
    std::fs::write(&script, "1 ICON \"icon.ico\"\n").unwrap();
    let arch = target.split('-').next().unwrap();
    let done = [format!("{arch}-w64-mingw32-windres"), "windres".to_string()].iter().any(|windres| {
        std::process::Command::new(windres)
            .current_dir(&out)
            .args(["icon.rc", "-O", "coff", "-o", "icon.o"])
            .status()
            .is_ok_and(|s| s.success())
    });
    if done {
        println!("cargo:rustc-link-arg-bins={}", object.display());
    } else {
        println!("cargo:warning=windres introuvable : programme sans icône");
    }
}
