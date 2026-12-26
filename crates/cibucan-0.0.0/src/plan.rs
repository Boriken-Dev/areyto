//! The cheapest chain of edges from what there is to what is wanted.
//!
//! [`plan`] is pure: the same [`Request`] gives the same [`Plan`]. It searches the flows that can be made, cheapest
//! first, firing an edge once every flow it takes is made (a generalisation of Dijkstra's search to edges that take
//! several flows), and stops after [`Request::most`] flows. A flow is its form, its description and where its units
//! are; an edge takes one when the form is one it names and the description holds every limit it accepts. An edge's
//! output keeps an input's description where it says so, sets what it sets, and when it obeys a limit that is wanted
//! (or that a next edge accepts), it is asked to hold it, which the stage carries in [`Stage::holds`].
//!
//! Costs: each edge's [`Cost::total`](crate::model::Cost::total), plus [`Request::leaving`] for each flow whose units
//! leave a device for another step. Neighbours of one step whose edges share a [`joins`](crate::model::Edge::joins)
//! group are handed to the step as one stage ([`Stage::joined`]), and their units do not leave. An edge that needs a
//! program is planned through only when [`Request::allow`] names programs; a need that is not met never is.
//!
//! A flow taken by several (stages, or the flows wanted) is a [`Tee`]: the runner hands each taker its own unit,
//! shared without a copy when the edge that gives it says its units share, else copied, which the plan says. A flow
//! on a surface whose units cannot be shared is never fed to several: that is no way.
//!
//! When there is no way, [`NoWay`] says why, for each flow wanted that could not be had.

#![forbid(unsafe_code)]

use alloc::collections::BinaryHeap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;

use guatiao::{FromValue, Map, Schema, ToValue};

use crate::model::{Described, Edge, Edges, Limit, need};

/// The most flows a search considers when the request does not say.
pub const MOST: u32 = 4096;

/// A flow wanted.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Want {
    /// Its form.
    pub form: String,
    /// What its description must hold.
    #[map(default)]
    pub limits: Vec<Limit>,
    /// Where its units are to be: a surface kind; memory when absent.
    pub on: Option<String>,
}

impl Want {
    /// A flow of `form`, in memory.
    pub fn of(form: &str) -> Want {
        Want {
            form: form.to_string(),
            ..Want::default()
        }
    }

    /// The same, holding `limit`.
    #[must_use]
    pub fn holding(mut self, limit: Limit) -> Want {
        self.limits.push(limit);
        self
    }
}

/// What [`plan`] is asked.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Request {
    /// The flows there are.
    pub have: Vec<Described>,
    /// The flows wanted.
    pub want: Vec<Want>,
    /// What each step at hand can do, by its place.
    #[map(default)]
    pub steps: Vec<Edges>,
    /// The kinds of need the host allows that are held back otherwise: [`need::PROGRAM`].
    #[map(default)]
    pub allow: Vec<String>,
    /// What it costs a flow's units to leave a device for another step.
    #[map(default = 1.0)]
    pub leaving: f32,
    /// The most flows the search considers; [`MOST`] when 0.
    #[map(default)]
    pub most: u32,
}

/// Where a stage's input comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Source {
    /// The stage it is an output of; absent for a flow there is ([`Request::have`]).
    pub stage: Option<u32>,
    /// Which output of that stage, or which flow there is.
    pub at: u32,
}

/// One step's run in a plan.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Stage {
    /// The step, by its place in [`Request::steps`].
    pub step: u32,
    /// The edges, by name: one, or neighbours joined.
    pub edges: Vec<String>,
    /// Whether neighbours were joined into it.
    #[map(default)]
    pub joined: bool,
    /// Where each flow it takes comes from.
    pub inputs: Vec<Source>,
    /// The limits each output is held to.
    #[map(default)]
    pub holds: Vec<Vec<Limit>>,
    /// What each output is expected to be.
    #[map(default)]
    pub gives: Vec<Described>,
}

/// One flow fed to several takers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Tee {
    /// The flow.
    pub source: Source,
    /// How many take it: stages' inputs and flows wanted.
    pub takers: u32,
    /// Whether each taker but the first gets a copy of every unit, its units not being shared.
    #[map(default)]
    pub copies: bool,
}

/// The way found.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Plan {
    /// The stages, each after those it takes from.
    pub stages: Vec<Stage>,
    /// Where each flow wanted comes from, in the order of [`Request::want`].
    pub outputs: Vec<Source>,
    /// What it costs.
    pub cost: f32,
    /// The flows fed to several, and whether that copies.
    #[map(default)]
    pub tees: Vec<Tee>,
}

/// Why there is no way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoWay {
    /// Each reason, for a person.
    pub reasons: Vec<String>,
}

impl fmt::Display for NoWay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no way: ")?;
        f.write_str(&self.reasons.join("; "))
    }
}

impl core::error::Error for NoWay {}

/// How a flow was made.
#[derive(Debug, Clone)]
enum Made {
    Have(u32),
    Fired {
        step: u32,
        edge: u32,
        inputs: Vec<usize>,
        output: u32,
        holds: Vec<Limit>,
    },
}

#[derive(Debug, Clone)]
struct Node {
    flow: Described,
    on: Option<String>,
    cost: f32,
    made: Made,
    done: bool,
}

#[derive(Debug, PartialEq)]
struct Queued(f32, usize);

impl Eq for Queued {}

impl Ord for Queued {
    fn cmp(&self, other: &Self) -> Ordering {
        // The heap is a max-heap: the cheapest, then the first made, comes out first.
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct Search<'a> {
    request: &'a Request,
    nodes: Vec<Node>,
    queue: BinaryHeap<Queued>,
    most: usize,
    bounded: bool,
    relevant: Vec<Limit>,
}

impl Search<'_> {
    fn usable(&self, edge: &Edge) -> bool {
        edge.needs.iter().all(|needed| {
            needed.met
                && (needed.kind != need::PROGRAM
                    || self.request.allow.iter().any(|kind| kind == need::PROGRAM))
        })
    }

    fn add(&mut self, flow: Described, on: Option<String>, cost: f32, made: Made) {
        if let Some(at) = self
            .nodes
            .iter()
            .position(|node| node.flow == flow && node.on == on)
        {
            let node = &mut self.nodes[at];
            if !node.done && cost < node.cost {
                node.cost = cost;
                node.made = made;
                self.queue.push(Queued(cost, at));
            }
            return;
        }
        if self.nodes.len() >= self.most {
            self.bounded = true;
            return;
        }
        self.nodes.push(Node {
            flow,
            on,
            cost,
            made,
            done: false,
        });
        self.queue.push(Queued(cost, self.nodes.len() - 1));
    }

    /// The cheapest made flow that input `port` of `edge` takes, other than those in `taken`.
    fn cheapest_for(&self, edge: &Edge, port: usize, taken: &[usize]) -> Option<usize> {
        let input = &edge.takes[port];
        self.nodes
            .iter()
            .enumerate()
            .filter(|(at, node)| {
                node.done && !taken.contains(at) && input.takes(&node.flow, node.on.as_deref())
            })
            .min_by(|(a_at, a), (b_at, b)| a.cost.total_cmp(&b.cost).then(a_at.cmp(b_at)))
            .map(|(at, _)| at)
    }

    /// Whether `node` was made by an edge of `step` in `group`.
    fn made_in_group(&self, node: usize, step: u32, group: Option<&str>) -> bool {
        let Some(group) = group else { return false };
        match &self.nodes[node].made {
            Made::Fired { step: by, edge, .. } => {
                *by == step
                    && self.request.steps[*by as usize].edges[*edge as usize]
                        .joins
                        .as_deref()
                        == Some(group)
            }
            Made::Have(_) => false,
        }
    }

    fn fire(&mut self, step: u32, edge_at: u32, inputs: Vec<usize>) {
        let edge = &self.request.steps[step as usize].edges[edge_at as usize];
        let mut cost = edge.cost.total();
        for &input in &inputs {
            cost += self.nodes[input].cost;
            if self.nodes[input].on.is_some()
                && !self.made_in_group(input, step, edge.joins.as_deref())
            {
                cost += self.request.leaving.max(0.0);
            }
        }
        let mut made = Vec::new();
        for (output_at, output) in edge.gives.iter().enumerate() {
            let mut description = match output.keeps {
                Some(kept) => inputs
                    .get(kept as usize)
                    .map(|&input| self.nodes[input].flow.description.clone())
                    .unwrap_or_default(),
                None => Map::new(),
            };
            for entry in output.sets.iter() {
                description.set(entry.key(), entry.value().clone());
            }
            let applicable: Vec<&Limit> = self
                .relevant
                .iter()
                .filter(|limit| {
                    output.obeys.iter().any(|obeys| obeys.can(limit)) && !limit.holds(&description)
                })
                .collect();
            let mut variants: Vec<Vec<Limit>> = alloc::vec![Vec::new()];
            for limit in &applicable {
                variants.push(alloc::vec![(*limit).clone()]);
            }
            if applicable.len() > 1 {
                variants.push(applicable.iter().map(|limit| (*limit).clone()).collect());
            }
            for holds in variants {
                let mut held = description.clone();
                for limit in &holds {
                    limit.apply(&mut held);
                }
                let flow = Described {
                    form: output.form.clone(),
                    description: held,
                };
                made.push((
                    flow,
                    output.on.clone(),
                    Made::Fired {
                        step,
                        edge: edge_at,
                        inputs: inputs.clone(),
                        output: output_at as u32,
                        holds,
                    },
                ));
            }
        }
        for (flow, on, how) in made {
            self.add(flow, on, cost, how);
        }
    }

    /// Fires every edge one of whose inputs `node` (just made final) can be.
    fn expand(&mut self, node: usize) {
        let request = self.request;
        for (step_at, step) in request.steps.iter().enumerate() {
            for (edge_at, edge) in step.edges.iter().enumerate() {
                if !self.usable(edge) {
                    continue;
                }
                for port in 0..edge.takes.len() {
                    let flow = &self.nodes[node];
                    if !edge.takes[port].takes(&flow.flow, flow.on.as_deref()) {
                        continue;
                    }
                    let mut inputs: Vec<usize> = Vec::with_capacity(edge.takes.len());
                    let mut whole = true;
                    for other in 0..edge.takes.len() {
                        if other == port {
                            inputs.push(node);
                            continue;
                        }
                        match self.cheapest_for(edge, other, &inputs) {
                            Some(found) if found != node => inputs.push(found),
                            _ => {
                                whole = false;
                                break;
                            }
                        }
                    }
                    if whole {
                        self.fire(step_at as u32, edge_at as u32, inputs);
                    }
                }
            }
        }
    }

    fn found(&self, want: &Want) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                node.done
                    && node.flow.form == want.form
                    && node.on == want.on
                    && want
                        .limits
                        .iter()
                        .all(|limit| limit.holds(&node.flow.description))
            })
            .min_by(|(a_at, a), (b_at, b)| a.cost.total_cmp(&b.cost).then(a_at.cmp(b_at)))
            .map(|(at, _)| at)
    }

    fn why_not(&self, want: &Want) -> Vec<String> {
        let mut reasons = Vec::new();
        let made_of_form: Vec<&Node> = self
            .nodes
            .iter()
            .filter(|node| node.done && node.flow.form == want.form)
            .collect();
        let givers: Vec<(&Edges, &Edge)> = self
            .request
            .steps
            .iter()
            .flat_map(|step| step.edges.iter().map(move |edge| (step, edge)))
            .filter(|(_, edge)| edge.gives.iter().any(|output| output.form == want.form))
            .collect();
        if made_of_form.is_empty() && givers.is_empty() {
            reasons.push(format!("nothing here gives form `{}`", want.form));
        }
        for (step, edge) in &givers {
            let named = format!("`{}` of `{}`", edge.name, step.step);
            for needed in &edge.needs {
                if !needed.met {
                    reasons.push(format!(
                        "{named} needs {} `{}`, which is not here",
                        needed.kind, needed.name
                    ));
                } else if needed.kind == need::PROGRAM && !self.usable(edge) {
                    reasons.push(format!(
                        "{named} runs the program `{}`, and programs are not allowed",
                        needed.name
                    ));
                }
            }
            for input in &edge.takes {
                let taken = self
                    .nodes
                    .iter()
                    .any(|node| node.done && input.takes(&node.flow, node.on.as_deref()));
                if !taken {
                    reasons.push(format!(
                        "{named} takes {}, which nothing here gives as it accepts",
                        input.forms.join(" or ")
                    ));
                }
            }
            for limit in &want.limits {
                let output = edge.gives.iter().find(|output| output.form == want.form);
                let holds = output.is_some_and(|output| {
                    output.obeys.iter().any(|obeys| obeys.can(limit)) || limit.holds(&output.sets)
                });
                if !holds && output.is_some_and(|output| output.keeps.is_none()) {
                    reasons.push(format!(
                        "{named} cannot hold `{}` {}",
                        limit.property, limit.compare
                    ));
                }
            }
        }
        if !made_of_form.is_empty() {
            for limit in &want.limits {
                if !made_of_form
                    .iter()
                    .any(|node| limit.holds(&node.flow.description))
                {
                    reasons.push(format!(
                        "form `{}` is made, but never holding `{}` {}",
                        want.form, limit.property, limit.compare
                    ));
                }
            }
            if made_of_form.iter().all(|node| node.on != want.on) {
                reasons.push(format!(
                    "form `{}` is made, but not where it is wanted",
                    want.form
                ));
            }
        }
        if self.bounded {
            reasons.push(format!("the search stopped at {} flows", self.most));
        }
        if reasons.is_empty() {
            reasons.push(format!("no chain of edges reaches form `{}`", want.form));
        }
        reasons
    }
}

/// The cheapest way from what there is to everything wanted.
///
/// # Errors
///
/// [`NoWay`], with a reason for each flow wanted that cannot be had.
pub fn plan(request: &Request) -> Result<Plan, NoWay> {
    let mut relevant: Vec<Limit> = Vec::new();
    let mut note = |limit: &Limit| {
        if !relevant.contains(limit) {
            relevant.push(limit.clone());
        }
    };
    for want in &request.want {
        want.limits.iter().for_each(&mut note);
    }
    for step in &request.steps {
        for edge in &step.edges {
            edge.takes
                .iter()
                .flat_map(|input| &input.accepts)
                .for_each(&mut note);
        }
    }
    let most = match request.most {
        0 => MOST,
        most => most,
    } as usize;
    let mut search = Search {
        request,
        nodes: Vec::new(),
        queue: BinaryHeap::new(),
        most,
        bounded: false,
        relevant,
    };
    for (at, flow) in request.have.iter().enumerate() {
        search.add(flow.clone(), None, 0.0, Made::Have(at as u32));
    }
    while let Some(Queued(cost, at)) = search.queue.pop() {
        if search.nodes[at].done || cost > search.nodes[at].cost {
            continue;
        }
        search.nodes[at].done = true;
        if request.want.iter().all(|want| search.found(want).is_some()) {
            break;
        }
        search.expand(at);
    }

    let mut found = Vec::new();
    let mut reasons = Vec::new();
    for want in &request.want {
        match search.found(want) {
            Some(at) => found.push(at),
            None => reasons.extend(search.why_not(want)),
        }
    }
    if !reasons.is_empty() {
        return Err(NoWay { reasons });
    }
    let mut plan = extract(&search, &found);
    plan.tees = tees(request, &plan).map_err(|reason| NoWay {
        reasons: alloc::vec![reason],
    })?;
    Ok(plan)
}

/// The flows of `plan` taken by several, or why one cannot be.
fn tees(request: &Request, plan: &Plan) -> Result<Vec<Tee>, String> {
    let mut tees: Vec<Tee> = Vec::new();
    let takers = plan
        .stages
        .iter()
        .flat_map(|stage| stage.inputs.iter())
        .chain(plan.outputs.iter());
    for source in takers {
        match tees.iter_mut().find(|tee| tee.source == *source) {
            Some(tee) => tee.takers += 1,
            None => tees.push(Tee {
                source: *source,
                takers: 1,
                copies: false,
            }),
        }
    }
    tees.retain(|tee| tee.takers > 1);
    for tee in &mut tees {
        // A flow there is: what its feed's units are is not known here, so a copy is planned for.
        let Some(stage_at) = tee.source.stage else {
            tee.copies = true;
            continue;
        };
        let stage = &plan.stages[stage_at as usize];
        let output = stage.edges.last().and_then(|last| {
            request.steps[stage.step as usize]
                .edges
                .iter()
                .find(|edge| edge.name == *last)
                .and_then(|edge| edge.gives.get(tee.source.at as usize))
        });
        let shares = output.is_some_and(|output| output.shares);
        if !shares {
            if let Some(on) = output.and_then(|output| output.on.as_deref()) {
                return Err(format!(
                    "a flow of form `{}` on `{on}` is taken by {} and its units cannot be shared",
                    output.map_or("", |output| output.form.as_str()),
                    tee.takers
                ));
            }
            tee.copies = true;
        }
    }
    Ok(tees)
}

/// The stages that make `found`, each once, in order.
fn extract(search: &Search<'_>, found: &[usize]) -> Plan {
    let mut stages: Vec<Stage> = Vec::new();
    // For each stage: the inputs and the edge, to find it again.
    let mut keys: Vec<(u32, u32, Vec<usize>)> = Vec::new();
    let mut sources: Vec<Option<Source>> = alloc::vec![None; search.nodes.len()];

    fn visit(
        search: &Search<'_>,
        node: usize,
        stages: &mut Vec<Stage>,
        keys: &mut Vec<(u32, u32, Vec<usize>)>,
        sources: &mut Vec<Option<Source>>,
    ) -> Source {
        if let Some(source) = sources[node] {
            return source;
        }
        let source = match &search.nodes[node].made {
            Made::Have(at) => Source {
                stage: None,
                at: *at,
            },
            Made::Fired {
                step,
                edge,
                inputs,
                output,
                holds,
            } => {
                let froms: Vec<Source> = inputs
                    .iter()
                    .map(|&input| visit(search, input, stages, keys, sources))
                    .collect();
                let edge_of = &search.request.steps[*step as usize].edges[*edge as usize];
                let key = (*step, *edge, inputs.clone());
                let at = match keys.iter().position(|have| *have == key) {
                    Some(at)
                        if stages[at].holds[*output as usize].is_empty()
                            || stages[at].holds[*output as usize] == *holds =>
                    {
                        at
                    }
                    _ => {
                        keys.push(key);
                        stages.push(Stage {
                            step: *step,
                            edges: alloc::vec![edge_of.name.clone()],
                            joined: false,
                            inputs: froms,
                            holds: alloc::vec![Vec::new(); edge_of.gives.len()],
                            gives: edge_of
                                .gives
                                .iter()
                                .map(|output| Described::new(&output.form))
                                .collect(),
                        });
                        stages.len() - 1
                    }
                };
                stages[at].holds[*output as usize] = holds.clone();
                stages[at].gives[*output as usize] = search.nodes[node].flow.clone();
                Source {
                    stage: Some(at as u32),
                    at: *output,
                }
            }
        };
        sources[node] = Some(source);
        source
    }

    let mut outputs: Vec<Source> = found
        .iter()
        .map(|&node| visit(search, node, &mut stages, &mut keys, &mut sources))
        .collect();
    let cost = {
        let mut cost = 0.0f32;
        let mut seen: Vec<usize> = Vec::new();
        for &node in found {
            let mut stack = alloc::vec![node];
            while let Some(at) = stack.pop() {
                if let Made::Fired { inputs, .. } = &search.nodes[at].made {
                    stack.extend(inputs.iter().copied());
                }
                if !seen.contains(&at) {
                    seen.push(at);
                }
            }
        }
        for &node in found {
            cost = cost.max(search.nodes[node].cost);
        }
        if found.len() > 1 {
            // Several flows share their stages: each stage counted once.
            cost = 0.0;
            let mut fired: Vec<(u32, u32, Vec<usize>)> = Vec::new();
            for &at in &seen {
                if let Made::Fired {
                    step, edge, inputs, ..
                } = &search.nodes[at].made
                {
                    let key = (*step, *edge, inputs.clone());
                    if !fired.contains(&key) {
                        cost += search.request.steps[*step as usize].edges[*edge as usize]
                            .cost
                            .total();
                        fired.push(key);
                    }
                }
            }
        }
        cost
    };
    join(search.request, &mut stages, &mut outputs);
    Plan {
        stages,
        outputs,
        cost,
        tees: Vec::new(),
    }
}

/// Hands neighbours of one step and one group to the step as one stage: a stage whose only input is the only
/// output of the stage before it, used by nothing else.
fn join(request: &Request, stages: &mut Vec<Stage>, outputs: &mut [Source]) {
    loop {
        let group_of = |stage: &Stage| {
            let step = &request.steps[stage.step as usize];
            let last = stage.edges.last()?;
            step.edges
                .iter()
                .find(|edge| edge.name == *last)?
                .joins
                .clone()
        };
        let first_of = |stage: &Stage| {
            let step = &request.steps[stage.step as usize];
            let first = stage.edges.first()?;
            step.edges
                .iter()
                .find(|edge| edge.name == *first)?
                .joins
                .clone()
        };
        let mut merged = None;
        'search: for (b_at, b) in stages.iter().enumerate() {
            let [
                Source {
                    stage: Some(a_at),
                    at: 0,
                },
            ] = b.inputs[..]
            else {
                continue;
            };
            let a = &stages[a_at as usize];
            if a.step != b.step
                || a.gives.len() != 1
                || group_of(a).is_none()
                || group_of(a) != first_of(b)
            {
                continue;
            }
            let users = stages
                .iter()
                .flat_map(|stage| &stage.inputs)
                .chain(outputs.iter())
                .filter(|source| source.stage == Some(a_at))
                .count();
            if users == 1 {
                merged = Some((a_at as usize, b_at));
                break 'search;
            }
        }
        let Some((a_at, b_at)) = merged else { return };
        let b = stages[b_at].clone();
        let a = &mut stages[a_at];
        a.edges.extend(b.edges);
        a.joined = true;
        // What was asked of the first's one output is asked of the stage still: every output carries it.
        let earlier = a.holds.first().cloned().unwrap_or_default();
        a.holds = b
            .holds
            .into_iter()
            .map(|mut holds| {
                for limit in &earlier {
                    if !holds.contains(limit) {
                        holds.insert(0, limit.clone());
                    }
                }
                holds
            })
            .collect();
        a.gives = b.gives;
        // B's place is taken by A: whatever took from B takes from A.
        let renumber = |source: &mut Source| {
            if let Some(stage) = source.stage {
                if stage as usize == b_at {
                    source.stage = Some(a_at as u32);
                } else if stage as usize > b_at {
                    source.stage = Some(stage - 1);
                }
            }
        };
        stages.remove(b_at);
        for stage in stages.iter_mut() {
            stage.inputs.iter_mut().for_each(renumber);
        }
        outputs.iter_mut().for_each(renumber);
    }
}

#[cfg(test)]
mod tests;
