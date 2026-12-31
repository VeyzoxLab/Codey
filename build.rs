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
    let version = fs::read_to_string("VERSION")
        .expect("Read VERSION")
        .trim()
        .to_owned();
    let parts: Vec<&str> = version.split('.').collect();
    if !(parts.len() == 3 || parts.len() == 4)
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        panic!("VERSION must be major.minor.patch or major.minor.patch.revision");
    }
    let numbers: Vec<u64> = parts
        .iter()
        .map(|part| part.parse::<u64>().expect("Numeric VERSION"))
        .collect();
    if numbers.iter().any(|number| *number > 65535) {
        panic!("VERSION component exceeds the Windows resource limit");
    }
    let major = numbers[0];
    let minor = numbers[1];
    let patch = numbers[2];
    #[cfg(windows)]
    let revision = numbers.get(3).copied().unwrap_or(0);
    let cargo_version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let prefix = format!("{major}.{minor}.{patch}");
    if cargo_version != prefix {
        panic!("Cargo.toml version {cargo_version} must match VERSION prefix {prefix}");
    }
    println!("cargo:rerun-if-changed=VERSION");
    println!("cargo:rustc-env=CODEY_VERSION={version}");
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
        let encoded = (major << 48) | (minor << 32) | (patch << 16) | revision;
        tauri_winres::WindowsResource::new()
            .set_icon("assets/codey.ico")
            .set("FileDescription", "Codey")
            .set("ProductName", "Codey")
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set_version_info(tauri_winres::VersionInfo::FILEVERSION, encoded)
            .set_version_info(tauri_winres::VersionInfo::PRODUCTVERSION, encoded)
            .compile()
            .unwrap();
    }
}
