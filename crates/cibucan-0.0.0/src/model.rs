//! What is said while a flow is set up, never per unit: forms, descriptions, limits, and what a step can do.
//!
//! A **form** is what a flow's units are: an open name its provider makes up (`acme.scan`), or [`BYTES`](crate::BYTES)
//! for a file's own bytes. A **description** is what is true of the whole flow, a guatiao value under a schema the
//! form's owner declares; its top-level keys are the **properties** limits are measured against. The core compares
//! names and applies limits; it never asks what a form or a property means.

#![forbid(unsafe_code)]

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use guatiao::{FromValue, Map, Number, Schema, ToValue, TryAsRef, Value};

/// The axes a [`Range`] is on.
pub mod axis {
    /// Time on the item's own clock, in milliseconds.
    pub const TIME: &str = "time";
    /// Whole units of the item, counted from 0: pages, records.
    pub const UNITS: &str = "units";
    /// Bytes of the output.
    pub const BYTES: &str = "bytes";
}

/// Which part of an item is wanted, on the item's own axis: [`axis`].
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Range {
    /// The axis and therefore the unit of both bounds.
    pub axis: String,
    /// Where it begins.
    pub start: u64,
    /// Where it ends, excluded. Absent means through the item's end.
    pub end: Option<u64>,
}

/// How a [`Limit`] compares a property with its value.
pub mod compare {
    /// The property is at most the value (numbers).
    pub const AT_MOST: &str = "at_most";
    /// The property is at least the value (numbers).
    pub const AT_LEAST: &str = "at_least";
    /// The property is the value (numbers or text).
    pub const EXACTLY: &str = "exactly";
    /// The property is one of the values, a list (numbers or text).
    pub const ONE_OF: &str = "one_of";
    /// Every way, in order.
    pub const ALL: [&str; 4] = [AT_MOST, AT_LEAST, EXACTLY, ONE_OF];
}

/// What a step needs before it runs ([`Need::kind`]).
pub mod need {
    /// A program it starts. The planner uses such a step only when the host allows programs.
    pub const PROGRAM: &str = "program";
    /// A library it loads.
    pub const LIBRARY: &str = "library";
    /// A device it runs on.
    pub const DEVICE: &str = "device";
    /// Memory, in bytes.
    pub const MEMORY: &str = "memory";
    /// Disk, in bytes.
    pub const DISK: &str = "disk";
}

/// How an edge's output can be begun part of the way through ([`Edge::seek`]).
pub mod seek {
    /// Only from the beginning.
    pub const NONE: &str = "none";
    /// From wherever its input is given from.
    pub const BY_INPUT: &str = "by_input";
    /// From a position on the axis, asked when it is opened.
    pub const BY_POSITION: &str = "by_position";
}

/// The properties the core itself reads in any flow's description, whatever its form. There is one.
pub mod property {
    /// `true` when every unit of the flow stands alone: losing one harms no other. A live chain drops the oldest
    /// unit of a full queue only for such a flow, and makes the producer of any other wait. Absent, or anything but
    /// `true`: they do not.
    pub const ALONE: &str = "alone";
}

/// The requests the core names ([`Run::ask`](crate::kinds::Run::ask)), for any flow. A run that does not know one
/// answers unsupported.
pub mod request {
    /// Give every unit held now (units a run keeps back until those after them come, or until its input ends) as if
    /// the input ended, without ending: the output does not end, and the run takes input again once it gave them. It
    /// may have forgotten what it was given before: whoever asks sends next a unit that can be begun at
    /// ([`BEGINS`](crate::unit::flags::BEGINS)). A run that needs one and is given another skips to the next there is,
    /// flags the first unit after with [`GAP`](crate::unit::flags::GAP), and asks for one if its medium has a request
    /// for it. Its value is null.
    pub const GIVE_HELD: &str = "give_held";
}

/// Whether a flow described by `description` has units that stand alone ([`property::ALONE`]).
pub fn stands_alone(description: &Map) -> bool {
    description
        .get(property::ALONE)
        .and_then(|value| bool::from_value(value).ok())
        .unwrap_or(false)
}

/// The properties of the core's own form, [`BYTES`](crate::BYTES).
pub mod bytes {
    /// What the bytes are: an open name the type's owner gives. Text.
    pub const TYPE: &str = "type";
    /// How many bytes there are, when known. A number.
    pub const LENGTH: &str = "length";
}

/// A flow: its form and its description.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Described {
    /// Its form.
    pub form: String,
    /// What is true of the whole flow: a map of properties under the form's owner's schema.
    #[map(default)]
    pub description: Map,
}

impl Described {
    /// A flow of `form` with no properties yet.
    pub fn new(form: &str) -> Described {
        Described {
            form: form.to_string(),
            description: Map::new(),
        }
    }

    /// The same with `property` set to `value`.
    #[must_use]
    pub fn with(mut self, property: &str, value: impl Into<Value>) -> Described {
        self.description.set(property, value);
        self
    }

    /// Property `name`.
    pub fn property(&self, name: &str) -> Option<&Value> {
        self.description.get(name)
    }
}

/// A limit: a described property compared with a value. Declared by whoever asks, measured by the core.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Limit {
    /// The property it is measured against: a top-level key of the description.
    pub property: String,
    /// How it compares: [`compare`].
    pub compare: String,
    /// The value: a number or text, a list of them for `one_of`.
    pub value: Value,
}

impl Limit {
    /// `property` compared by `compare` with `value`.
    pub fn new(property: &str, compare: &str, value: impl Into<Value>) -> Limit {
        Limit {
            property: property.to_string(),
            compare: compare.to_string(),
            value: value.into(),
        }
    }

    /// At most `value`.
    pub fn at_most(property: &str, value: u64) -> Limit {
        Limit::new(property, compare::AT_MOST, value)
    }

    /// At least `value`.
    pub fn at_least(property: &str, value: u64) -> Limit {
        Limit::new(property, compare::AT_LEAST, value)
    }

    /// Exactly `value`.
    pub fn exactly(property: &str, value: impl Into<Value>) -> Limit {
        Limit::new(property, compare::EXACTLY, value)
    }

    /// One of `values`.
    pub fn one_of<V: Into<Value>>(property: &str, values: impl IntoIterator<Item = V>) -> Limit {
        let list: guatiao::List = values.into_iter().map(Into::into).collect();
        Limit::new(property, compare::ONE_OF, list)
    }

    /// Whether `description` holds it. A property the description does not have does not: a limit on something
    /// nobody said is enforced, never assumed met. A comparison the core does not know does not hold either.
    pub fn holds(&self, description: &Map) -> bool {
        description
            .get(&self.property)
            .is_some_and(|have| self.holds_for(have))
    }

    /// Whether the value `have` holds it.
    pub fn holds_for(&self, have: &Value) -> bool {
        match self.compare.as_str() {
            compare::AT_MOST => order(have, &self.value).is_some_and(Ordering::is_le),
            compare::AT_LEAST => order(have, &self.value).is_some_and(Ordering::is_ge),
            compare::EXACTLY => same(have, &self.value),
            compare::ONE_OF => <&[Value]>::try_from(&self.value)
                .is_ok_and(|list| list.iter().any(|value| same(have, value))),
            _ => false,
        }
    }

    /// What a description becomes when an output is held to this limit: the property set to the nearest value
    /// that holds it, when it does not hold already. `None` for a comparison the core does not know.
    pub fn apply(&self, description: &mut Map) -> Option<()> {
        if self.holds(description) {
            return Some(());
        }
        let value = match self.compare.as_str() {
            compare::AT_MOST | compare::AT_LEAST | compare::EXACTLY => self.value.clone(),
            compare::ONE_OF => <&[Value]>::try_from(&self.value).ok()?.first()?.clone(),
            _ => return None,
        };
        description.set(&self.property, value);
        Some(())
    }
}

/// Two numbers by value, or two texts by their bytes; `None` for anything else.
fn order(a: &Value, b: &Value) -> Option<Ordering> {
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return a.partial_cmp(&b);
    }
    let (a, b): (&str, &str) = (a.try_into().ok()?, b.try_into().ok()?);
    Some(a.cmp(b))
}

fn same(a: &Value, b: &Value) -> bool {
    order(a, b) == Some(Ordering::Equal)
}

/// A number's value: exact for whole numbers up to 2^53, close beyond.
pub(crate) fn number(value: &Value) -> Option<f64> {
    let number: &Number = value.try_as_ref()?;
    number.parse::<f64>().ok()
}

/// A property a step can hold its output to, and how ([`Output::obeys`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Obeys {
    /// The property.
    pub property: String,
    /// The comparisons it can be held to: [`compare`].
    #[map(default)]
    pub compare: Vec<String>,
    /// Whether the limit may also change while it runs ([`Run::hold`](crate::kinds::Run::hold)), not only when it
    /// opens.
    #[map(default)]
    pub changes: bool,
}

impl Obeys {
    /// `property`, by every comparison in `compare`.
    pub fn new(property: &str, compare: &[&str]) -> Obeys {
        Obeys {
            property: property.to_string(),
            compare: compare.iter().map(ToString::to_string).collect(),
            changes: false,
        }
    }

    /// The same, the limit also changed while it runs.
    #[must_use]
    pub fn changing(mut self) -> Obeys {
        self.changes = true;
        self
    }

    /// Whether it can hold `limit`.
    pub fn can(&self, limit: &Limit) -> bool {
        self.property == limit.property && self.compare.contains(&limit.compare)
    }
}

/// One flow an edge takes.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Input {
    /// The forms it takes.
    pub forms: Vec<String>,
    /// What a flow's description must hold for it to be taken.
    #[map(default)]
    pub accepts: Vec<Limit>,
    /// Where its units may be: the surface kinds it reads, by name. Empty: memory.
    #[map(default)]
    pub on: Vec<String>,
}

impl Input {
    /// Takes `form`, any description.
    pub fn of(form: &str) -> Input {
        Input {
            forms: alloc::vec![form.to_string()],
            ..Input::default()
        }
    }

    /// The same, when the description holds `limit` too.
    #[must_use]
    pub fn accepting(mut self, limit: Limit) -> Input {
        self.accepts.push(limit);
        self
    }

    /// Whether it takes `flow`, whose units are `on` (a surface kind; `None` for memory).
    pub fn takes(&self, flow: &Described, on: Option<&str>) -> bool {
        self.forms.contains(&flow.form)
            && self
                .accepts
                .iter()
                .all(|limit| limit.holds(&flow.description))
            && on.is_none_or(|on| self.on.iter().any(|kind| kind == on))
    }
}

/// One flow an edge gives.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Output {
    /// Its form.
    pub form: String,
    /// The properties it sets, whatever came in.
    #[map(default)]
    pub sets: Map,
    /// Which input's description it keeps the rest of; none when it keeps nothing.
    pub keeps: Option<u32>,
    /// The limits it can be held to.
    #[map(default)]
    pub obeys: Vec<Obeys>,
    /// Where its units are: a surface kind, by name; memory when absent.
    pub on: Option<String>,
    /// Outputs like this one come while it runs, as many as there turn out to be: an archive's members, a book's
    /// pages, a capture's flows.
    #[map(default)]
    pub repeats: bool,
    /// Its units can be shared ([`Unit::share`](crate::unit::Unit::share)): one output fed to several steps costs
    /// no copy. Without it a tee copies memory units, and a flow on a surface cannot be fed to several.
    #[map(default)]
    pub shares: bool,
}

impl Output {
    /// Gives `form`, keeping nothing.
    pub fn of(form: &str) -> Output {
        Output {
            form: form.to_string(),
            ..Output::default()
        }
    }

    /// The same, setting `property`.
    #[must_use]
    pub fn setting(mut self, property: &str, value: impl Into<Value>) -> Output {
        self.sets.set(property, value);
        self
    }

    /// The same, keeping input `at`'s description.
    #[must_use]
    pub fn keeping(mut self, at: u32) -> Output {
        self.keeps = Some(at);
        self
    }

    /// The same, obeying limits on `property`.
    #[must_use]
    pub fn obeying(mut self, property: &str, compare: &[&str]) -> Output {
        self.obeys.push(Obeys::new(property, compare));
        self
    }

    /// The same, obeying limits on `property` when it opens and as they change while it runs.
    #[must_use]
    pub fn obeying_changes(mut self, property: &str, compare: &[&str]) -> Output {
        self.obeys.push(Obeys::new(property, compare).changing());
        self
    }

    /// The same, its units shared without a copy.
    #[must_use]
    pub fn sharing(mut self) -> Output {
        self.shares = true;
        self
    }
}

/// Something a step needs before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Need {
    /// What: [`need`].
    pub kind: String,
    /// Which: a program's name, a library's, a device's id.
    #[map(default)]
    pub name: String,
    /// How much, for memory and disk, in bytes.
    pub amount: Option<u64>,
    /// Whether it is there now. A need that is not is never planned through.
    #[map(default = true)]
    pub met: bool,
}

/// What an edge costs, in the step's own rough units: work per unit and to start.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Cost {
    /// Work for each unit.
    #[map(default)]
    pub per_unit: f32,
    /// Work to start.
    #[map(default)]
    pub setup: f32,
    /// Time to the first unit out, in milliseconds.
    #[map(default)]
    pub latency_ms: u32,
}

impl Cost {
    /// What the planner adds for this edge.
    pub fn total(&self) -> f32 {
        self.per_unit.max(0.0) + self.setup.max(0.0)
    }
}

/// One thing a step can do: flows in, flows out.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Edge {
    /// Its name, unique within the step.
    pub name: String,
    /// The flows it takes, in order.
    pub takes: Vec<Input>,
    /// The flows it gives, in order. One that [`repeats`](Output::repeats) is last.
    pub gives: Vec<Output>,
    /// What it needs before it runs.
    #[map(default)]
    pub needs: Vec<Need>,
    /// What it costs.
    #[map(default)]
    pub cost: Cost,
    /// Whether it loses anything of what it takes.
    #[map(default)]
    pub lossy: bool,
    /// How it seeks: [`seek`].
    #[map(default = String::from(seek::NONE))]
    pub seek: String,
    /// Whether its output begins before its input ends.
    #[map(default)]
    pub streams: bool,
    /// Edges of one step with the same group may be run as one, their units never leaving the step: the planner
    /// hands neighbours of a group to the step together.
    pub joins: Option<String>,
}

/// What a step can do here, now.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Edges {
    /// The step and its version, to show.
    pub step: String,
    /// Each thing it can do.
    #[map(default)]
    pub edges: Vec<Edge>,
    /// Why it can do nothing, when it can do nothing. A host shows it.
    pub why: Option<String>,
}

/// What a step is asked to run.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Open {
    /// The edges, by name: one, or neighbours of one group the planner joined, in order.
    pub edges: Vec<String>,
    /// Each flow it takes, as it is.
    #[map(default)]
    pub inputs: Vec<Described>,
    /// The limits each output is held to, by output: what the planner asked of it.
    #[map(default)]
    pub holds: Vec<Vec<Limit>>,
    /// Where to begin on the axis, for an edge that seeks by position.
    pub from: Option<i64>,
    /// The step's own options, under its own schema.
    #[map(default)]
    pub options: Map,
}

/// A request a step makes of what feeds it ([`Run::asking`](crate::kinds::Run::asking)), by an open name its
/// form's owner declares: a runner hands it to the step before, as [`Run::ask`](crate::kinds::Run::ask) on the
/// output that feeds `input`.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Ask {
    /// The input it is about.
    #[map(default)]
    pub input: u32,
    /// What it asks.
    pub name: String,
    /// What it needs with it; null when nothing.
    #[map(default)]
    pub value: Value,
}

impl Ask {
    /// `name` of what feeds `input`, with nothing more.
    pub fn new(input: u32, name: &str) -> Ask {
        Ask {
            input,
            name: name.to_string(),
            value: Value::null(),
        }
    }
}

/// How far a run is.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Progress {
    /// Units taken.
    #[map(default)]
    pub taken: u64,
    /// Units given.
    #[map(default)]
    pub given: u64,
    /// The furthest position given on the axis.
    pub position: Option<i64>,
    /// Where the axis ends, when known.
    pub end: Option<i64>,
}

/// Something a step uses that is somebody else's, said the way its licence asks, for a host to show.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Notice {
    /// What it is.
    pub component: String,
    /// Its version, as it says it itself.
    pub version: Option<String>,
    /// Its licence.
    pub license: Option<String>,
    /// What there is to say of it, as plain text.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_comparison_measures_its_property() {
        let flow = Described::new("acme.thing")
            .with("size", 10u64)
            .with("kind", "x");
        assert!(Limit::at_most("size", 10).holds(&flow.description));
        assert!(!Limit::at_most("size", 9).holds(&flow.description));
        assert!(Limit::at_least("size", 10).holds(&flow.description));
        assert!(Limit::exactly("kind", "x").holds(&flow.description));
        assert!(Limit::one_of("kind", ["y", "x"]).holds(&flow.description));
        assert!(!Limit::one_of("kind", ["y"]).holds(&flow.description));
        assert!(!Limit::at_most("missing", 1).holds(&flow.description));
        assert!(!Limit::new("size", "roughly", 10u64).holds(&flow.description));
    }

    #[test]
    fn applying_a_limit_sets_the_nearest_value_that_holds() {
        let mut description = Described::new("acme.thing").with("size", 10u64).description;
        Limit::at_most("size", 4).apply(&mut description);
        assert!(Limit::exactly("size", 4u64).holds(&description));
        Limit::at_most("size", 8).apply(&mut description);
        assert!(Limit::exactly("size", 4u64).holds(&description));
        assert!(
            Limit::new("size", "roughly", 1u64)
                .apply(&mut description)
                .is_none()
        );
    }
}
