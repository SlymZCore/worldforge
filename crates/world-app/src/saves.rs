//! Worlds kept by the user, one file each. Only what a world is made from is kept, its sketch included: the same
//! settings always give the same world.

use serde::Serialize;
use serde_json::{json, Value};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Settings of the last world shown, which the list leaves out: the window opens again on it.
pub const LAST: &str = "dernier";

fn file(dir: &Path, id: impl Display) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// What there is to choose from, the latest first.
pub fn list(dir: &Path) -> Vec<Value> {
    let mut all: Vec<Value> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id: u64 = entry.file_name().to_str()?.strip_suffix(".json")?.parse().ok()?;
            let save: Value = serde_json::from_slice(&read(dir, id).ok()?).ok()?;
            let params = &save["params"];
            Some(json!({
                "id": id,
                "name": save["name"],
                "saved_at": save["saved_at"],
                "seed": params["seed"],
                "drawn": !params["sketch"].is_null(),
            }))
        })
        .collect();
    all.sort_by_key(|save| std::cmp::Reverse(save["saved_at"].as_u64()));
    all
}

pub fn read(dir: &Path, id: impl Display) -> io::Result<Vec<u8>> {
    fs::read(file(dir, id))
}

pub fn write(dir: &Path, id: impl Display, save: &impl Serialize) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    // Written aside first: a failure must not damage the save being replaced.
    let aside = dir.join(format!("{id}.tmp"));
    fs::write(&aside, serde_json::to_vec(save)?)?;
    fs::rename(aside, file(dir, id))
}

pub fn remove(dir: &Path, id: u64) -> io::Result<()> {
    fs::remove_file(file(dir, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_are_listed_replaced_and_removed() {
        let dir = std::env::temp_dir().join(format!("worldforge-saves-{}", std::process::id()));
        assert!(list(&dir).is_empty());
        let save = |name: &str, saved_at: u64, sketch: Value| json!({ "name": name, "saved_at": saved_at, "params": { "seed": "s", "sketch": sketch } });
        write(&dir, 1, &save("un", 10, json!({ "runs": "w8" }))).unwrap();
        write(&dir, 2, &save("deux", 20, Value::Null)).unwrap();
        fs::write(dir.join("3.json"), "{").unwrap();
        let shown = || list(&dir).iter().map(|s| (s["id"].as_u64().unwrap(), s["name"].as_str().unwrap().to_string(), s["drawn"] == true)).collect::<Vec<_>>();
        assert_eq!(shown(), [(2, "deux".into(), false), (1, "un".into(), true)]);
        write(&dir, 1, &save("un bis", 30, Value::Null)).unwrap();
        assert_eq!(shown(), [(1, "un bis".into(), false), (2, "deux".into(), false)]);
        remove(&dir, 1).unwrap();
        assert!(read(&dir, 1).is_err());
        assert_eq!(shown(), [(2, "deux".into(), false)]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
