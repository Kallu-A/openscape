use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let countries = root.join("src").join("country");
    println!("cargo:rerun-if-changed={}", countries.display());
    let mut folders: Vec<String> = fs::read_dir(&countries)
        .expect("src/country lists the countries")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("mod.rs").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != "shared")
        .collect();
    folders.sort();

    let mut code = String::new();
    for folder in &folders {
        let path = countries.join(folder).join("mod.rs");
        code.push_str(&format!("#[path = {:?}]\nmod {folder};\n", path.display().to_string()));
    }
    code.push_str("\nfn registered() -> Vec<Box<dyn Country>> {\n    vec![\n");
    for folder in &folders {
        code.push_str(&format!("        {folder}::country(),\n"));
    }
    code.push_str("    ]\n}\n");
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out.join("countries.rs"), code).expect("the country list is written");
}
