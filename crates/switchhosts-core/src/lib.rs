//! Pure-Rust core for the SwitchHosts rewrite.
//!
//! The crate deliberately has no GUI dependency. Both the desktop application
//! and the headless command-line mode use this same implementation.

pub mod aggregate;
pub mod error;
pub mod model;
pub mod remote;
pub mod selection;
pub mod storage;
pub mod system;

pub use aggregate::{aggregate_entries, remove_duplicate_records};
pub use error::{CoreError, CoreResult};
pub use model::{
    write_backup, write_dataset, Dataset, FolderMode, HostsNode, NodeKind, Settings, ThemeMode,
    WriteMode,
};
pub use remote::{fetch_remote_hosts, RemoteError};
pub use selection::{
    enabled_leaf_ids, find_node, find_node_mut, flatten_nodes, insert_node, parent_id_of,
    remove_node, set_node_enabled,
};
pub use storage::{DataPaths, Storage};
pub use system::{
    apply_hosts_to_path, apply_system_hosts, build_applied_hosts, elevated_write_from_payload,
    system_hosts_path, ApplyOutcome,
};
