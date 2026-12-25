//! Windows. Everything here runs in the worker process, which is per-monitor DPI aware before any window exists: every
//! coordinate is a physical pixel.
pub mod apps;
pub mod capture;
pub mod element;
pub mod hook;
pub mod input;
pub mod overlay;
