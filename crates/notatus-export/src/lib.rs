//! Import and export adapters for training and interoperability formats.
//!
//! The canonical Notatus schema remains the source of truth. Format modules
//! only translate to and from that schema.

mod error;
mod filter;
mod output;
mod selection;

pub mod classification;
pub mod coco;
pub mod yolo;

pub use error::ExportError;
pub use filter::AnnotationFilter;
pub use selection::{ExportCounts, finished_media, reviewed_media};

#[cfg(test)]
mod tests;
