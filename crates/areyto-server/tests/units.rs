//! Units and members for a browser: a comic's page as a picture an `<img>` draws, a book's section in a frame with
//! its relative links working, by the sign-in cookie or the item's ticket alone, and nothing that runs a script.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use std::io::{Cursor, Write as _};

use areyto_server::config;
use areyto_server::gate::Gate;
use coqui_access_kit::ThrottleLimits;
use serde_json::{Value, json};
use support::{Answer, Lab};

const POLICY: &str = "sandbox allow-same-origin; default-src 'none'; img-src 'self' data:; \
    style-src 'self' 'unsafe-inline'; font-src 'self' data:";
const SITE: &str = "https://media.example.org";
const INSIDE: &str = "10.1.2.3";
const PASSWORD: &str = "a long secret phrase";

fn picture(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(width, height, |x, _| image::Rgb([x as u8, 9, 9]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(pixels)
        .write_to(&mut out, format)
        .expect("a picture");
    out.into_inner()
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("an entry");
        w.write_all(bytes).expect("its bytes");
    }
    w.finish().expect("an archive").into_inner()
}

/// Pages `p1`, `p2`, `p10`, stored out of order, each as wide as its number times ten.
fn comic() -> Vec<u8> {
    let (p1, p2, p10) = (
        picture(10, 40, image::ImageFormat::Png),
        picture(20, 40, image::ImageFormat::Png),
        picture(100, 40, image::ImageFormat::Png),
    );
    zip(&[("p10.png", &p10), ("p2.png", &p2), ("p1.png", &p1)])
}

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

const OPF: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Linked</dc:title></metadata>
  <manifest>
    <item id="s1" href="Text/one.xhtml" media-type="application/xhtml+xml"/>
    <item id="s2" href="Text/two%20b.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="Styles/book.css" media-type="text/css"/>
    <item id="js" href="Scripts/run.js" media-type="application/javascript"/>
  </manifest>
  <spine><itemref idref="s1"/><itemref idref="s2"/></spine>
</package>"#;

const SECTION: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><link rel="stylesheet" href="../Styles/book.css"/><script>alert(1)</script><script src="../Scripts/run.js"></script></head><body>One</body></html>"#;

/// A book whose first section links a style and holds scripts, inline and linked.
fn book() -> Vec<u8> {
    zip(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", OPF.as_bytes()),
        ("OEBPS/Text/one.xhtml", SECTION.as_bytes()),
        ("OEBPS/Text/two b.xhtml", b"<html><body>Two</body></html>"),
        ("OEBPS/Styles/book.css", b"body { margin: 1em }"),
        ("OEBPS/Scripts/run.js", b"alert(2)"),
        ("OEBPS/secret.txt", b"not listed"),
    ])
}

/// A node holding the comic and the book, with `ana`, who may read and stream, signing in from a page of its own.
fn lab(name: &str) -> Lab {
    let lab = Lab::with(name, &[("comic.cbz", &comic()), ("book.epub", &book())]);
    let people = &lab.node.access;
    people
        .add_password("ana", PASSWORD, &["readers"])
        .expect("an account");
    people
        .grant("group:readers", &["read", "play.stream"])
        .expect("a grant");
    let mut limits = ThrottleLimits::DEFAULT;
    limits.refusal_s = 0;
    limits.slow_s = 0;
    let access = config::Access {
        trusted_proxies: vec!["127.0.0.1".to_owned()],
        throttle: config::Throttle(limits),
        ..config::Access::default()
    };
    lab.node
        .set_gate(Gate::new(&access).expect("a gate"))
        .expect("keyed");
    lab.node.set_public_url(SITE);
    lab
}

/// `ana`'s sign-in cookie, as a browser sends it back.
fn cookie(lab: &Lab) -> String {
    let body = json!({ "name": "ana", "password": PASSWORD });
    let headers = [("X-Forwarded-For", INSIDE), ("Origin", SITE)];
    let signed = lab.request("POST", "/api/v1/sign-in?cookie=true", None, &headers, &body);
    assert_eq!(signed.status, 200, "{}", signed.text());
    let set = signed.header("set-cookie").expect("a cookie");
    set.split("; ").next().expect("a pair").to_owned()
}

/// GET `path` with the cookie alone, as a frame or an `<img>` asks.
fn by_cookie(lab: &Lab, path: &str, cookie: &str) -> Answer {
    let headers = [("X-Forwarded-For", INSIDE), ("Cookie", cookie)];
    lab.request("GET", path, None, &headers, &Value::Null)
}

fn only(lab: &Lab, q: &str) -> String {
    let ids = lab.ids(q);
    assert_eq!(ids.len(), 1, "{q}: {ids:?}");
    support::item_ref(&ids[0])
}

fn ticket(lab: &Lab, reference: &str) -> String {
    let issued = lab.post(&format!("/api/v1/items/{reference}/ticket"), &json!({}));
    assert_eq!(issued.status, 200, "{}", issued.text());
    issued.json()["ticket"]
        .as_str()
        .expect("a ticket")
        .to_owned()
}

/// `link` resolved against the page at `base`, as a browser resolves a relative link.
fn resolve(base: &str, link: &str) -> String {
    let mut steps: Vec<&str> = base.split('/').collect();
    steps.pop();
    for step in link.split('/') {
        match step {
            ".." => {
                steps.pop();
            }
            "." => {}
            step => steps.push(step),
        }
    }
    steps.join("/")
}

fn size_of(bytes: &[u8]) -> (u32, u32) {
    let picture = image::load_from_memory(bytes).expect("a picture");
    (picture.width(), picture.height())
}

#[track_caller]
fn guarded(answer: &Answer) {
    assert_eq!(answer.header("content-security-policy"), Some(POLICY));
    let policy = answer.header("content-security-policy").unwrap_or("");
    assert!(
        !policy.contains("allow-scripts") && !policy.contains("script-src"),
        "{policy}"
    );
}

#[test]
fn a_page_is_its_picture_in_reading_order_kept_by_its_validator_and_fitted_on_asking() {
    let lab = lab("units-pages");
    let comic = only(&lab, "kind:comic");
    let page = |n: u32, query: &str| lab.get(&format!("/api/v1/items/{comic}/units/{n}{query}"));
    let first = page(0, "");
    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(first.header("content-type"), Some("image/png"));
    assert_eq!(first.body, picture(10, 40, image::ImageFormat::Png));
    guarded(&first);
    assert_eq!(first.header("cache-control"), Some("private, max-age=3600"));
    assert_eq!(size_of(&page(1, "").body), (20, 40), "p2 before p10");
    assert_eq!(size_of(&page(2, "").body), (100, 40));
    assert_eq!(page(3, "").status, 404);

    let etag = first.header("etag").expect("a validator").to_owned();
    let again = lab.get_as(
        &format!("/api/v1/items/{comic}/units/0"),
        Some(&lab.admin),
        &[("If-None-Match", &etag)],
    );
    assert_eq!(again.status, 304);
    assert!(again.body.is_empty());

    let fitted = page(2, "?edge=50");
    assert_eq!(fitted.status, 200, "{}", fitted.text());
    assert_eq!(fitted.header("content-type"), Some("image/jpeg"));
    assert_eq!(size_of(&fitted.body), (50, 20));
    assert_ne!(fitted.header("etag"), page(2, "").header("etag"));
    let webp = lab.get_as(
        &format!("/api/v1/items/{comic}/units/2?edge=50"),
        Some(&lab.admin),
        &[("Accept", "image/webp,image/*;q=0.8")],
    );
    assert_eq!(webp.header("content-type"), Some("image/webp"));
    assert_eq!(page(0, "?edge=0").status, 400);
}

#[test]
fn a_page_is_read_by_the_cookie_or_the_ticket_and_refused_without_either() {
    let lab = lab("units-page-reads");
    let comic = only(&lab, "kind:comic");
    let path = format!("/api/v1/items/{comic}/units/1");
    assert_eq!(lab.get_as(&path, None, &[]).status, 401);
    let cookie = cookie(&lab);
    let by_cookie = by_cookie(&lab, &path, &cookie);
    assert_eq!(by_cookie.status, 200, "{}", by_cookie.text());
    assert_eq!(size_of(&by_cookie.body), (20, 40));
    let ticket = ticket(&lab, &comic);
    let by_ticket = lab.get_as(&format!("{path}?ticket={ticket}"), None, &[]);
    assert_eq!(by_ticket.status, 200, "{}", by_ticket.text());
    let book = only(&lab, "kind:book");
    let other = lab.get_as(
        &format!("/api/v1/items/{book}/units/0?ticket={ticket}"),
        None,
        &[],
    );
    assert_eq!(other.status, 401, "a ticket reads its own item alone");
}

#[test]
fn a_section_opened_by_its_ticket_alone_reaches_its_style_by_a_relative_link() {
    let lab = lab("units-ticket-links");
    let book = only(&lab, "kind:book");
    let ticket = ticket(&lab, &book);
    let opened = lab.get_as(
        &format!("/api/v1/items/{book}/units/0?ticket={ticket}"),
        None,
        &[],
    );
    assert_eq!(opened.status, 303, "{}", opened.text());
    let section = opened.header("location").expect("where it is").to_owned();
    assert_eq!(
        section,
        format!("/api/v1/items/{book}/tickets/{ticket}/files/OEBPS/Text/one.xhtml")
    );
    let shown = lab.get_as(&section, None, &[]);
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.header("content-type"), Some("application/xhtml+xml"));
    assert_eq!(shown.text(), SECTION);
    guarded(&shown);
    let style = lab.get_as(&resolve(&section, "../Styles/book.css"), None, &[]);
    assert_eq!(style.status, 200, "{}", style.text());
    assert_eq!(style.header("content-type"), Some("text/css"));
    assert_eq!(style.text(), "body { margin: 1em }");
    guarded(&style);
    let second = lab.get_as(
        &format!("/api/v1/items/{book}/units/1?ticket={ticket}"),
        None,
        &[],
    );
    assert_eq!(
        second.header("location"),
        Some(
            format!("/api/v1/items/{book}/tickets/{ticket}/files/OEBPS/Text/two%20b.xhtml")
                .as_str()
        )
    );
    let wrong = section.replace(&ticket, "0000");
    assert_eq!(lab.get_as(&wrong, None, &[]).status, 401);
}

#[test]
fn a_section_opened_by_the_cookie_alone_reaches_its_style_by_a_relative_link() {
    let lab = lab("units-cookie-links");
    let book = only(&lab, "kind:book");
    let cookie = cookie(&lab);
    let opened = by_cookie(&lab, &format!("/api/v1/items/{book}/units/0"), &cookie);
    assert_eq!(opened.status, 303, "{}", opened.text());
    let section = opened.header("location").expect("where it is").to_owned();
    assert_eq!(
        section,
        format!("/api/v1/items/{book}/files/OEBPS/Text/one.xhtml")
    );
    let shown = by_cookie(&lab, &section, &cookie);
    assert_eq!(shown.status, 200, "{}", shown.text());
    guarded(&shown);
    let style = by_cookie(&lab, &resolve(&section, "../Styles/book.css"), &cookie);
    assert_eq!(style.status, 200, "{}", style.text());
    assert_eq!(style.text(), "body { margin: 1em }");
    assert_eq!(lab.get_as(&section, None, &[]).status, 401);
}

#[test]
fn a_member_is_one_the_manifest_lists_by_a_plain_path_and_never_a_script() {
    let lab = lab("units-members");
    let book = only(&lab, "kind:book");
    let file = |path: &str| lab.get(&format!("/api/v1/items/{book}/files/{path}"));
    assert_eq!(file("OEBPS/Styles/book.css").status, 200);
    for (path, status) in [
        ("OEBPS/Scripts/run.js", 400),
        ("OEBPS/secret.txt", 404),
        ("META-INF/container.xml", 404),
        ("OEBPS/Text/%2E%2E/Styles/book.css", 400),
        ("OEBPS/Text/../Styles/book.css", 400),
        ("%2FOEBPS/Styles/book.css", 400),
        ("OEBPS//Styles/book.css", 400),
    ] {
        let answer = file(path);
        assert_eq!(answer.status, status, "{path}: {}", answer.text());
    }
    assert_eq!(file(&"a/".repeat(600)).status, 400);
    let comic = only(&lab, "kind:comic");
    assert_eq!(
        lab.get(&format!("/api/v1/items/{comic}/files/p1.png"))
            .status,
        400,
        "a comic's units are pages by number"
    );
}

#[test]
fn the_site_may_frame_the_node_and_play_its_streams_and_buffers() {
    let lab = lab("units-site");
    let site = support::Folder::new("units-site-files");
    site.file("index.html", b"<html></html>");
    let server = areyto_server::api::Running::start_with_site(
        Arc::clone(&lab.node),
        "127.0.0.1:0",
        Some(site.0.clone()),
    )
    .expect("a server");
    let page = ureq::get(&format!("{}/", server.url()))
        .call()
        .expect("the site");
    let policy = page
        .headers()
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .expect("a policy")
        .to_owned();
    assert!(policy.contains("frame-src 'self';"), "{policy}");
    assert!(policy.contains("media-src 'self' blob:;"), "{policy}");
    assert!(policy.contains("default-src 'self';"), "{policy}");
    assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
}
