//! Nodes: the processes that run jobs, and what each one has. A job says what it needs; a node
//! claims only jobs whose needs it meets.

use std::time::{SystemTime, UNIX_EPOCH};

use areyto_api::guatiao::{FromValue, Schema, ToValue};

use crate::profile::DeviceLimit;

/// The lease ([`crate::DbStore::leases`]) of the node that runs once-only work (scheduled scans, change feeds, model
/// refresh, purging).
pub const LEADER: &str = "leader";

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
    /// Whether this node has one of the devices `needs` names, when it names any.
    pub(crate) fn has_device(&self, needs: &Needs) -> bool {
        needs.devices.is_empty()
            || self
                .devices
                .iter()
                .any(|d| needs.devices.iter().any(|w| device_is(&d.device, w)))
    }

    /// Whether this node has everything `needs` asks.
    pub fn meets(&self, needs: &Needs) -> bool {
        let named = |list: &[String], want: &Option<String>| {
            want.as_ref().is_none_or(|w| list.iter().any(|v| v == w))
        };
        let device = self.has_device(needs);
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

/// The characters a lane's value escapes: the separators, and the escape itself.
const LANE_ESCAPED: [char; 4] = ['%', ';', ',', '='];

/// `value` as it stands in a lane: each of [`LANE_ESCAPED`] as `%` and its two hex digits.
fn lane_value(value: &str, into: &mut String) {
    for c in value.chars() {
        if LANE_ESCAPED.contains(&c) {
            into.push_str(&format!("%{:02X}", u32::from(c)));
        } else {
            into.push(c);
        }
    }
}

/// A value of a lane read back; `None` for an escape [`lane_value`] does not write.
fn from_lane_value(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let hex = rest.get(at + 1..at + 3)?;
        let c = char::from(u8::from_str_radix(hex, 16).ok()?);
        if !LANE_ESCAPED.contains(&c) {
            return None;
        }
        out.push(c);
        rest = &rest[at + 3..];
    }
    out.push_str(rest);
    Some(out)
}

impl Needs {
    /// What it asks, written one way: each part asked as `name=value`, in the order of their names, joined by `;`;
    /// the devices sorted, each once, joined by `,`; `%`, `;`, `,` and `=` in a value as `%25`, `%3B`, `%2C` and
    /// `%3D`. Empty when it asks nothing. Jobs that ask the same are in one lane, however their lists were ordered.
    pub fn lane(&self) -> String {
        let mut devices = self.devices.clone();
        devices.sort();
        devices.dedup();
        fn one(v: &Option<String>) -> Vec<&str> {
            v.iter().map(String::as_str).collect()
        }
        let parts: [(&str, Vec<&str>); 6] = [
            ("converter", one(&self.converter)),
            ("devices", devices.iter().map(String::as_str).collect()),
            ("interface", one(&self.interface)),
            ("network", one(&self.network)),
            ("service", one(&self.service)),
            ("source", one(&self.source)),
        ];
        let mut lane = String::new();
        for (name, values) in parts.iter().filter(|(_, values)| !values.is_empty()) {
            if !lane.is_empty() {
                lane.push(';');
            }
            lane.push_str(name);
            lane.push('=');
            for (n, value) in values.iter().enumerate() {
                if n > 0 {
                    lane.push(',');
                }
                lane_value(value, &mut lane);
            }
        }
        lane
    }

    /// The needs `lane` ([`Needs::lane`]) writes; `None` for a text it does not write.
    pub fn from_lane(lane: &str) -> Option<Needs> {
        let mut needs = Needs::default();
        if lane.is_empty() {
            return Some(needs);
        }
        let mut last = "";
        for part in lane.split(';') {
            let (name, value) = part.split_once('=')?;
            // Each part once, in the order of their names.
            if name <= last {
                return None;
            }
            last = name;
            let slot = match name {
                "devices" => {
                    needs.devices = value
                        .split(',')
                        .map(from_lane_value)
                        .collect::<Option<Vec<_>>>()?;
                    continue;
                }
                "converter" => &mut needs.converter,
                "interface" => &mut needs.interface,
                "network" => &mut needs.network,
                "service" => &mut needs.service,
                "source" => &mut needs.source,
                _ => return None,
            };
            *slot = Some(from_lane_value(value)?);
        }
        Some(needs)
    }
}

/// Now, in milliseconds since the Unix epoch: what claims, leases and `seen` are kept in.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    /// Needs written as a lane read back as they were, their devices sorted, and two orders of one list are one lane.
    #[test]
    fn a_lane_reads_back_as_the_needs_it_was_written_from() {
        let needs = Needs {
            devices: vec!["npu".to_string(), "gpu:1".to_string(), "gpu:1".to_string()],
            source: some("a;b=c,d%e"),
            interface: some(""),
            network: some("10.0.0.0/8"),
            converter: some("pcap-to-text"),
            service: some("tmdb"),
        };
        let lane = needs.lane();
        assert_eq!(
            lane,
            "converter=pcap-to-text;devices=gpu:1,npu;interface=;network=10.0.0.0/8;service=tmdb;\
             source=a%3Bb%3Dc%2Cd%25e"
        );
        let back = Needs::from_lane(&lane).expect("a lane");
        assert_eq!(
            back,
            Needs {
                devices: vec!["gpu:1".to_string(), "npu".to_string()],
                ..needs.clone()
            }
        );
        let reordered = Needs {
            devices: vec!["gpu:1".to_string(), "npu".to_string()],
            ..needs
        };
        assert_eq!(reordered.lane(), lane);
        assert_eq!(Needs::default().lane(), "");
        assert_eq!(Needs::from_lane(""), Some(Needs::default()));
        let device = Needs {
            devices: vec![String::new()],
            ..Needs::default()
        };
        assert_eq!(Needs::from_lane(&device.lane()), Some(device));
    }

    /// A text no needs write is no lane: an unknown part, a part twice or out of order, an escape of another character.
    #[test]
    fn a_text_no_needs_write_is_no_lane() {
        for text in [
            "speed=fast",
            "source=a;source=b",
            "source=a;converter=b",
            "source",
            "source=%41",
            "source=%2",
        ] {
            assert_eq!(Needs::from_lane(text), None, "{text}");
        }
    }
}
