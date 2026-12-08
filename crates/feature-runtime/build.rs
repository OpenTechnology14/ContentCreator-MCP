// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
use std::{env, fs, path::PathBuf};
fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../..")
        .canonicalize()
        .unwrap();
    let mut sources = Vec::new();
    for directory in [
        "modules/image-editing/workflows",
        "modules/realtime-ai/comfyui/workflows",
    ] {
        let base = root.join(directory).canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", base.display());
        for entry in fs::read_dir(&base).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let canonical = path.canonicalize().unwrap();
            assert!(
                canonical.starts_with(&base),
                "workflow escaped its curated directory"
            );
            sources.push((
                format!(
                    "{}/{}",
                    directory,
                    path.file_name().unwrap().to_str().unwrap()
                ),
                canonical,
            ));
        }
    }
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    let mut code = String::from("const BUNDLED_WORKFLOWS: &[(&str, &str)] = &[\n");
    for (key, path) in sources {
        code.push_str(&format!(
            "({:?}, include_str!({:?})),\n",
            key,
            path.to_str().unwrap()
        ));
    }
    code.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("workflow_catalog.rs"),
        code,
    )
    .unwrap();
    // Embed the same declaration inputs used by module_readiness.py, not caller roots.
    let catalog_path = root.join("configs/local/module-install-catalog.json");
    println!("cargo:rerun-if-changed={}", catalog_path.display());
    let catalog: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(catalog_path).unwrap()).unwrap();
    let mut requirements = String::from("const MODULE_REQUIREMENTS: &[(&str, &str)] = &[\n");
    for (id, module) in catalog["modules"].as_object().unwrap() {
        let mut declarations = Vec::new();
        for relative in module["requirements"].as_array().unwrap() {
            let path = root.join(relative.as_str().unwrap());
            println!("cargo:rerun-if-changed={}", path.display());
            for raw in fs::read_to_string(path).unwrap().lines() {
                let line = raw.split('#').next().unwrap().trim();
                if !line.is_empty() {
                    declarations.push(line.to_string());
                }
            }
        }
        requirements.push_str(&format!(
            "({:?}, {:?}),\n",
            id,
            serde_json::to_string(&declarations).unwrap()
        ));
    }
    requirements.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("module_requirements.rs"),
        requirements,
    )
    .unwrap();
}
