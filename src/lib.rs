//! ru-linux build engine. Build scripts are trusted input; isolation is fail-closed.
pub mod cli;
pub mod compiler;
pub mod config;
pub mod engine;
pub mod fetcher;
pub mod kernel;
pub mod packager;
pub mod recipe;
pub mod sandbox;
pub mod util;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn error(message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    std::io::Error::other(message.into()).into()
}
