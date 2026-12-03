use std::{collections::BTreeMap, env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=locales");
    let mut catalogs = BTreeMap::new();
    for entry in fs::read_dir("locales")? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or("Invalid locale filename")?;
        let source = fs::read_to_string(&path)?;
        let strings: BTreeMap<String, String> = serde_json::from_str(&source)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if strings
            .get("language.name")
            .is_none_or(|name| name.trim().is_empty())
        {
            return Err(format!("{}: missing language.name", path.display()).into());
        }
        catalogs.insert(id.to_owned(), source);
    }
    if !catalogs.contains_key("en") {
        return Err("locales/en.json is required for the English fallback".into());
    }

    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is missing")?);
    let mut generated = String::from("&[\n");
    for (id, source) in catalogs {
        generated.push_str(&format!("    ({id:?}, {source:?}),\n"));
    }
    generated.push_str("]\n");
    fs::write(output.join("locales.rs"), generated)?;
    Ok(())
}
