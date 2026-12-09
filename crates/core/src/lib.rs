pub mod db;
pub mod meter;
pub mod net;
pub mod platform;
pub mod report;
pub mod update;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
