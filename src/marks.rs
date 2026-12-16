//! Stars and notes: teri's own bookkeeping, kept in `data_dir()/marks.json` (session key →
//! mark). Titles are not kept here: renaming writes each client's own title record.
use crate::util::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Mark {
    #[serde(default)]
    pub star: bool,
    #[serde(default)]
    pub note: String,
}

fn path() -> PathBuf {
    data_dir().join("marks.json")
}

pub fn load() -> HashMap<String, Mark> {
    read_json(&path()).ok().flatten().unwrap_or_default()
}

fn save(m: &HashMap<String, Mark>) -> R<()> {
    mkdir_private(&data_dir()).ctx("create data dir")?;
    write_json(&path(), m)
}

pub fn update(key: &str, f: impl FnOnce(&mut Mark)) -> R<Mark> {
    let mut all = load();
    let mut m = all.remove(key).unwrap_or_default();
    f(&mut m);
    m.note = m.note.trim().to_string();
    if m != Mark::default() {
        all.insert(key.to_string(), m.clone());
    }
    save(&all)?;
    Ok(m)
}
