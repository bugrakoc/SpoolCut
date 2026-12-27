//! Compile against the installed FFmpeg headers so Rust never assumes a
//! particular libavformat structure layout.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=src/remux.c");
    println!("cargo:rerun-if-env-changed=SPOOLCUT_FFMPEG_PREFIX");
    let mut build = cc::Build::new();
    if env::var("TARGET").unwrap() == "x86_64-pc-windows-msvc" {
        let prefix = env::var_os("SPOOLCUT_FFMPEG_PREFIX")
            .expect("Set SPOOLCUT_FFMPEG_PREFIX to the MSYS2 UCRT64 directory");
        let out = env::var_os("OUT_DIR").unwrap();
        msvc_imports(Path::new(&prefix), Path::new(&out));
        build.include(out).flag("/std:c11");
    } else {
        for name in ["libavformat", "libavcodec", "libavutil"] {
            let lib = pkg_config::probe_library(name).expect("FFmpeg development files required");
            build.includes(lib.include_paths);
        }
    }
    build.file("src/remux.c").compile("remux");
}

/// MSYS2 supplies GNU import archives. Generate native import libraries
/// from the matching DLLs and keep MinGW CRT headers off MSVC's include path.
fn msvc_imports(prefix: &Path, out: &Path) {
    let tool = |name| cc::windows_registry::find("x64", name).expect("MSVC tools required");
    for name in ["avformat", "avcodec", "avutil"] {
        let subdir = format!("lib{name}");
        let headers = prefix.join("include").join(&subdir);
        println!("cargo:rerun-if-changed={}", headers.display());
        fs::create_dir_all(out.join(&subdir)).unwrap();
        for entry in fs::read_dir(headers).unwrap() {
            let entry = entry.unwrap();
            if entry.path().is_file() {
                fs::copy(entry.path(), out.join(&subdir).join(entry.file_name())).unwrap();
            }
        }
        let dlls: Vec<_> = fs::read_dir(prefix.join("bin"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| {
                let file = p.file_name().unwrap().to_string_lossy();
                file.starts_with(&format!("{name}-")) && file.ends_with(".dll")
            })
            .collect();
        let [dll] = dlls.as_slice() else {
            panic!("Expected one {name} DLL in UCRT64/bin")
        };
        println!("cargo:rerun-if-changed={}", dll.display());
        let exports = tool("dumpbin.exe")
            .arg("/exports")
            .arg(dll)
            .output()
            .unwrap();
        assert!(exports.status.success());
        let mut def = format!(
            "LIBRARY {}\nEXPORTS\n",
            dll.file_name().unwrap().to_string_lossy()
        );
        // dumpbin lists ordinal, hint, RVA and exported C name.
        for line in String::from_utf8_lossy(&exports.stdout).lines() {
            let mut fields = line.split_whitespace();
            if fields.next().is_some_and(|s| s.parse::<u32>().is_ok())
                && let Some(symbol) = fields.nth(2)
                && symbol.starts_with("av")
            {
                def.push_str(symbol);
                def.push('\n');
            }
        }
        fs::write(out.join(format!("{name}.def")), def).unwrap();
        assert!(
            tool("lib.exe")
                .current_dir(out)
                .args([
                    "/machine:x64",
                    &format!("/def:{name}.def"),
                    &format!("/out:{name}.lib")
                ])
                .status()
                .unwrap()
                .success()
        );
        println!("cargo:rustc-link-lib={name}");
    }
}
