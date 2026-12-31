//! Profiles: named, editable data that says how pairing and enrichment run. Every limit has a default here and none
//! is a constant elsewhere; each derives `Schema`, so a form for it comes from its schema.

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::names;

use crate::nodes::device_is;

/// How a library pairs its items with metadata.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct MetadataProfile {
    /// Its name.
    #[map(default = MetadataProfile::default().name)]
    pub name: String,
    /// Metadata locations (`names::location`) or provider ids, most preferred first; a provider named by neither is
    /// not asked. None for [`MetadataProfile::ORDER`], as it is in the build that reads it.
    #[map(default)]
    pub order: Vec<String>,
    /// A candidate at or above this confidence (0 to 100) is linked without asking; one below waits for a person.
    #[map(default = MetadataProfile::AUTO_ACCEPT)]
    pub auto_accept: u8,
}

impl MetadataProfile {
    /// The default [`auto_accept`](MetadataProfile::auto_accept).
    pub const AUTO_ACCEPT: u8 = 80;

    /// The order of a library nobody chose one for.
    pub const ORDER: [&str; 5] = [
        names::location::SIDECAR,
        names::location::XATTR,
        names::location::EMBEDDED,
        names::location::REMOTE,
        names::location::ONLINE,
    ];

    /// Where `provider` (with its `location`) ranks: lower is preferred; `None` when the profile does not use it.
    pub fn rank(&self, provider: &str, location: &str) -> Option<usize> {
        let place = |word: &str| {
            if self.order.is_empty() {
                MetadataProfile::ORDER.iter().position(|o| *o == word)
            } else {
                self.order.iter().position(|o| o == word)
            }
        };
        place(provider).or_else(|| place(location))
    }
}

impl Default for MetadataProfile {
    fn default() -> MetadataProfile {
        MetadataProfile {
            name: "default".to_string(),
            order: Vec::new(),
            auto_accept: MetadataProfile::AUTO_ACCEPT,
        }
    }
}

/// How many jobs one device runs at once.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct DeviceLimit {
    /// A device: a compute word (`cpu`), or one of its units (`npu:0`, `gpu:1`).
    pub device: String,
    /// Jobs at once, at least one.
    #[map(default = 1)]
    pub concurrency: u32,
}

impl Default for DeviceLimit {
    /// One job at once on the CPU.
    fn default() -> DeviceLimit {
        DeviceLimit {
            device: names::compute::CPU.to_string(),
            concurrency: 1,
        }
    }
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
        self.devices
            .iter()
            .find(|d| compute.iter().any(|c| device_is(&d.device, c)))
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
            devices: vec![DeviceLimit::default()],
            idle_hours: (1..=5).collect(),
            sends_content: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_names_no_limit_runs_one_job_either_way() {
        let cpu = DeviceLimit::default();
        let mut named = areyto_api::guatiao::Map::new();
        named.set("device", cpu.device.as_str());
        let read = DeviceLimit::from_value(&named.into()).expect("read");
        assert_eq!(read, cpu);
    }

    #[test]
    fn a_library_nobody_chose_an_order_for_follows_the_builds_and_keeps_none() {
        let none = MetadataProfile::default();
        assert_eq!(none.rank("any", names::location::SIDECAR), Some(0));
        assert_eq!(none.rank("any", names::location::ONLINE), Some(4));
        assert_eq!(none.rank("any", "elsewhere"), None);
        let kept = none.to_value().expect("a value");
        let read = MetadataProfile::from_value(&kept).expect("read");
        assert!(read.order.is_empty(), "the order it was made with is kept");

        let chosen = MetadataProfile {
            order: vec!["mine".to_string(), names::location::ONLINE.to_string()],
            ..MetadataProfile::default()
        };
        assert_eq!(chosen.rank("mine", names::location::ONLINE), Some(0));
        assert_eq!(chosen.rank("any", names::location::ONLINE), Some(1));
        assert_eq!(chosen.rank("any", names::location::SIDECAR), None);
    }
}
