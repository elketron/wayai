//! A golden screenshot and how it is stored next to its PNG.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use wayai_core::{GoldenName, Region, Resolution, Screenshot};

/// A screenshot saved to compare later screens against.
#[derive(Debug, Clone)]
pub struct Golden {
    pub name: GoldenName,
    /// The saved pixels: the whole screen, or `region` of it.
    pub image: Screenshot,
    /// The screen size when it was saved; comparisons need the same size.
    pub screen: Resolution,
    /// The part of the screen it shows; the whole screen if `None`.
    pub region: Option<Region>,
    pub saved_at: SystemTime,
}

/// `<name>.json`, beside `<name>.png`.
#[derive(Debug, Serialize, Deserialize)]
pub struct GoldenMeta {
    /// `WIDTHxHEIGHT`.
    pub screen: String,
    pub region: Option<RegionMeta>,
    /// Seconds since the Unix epoch.
    pub saved_unix: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RegionMeta {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
