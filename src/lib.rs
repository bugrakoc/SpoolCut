//! Shared editing, media inspection, export and playback primitives for the
//! desktop application and standalone command-line interface.
//!
//! The editing model and export planner use exact rational media time; GUI
//! coordinates and renderer-specific state remain outside this library.
pub mod cli;
pub mod edit;
pub mod export;
mod iso;
pub mod media;
pub mod mpv;
pub mod plan;
pub mod process;
pub mod project;
pub mod timing;
mod video;
