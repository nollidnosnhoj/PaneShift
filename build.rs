fn main() {
    println!("cargo:rerun-if-changed=src/win/paneshift.ico");
    println!("cargo:rerun-if-changed=src/win/paneshift.rc");
    println!("cargo:rerun-if-changed=src/win/LICENSE-LUCIDE");
    embed_resource::compile_for(
        "src/win/paneshift.rc",
        ["paneshift", "setup"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("compile PaneShift icon with the Windows SDK");
    let manifest = std::path::Path::new("app.manifest").canonicalize().unwrap();
    println!("cargo:rerun-if-changed=app.manifest");
    // GPUI supplies RT_MANIFEST #1 (PerMonitorV2, asInvoker) to the app.
    // The standalone probe doesn't link GPUI and still needs its own manifest.
    println!("cargo:rustc-link-arg-bin=native-probe=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bin=setup=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=setup=/MANIFESTINPUT:{}",
        manifest.display()
    );
    println!(
        "cargo:rustc-link-arg-bin=native-probe=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
