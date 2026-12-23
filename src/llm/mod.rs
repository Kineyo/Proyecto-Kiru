pub mod backend;
pub mod catalog;
pub mod client;
pub mod downloader;
pub mod manager;
pub mod setup;

pub use backend::{ChatMessage, SamplingOptions};
pub use downloader::{list_installed_models, DownloadCoordinator};
pub use manager::LlamaManager;
