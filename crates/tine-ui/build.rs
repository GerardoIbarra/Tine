use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir
        .join("../../data")
        .canonicalize()
        .expect("data directory must exist");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let ui_out_dir = out_dir.join("ui");
    fs::create_dir_all(&ui_out_dir).expect("failed to create OUT_DIR/ui");

    let blp_files = ["ui/window.blp", "ui/repo_view.blp", "ui/personal_stats.blp"];

    println!(
        "cargo:rerun-if-changed={}",
        data_dir.join("resources.gresource.xml").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        data_dir.join("style.css").display()
    );

    fs::copy(data_dir.join("style.css"), out_dir.join("style.css"))
        .expect("failed to copy style.css into OUT_DIR");

    for rel in blp_files {
        let src = data_dir.join(rel);
        println!("cargo:rerun-if-changed={}", src.display());

        let dst = out_dir.join(rel).with_extension("ui");
        compile_blueprint(&src, &dst);
    }

    let gresource_xml = data_dir.join("resources.gresource.xml");
    let gresource_out = out_dir.join("tine.gresource");

    let status = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(&out_dir)
        .arg("--target")
        .arg(&gresource_out)
        .arg(&gresource_xml)
        .status()
        .expect(
            "failed to run `glib-compile-resources`. Install `libglib2.0-dev-bin` (part of `libgtk-4-dev`).",
        );

    assert!(
        status.success(),
        "`glib-compile-resources` exited with status {status}"
    );
}

fn compile_blueprint(src: &Path, dst: &Path) {
    let status = Command::new("blueprint-compiler")
        .arg("compile")
        .arg("--output")
        .arg(dst)
        .arg(src)
        .status()
        .unwrap_or_else(|err| {
            panic!(
                "failed to run `blueprint-compiler` ({err}).\n\
                 On Debian 12 (Bookworm), either install `blueprint-compiler` from source \
                 or build with Flatpak. See docs/DEV_DEBIAN12.md for exact commands."
            )
        });

    assert!(
        status.success(),
        "`blueprint-compiler` failed on {} with status {status}",
        src.display()
    );
}
