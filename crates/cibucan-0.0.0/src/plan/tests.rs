//! The planner, case by case.

use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::model::{Cost, Edge, Edges, Input, Need, Output, compare};

fn edge(name: &str, takes: Vec<Input>, gives: Vec<Output>, cost: f32) -> Edge {
    Edge {
        name: name.to_string(),
        takes,
        gives,
        cost: Cost {
            per_unit: cost,
            ..Cost::default()
        },
        ..Edge::default()
    }
}

fn step(name: &str, edges: Vec<Edge>) -> Edges {
    Edges {
        step: name.to_string(),
        edges,
        why: None,
    }
}

fn request(have: Vec<Described>, want: Vec<Want>, steps: Vec<Edges>) -> Request {
    Request {
        have,
        want,
        steps,
        leaving: 1.0,
        ..Request::default()
    }
}

fn names(plan: &Plan) -> Vec<Vec<String>> {
    plan.stages
        .iter()
        .map(|stage| stage.edges.clone())
        .collect()
}

#[test]
fn what_is_had_already_needs_no_stage() {
    let plan = plan(&request(
        vec![Described::new("a.thing")],
        vec![Want::of("a.thing")],
        Vec::new(),
    ))
    .expect("a way");
    assert!(plan.stages.is_empty());
    assert_eq!(plan.outputs, vec![Source { stage: None, at: 0 }]);
}

#[test]
fn the_cheapest_of_two_chains_is_taken() {
    let steps = vec![step(
        "s",
        vec![
            edge("direct", vec![Input::of("a")], vec![Output::of("c")], 5.0),
            edge("a_to_b", vec![Input::of("a")], vec![Output::of("b")], 1.0),
            edge("b_to_c", vec![Input::of("b")], vec![Output::of("c")], 1.0),
        ],
    )];
    let plan = plan(&request(
        vec![Described::new("a")],
        vec![Want::of("c")],
        steps,
    ))
    .expect("a way");
    assert_eq!(
        names(&plan),
        vec![vec!["a_to_b".to_string()], vec!["b_to_c".to_string()]]
    );
    assert!((plan.cost - 2.0).abs() < 1e-6);
}

#[test]
fn an_edge_takes_only_what_its_limits_accept() {
    let steps = vec![step(
        "s",
        vec![
            edge(
                "small_only",
                vec![Input::of("a").accepting(Limit::at_most("size", 10))],
                vec![Output::of("b")],
                1.0,
            ),
            edge("any", vec![Input::of("a")], vec![Output::of("b")], 3.0),
        ],
    )];
    let big = Described::new("a").with("size", 20u64);
    let plan = plan(&request(vec![big], vec![Want::of("b")], steps.clone())).expect("a way");
    assert_eq!(names(&plan), vec![vec!["any".to_string()]]);
    let small = Described::new("a").with("size", 5u64);
    let plan = super::plan(&request(vec![small], vec![Want::of("b")], steps)).expect("a way");
    assert_eq!(names(&plan), vec![vec!["small_only".to_string()]]);
}

#[test]
fn a_wanted_limit_is_asked_of_an_edge_that_obeys_it() {
    let steps = vec![step(
        "s",
        vec![edge(
            "shrink",
            vec![Input::of("a")],
            vec![
                Output::of("a")
                    .keeping(0)
                    .obeying("size", &[compare::AT_MOST]),
            ],
            1.0,
        )],
    )];
    let plan = plan(&request(
        vec![Described::new("a").with("size", 100u64)],
        vec![Want::of("a").holding(Limit::at_most("size", 10))],
        steps,
    ))
    .expect("a way");
    assert_eq!(plan.stages.len(), 1);
    assert_eq!(plan.stages[0].holds[0], vec![Limit::at_most("size", 10)]);
    assert!(Limit::exactly("size", 10u64).holds(&plan.stages[0].gives[0].description));
}

#[test]
fn a_limit_nobody_can_hold_is_a_reason() {
    let steps = vec![step(
        "s",
        vec![edge(
            "copy",
            vec![Input::of("a")],
            vec![Output::of("b")],
            1.0,
        )],
    )];
    let refused = plan(&request(
        vec![Described::new("a")],
        vec![Want::of("b").holding(Limit::at_most("size", 10))],
        steps,
    ))
    .expect_err("no way");
    assert!(
        refused
            .reasons
            .iter()
            .any(|reason| reason.contains("cannot hold `size`")),
        "{refused}"
    );
}

#[test]
fn a_form_nothing_gives_is_named() {
    let refused = plan(&request(
        vec![Described::new("a")],
        vec![Want::of("zzz")],
        Vec::new(),
    ))
    .expect_err("no way");
    assert_eq!(
        refused.reasons,
        vec!["nothing here gives form `zzz`".to_string()]
    );
}

#[test]
fn an_edge_of_two_inputs_fires_once_both_are_made() {
    let steps = vec![
        step(
            "split",
            vec![edge(
                "split",
                vec![Input::of("whole")],
                vec![Output::of("left"), Output::of("right")],
                1.0,
            )],
        ),
        step(
            "join",
            vec![edge(
                "join",
                vec![Input::of("left"), Input::of("right")],
                vec![Output::of("pair")],
                1.0,
            )],
        ),
    ];
    let plan = plan(&request(
        vec![Described::new("whole")],
        vec![Want::of("pair")],
        steps,
    ))
    .expect("a way");
    assert_eq!(plan.stages.len(), 2);
    assert_eq!(
        plan.stages[1].inputs,
        vec![
            Source {
                stage: Some(0),
                at: 0
            },
            Source {
                stage: Some(0),
                at: 1
            }
        ]
    );
}

#[test]
fn several_wanted_flows_share_their_stages() {
    let steps = vec![step(
        "s",
        vec![
            edge(
                "open",
                vec![Input::of("file")],
                vec![Output::of("inner")],
                1.0,
            ),
            edge(
                "first",
                vec![Input::of("inner")],
                vec![Output::of("x")],
                1.0,
            ),
            edge(
                "second",
                vec![Input::of("inner")],
                vec![Output::of("y")],
                1.0,
            ),
        ],
    )];
    let plan = plan(&request(
        vec![Described::new("file")],
        vec![Want::of("x"), Want::of("y")],
        steps,
    ))
    .expect("a way");
    assert_eq!(plan.stages.len(), 3, "{:?}", names(&plan));
    assert!((plan.cost - 3.0).abs() < 1e-6);
}

#[test]
fn a_program_is_planned_through_only_when_the_host_allows_it() {
    let mut by_program = edge("command", vec![Input::of("a")], vec![Output::of("b")], 0.5);
    by_program.needs.push(Need {
        kind: need::PROGRAM.to_string(),
        name: "tool".to_string(),
        amount: None,
        met: true,
    });
    let library = edge("library", vec![Input::of("a")], vec![Output::of("b")], 2.0);
    let steps = vec![step("s", vec![by_program.clone(), library])];
    let mut asked = request(vec![Described::new("a")], vec![Want::of("b")], steps);
    assert_eq!(
        names(&plan(&asked).expect("a way")),
        vec![vec!["library".to_string()]]
    );
    asked.allow.push(need::PROGRAM.to_string());
    assert_eq!(
        names(&plan(&asked).expect("a way")),
        vec![vec!["command".to_string()]]
    );
    asked.steps = vec![step("s", vec![by_program])];
    asked.allow.clear();
    let refused = plan(&asked).expect_err("no way");
    assert!(
        refused
            .reasons
            .iter()
            .any(|reason| reason.contains("programs are not allowed")),
        "{refused}"
    );
}

#[test]
fn an_unmet_need_is_never_planned_through() {
    let mut needs_device = edge(
        "on_device",
        vec![Input::of("a")],
        vec![Output::of("b")],
        1.0,
    );
    needs_device.needs.push(Need {
        kind: need::DEVICE.to_string(),
        name: "gpu0".to_string(),
        amount: None,
        met: false,
    });
    let refused = plan(&request(
        vec![Described::new("a")],
        vec![Want::of("b")],
        vec![step("s", vec![needs_device])],
    ))
    .expect_err("no way");
    assert!(
        refused.reasons[0].contains("needs device `gpu0`"),
        "{refused}"
    );
}

fn device_steps(leaving: f32) -> Request {
    let on = |output: Output| Output {
        on: Some("dev.surface".to_string()),
        ..output
    };
    let device_in = |form: &str| Input {
        on: vec!["dev.surface".to_string()],
        ..Input::of(form)
    };
    let mut upload = edge(
        "upload",
        vec![Input::of("raw")],
        vec![on(Output::of("grid"))],
        1.0,
    );
    upload.joins = Some("dev".to_string());
    let mut scale = edge(
        "scale",
        vec![device_in("grid")],
        vec![on(Output::of("scaled"))],
        1.0,
    );
    scale.joins = Some("dev".to_string());
    let mut download = edge(
        "download",
        vec![device_in("scaled")],
        vec![Output::of("scaled")],
        1.0,
    );
    download.joins = Some("dev".to_string());
    let cpu_grid = edge(
        "cpu_grid",
        vec![Input::of("raw")],
        vec![Output::of("grid")],
        1.0,
    );
    let cpu_scale = edge(
        "cpu_scale",
        vec![Input::of("grid")],
        vec![Output::of("scaled")],
        2.5,
    );
    Request {
        have: vec![Described::new("raw")],
        want: vec![Want::of("scaled")],
        steps: vec![
            step("device", vec![upload, scale, download]),
            step("cpu", vec![cpu_grid, cpu_scale]),
        ],
        leaving,
        ..Request::default()
    }
}

#[test]
fn neighbours_of_one_group_are_joined_into_one_stage() {
    let plan = plan(&device_steps(1.0)).expect("a way");
    assert_eq!(plan.stages.len(), 1, "{:?}", names(&plan));
    assert!(plan.stages[0].joined);
    assert_eq!(
        plan.stages[0].edges,
        vec![
            "upload".to_string(),
            "scale".to_string(),
            "download".to_string()
        ]
    );
}

#[test]
fn leaving_a_device_costs() {
    // Within the group leaving costs nothing; across steps it does. With the device's units made to leave it,
    // dearly, the processor's way wins.
    let mut asked = device_steps(1.0);
    asked.steps[0].edges[1].joins = None;
    asked.steps[0].edges[2].joins = None;
    asked.leaving = 10.0;
    let plan = plan(&asked).expect("a way");
    assert_eq!(
        names(&plan),
        vec![vec!["cpu_grid".to_string()], vec!["cpu_scale".to_string()]]
    );
}

#[test]
fn the_search_is_bounded() {
    // Forty forms from one, and what is wanted is behind the last of them.
    let mut edges: Vec<Edge> = (0..40)
        .map(|at| {
            edge(
                &alloc::format!("e{at}"),
                vec![Input::of("n")],
                vec![Output::of(&alloc::format!("f{at}"))],
                1.0,
            )
        })
        .collect();
    edges.push(edge(
        "last",
        vec![Input::of("f39")],
        vec![Output::of("wanted")],
        1.0,
    ));
    let mut asked = request(
        vec![Described::new("n")],
        vec![Want::of("wanted")],
        vec![step("s", edges)],
    );
    assert!(plan(&asked).is_ok());
    asked.most = 8;
    let refused = plan(&asked).expect_err("no way");
    assert!(
        refused
            .reasons
            .iter()
            .any(|reason| reason.contains("stopped at 8 flows")),
        "{refused}"
    );
}

#[test]
fn the_same_request_gives_the_same_plan() {
    let asked = device_steps(1.0);
    assert_eq!(plan(&asked), plan(&asked));
}

fn fed_to_two(output: Output) -> Request {
    request(
        vec![Described::new("a.source")],
        vec![Want::of("a.left"), Want::of("a.right")],
        vec![
            step(
                "make",
                vec![edge("make", vec![Input::of("a.source")], vec![output], 1.0)],
            ),
            step(
                "left",
                vec![edge(
                    "left",
                    vec![Input::of("a.middle")],
                    vec![Output::of("a.left")],
                    1.0,
                )],
            ),
            step(
                "right",
                vec![edge(
                    "right",
                    vec![Input::of("a.middle")],
                    vec![Output::of("a.right")],
                    1.0,
                )],
            ),
        ],
    )
}

#[test]
fn one_flow_taken_by_two_is_a_tee_that_shares_when_its_units_do() {
    let shared = plan(&fed_to_two(Output::of("a.middle").sharing())).expect("a way");
    assert_eq!(
        shared.tees,
        vec![Tee {
            source: Source {
                stage: Some(0),
                at: 0
            },
            takers: 2,
            copies: false
        }]
    );
    let copied = plan(&fed_to_two(Output::of("a.middle"))).expect("a way");
    assert!(copied.tees[0].copies, "memory that is not shared is copied");
}

#[test]
fn a_surface_that_cannot_be_shared_is_not_fed_to_two() {
    let on = |output: Output| Output {
        on: Some("a.device".to_string()),
        ..output
    };
    let mut asked = fed_to_two(on(Output::of("a.middle")));
    for step in &mut asked.steps[1..] {
        step.edges[0].takes[0].on = vec!["a.device".to_string()];
    }
    let refused = plan(&asked).expect_err("no way");
    assert!(refused.reasons[0].contains("cannot be shared"), "{refused}");
    let mut shared = fed_to_two(on(Output::of("a.middle").sharing()));
    for step in &mut shared.steps[1..] {
        step.edges[0].takes[0].on = vec!["a.device".to_string()];
    }
    assert!(!plan(&shared).expect("a way").tees[0].copies);
}
