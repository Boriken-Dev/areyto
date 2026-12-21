//! `[server] site`: the web app's files at every path outside `/api/`, `index.html` for a path the folder lacks, and
//! the API's own answers, its refusal of an unknown API path included, unchanged beside them.

mod support;

extern crate alloc;

use alloc::sync::Arc;

use areyto_server::api::Running;

const INDEX: &str = "<!doctype html><title>areyto</title>";

/// A second server over the lab's node, serving `site`.
fn serving(lab: &support::Lab, site: Option<std::path::PathBuf>) -> (Running, ureq::Agent) {
    let server =
        Running::start_with_site(Arc::clone(&lab.node), "127.0.0.1:0", site).expect("a server");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    (server, agent)
}

/// The status, `Content-Type`, `Content-Security-Policy` and body of `path`.
fn get(server: &Running, agent: &ureq::Agent, path: &str) -> (u16, String, String, String) {
    let mut response = agent
        .get(&format!("{}{path}", server.url()))
        .call()
        .expect("an answer");
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let (kind, policy) = (header("content-type"), header("content-security-policy"));
    let body = response.body_mut().read_to_string().expect("a body");
    (response.status().as_u16(), kind, policy, body)
}

#[test]
fn the_site_answers_outside_the_api_and_the_api_is_unchanged() {
    let site = support::Folder::new("site");
    site.file("index.html", INDEX.as_bytes());
    site.file("main.dart.js", b"console.log(1);");
    let lab = support::Lab::empty("site");
    let (server, agent) = serving(&lab, Some(site.0.clone()));

    let (status, kind, policy, body) = get(&server, &agent, "/");
    assert_eq!(
        (status, body.as_str()),
        (200, INDEX),
        "the folder's index at /"
    );
    assert!(kind.starts_with("text/html"), "{kind}");
    assert!(
        policy.starts_with("default-src 'self';") && policy.contains("frame-ancestors 'none'"),
        "the site's pages load only the node's own files: {policy}"
    );

    let (status, kind, _, body) = get(&server, &agent, "/main.dart.js");
    assert_eq!((status, body.as_str()), (200, "console.log(1);"));
    assert!(kind.contains("javascript"), "{kind}");

    let (status, _, _, body) = get(&server, &agent, "/library/movies");
    assert_eq!(
        (status, body.as_str()),
        (200, INDEX),
        "an app route loads the index"
    );

    let (status, _, _, body) = get(&server, &agent, "/../Cargo.toml");
    assert_eq!(
        (status, body.as_str()),
        (200, INDEX),
        "no path leaves the folder"
    );

    let (status, kind, policy, _) = get(&server, &agent, "/api/v1/no-such-route");
    assert_eq!(status, 404, "an unknown API path is still refused");
    assert!(kind.contains("json"), "{kind}");
    assert!(policy.is_empty(), "the API's answers carry no page policy");

    let (status, _, _, _) = get(&server, &agent, "/healthz");
    assert_eq!(status, 200);
}

#[test]
fn without_a_site_only_the_api_answers() {
    let lab = support::Lab::empty("no-site");
    let (server, agent) = serving(&lab, None);
    let (status, kind, _, _) = get(&server, &agent, "/");
    assert_eq!(status, 404);
    assert!(kind.contains("json"), "{kind}");
}
