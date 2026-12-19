// build.rs - Copy scripts folder to output directory
use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let out_dir = env::var("OUT_DIR").unwrap();
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();

    // Copy scripts folder to OUT_DIR (which is target/release/build/.../out)
    // Also copy to target/release for easier access
    let scripts_src = Path::new(&manifest_dir)
        .join("..")
        .join("..")
        .join("scripts");
    let scripts_dst_out = Path::new(&out_dir).join("scripts");
    let scripts_dst_release = Path::new(&manifest_dir)
        .join("..")
        .join("..")
        .join("target")
        .join("release")
        .join("scripts");

    if scripts_src.exists() {
        // Copy to OUT_DIR
        if let Err(e) = copy_dir_all(&scripts_src, &scripts_dst_out) {
            eprintln!("Warning: Failed to copy scripts to OUT_DIR: {}", e);
        }

        // Copy to target/release/scripts
        if let Err(e) = copy_dir_all(&scripts_src, &scripts_dst_release) {
            eprintln!("Warning: Failed to copy scripts to target/release: {}", e);
        }
    }

    // Also copy the DLLs and other assets
    let target_release = Path::new(&manifest_dir)
        .join("..")
        .join("..")
        .join("target")
        .join("release");
    let ime_tsf_dll = target_release.join("ime_tsf.dll");
    let installer_exe = target_release.join("samoyed-ime-installer.exe");

    // Copy to OUT_DIR for bundling
    if ime_tsf_dll.exists() {
        let _ = fs::copy(&ime_tsf_dll, scripts_dst_out.join("ime_tsf.dll"));
    }
    if installer_exe.exists() {
        let _ = fs::copy(
            &installer_exe,
            scripts_dst_out.join("samoyed-ime-installer.exe"),
        );
    }

    // Re-run if scripts folder changes
    println!("cargo:rerun-if-changed=../../scripts");
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());

        if ty.is_dir() {
            copy_dir_all(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}
