//! Profiles: named, editable data that says how pairing and enrichment run. Every limit has a default here and none
//! is a constant elsewhere; each derives `Schema`, so a form for it comes from its schema.

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::names;

/// How a library pairs its items with metadata.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct MetadataProfile {
    /// Its name.
    #[map(default = MetadataProfile::default().name)]
    pub name: String,
    /// Metadata locations (`names::location`) or provider ids, most preferred first; a provider named by neither is
    /// not asked.
    #[map(default = MetadataProfile::default().order)]
    pub order: Vec<String>,
    /// A candidate at or above this confidence (0 to 100) is linked without asking; one below waits for a person.
    #[map(default = MetadataProfile::AUTO_ACCEPT)]
    pub auto_accept: u8,
}

impl MetadataProfile {
    /// The default [`auto_accept`](MetadataProfile::auto_accept).
    pub const AUTO_ACCEPT: u8 = 80;

    /// Where `provider` (with its `location`) ranks: lower is preferred; `None` when the profile does not use it.
    pub fn rank(&self, provider: &str, location: &str) -> Option<usize> {
        self.order
            .iter()
            .position(|o| o == provider)
            .or_else(|| self.order.iter().position(|o| o == location))
    }
}

impl Default for MetadataProfile {
    fn default() -> MetadataProfile {
        MetadataProfile {
            name: "default".to_string(),
            order: [
                names::location::SIDECAR,
                names::location::XATTR,
                names::location::EMBEDDED,
                names::location::REMOTE,
                names::location::ONLINE,
            ]
            .map(str::to_string)
            .to_vec(),
            auto_accept: MetadataProfile::AUTO_ACCEPT,
        }
    }
}

/// How many jobs one device runs at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct DeviceLimit {
    /// A device: a compute word (`cpu`), or one of its units (`npu:0`, `gpu:1`).
    pub device: String,
    /// Jobs at once, at least one.
    #[map(default = 1)]
    pub concurrency: u32,
}

/// Where and when enrichment runs.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ComputeProfile {
    /// Its name.
    #[map(default = ComputeProfile::default().name)]
    pub name: String,
    /// The devices jobs may run on, each with its concurrency; an enricher runs on the first whose compute word it
    /// lists.
    #[map(default = ComputeProfile::default().devices)]
    pub devices: Vec<DeviceLimit>,
    /// The hours of the day (0 to 23, local time) in which idle work runs.
    #[map(default = ComputeProfile::default().idle_hours)]
    pub idle_hours: Vec<u8>,
    /// Whether an enricher that sends content off this node may run at all.
    #[map(default)]
    pub sends_content: bool,
}

impl ComputeProfile {
    /// The device an enricher computing on any of `compute` runs on, with its limit.
    pub fn device_for(&self, compute: &[String]) -> Option<&DeviceLimit> {
        self.devices.iter().find(|d| {
            let word = d.device.split(':').next().unwrap_or_default();
            compute.iter().any(|c| c == word || *c == d.device)
        })
    }

    /// Whether `hour` (0 to 23) is idle time.
    pub fn is_idle(&self, hour: u8) -> bool {
        self.idle_hours.contains(&hour)
    }
}

impl Default for ComputeProfile {
    /// Local only: one job at a time on the CPU, idle from 01:00 to 06:00, nothing sent away.
    fn default() -> ComputeProfile {
        ComputeProfile {
            name: "local".to_string(),
            devices: vec![DeviceLimit {
                device: names::compute::CPU.to_string(),
                concurrency: 1,
            }],
            idle_hours: (1..=5).collect(),
            sends_content: false,
        }
    }
}
