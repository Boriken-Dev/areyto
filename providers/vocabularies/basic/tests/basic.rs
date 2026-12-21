//! The basic vocabularies: paged, looked up, and the protocol tree's paths.

use areyto_api::Vocabulary;
use areyto_api::guatiao::Status;
use areyto_api::kinds::vocabulary::Term;
use areyto_api::testing::suites;
use areyto_vocabulary_basic::{Basic, GENRE_FILM, IANA_SERVICES, PAGE, PROTOCOL};

fn all(id: &str) -> Vec<Term> {
    all_of(&Basic::default(), id)
}

fn all_of(basic: &Basic, id: &str) -> Vec<Term> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    for _ in 0..100 {
        let page = basic.terms(id, &cursor).expect("a page");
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
    suites::vocabulary(&Basic::default()).assert_ok();
}

#[test]
fn describes_three_open_vocabularies_of_the_sizes_it_pages() {
    let infos = Basic::default().describe().unwrap();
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
    let found = |text: &str| ids(&Basic::default().lookup(GENRE_FILM, text).unwrap()).join(",");
    assert_eq!(found("Sci-Fi"), "science_fiction");
    assert_eq!(found("science fiction"), "science_fiction");
    assert_eq!(found("FILM-NOIR"), "film_noir");
    assert_eq!(found("Space opera"), "");
}

#[test]
fn services_page_through_a_services_file_and_are_found_by_port_and_alias() {
    let mut text = String::from(
        "# a comment line\n\
         \n\
         https\t\t443/tcp\t\t\t# HTTP over TLS\n\
         https\t\t443/udp\n\
         http\t\t80/tcp\t\twww www-http\t# World Wide Web\n\
         vision-mon\t1909/tcp\t\t# FORTÉ Vision Monitoring platform\n\
         vision-mon-disc 1910/udp\t\t# FORTÉ Vision Monitoring platform\n\
         broken\t\tnot-a-port\n\
         tcpmux\t\t1/tcp\n",
    );
    for n in 0..1200 {
        text.push_str(&format!("filler{n} {}/tcp\n", 20000 + n));
    }
    let file = std::env::temp_dir().join(format!("areyto-basic-services-{}", std::process::id()));
    std::fs::write(&file, text).unwrap();
    let basic = Basic::with_services(&file);

    let services = all_of(&basic, IANA_SERVICES);
    assert_eq!(
        services.len(),
        1205,
        "one term a name; the broken line left out"
    );
    assert_eq!(services[0].id, "tcpmux", "ordered by port");
    let found = |text: &str| ids(&basic.lookup(IANA_SERVICES, text).unwrap()).join(",");
    assert_eq!(found("443/tcp"), "https");
    assert_eq!(found("443/UDP"), "https", "both transports on one term");
    assert_eq!(found("www"), "http", "other names are aliases");
    assert_eq!(found("http over tls"), "https", "the comment is the label");
    assert_eq!(found("tcpmux"), "tcpmux");
    assert_eq!(
        found("FORTÉ Vision Monitoring platform"),
        "vision-mon,vision-mon-disc",
        "labels with accents"
    );
    assert_eq!(found("5432/tcp"), "", "a port the file lacks");
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn services_come_from_the_systems_services_file() {
    let found = ids(&Basic::default().lookup(IANA_SERVICES, "443/tcp").unwrap()).join(",");
    assert_eq!(
        found, "https",
        "Linux, macOS and Windows each keep a services file naming 443"
    );
}

#[test]
fn a_named_services_file_that_is_missing_is_refused() {
    let config = areyto_vocabulary_basic::BasicConfig {
        services: "/no/such/services-file".into(),
    };
    let refused = Basic::try_from(config).unwrap_err();
    assert!(
        refused.message().contains("/no/such/services-file"),
        "{}",
        refused.message()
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
    let tls = Basic::default().lookup(PROTOCOL, "TLS").unwrap();
    assert!(
        tls.len() > 4 && tls.iter().all(|t| t.id.ends_with("/tls")),
        "{:?}",
        ids(&tls)
    );
}

#[test]
fn a_wrong_vocabulary_or_cursor_is_said_so() {
    assert_eq!(
        Basic::default()
            .terms("genre.music", "")
            .unwrap_err()
            .status,
        Status::GUATIAO_ERR_NOT_FOUND
    );
    for cursor in ["x", "0", "999999"] {
        assert_eq!(
            Basic::default()
                .terms(IANA_SERVICES, cursor)
                .unwrap_err()
                .status,
            Status::GUATIAO_ERR_BAD_VALUE,
            "{cursor}"
        );
    }
}
