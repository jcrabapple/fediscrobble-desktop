use crate::models::PersistedData;
use directories::ProjectDirs;
use std::fs;
use std::path::PathBuf;

fn data_file_path() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("app", "fediscrobble", "FediScrobble") {
        let dir = proj.config_dir();
        let _ = fs::create_dir_all(dir);
        return dir.join("state.json");
    }
    PathBuf::from("fediscrobble-desktop-state.json")
}

pub fn load_persisted() -> PersistedData {
    let path = data_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return PersistedData::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_persisted(data: &PersistedData) {
    let path = data_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &json).is_ok() {
            let _ = fs::rename(&tmp, &path);
        } else {
            let _ = fs::write(&path, &json);
        }
    }
}
