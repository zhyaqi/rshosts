use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid JSON in {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("invalid data: {0}")]
    InvalidData(String),
    #[error("node not found: {0}")]
    NodeNotFound(String),
    #[error("node is not a folder: {0}")]
    NotAFolder(String),
    #[error("system hosts write was denied; administrator approval is required")]
    PermissionDenied,
    #[error("administrator approval was cancelled or failed: {0}")]
    ElevationFailed(String),
    #[error("remote source error: {0}")]
    Remote(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

impl CoreError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
