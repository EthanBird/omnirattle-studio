use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn guess_mime(rel_path: &str) -> &'static str {
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if lower.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if lower.ends_with(".json") || lower.ends_with(".map") {
        "application/json; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".ico") {
        "image/x-icon"
    } else if lower.ends_with(".woff2") {
        "font/woff2"
    } else if lower.ends_with(".woff") {
        "font/woff"
    } else if lower.ends_with(".wasm") {
        "application/wasm"
    } else {
        "application/octet-stream"
    }
}

fn collect_files_recursive(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut sorted: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    sorted.sort();
    for path in sorted {
        if path.is_dir() {
            collect_files_recursive(base, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                let web_path = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if let Ok(canon) = fs::canonicalize(&path) {
                    out.push((web_path, canon));
                }
            }
        }
    }
}

fn escape_rust_path(p: &Path) -> String {
    // Strip Windows `\\?\` extended-length prefix if `canonicalize` added it so `include_bytes!` stays clean
    let raw = p.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.replace('\\', "/")
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().expect("workspace root");
    let frontend_dist = repo_root.join("frontend").join("dist");
    let vendor_bob = repo_root.join("vendor").join("bob");
    let vendor_webxtract = repo_root.join("vendor").join("webxtract");
    let builtin_skills = repo_root.join("skills");
    let fastcolab_rel = repo_root
        .join("vendor")
        .join("fastcolab")
        .join("target")
        .join("release");
    println!("cargo:rerun-if-changed={}", frontend_dist.display());
    println!("cargo:rerun-if-changed={}", vendor_webxtract.display());
    println!("cargo:rerun-if-changed={}", builtin_skills.display());

    let mut frontend_entries = Vec::new();
    if frontend_dist.exists() {
        collect_files_recursive(&frontend_dist, &frontend_dist, &mut frontend_entries);
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_else(|_| "windows".into());
    let mut runtime_entries: Vec<(String, bool, PathBuf)> = Vec::new();

    if target_os == "windows" {
        for name in ["bob-windows-x86_64.exe", "bob-gpu-windows-x86_64.exe"] {
            let p = vendor_bob.join(name);
            if let Ok(c) = fs::canonicalize(&p) {
                println!("cargo:rerun-if-changed={}", p.display());
                runtime_entries.push((name.to_string(), true, c));
            }
        }
        let fc = fastcolab_rel.join("fastcolab.exe");
        if let Ok(c) = fs::canonicalize(&fc) {
            println!("cargo:rerun-if-changed={}", fc.display());
            runtime_entries.push(("fastcolab.exe".into(), true, c));
        }
    } else {
        for name in ["bob-linux-x86_64", "bob-gpu-linux-x86_64"] {
            let p = vendor_bob.join(name);
            if let Ok(c) = fs::canonicalize(&p) {
                println!("cargo:rerun-if-changed={}", p.display());
                runtime_entries.push((name.to_string(), true, c));
            }
        }
        let fc = fastcolab_rel.join("fastcolab");
        if let Ok(c) = fs::canonicalize(&fc) {
            println!("cargo:rerun-if-changed={}", fc.display());
            runtime_entries.push(("fastcolab".into(), true, c));
        }
    }

    // Always embed Linux bob binaries for zero-mount Colab GPU remote dispatch bundles too!
    for name in ["bob-linux-x86_64", "bob-gpu-linux-x86_64"] {
        if !runtime_entries.iter().any(|(n, _, _)| n == name) {
            let p = vendor_bob.join(name);
            if let Ok(c) = fs::canonicalize(&p) {
                runtime_entries.push((name.to_string(), true, c));
            }
        }
    }

    let antt_overlay_tar = repo_root
        .join("cartridges")
        .join("cartridge-3d-studio")
        .join("colab-optix-worker")
        .join("antt_stdlib_overlay.tar.gz");
    if let Ok(c) = fs::canonicalize(&antt_overlay_tar) {
        println!("cargo:rerun-if-changed={}", antt_overlay_tar.display());
        runtime_entries.push(("antt_stdlib_overlay.tar.gz".into(), false, c));
    }

    // Embed `taehnkim/webxtract` v0.0.7 zero-dependency ML DOM extractor (`~245 KB`) for single-binary mode!
    for rel in [
        "package.json",
        "LICENSE",
        "webxtract_runner.mjs",
        "dist/index.js",
        "dist/batch.js",
    ] {
        let p = vendor_webxtract.join(rel);
        if let Ok(c) = fs::canonicalize(&p) {
            runtime_entries.push((format!("webxtract/{rel}"), false, c));
        }
    }

    // Embed all built-in `skills/**/SKILL.md` playbooks for single-binary mode!
    if builtin_skills.exists() {
        let mut sk_files = Vec::new();
        collect_files_recursive(&builtin_skills, &builtin_skills, &mut sk_files);
        for (rel, canon) in sk_files {
            runtime_entries.push((format!("skills/{rel}"), false, canon));
        }
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("embedded_assets.rs");
    let mut f = fs::File::create(&dest).expect("create embedded_assets.rs");

    writeln!(
        f,
        "pub static EMBEDDED_FRONTEND_FILES: &[(&str, &str, &[u8])] = &["
    )
    .unwrap();
    for (rel, abs) in &frontend_entries {
        let mime = guess_mime(rel);
        let esc = escape_rust_path(abs);
        writeln!(f, "    ({rel:?}, {mime:?}, include_bytes!({esc:?})),").unwrap();
    }
    writeln!(f, "];\n").unwrap();

    writeln!(
        f,
        "pub static EMBEDDED_RUNTIME_FILES: &[(&str, bool, &[u8])] = &["
    )
    .unwrap();
    for (name, is_exec, abs) in &runtime_entries {
        let esc = escape_rust_path(abs);
        writeln!(f, "    ({name:?}, {is_exec}, include_bytes!({esc:?})),").unwrap();
    }
    writeln!(f, "];").unwrap();
}
