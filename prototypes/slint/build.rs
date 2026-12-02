fn main() {
    println!("cargo:rerun-if-env-changed=SPOOLCUT_SLINT_BUILD_REVISION");
    let revision = std::env::var("SPOOLCUT_SLINT_BUILD_REVISION")
        .unwrap_or_else(|_| "unversioned-local-build".into());
    assert!(
        revision == "unversioned-local-build"
            || (revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit())),
        "SPOOLCUT_SLINT_BUILD_REVISION must contain a full Git revision"
    );
    println!("cargo:rustc-env=SPOOLCUT_SLINT_SOURCE_ID=SpoolCut-Slint-V2-Source={revision}");
    slint_build::compile("ui/editor.slint").expect("compile editor UI");
}
