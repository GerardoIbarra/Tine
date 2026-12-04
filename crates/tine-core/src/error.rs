use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("no se encontró un repositorio Git en '{path}': {source}")]
    RepoDiscover {
        path: PathBuf,
        #[source]
        source: Box<gix::discover::Error>,
    },

    #[error("no se pudo leer HEAD: {0}")]
    HeadRead(String),

    #[error("error ejecutando git CLI: {0}")]
    GitCli(String),

    #[error("error guardando estado de la aplicación: {0}")]
    State(String),

    #[error("error al comprobar o aplicar actualización: {0}")]
    Update(String),

    #[error("GitHub: {0}")]
    GitHub(String),

    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),
}
