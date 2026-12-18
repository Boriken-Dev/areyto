//! The basic vocabularies: paged, looked up, and the protocol tree's paths.

use areyto_api::Vocabulary;
use areyto_api::guatiao::Status;
use areyto_api::kinds::vocabulary::Term;
use areyto_api::testing::suites;
use areyto_vocabularies_basic::{Basic, GENRE_FILM, IANA_SERVICES, PAGE, PROTOCOL};

fn all(id: &str) -> Vec<Term> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    for _ in 0..100 {
        let page = Basic.terms(id, &cursor).expect("a page");
        assert!(page.terms.len() <= PAGE);
        out.extend(page.terms);
        match page.next {
            Some(next) => {
                assert_ne!(next, cursor, "the cursor moves");
                cursor = next;
            }
            None => return out,
        }
    }
    panic!("{id} never ends");
}

fn ids(terms: &[Term]) -> Vec<&str> {
    terms.iter().map(|t| t.id.as_str()).collect()
}

#[test]
fn passes_the_vocabulary_suite() {
    suites::vocabulary(&Basic).assert_ok();
}

#[test]
fn describes_three_open_vocabularies_of_the_sizes_it_pages() {
    let infos = Basic.describe().unwrap();
    let described: Vec<_> = infos
        .iter()
        .map(|i| (i.id.as_str(), i.hierarchical, i.open))
        .collect();
    assert_eq!(
        described,
        [
            (GENRE_FILM, false, true),
            (IANA_SERVICES, false, true),
            (PROTOCOL, true, true)
        ]
    );
    for info in &infos {
        assert_eq!(info.size, Some(all(&info.id).len() as u64), "{}", info.id);
    }
}

#[test]
fn genres_are_found_by_the_spellings_they_come_in() {
    let found = |text: &str| ids(&Basic.lookup(GENRE_FILM, text).unwrap()).join(",");
    assert_eq!(found("Sci-Fi"), "science_fiction");
    assert_eq!(found("science fiction"), "science_fiction");
    assert_eq!(found("FILM-NOIR"), "film_noir");
    assert_eq!(found("Space opera"), "");
}

#[test]
fn services_page_through_the_registry_and_are_found_by_port() {
    let services = all(IANA_SERVICES);
    assert!(services.len() > 6000, "{} services", services.len());
    assert_eq!(services[0].id, "tcpmux", "ordered by port");
    let found = |text: &str| ids(&Basic.lookup(IANA_SERVICES, text).unwrap()).join(",");
    assert_eq!(found("443/tcp"), "https");
    assert_eq!(found("5432/tcp"), "postgresql");
    assert_eq!(found("ssh"), "ssh");
    assert_eq!(
        found("FORTÉ Vision Monitoring platform"),
        "vision-mon,vision-mon-disc",
        "labels with accents"
    );
}

#[test]
fn protocols_are_paths_under_their_carriers() {
    let tree = all(PROTOCOL);
    let paths = ids(&tree);
    for path in [
        "eth",
        "eth/ipv4/tcp/tls",
        "eth/ipv4/udp/dns",
        "eth/vlan/ipv6/udp/quic/http3",
        "ipv4/udp/dhcp",
    ] {
        assert!(paths.contains(&path), "{path} missing");
    }
    for path in [
        "eth/ipv6/udp/dhcp",
        "eth/ipv4/udp/dhcpv6",
        "eth/ipv4/icmpv6",
        "eth/tcp",
    ] {
        assert!(!paths.contains(&path), "{path} should not be");
    }
    for t in &tree {
        let expected = t.id.rsplit_once('/').map(|(head, _)| head.to_string());
        assert_eq!(t.parent, expected, "{} sits under its prefix", t.id);
    }
    let tls = Basic.lookup(PROTOCOL, "TLS").unwrap();
    assert!(
        tls.len() > 4 && tls.iter().all(|t| t.id.ends_with("/tls")),
        "{:?}",
        ids(&tls)
    );
}

#[test]
fn a_wrong_vocabulary_or_cursor_is_said_so() {
    assert_eq!(
        Basic.terms("genre.music", "").unwrap_err().status,
        Status::GUATIAO_ERR_NOT_FOUND
    );
    for cursor in ["x", "0", "999999"] {
        assert_eq!(
            Basic.terms(IANA_SERVICES, cursor).unwrap_err().status,
            Status::GUATIAO_ERR_BAD_VALUE,
            "{cursor}"
        );
    }
}
