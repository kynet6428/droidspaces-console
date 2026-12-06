use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist_dir = manifest_dir.join("..").join("frontend").join("dist");
    println!("cargo:rerun-if-changed={}", dist_dir.display());

    let mut files = Vec::new();
    if dist_dir.exists() {
        collect_files(&dist_dir, &dist_dir, &mut files);
    }
    files.sort();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let out_file = out_dir.join("embedded_assets.rs");
    let mut f = fs::File::create(&out_file).expect("failed to create embedded_assets.rs");

    writeln!(f, "pub fn get_embedded_asset(path: &str) -> Option<&'static [u8]> {{").unwrap();
    writeln!(f, "    match path {{").unwrap();
    for (rel_path, abs_path) in &files {
        println!("cargo:rerun-if-changed={}", abs_path.display());
        let abs_str = abs_path
            .canonicalize()
            .unwrap_or_else(|_| abs_path.clone())
            .to_string_lossy()
            .replace('\\', "/");
        // Strip Windows verbatim prefix //?/ if present so include_bytes! works cleanly
        let clean_abs = abs_str.strip_prefix("//?/").unwrap_or(&abs_str);
        writeln!(
            f,
            "        {:?} => Some(include_bytes!({:?})),",
            rel_path, clean_abs
        )
        .unwrap();
    }
    writeln!(f, "        _ => None,").unwrap();
    writeln!(f, "    }}").unwrap();
    writeln!(f, "}}").unwrap();
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_posix = rel.to_string_lossy().replace('\\', "/");
                out.push((rel_posix, path));
            }
        }
    }
}
