pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod presentation;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
