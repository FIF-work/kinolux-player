use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/kinolux.ico");
    println!("cargo:rerun-if-changed=assets/kinolux.rc");
    println!("cargo:rerun-if-changed=assets/kinolux.manifest");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_src = manifest_dir.join("assets").join("kinolux.ico");
    let rc_src = manifest_dir.join("assets").join("kinolux.rc");
    let man_src = manifest_dir.join("assets").join("kinolux.manifest");

    if !ico_src.exists() || !rc_src.exists() {
        return;
    }

    // Copy into ASCII OUT_DIR because MinGW windres can choke on non-ASCII paths.
    // The manifest defaults to `asInvoker` so startup never prompts UAC and Explorer
    // drag-and-drop works without UIPI blocking; driver writes elevate on demand at runtime.
    let ico_dst = out_dir.join("kinolux.ico");
    let rc_dst = out_dir.join("kinolux.rc");
    let man_dst = out_dir.join("kinolux.manifest");
    let obj_dst = out_dir.join("kinolux_icon.o");
    fs::copy(&ico_src, &ico_dst).expect("copy kinolux.ico to OUT_DIR");
    fs::copy(&rc_src, &rc_dst).expect("copy kinolux.rc to OUT_DIR");
    if man_src.exists() {
        fs::copy(&man_src, &man_dst).expect("copy kinolux.manifest to OUT_DIR");
    }

    let output = Command::new("windres")
        .arg("--preprocessor=cmd")
        .arg("--preprocessor-arg=/c")
        .arg("--preprocessor-arg=type")
        .arg("-i")
        .arg("kinolux.rc")
        .arg("-o")
        .arg("kinolux_icon.o")
        .arg("-O")
        .arg("coff")
        .current_dir(&out_dir)
        .output();

    match output {
        Ok(o) if o.status.success() && obj_dst.exists() => {
            println!("cargo:rustc-link-arg-bins={}", obj_dst.display());
            println!("cargo:warning=Embedded Windows icon from kinolux.ico");
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            println!("cargo:warning=windres failed ({}): {}", o.status, err.trim());
        }
        Err(e) => {
            println!("cargo:warning=windres not available ({e}); exe icon not embedded");
        }
    }
}
