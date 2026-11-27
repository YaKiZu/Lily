fn main() {
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_windows_icon();
    }
}

#[cfg(windows)]
fn embed_windows_icon() {
    use std::env;
    use std::path::PathBuf;

    println!("cargo:rerun-if-changed=assets/icon.ico");
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Lily")
            .set("FileDescription", "Lily");
        res.compile_for("lily")
            .unwrap_or_else(|err| panic!("failed to embed Windows icon resource: {err}"));
        return;
    }

    // GNU `windres` splits unquoted `-I<dir>` paths containing spaces inside its preprocessor
    // invocation; invoke `windres` directly from `CARGO_MANIFEST_DIR` with a relative icon path
    // so paths with spaces (e.g. `Projet 5`) compile reliably.
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let rc_path = out_dir.join("lily_res.rc");
    let obj_path = out_dir.join("lily_res.o");
    std::fs::write(&rc_path, "1 ICON \"assets/icon.ico\"\n")
        .unwrap_or_else(|err| panic!("failed to write {}: {err}", rc_path.display()));

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
    let mut cmd = std::process::Command::new(&windres);
    cmd.current_dir(&manifest_dir);
    match target_arch.as_str() {
        "x86_64" => {
            cmd.args(["--target", "pe-x86-64"]);
        }
        "x86" => {
            cmd.args(["--target", "pe-i386"]);
        }
        _ => {}
    }
    cmd.args(["-O", "coff", "-i"])
        .arg(&rc_path)
        .arg("-o")
        .arg(&obj_path);
    let output = cmd
        .output()
        .unwrap_or_else(|err| panic!("failed to run {windres}: {err}"));
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!("{windres} failed ({}): {stderr}", output.status);
    }
    println!("cargo:rustc-link-arg-bin=lily={}", obj_path.display());
}
