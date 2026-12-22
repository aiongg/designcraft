//! `cargo xtask idml-validate <file.idml>…`: checks packages against IDML's RelaxNG schemas.
//!
//! Neither the schemas nor a validator is in this repository. `DESIGNCRAFT_IDML_SCHEMA` names the
//! folder of the package schemas in compact syntax (`designmap.rnc`, `Stories/Story.rnc`, …), and
//! `DESIGNCRAFT_JING` the Jing command, `jing` without it. With no schema folder nothing is checked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(files: &[&str]) -> Result<(), String> {
    if files.is_empty() {
        return Err("usage: cargo xtask idml-validate <file.idml>…".into());
    }
    let Some(schemas) = std::env::var_os("DESIGNCRAFT_IDML_SCHEMA").map(PathBuf::from) else {
        println!("no schema directory; skipped (set DESIGNCRAFT_IDML_SCHEMA)");
        return Ok(());
    };
    let version = schema_version(&schemas)?;
    let mut failed = 0;
    for (i, file) in files.iter().enumerate() {
        let work = std::env::temp_dir().join(format!("designcraft-idml-validate-{}-{i}", std::process::id()));
        std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
        let checked = validate(Path::new(file), &schemas, version.as_deref(), &work);
        // The folder is this run's own.
        let _ = std::fs::remove_dir_all(&work);
        if checked? {
            println!("{file}: valid");
        } else {
            failed += 1;
        }
    }
    if failed > 0 { Err(format!("{failed} of {} package(s) don't match the schema", files.len())) } else { Ok(()) }
}

/// The DOM version the schemas were made for: they accept no other.
fn schema_version(schemas: &Path) -> Result<Option<String>, String> {
    let path = schemas.join("designmap.rnc");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let after = text.split_once("DOMVersion").map(|(_, after)| after);
    Ok(after.and_then(|a| a.split('"').nth(1)).filter(|v| v.starts_with(|c: char| c.is_ascii_digit())).map(str::to_owned))
}

/// Whether every part of `file` that has a schema matches it; what doesn't is printed.
fn validate(file: &Path, schemas: &Path, version: Option<&str>, work: &Path) -> Result<bool, String> {
    run_tool(Command::new("unzip").arg("-qq").arg(file).args(["*.xml", "-d"]).arg(work), "unzip")?;
    let mut parts = Vec::new();
    collect(work, &mut parts)?;
    let mut by_schema: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for part in parts {
        let Some(schema) = part.strip_prefix(work).ok().and_then(schema_of) else { continue };
        if let Some(version) = version {
            let text = std::fs::read_to_string(&part).map_err(|e| format!("{}: {e}", part.display()))?;
            std::fs::write(&part, with_version(&text, version)).map_err(|e| format!("{}: {e}", part.display()))?;
        }
        by_schema.entry(schemas.join(schema)).or_default().push(part);
    }
    if by_schema.is_empty() {
        return Err(format!("{}: no part of an IDML package in it", file.display()));
    }
    let jing = std::env::var_os("DESIGNCRAFT_JING").unwrap_or_else(|| "jing".into());
    let mut valid = true;
    for (schema, parts) in by_schema {
        for parts in parts.chunks(200) {
            let out = Command::new(&jing).arg("-c").arg(&schema).args(parts).output().map_err(|e| format!("{}: {e}", jing.to_string_lossy()))?;
            if !out.status.success() {
                valid = false;
                let said = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
                print!("{}", said.replace(&format!("{}/", work.display()), &format!("{}: ", file.display())));
            }
        }
    }
    Ok(valid)
}

fn run_tool(command: &mut Command, name: &str) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("{name}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{name} failed ({status})")) }
}

fn collect(folder: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// The schema of a part, named by its place in the package; none for the parts of the container.
fn schema_of(part: &Path) -> Option<PathBuf> {
    let folder = part.parent()?.to_str()?;
    Some(match folder {
        "" => return (part.to_str()? == "designmap.xml").then(|| "designmap.rnc".into()),
        "Spreads" => "Spreads/Spread.rnc".into(),
        "MasterSpreads" => "MasterSpreads/MasterSpread.rnc".into(),
        "Stories" => "Stories/Story.rnc".into(),
        "Resources" | "XML" => part.with_extension("rnc"),
        _ => return None,
    })
}

/// `text` with the DOM version the schemas expect: what is checked is the structure.
fn with_version(text: &str, version: &str) -> String {
    let Some((before, rest)) = text.split_once("DOMVersion=\"") else { return text.to_owned() };
    let Some((_, after)) = rest.split_once('"') else { return text.to_owned() };
    format!("{before}DOMVersion=\"{version}\"{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_checked_against_the_schema_of_its_kind() {
        let schema = |part: &str| schema_of(Path::new(part)).map(|p| p.to_string_lossy().replace('\\', "/"));
        assert_eq!(schema("Stories/Story_u1.xml").as_deref(), Some("Stories/Story.rnc"));
        assert_eq!(schema("Resources/Styles.xml").as_deref(), Some("Resources/Styles.rnc"));
        assert_eq!(schema("designmap.xml").as_deref(), Some("designmap.rnc"));
        assert_eq!(schema("META-INF/container.xml"), None);
        assert_eq!(with_version(r#"<a DOMVersion="16.0" b="1"/>"#, "21.5"), r#"<a DOMVersion="21.5" b="1"/>"#);
    }
}
