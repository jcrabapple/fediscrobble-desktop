use crate::models::PersistedData;
use directories::ProjectDirs;
use std::fs;
use std::path::PathBuf;

fn data_file_path() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("app", "fediscrobble", "FediScrobble") {
        let dir = proj.config_dir();
        let _ = fs::create_dir_all(dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
            }
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::remove_file(&tmp);
            }
        } else if fs::write(&path, &json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
        }
    }
}
