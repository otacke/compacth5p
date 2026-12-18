//! compacth5p — compact H5P files.
//!
//! The compaction core lives in [`h5p`]; [`cli`] is the command-line shell around it.
//! Later milestones add the web service and the GUI as further shells over the same core.

pub mod cli;
#[cfg(feature = "gui")]
pub mod gui;
pub mod h5p;
pub mod report;
pub mod serve;
