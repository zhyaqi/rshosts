use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{CoreError, CoreResult};

pub const DATA_FORMAT: &str = "switchhosts-rs-data";
pub const BACKUP_FORMAT: &str = "switchhosts-rs-backup";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteMode {
    Overwrite,
    #[default]
    Append,
}

impl WriteMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overwrite => "覆盖",
            Self::Append => "追加",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderMode {
    #[default]
    Inherit,
    Single,
    Multi,
}

impl FolderMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inherit => "跟随全局",
            Self::Single => "单选",
            Self::Multi => "多选",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub write_mode: WriteMode,
    #[serde(default)]
    pub single_choice: bool,
    #[serde(default)]
    pub remove_duplicate_records: bool,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default = "default_true")]
    pub apply_after_remote_refresh: bool,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default = "default_true")]
    pub refresh_remote_on_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            write_mode: WriteMode::Append,
            single_choice: false,
            remove_duplicate_records: false,
            history_limit: default_history_limit(),
            apply_after_remote_refresh: true,
            theme: ThemeMode::System,
            refresh_remote_on_start: true,
        }
    }
}

fn default_history_limit() -> usize {
    50
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostsNode {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub on: bool,
    #[serde(flatten)]
    pub kind: NodeKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Local,
    Remote {
        #[serde(default)]
        url: String,
        #[serde(default)]
        refresh_interval: u64,
        #[serde(default)]
        last_refresh: Option<String>,
        #[serde(default)]
        last_refresh_ms: Option<i64>,
        #[serde(default)]
        last_error: Option<String>,
    },
    Group {
        #[serde(default)]
        include: Vec<String>,
    },
    Folder {
        #[serde(default)]
        folder_mode: FolderMode,
        #[serde(default)]
        children: Vec<HostsNode>,
    },
}

impl HostsNode {
    pub fn local(title: impl Into<String>, on: bool) -> Self {
        Self::new(title, on, NodeKind::Local)
    }

    pub fn remote(title: impl Into<String>, url: impl Into<String>, on: bool) -> Self {
        Self::new(
            title,
            on,
            NodeKind::Remote {
                url: url.into(),
                refresh_interval: 0,
                last_refresh: None,
                last_refresh_ms: None,
                last_error: None,
            },
        )
    }

    pub fn folder(title: impl Into<String>, on: bool) -> Self {
        Self::new(
            title,
            on,
            NodeKind::Folder {
                folder_mode: FolderMode::Inherit,
                children: Vec::new(),
            },
        )
    }

    pub fn group(title: impl Into<String>, on: bool, include: Vec<String>) -> Self {
        Self::new(title, on, NodeKind::Group { include })
    }

    fn new(title: impl Into<String>, on: bool, kind: NodeKind) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            title: title.into(),
            on,
            kind,
        }
    }

    pub fn type_label(&self) -> &'static str {
        match &self.kind {
            NodeKind::Local => "本地",
            NodeKind::Remote { .. } => "远程",
            NodeKind::Group { .. } => "组合",
            NodeKind::Folder { .. } => "文件夹",
        }
    }

    pub fn is_leaf(&self) -> bool {
        matches!(self.kind, NodeKind::Local | NodeKind::Remote { .. })
    }

    pub fn children(&self) -> Option<&[HostsNode]> {
        match &self.kind {
            NodeKind::Folder { children, .. } => Some(children),
            _ => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<HostsNode>> {
        match &mut self.kind {
            NodeKind::Folder { children, .. } => Some(children),
            _ => None,
        }
    }

    pub fn remote_url(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Remote { url, .. } => Some(url),
            _ => None,
        }
    }

    pub fn remote_url_mut(&mut self) -> Option<&mut String> {
        match &mut self.kind {
            NodeKind::Remote { url, .. } => Some(url),
            _ => None,
        }
    }

    pub fn refresh_interval(&self) -> Option<u64> {
        match &self.kind {
            NodeKind::Remote {
                refresh_interval, ..
            } => Some(*refresh_interval),
            _ => None,
        }
    }

    pub fn last_refresh_ms(&self) -> Option<i64> {
        match &self.kind {
            NodeKind::Remote {
                last_refresh_ms, ..
            } => *last_refresh_ms,
            _ => None,
        }
    }

    pub fn update_remote_success(&mut self, timestamp: &str, timestamp_ms: i64) {
        if let NodeKind::Remote {
            last_refresh,
            last_refresh_ms,
            last_error,
            ..
        } = &mut self.kind
        {
            *last_refresh = Some(timestamp.to_string());
            *last_refresh_ms = Some(timestamp_ms);
            *last_error = None;
        }
    }

    pub fn update_remote_error(&mut self, message: impl Into<String>) {
        if let NodeKind::Remote { last_error, .. } = &mut self.kind {
            *last_error = Some(message.into());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dataset {
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub nodes: Vec<HostsNode>,
}

impl Default for Dataset {
    fn default() -> Self {
        Self {
            format: default_format(),
            schema_version: default_schema_version(),
            settings: Settings::default(),
            nodes: Vec::new(),
        }
    }
}

impl Dataset {
    pub fn starter() -> Self {
        Self {
            nodes: vec![HostsNode::local("本地 Hosts", true)],
            ..Self::default()
        }
    }

    pub fn all_nodes(&self) -> Vec<&HostsNode> {
        flatten_nodes(&self.nodes)
    }

    pub fn ensure_defaults(&mut self) {
        fn ensure(node: &mut HostsNode) {
            if node.id.trim().is_empty() {
                node.id = Uuid::new_v4().to_string();
            }
            if node.title.trim().is_empty() {
                node.title = format!("未命名{}", node.type_label());
            }
            if let Some(children) = node.children_mut() {
                for child in children {
                    ensure(child);
                }
            }
        }

        for node in &mut self.nodes {
            ensure(node);
        }
    }
}

pub fn flatten_nodes(nodes: &[HostsNode]) -> Vec<&HostsNode> {
    let mut out = Vec::new();
    fn walk<'a>(nodes: &'a [HostsNode], out: &mut Vec<&'a HostsNode>) {
        for node in nodes {
            out.push(node);
            if let Some(children) = node.children() {
                walk(children, out);
            }
        }
    }
    walk(nodes, &mut out);
    out
}

fn default_format() -> String {
    DATA_FORMAT.to_string()
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    pub format: String,
    pub schema_version: u32,
    pub exported_at: String,
    pub settings: Settings,
    pub nodes: Vec<HostsNode>,
    pub entries: BTreeMap<String, String>,
}

impl Backup {
    pub fn new(dataset: &Dataset, entries: BTreeMap<String, String>) -> Self {
        Self {
            format: BACKUP_FORMAT.to_string(),
            schema_version: SCHEMA_VERSION,
            exported_at: chrono::Utc::now().to_rfc3339(),
            settings: dataset.settings.clone(),
            nodes: dataset.nodes.clone(),
            entries,
        }
    }
}

pub fn write_dataset(path: &Path, dataset: &Dataset) -> CoreResult<()> {
    let bytes = serde_json::to_vec_pretty(dataset).map_err(|source| CoreError::Json {
        path: path.to_path_buf(),
        source,
    })?;
    crate::storage::atomic_write(path, &bytes)
}

pub fn write_backup(path: &Path, backup: &Backup) -> CoreResult<()> {
    let bytes = serde_json::to_vec_pretty(backup).map_err(|source| CoreError::Json {
        path: path.to_path_buf(),
        source,
    })?;
    crate::storage::atomic_write(path, &bytes)
}

pub(crate) fn parse_imported_nodes(value: &Value) -> CoreResult<Vec<HostsNode>> {
    let root = value
        .get("nodes")
        .and_then(Value::as_array)
        .or_else(|| {
            value
                .get("manifest")
                .and_then(|m| m.get("root"))
                .and_then(Value::as_array)
        })
        .or_else(|| value.get("root").and_then(Value::as_array))
        .ok_or_else(|| CoreError::InvalidData("备份中找不到 nodes/manifest.root".into()))?;

    let mut nodes = Vec::new();
    for node in root {
        if let Some(parsed) = imported_node(node)? {
            nodes.push(parsed);
        }
    }
    Ok(nodes)
}

fn imported_node(value: &Value) -> CoreResult<Option<HostsNode>> {
    if !value.is_object() {
        return Ok(None);
    }
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    if id == "0" || value.get("is_sys").and_then(Value::as_bool) == Some(true) {
        return Ok(None);
    }
    let node_type = value
        .get("type")
        .or_else(|| value.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("local");
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("导入的 Hosts")
        .to_string();
    let on = value.get("on").and_then(Value::as_bool).unwrap_or(false);

    let kind = match node_type {
        "local" => NodeKind::Local,
        "remote" => {
            let source = value.get("source").and_then(Value::as_object);
            let source_kind = value
                .get("source")
                .and_then(Value::as_str)
                .or_else(|| source.and_then(|s| s.get("kind")).and_then(Value::as_str));
            if source_kind == Some("domain") {
                return Ok(None);
            }
            let url = value
                .get("url")
                .and_then(Value::as_str)
                .or_else(|| source.and_then(|s| s.get("url")).and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let refresh_interval = value
                .get("refresh_interval")
                .and_then(Value::as_u64)
                .or_else(|| {
                    source
                        .and_then(|s| s.get("refreshIntervalSec"))
                        .and_then(Value::as_u64)
                })
                .unwrap_or(0);
            let last_refresh = value
                .get("last_refresh")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| {
                    source
                        .and_then(|s| s.get("lastRefresh"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                });
            let last_refresh_ms = value
                .get("last_refresh_ms")
                .and_then(Value::as_i64)
                .or_else(|| {
                    source
                        .and_then(|s| s.get("lastRefreshMs"))
                        .and_then(Value::as_i64)
                });
            NodeKind::Remote {
                url,
                refresh_interval,
                last_refresh,
                last_refresh_ms,
                last_error: None,
            }
        }
        "group" => {
            let include = value
                .get("include")
                .or_else(|| value.get("group").and_then(|g| g.get("include")))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            NodeKind::Group { include }
        }
        "folder" => {
            let mode = value
                .get("folder_mode")
                .and_then(Value::as_u64)
                .or_else(|| {
                    value
                        .get("folder")
                        .and_then(|f| f.get("mode"))
                        .and_then(Value::as_u64)
                })
                .unwrap_or(0);
            let folder_mode = match mode {
                1 => FolderMode::Single,
                2 => FolderMode::Multi,
                _ => FolderMode::Inherit,
            };
            let mut children = Vec::new();
            if let Some(items) = value.get("children").and_then(Value::as_array) {
                for child in items {
                    if let Some(child) = imported_node(child)? {
                        children.push(child);
                    }
                }
            }
            NodeKind::Folder {
                folder_mode,
                children,
            }
        }
        _ => return Ok(None),
    };

    Ok(Some(HostsNode {
        id,
        title,
        on,
        kind,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_dataset_has_one_enabled_local_entry() {
        let dataset = Dataset::starter();
        assert_eq!(dataset.nodes.len(), 1);
        assert!(dataset.nodes[0].on);
        assert!(matches!(dataset.nodes[0].kind, NodeKind::Local));
    }

    #[test]
    fn imports_legacy_and_v5_tree_shapes() {
        let legacy = serde_json::json!({
            "manifest": {"root": [
                {"id": "f", "type": "folder", "title": "Folder", "on": true, "children": [
                    {"id": "r", "type": "remote", "title": "Remote", "on": true,
                     "url": "https://example.test/hosts", "refresh_interval": 60},
                    {"id": "g", "type": "group", "title": "Group", "on": false, "include": ["r"]}
                ]}
            ]}
        });
        let nodes = parse_imported_nodes(&legacy).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].children().unwrap().len(), 2);

        let v5 = serde_json::json!({
            "manifest": {"root": [
                {"id": "r", "type": "remote", "on": true,
                 "source": {"url": "https://example.test/hosts", "refreshIntervalSec": 30}},
                {"id": "g", "type": "group", "group": {"include": ["r"]}}
            ]}
        });
        let nodes = parse_imported_nodes(&v5).unwrap();
        let NodeKind::Remote {
            url,
            refresh_interval,
            ..
        } = &nodes[0].kind
        else {
            panic!("expected remote");
        };
        assert_eq!(url, "https://example.test/hosts");
        assert_eq!(*refresh_interval, 30);
        let NodeKind::Group { include } = &nodes[1].kind else {
            panic!("expected group");
        };
        assert_eq!(include, &["r"]);
    }
}
