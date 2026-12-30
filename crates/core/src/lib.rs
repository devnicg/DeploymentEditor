//! Domain logic of Deployment Editor: project storage, script generation,
//! checks, packaging, documentation and the Intune client. No UI, no process launches.

pub mod catalog;
pub mod condition;
pub mod detection;
pub mod generator;
pub mod import;
pub mod intune;
pub mod intunewin;
pub mod logs;
pub mod paths;
pub mod pdf;
pub mod pdf_metrics;
pub mod plugins;
pub mod project;
pub mod ps;
pub mod remote;
pub mod report;
pub mod services;
pub mod validate;
pub mod winget;
