use std::{env, fs, path::Path};

fn bundle(root: &Path, dir: &Path, output: &mut String) {
    if !dir.exists() {
        return;
    }
    for item in fs::read_dir(dir).unwrap() {
        let path = item.unwrap().path();
        if path.is_dir() {
            bundle(root, &path, output);
            continue;
        }
        let url = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let full = std::path::PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(&path);
        output.push_str(&format!(
            "\"/{url}\" => Some(include_bytes!({full:?}).as_slice()),\n"
        ));
    }
}
fn main() {
    let dist = Path::new(if cfg!(feature = "official") {
        "target/official/dist"
    } else {
        "dist"
    });
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed=rattle/src/lib.rt");
    let out = std::path::PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let src = fs::read_to_string("rattle/src/lib.rt").unwrap();
    // Only erase compile-time AnTT annotations. Do not duplicate the logic.
    let runtime = src
        .lines()
        .filter(|line| {
            let line = line.trim();
            !line.is_empty()
                && line != "#[total]"
                && !(line.starts_with("ensures { ") && line.ends_with('}'))
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(out.join("gate.rs"), runtime).unwrap();
    let mut assets = String::from("fn asset(url:&str)->Option<&'static [u8]> {match url {\n");
    assert!(
        dist.join("index.html").is_file(),
        "Build the matching frontend first"
    );
    bundle(dist, dist, &mut assets);
    assets.push_str("_ => None }}");
    fs::write(out.join("assets.rs"), assets).unwrap();
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/codey.ico");
        tauri_winres::WindowsResource::new()
            .set_icon("assets/codey.ico")
            .set("FileDescription", "Codey")
            .set("ProductName", "Codey")
            .compile()
            .unwrap();
    }
}
