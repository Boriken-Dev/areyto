//! Nodes: the processes that run jobs, and what each one has. A job says what it needs; a node
//! claims only jobs whose needs it meets.

use std::time::{SystemTime, UNIX_EPOCH};

use areyto_api::guatiao::{FromValue, Schema, ToValue};

use crate::profile::DeviceLimit;

/// A network interface a node can send on.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Interface {
    /// Its name on the host (`eth1`).
    pub name: String,
    /// The networks it reaches.
    #[map(default)]
    pub networks: Vec<String>,
}

/// A node and what it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Node {
    /// Its id, unique among the nodes sharing a catalog.
    pub id: String,
    /// Its devices, each with how many jobs at once.
    #[map(default)]
    pub devices: Vec<DeviceLimit>,
    /// The sources it reads, by id.
    #[map(default)]
    pub sources: Vec<String>,
    /// Its network interfaces.
    #[map(default)]
    pub interfaces: Vec<Interface>,
    /// The networks it reaches besides its interfaces'.
    #[map(default)]
    pub networks: Vec<String>,
    /// The converters it runs, by id.
    #[map(default)]
    pub converters: Vec<String>,
    /// The services it asks for metadata lookups, by metadata provider id. A node claiming with services claims
    /// lookups of those services only, and one claiming without any claims no lookup.
    #[map(default)]
    pub services: Vec<String>,
    /// When it last checked in, milliseconds since the Unix epoch.
    pub seen: Option<i64>,
}

/// What a job takes from the node that runs it. Every field left empty asks nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Needs {
    /// Devices any one of which runs it: a compute word (`gpu`) or one unit (`gpu:1`).
    #[map(default)]
    pub devices: Vec<String>,
    /// The source its bytes come from.
    pub source: Option<String>,
    /// The interface it sends on.
    pub interface: Option<String>,
    /// The network it reaches.
    pub network: Option<String>,
    /// The converter it runs.
    pub converter: Option<String>,
    /// The metadata provider a lookup asks: only a node claiming for it runs the job.
    pub service: Option<String>,
}

/// Whether `device` (`gpu:1`) is `wanted` (`gpu` or `gpu:1`).
pub fn device_is(device: &str, wanted: &str) -> bool {
    device == wanted || device.split(':').next() == Some(wanted)
}

impl Node {
    /// Whether this node has everything `needs` asks.
    pub fn meets(&self, needs: &Needs) -> bool {
        let named = |list: &[String], want: &Option<String>| {
            want.as_ref().is_none_or(|w| list.iter().any(|v| v == w))
        };
        let device = needs.devices.is_empty()
            || self
                .devices
                .iter()
                .any(|d| needs.devices.iter().any(|w| device_is(&d.device, w)));
        let interface = needs
            .interface
            .as_ref()
            .is_none_or(|w| self.interfaces.iter().any(|i| i.name == *w));
        let network = needs.network.as_ref().is_none_or(|w| {
            self.networks.iter().any(|n| n == w)
                || self
                    .interfaces
                    .iter()
                    .any(|i| i.networks.iter().any(|n| n == w))
        });
        let service = match &needs.service {
            Some(wanted) => self.services.iter().any(|s| s == wanted),
            None => self.services.is_empty(),
        };
        device
            && interface
            && network
            && named(&self.sources, &needs.source)
            && named(&self.converters, &needs.converter)
            && service
    }
}

/// Now, in milliseconds since the Unix epoch: what claims, leases and `seen` are kept in.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
