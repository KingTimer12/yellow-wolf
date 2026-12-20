use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    /// The file could not be decoded or parsed by `fenriir`.
    #[error("invalid Wolf data: {0}")]
    Wolf(String),
    #[error("malformed data: {0}")]
    Malformed(&'static str),
    #[error("missing file: {0}")]
    Missing(String),
}

impl From<fenriir::error::WolfError> for DataError {
    fn from(err: fenriir::error::WolfError) -> Self {
        Self::Wolf(err.to_string())
    }
}
