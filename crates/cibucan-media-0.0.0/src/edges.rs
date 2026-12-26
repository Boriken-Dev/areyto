//! An engine's abilities as the core's edges, and back: what lets a byte engine be planned and opened as a step.
//!
//! Each ability is an edge from bytes to bytes. It takes a flow whose `type` is its `from` (or whose `top` is, for a
//! pattern such as `video/*`), sets the output's `type` to its `to`, keeps the input's other properties, and obeys
//! each limit it holds on the properties that limit measures, at most. A host's [`Spec`] is rebuilt from what the
//! core opens it with: the input's description, the limits asked of the output, and the picture-and-sound settings,
//! which travel in the open's options under [`STREAM`].
//!
//! A host that loaded an engine as a plugin has its edges and no [`Abilities`]: [`abilities_of`] reads them back, for
//! [`plan`](crate::plan::plan), and [`open_of`] is how the [`Spec`] of a way it chose is opened, with the one codec it
//! wants of each track ([`TO`]) and the device ([`DEVICE`]).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use cibucan::guatiao::{FromValue, Map, ToValue};
use cibucan::model::{
    Cost as EdgeCost, Edge, Edges, Input, Limit, Need, Obeys, Open, Output, compare,
};
use cibucan::{BYTES, Described};

use crate::formats::Format;
use crate::forms::bytes;
use crate::limits::{self, Limits};
use crate::models::{Abilities, Ability, Cost, Media, Spec, StreamSpec};

/// The key of an open's options that carries a [`StreamSpec`].
pub const STREAM: &str = "stream";
/// The key of an open's options that says the format to make, of those the edge's `format` covers: which codec of
/// those it writes each track is to have. Not said, the edge's own.
pub const TO: &str = "to";
/// The key of an open's options that names the device ([`Spec::device`]).
pub const DEVICE: &str = "device";

/// The name of the edge of ability `at`.
pub fn edge_name(at: usize) -> String {
    format!("ability{at}")
}

/// The properties limit `name` is measured on: the well-known ones', else the name without `max_`.
pub fn properties_of(name: &str) -> Vec<String> {
    match limits::measure(name) {
        Some(measure) => measure.properties.iter().map(ToString::to_string).collect(),
        None => alloc::vec![name.strip_prefix("max_").unwrap_or(name).to_string()],
    }
}

/// The core's limits for media limits: each a ceiling on its properties (both sides, for `max_edge`).
pub fn core_limits(limits: &Limits) -> Vec<Limit> {
    let mut out = Vec::new();
    for (name, value) in limits.iter() {
        for property in properties_of(name) {
            out.push(Limit::at_most(&property, value));
        }
    }
    out
}

/// A bytes flow of `media`: its essence as `type`, its top-level type, its whole format, and its properties.
pub fn described(media: &Media) -> Described {
    let mut flow = Described::new(BYTES);
    if let Ok(format) = Format::parse(&media.format) {
        flow.description
            .set(cibucan::model::bytes::TYPE, format.essence());
        flow.description.set(bytes::TOP, format.top());
    }
    flow.description.set(bytes::FORMAT, media.format.as_str());
    for (name, value) in media.properties.iter() {
        flow.description.set(name, value);
    }
    flow
}

/// The edge of one ability.
pub fn edge_of(at: usize, ability: &Ability, needs: &[Need]) -> Option<Edge> {
    let from = Format::parse(&ability.from).ok()?;
    let to = Format::parse(&ability.to).ok()?;
    let accepts = if from.is_pattern() {
        Limit::exactly(bytes::TOP, from.top())
    } else {
        Limit::one_of(cibucan::model::bytes::TYPE, [from.essence()])
    };
    let mut output = Output::of(BYTES).keeping(0);
    if !to.is_pattern() {
        output = output
            .setting(cibucan::model::bytes::TYPE, to.essence())
            .setting(bytes::TOP, to.top())
            .setting(bytes::FORMAT, ability.to.as_str());
    }
    let mut obeys: Vec<Obeys> = Vec::new();
    for name in &ability.limits {
        for property in properties_of(name) {
            if !obeys.iter().any(|have| have.property == property) {
                obeys.push(Obeys::new(&property, &[compare::AT_MOST]));
            }
        }
    }
    output.obeys = obeys;
    Some(Edge {
        name: edge_name(at),
        takes: alloc::vec![Input::of(BYTES).accepting(accepts)],
        gives: alloc::vec![output],
        needs: needs.to_vec(),
        cost: EdgeCost {
            per_unit: ability.cost.cpu.max(0.0),
            setup: 0.0,
            latency_ms: ability.cost.latency_ms,
        },
        lossy: !ability.lossless,
        seek: ability.seek.clone(),
        streams: ability.streaming,
        joins: None,
    })
}

/// Every ability of an engine as edges.
pub fn edges_of(abilities: &Abilities, needs: &[Need]) -> Edges {
    Edges {
        step: abilities.engine.clone(),
        edges: abilities
            .abilities
            .iter()
            .enumerate()
            .filter_map(|(at, ability)| edge_of(at, ability, needs))
            .collect(),
        why: abilities.why.clone(),
    }
}

/// The spec a byte engine is opened with for `open`, through the abilities its edges were made from.
///
/// # Errors
///
/// Why it cannot be made: an edge it never named, an input that is not bytes, options that do not read.
pub fn spec_of(open: &Open, abilities: &Abilities) -> Result<Spec, String> {
    let [name] = &open.edges[..] else {
        return Err("a byte engine runs one edge at a time".to_string());
    };
    let ability = abilities
        .abilities
        .iter()
        .enumerate()
        .find(|(at, _)| edge_name(*at) == *name)
        .map(|(_, ability)| ability)
        .ok_or_else(|| format!("no edge `{name}`"))?;
    let [input] = &open.inputs[..] else {
        return Err("a byte engine takes one flow".to_string());
    };
    if input.form != BYTES {
        return Err("a byte engine takes bytes".to_string());
    }
    let text = |key: &str| {
        input
            .description
            .get(key)
            .and_then(|value| <&str>::try_from(value).ok())
            .map(ToString::to_string)
    };
    let from = text(bytes::FORMAT)
        .or_else(|| text(cibucan::model::bytes::TYPE))
        .ok_or("the input does not say what its bytes are")?;
    let mut limits = Limits::new();
    for limit in open.holds.iter().flatten() {
        if limit.compare != compare::AT_MOST {
            return Err(format!("`{}` is held only at most", limit.property));
        }
        let value = u64::from_value(&limit.value)
            .map_err(|_| format!("`{}` is not a whole number", limit.property))?;
        let name = ability
            .limits
            .iter()
            .find(|name| properties_of(name).contains(&limit.property))
            .cloned()
            .ok_or_else(|| format!("no limit on `{}` here", limit.property))?;
        let kept = limits.get(&name).map_or(value, |have| have.min(value));
        limits.set(&name, kept);
    }
    let stream = match open.options.get(STREAM) {
        Some(value) => Some(
            StreamSpec::from_value(value)
                .map_err(|_| "the stream settings do not read".to_string())?,
        ),
        None => None,
    };
    let said = |key: &str| match open.options.get(key) {
        Some(value) => <&str>::try_from(value)
            .map(|text| Some(text.to_string()))
            .map_err(|_| format!("the option `{key}` is not text")),
        None => Ok(None),
    };
    let to = match said(TO)? {
        Some(to) => {
            let covered = Format::parse(&ability.to)
                .is_ok_and(|made| Format::parse(&to).is_ok_and(|to| made.covers(&to)));
            if !covered {
                return Err(format!("`{name}` does not make `{to}`"));
            }
            to
        }
        None => ability.to.clone(),
    };
    let device = said(DEVICE)?;
    let mut options = open.options.clone();
    for key in [STREAM, TO, DEVICE] {
        options.remove(key);
    }
    Ok(Spec {
        from,
        to,
        limits,
        range: None,
        device,
        options,
        stream,
    })
}

/// The options of an open for a spec's stream settings.
pub fn options_of(stream: &StreamSpec) -> Map {
    let mut options = Map::new();
    if let Ok(value) = stream.to_value() {
        options.set(STREAM, value);
    }
    options
}

/// What opens ability `at` of an engine for `spec`: [`spec_of`] on the other side gives `spec` back, its range aside,
/// which no edge takes.
pub fn open_of(at: usize, spec: &Spec) -> Open {
    let mut options = spec.options.clone();
    if let Some(stream) = &spec.stream {
        for entry in options_of(stream).iter() {
            options.set(entry.key(), entry.value().clone());
        }
    }
    options.set(TO, spec.to.as_str());
    if let Some(device) = &spec.device {
        options.set(DEVICE, device.as_str());
    }
    Open {
        edges: alloc::vec![edge_name(at)],
        inputs: alloc::vec![described(&Media {
            format: spec.from.clone(),
            properties: Limits::new(),
        })],
        holds: alloc::vec![core_limits(&spec.limits)],
        from: None,
        options,
    }
}

/// The abilities `edges` were made from, each at its own place, as far as edges say them: not the devices, nor the
/// codecs an input may have. An edge that is no ability's is left out, and a place with no edge holds an ability that
/// takes nothing.
pub fn abilities_of(edges: &Edges) -> Abilities {
    let mut abilities: Vec<Ability> = Vec::new();
    for edge in &edges.edges {
        let Some(at) = edge
            .name
            .strip_prefix("ability")
            .and_then(|at| at.parse::<u16>().ok())
            .map(usize::from)
        else {
            continue;
        };
        let Some(ability) = ability_of(edge) else {
            continue;
        };
        if abilities.len() <= at {
            abilities.resize_with(at + 1, Ability::default);
        }
        abilities[at] = ability;
    }
    Abilities {
        engine: edges.step.clone(),
        abilities,
        failed: Vec::new(),
        why: edges.why.clone(),
    }
}

/// What one edge says of the ability it is.
fn ability_of(edge: &Edge) -> Option<Ability> {
    let ([takes], [gives]) = (&edge.takes[..], &edge.gives[..]) else {
        return None;
    };
    let from = takes.accepts.iter().find_map(|limit| {
        let first = <&[cibucan::guatiao::Value]>::try_from(&limit.value)
            .ok()
            .and_then(|list| list.first())
            .unwrap_or(&limit.value);
        let text = <&str>::try_from(first).ok()?;
        match limit.property.as_str() {
            bytes::TOP => Some(format!("{text}/*")),
            cibucan::model::bytes::TYPE => Some(text.to_string()),
            _ => None,
        }
    })?;
    let to = gives
        .sets
        .get(bytes::FORMAT)
        .and_then(|value| <&str>::try_from(value).ok())?;
    let obeyed = |property: &String| gives.obeys.iter().any(|obeys| obeys.property == *property);
    let mut limits: Vec<String> = limits::WELL_KNOWN
        .iter()
        .filter(|name| properties_of(name).iter().all(&obeyed))
        .map(ToString::to_string)
        .collect();
    for obeys in &gives.obeys {
        if !limits
            .iter()
            .any(|name| properties_of(name).contains(&obeys.property))
        {
            limits.push(format!("max_{}", obeys.property));
        }
    }
    Some(Ability {
        from,
        to: to.to_string(),
        limits,
        options: None,
        seek: edge.seek.clone(),
        streaming: edge.streams,
        lossless: !edge.lossy,
        devices: Vec::new(),
        cost: Cost {
            cpu: edge.cost.per_unit,
            latency_ms: edge.cost.latency_ms,
            ..Cost::default()
        },
    })
}
