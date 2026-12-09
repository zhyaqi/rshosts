use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use directories::BaseDirs;
use serde_json::Value;

use crate::aggregate::aggregate_entries;
use crate::model::{
    parse_imported_nodes, write_backup, write_dataset, Backup, Dataset, Settings, BACKUP_FORMAT,
};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub state_file: PathBuf,
    pub entries_dir: PathBuf,
    pub history_dir: PathBuf,
    pub backups_dir: PathBuf,
}

impl DataPaths {
    pub fn under(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            state_file: root.join("state.json"),
            entries_dir: root.join("entries"),
            history_dir: root.join("history"),
            backups_dir: root.join("backups"),
            root,
        }
    }

    pub fn default_location() -> CoreResult<Self> {
        if let Some(path) = std::env::var_os("SWH_DATA_DIR") {
            return Ok(Self::under(path));
        }
        let base = BaseDirs::new().ok_or_else(|| {
            CoreError::InvalidData("cannot locate the user home directory".into())
        })?;
        Ok(Self::under(base.home_dir().join(".rshosts")))
    }

    pub fn ensure(&self) -> CoreResult<()> {
        for directory in [
            &self.root,
            &self.entries_dir,
            &self.history_dir,
            &self.backups_dir,
        ] {
            fs::create_dir_all(directory).map_err(|error| CoreError::io(directory, error))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Storage {
    pub paths: DataPaths,
}

impl Storage {
    pub fn open_default() -> CoreResult<Self> {
        Self::open(DataPaths::default_location()?)
    }

    pub fn open(paths: DataPaths) -> CoreResult<Self> {
        paths.ensure()?;
        let storage = Self { paths };
        if !storage.paths.state_file.exists() {
            let dataset = Dataset::starter();
            let id = dataset.nodes[0].id.clone();
            storage.write_entry(&id, "# RsHosts\n127.0.0.1 localhost\n::1 localhost\n")?;
            storage.save_dataset(&dataset)?;
        }
        Ok(storage)
    }

    pub fn load_dataset(&self) -> CoreResult<Dataset> {
        let path = &self.paths.state_file;
        let bytes = fs::read(path).map_err(|error| CoreError::io(path, error))?;
        let mut dataset: Dataset =
            serde_json::from_slice(&bytes).map_err(|source| CoreError::Json {
                path: path.clone(),
                source,
            })?;
        dataset.ensure_defaults();
        Ok(dataset)
    }

    pub fn save_dataset(&self, dataset: &Dataset) -> CoreResult<()> {
        self.paths.ensure()?;
        write_dataset(&self.paths.state_file, dataset)
    }

    pub fn read_entry(&self, id: &str) -> CoreResult<String> {
        let path = entry_path(&self.paths.entries_dir, id)?;
        match fs::read_to_string(&path) {
            Ok(content) => Ok(content.replace("\r\n", "\n").replace('\r', "\n")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(CoreError::io(path, error)),
        }
    }

    pub fn write_entry(&self, id: &str, content: &str) -> CoreResult<()> {
        let path = entry_path(&self.paths.entries_dir, id)?;
        let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
        atomic_write(&path, normalized.as_bytes())
    }

    pub fn delete_entry(&self, id: &str) -> CoreResult<()> {
        let path = entry_path(&self.paths.entries_dir, id)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(CoreError::io(path, error)),
        }
    }

    pub fn read_all_entries(&self, dataset: &Dataset) -> CoreResult<BTreeMap<String, String>> {
        let mut entries = BTreeMap::new();
        for node in dataset.all_nodes() {
            if node.is_leaf() {
                entries.insert(node.id.clone(), self.read_entry(&node.id)?);
            }
        }
        Ok(entries)
    }

    pub fn aggregate(&self, dataset: &Dataset) -> CoreResult<String> {
        let entries = self.read_all_entries(dataset)?;
        aggregate_entries(
            &dataset.nodes,
            &entries,
            dataset.settings.remove_duplicate_records,
        )
    }

    pub fn export(&self, dataset: &Dataset, destination: &Path) -> CoreResult<()> {
        let entries = self.read_all_entries(dataset)?;
        let backup = Backup::new(dataset, entries);
        write_backup(destination, &backup)
    }

    pub fn import(&self, source: &Path) -> CoreResult<Dataset> {
        let bytes = fs::read(source).map_err(|error| CoreError::io(source, error))?;
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|source_error| CoreError::Json {
                path: source.to_path_buf(),
                source: source_error,
            })?;
        let format = value.get("format").and_then(Value::as_str);
        if format != Some(BACKUP_FORMAT)
            && format != Some("switchhosts-backup")
            && value.get("manifest").is_none()
            && value.get("nodes").is_none()
        {
            return Err(CoreError::InvalidData(
                "不是 SwitchHosts 或 RsHosts 备份".into(),
            ));
        }

        let nodes = parse_imported_nodes(&value)?;
        let settings = value
            .get("settings")
            .cloned()
            .and_then(|value| serde_json::from_value::<Settings>(value).ok())
            .unwrap_or_default();
        let dataset = Dataset {
            nodes,
            settings,
            ..Dataset::default()
        };

        let entries = value
            .get("entries")
            .and_then(Value::as_object)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|(id, content)| {
                        content
                            .as_str()
                            .map(|content| (id.clone(), content.to_string()))
                    })
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();

        self.backup_current()?;
        for node in dataset.all_nodes() {
            if node.is_leaf() {
                self.write_entry(
                    &node.id,
                    entries.get(&node.id).map(String::as_str).unwrap_or(""),
                )?;
            }
        }
        self.save_dataset(&dataset)?;
        Ok(dataset)
    }

    pub fn backup_current(&self) -> CoreResult<PathBuf> {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
        let destination = self
            .paths
            .backups_dir
            .join(format!("before-import-{stamp}.json"));
        if self.paths.state_file.exists() {
            let dataset = self.load_dataset()?;
            self.export(&dataset, &destination)?;
        }
        Ok(destination)
    }

    pub fn record_system_snapshot(&self, bytes: &[u8]) -> CoreResult<PathBuf> {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
        let path = self
            .paths
            .history_dir
            .join(format!("system-hosts-{stamp}.hosts"));
        atomic_write(&path, bytes)?;
        Ok(path)
    }

    pub fn trim_history(&self, limit: usize) -> CoreResult<()> {
        let mut files = fs::read_dir(&self.paths.history_dir)
            .map_err(|error| CoreError::io(&self.paths.history_dir, error))?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .collect::<Vec<_>>();
        files.sort_by_key(|entry| {
            entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(UNIX_EPOCH)
        });
        let remove_count = files.len().saturating_sub(limit);
        for entry in files.into_iter().take(remove_count) {
            let _ = fs::remove_file(entry.path());
        }
        Ok(())
    }
}

fn entry_path(entries_dir: &Path, id: &str) -> CoreResult<PathBuf> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.contains('\0')
    {
        return Err(CoreError::InvalidData(format!("illegal entry id: {id:?}")));
    }
    Ok(entries_dir.join(format!("{id}.hosts")))
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_extension(format!("tmp-{}-{stamp}", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|error| CoreError::io(path, error))
}

#[cfg(not(target_os = "windows"))]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

#[cfg(target_os = "windows")]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    fn wide(path: &OsStr) -> Vec<u16> {
        path.encode_wide().chain(Some(0)).collect()
    }
    let from = wide(from.as_os_str());
    let to = wide(to.as_os_str());
    let result = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostsNode;

    #[test]
    fn initializes_exports_and_imports_a_dataset() {
        let temp = tempfile::tempdir().unwrap();
        let storage = Storage::open(DataPaths::under(temp.path())).unwrap();
        let mut dataset = storage.load_dataset().unwrap();
        dataset.nodes.push(HostsNode::local("Second", false));
        let second_id = dataset.nodes[1].id.clone();
        storage
            .write_entry(&second_id, "10.0.0.2 second.test\n")
            .unwrap();
        storage.save_dataset(&dataset).unwrap();

        let backup_path = temp.path().join("backup.json");
        storage.export(&dataset, &backup_path).unwrap();
        assert!(backup_path.exists());

        let other = tempfile::tempdir().unwrap();
        let other_storage = Storage::open(DataPaths::under(other.path())).unwrap();
        let imported = other_storage.import(&backup_path).unwrap();
        assert_eq!(imported.nodes.len(), 2);
        assert!(other_storage
            .read_entry(&second_id)
            .unwrap()
            .contains("second.test"));
    }

    #[test]
    fn rejects_path_traversal_in_entry_ids() {
        let temp = tempfile::tempdir().unwrap();
        let storage = Storage::open(DataPaths::under(temp.path())).unwrap();
        assert!(storage.read_entry("../outside").is_err());
    }
}
