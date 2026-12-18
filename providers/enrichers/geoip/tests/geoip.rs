//! The GeoIP enricher over a database written here in DB-IP's CSV form and captures made here.

use core::net::IpAddr;
use std::io::Write;
use std::path::PathBuf;

use areyto_api::Enricher;
use areyto_api::guatiao::Status;
use areyto_api::kinds::enricher::{Enrichment, Job};
use areyto_api::names::place_reason;
use areyto_api::place::PlaceValue;
use areyto_api::testing::mocks::MemorySource;
use areyto_api::testing::suites;
use areyto_enricher_geoip::{Database, GeoIp, GeoIpConfig, TOP, date_of, is_public};
use etherparse::PacketBuilder;

const DATE: &str = "2026-12";

/// Three ranges: Google's resolver as the plan has it, a Brisbane block and an IPv6 block. The
/// city with a comma in its name is quoted, as DB-IP writes it.
const CSV: &str = "\
0.0.0.0,0.255.255.255,ZZ,ZZ,,,0,0
5.0.0.0,5.0.0.255,ZZ,ZZ,,,0,0
1.0.0.0,1.0.0.255,OC,AU,Queensland,South Brisbane,-27.4767,153.017
8.8.8.0,8.8.8.255,NA,US,Kansas,Cheney,37.75,-97.82
9.9.9.0,9.9.9.255,EU,CH,Zurich,\"Zurich, Kreis 1\",47.37,8.54
2001:4860::,2001:4860:ffff:ffff:ffff:ffff:ffff:ffff,NA,US,California,Mountain View,37.422,-122.085
";

const MAC_A: [u8; 6] = [2, 0, 0, 0, 0, 1];
const MAC_B: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn udp(src: ([u8; 4], u16), dst: ([u8; 4], u16), payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    PacketBuilder::ethernet2(MAC_A, MAC_B)
        .ipv4(src.0, dst.0, 64)
        .udp(src.1, dst.1)
        .write(&mut out, payload)
        .expect("a UDP frame");
    out
}

fn syn(src: ([u8; 4], u16), dst: ([u8; 4], u16)) -> Vec<u8> {
    let mut out = Vec::new();
    PacketBuilder::ethernet2(MAC_A, MAC_B)
        .ipv4(src.0, dst.0, 64)
        .tcp(src.1, dst.1, 1000, 65535)
        .syn()
        .write(&mut out, &[])
        .expect("a TCP frame");
    out
}

/// A legacy pcap of whole Ethernet frames.
fn pcap(frames: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(0xa1b2_c3d4_u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend([0u8; 8]);
    out.extend(65535u32.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    for (i, frame) in frames.iter().enumerate() {
        out.extend((1_700_000_000u32 + i as u32).to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend((frame.len() as u32).to_le_bytes());
        out.extend((frame.len() as u32).to_le_bytes());
        out.extend(frame);
    }
    out
}

const LAPTOP: [u8; 4] = [10, 0, 0, 2];
const GOOGLE: [u8; 4] = [8, 8, 8, 8];
const QUAD9: [u8; 4] = [9, 9, 9, 9];
const BRISBANE: [u8; 4] = [1, 0, 0, 5];

/// The plan's capture: a DNS question from 10.0.0.2 to 8.8.8.8 and its answer.
fn dns_capture() -> Vec<u8> {
    pcap(&[
        udp((LAPTOP, 53000), (GOOGLE, 53), b"question"),
        udp((GOOGLE, 53), (LAPTOP, 53000), b"a longer answer"),
    ])
}

fn geoip() -> GeoIp {
    GeoIp::new(Database::read(CSV.as_bytes(), DATE).unwrap())
}

fn enrich(geoip: &GeoIp, capture: Vec<u8>) -> Enrichment {
    let source = MemorySource::with_files([("c.pcap", capture.as_slice())]);
    geoip
        .enrich(Job::default(), &mut source.enrich_input("c.pcap"))
        .expect("an enrichment")
}

fn of<'a>(found: &'a Enrichment, reason: &str) -> Vec<&'a PlaceValue> {
    found.places.iter().filter(|p| p.reason == reason).collect()
}

fn entities(places: &[&PlaceValue]) -> Vec<String> {
    places.iter().map(|p| p.entity.clone().unwrap()).collect()
}

#[test]
fn passes_the_enricher_suite() {
    let source = MemorySource::with_files([("c.pcap", dns_capture().as_slice())]);
    suites::enricher(&geoip(), &mut source.enrich_input("c.pcap")).assert_ok();
}

#[test]
fn a_public_host_gets_a_point_and_the_capture_a_destination_there() {
    let geoip = geoip();
    let found = enrich(&geoip, dns_capture());
    let hosts = of(&found, place_reason::HOST);
    assert_eq!(entities(&hosts), ["8.8.8.8"], "10.0.0.2 gets none");
    let point = hosts[0].geometry.point.clone().unwrap();
    assert_eq!((point.lat, point.lon), (37.75, -97.82));
    assert_eq!(hosts[0].geometry.kind, "point");
    assert_eq!(hosts[0].via, "geoip:dbip-lite@2026-12");
    let name = hosts[0].name.clone().unwrap();
    assert_eq!(name.label.as_deref(), Some("Cheney, Kansas, US"));
    let destinations = of(&found, place_reason::DESTINATION);
    assert_eq!(entities(&destinations), ["8.8.8.8"]);
    assert_eq!(destinations[0].geometry.point, hosts[0].geometry.point);
    assert!(
        of(&found, place_reason::SOURCE).is_empty(),
        "the client is private"
    );
    assert_eq!(geoip.lookups(), 1, "no lookup is made for 10.0.0.2");
    assert!(found.notices.is_empty(), "{:?}", found.notices);
}

#[test]
fn the_end_that_opened_a_flow_is_its_source() {
    let found = enrich(&geoip(), pcap(&[syn((BRISBANE, 40000), (LAPTOP, 443))]));
    assert_eq!(entities(&of(&found, place_reason::SOURCE)), ["1.0.0.5"]);
    assert!(of(&found, place_reason::DESTINATION).is_empty());
}

#[test]
fn a_capture_that_starts_with_the_answer_still_has_the_server_as_destination() {
    let found = enrich(
        &geoip(),
        pcap(&[
            udp((GOOGLE, 53), (LAPTOP, 53000), b"an answer"),
            udp((LAPTOP, 53000), (GOOGLE, 53), b"the next question"),
        ]),
    );
    assert_eq!(
        entities(&of(&found, place_reason::DESTINATION)),
        ["8.8.8.8"]
    );
    assert!(of(&found, place_reason::SOURCE).is_empty());
}

#[test]
fn destinations_are_ordered_by_bytes_and_unknown_hosts_are_told() {
    let geoip = geoip();
    let found = enrich(
        &geoip,
        pcap(&[
            udp((LAPTOP, 53000), (GOOGLE, 53), b"q"),
            udp((LAPTOP, 53001), (QUAD9, 53), &[0u8; 400]),
            udp((LAPTOP, 53002), ([203, 0, 114, 1], 53), b"q"),
        ]),
    );
    assert_eq!(
        entities(&of(&found, place_reason::DESTINATION)),
        ["9.9.9.9", "8.8.8.8"],
        "most bytes first"
    );
    let quad9 = of(&found, place_reason::HOST)
        .into_iter()
        .find(|p| p.entity.as_deref() == Some("9.9.9.9"))
        .unwrap();
    assert_eq!(
        quad9.name.clone().unwrap().locality.as_deref(),
        Some("Zurich, Kreis 1"),
        "a quoted field"
    );
    assert_eq!(geoip.lookups(), 3);
    assert_eq!(found.notices.len(), 1);
    assert!(
        found.notices[0]
            .text
            .starts_with("1 public addresses are not in geoip:dbip-lite@2026-12"),
        "{:?}",
        found.notices
    );
}

#[test]
fn at_most_top_hosts_are_the_capture_s_destinations() {
    let mut frames = Vec::new();
    for i in 0..(TOP as u8 + 3) {
        frames.push(udp(
            (LAPTOP, 50000 + u16::from(i)),
            ([8, 8, 8, i], 53),
            b"q",
        ));
    }
    let found = enrich(&geoip(), pcap(&frames));
    assert_eq!(of(&found, place_reason::DESTINATION).len(), TOP);
    assert_eq!(
        of(&found, place_reason::HOST).len(),
        TOP + 3,
        "every host keeps its own"
    );
}

#[test]
fn only_public_addresses_are_looked_up() {
    let private = [
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "127.0.0.1",
        "169.254.1.1",
        "100.64.0.1",
        "0.1.2.3",
        "192.0.0.8",
        "192.0.2.1",
        "198.51.100.1",
        "203.0.113.1",
        "198.18.0.1",
        "224.0.0.251",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "fe80::1",
        "fc00::1",
        "fd12::1",
        "ff02::fb",
        "2001:db8::1",
        "64:ff9b::808:808",
        "::ffff:10.0.0.1",
    ];
    for ip in private {
        assert!(!is_public(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "8.8.8.8",
        "1.1.1.1",
        "100.128.0.1",
        "198.20.0.1",
        "2001:4860::8888",
        "::ffff:8.8.8.8",
    ] {
        assert!(is_public(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn the_database_finds_ranges_in_both_families() {
    let db = Database::read(CSV.as_bytes(), DATE).unwrap();
    let find = |ip: &str| {
        db.find(ip.parse::<IpAddr>().unwrap())
            .map(|l| l.city.clone())
    };
    assert_eq!(
        find("8.8.8.0").as_deref(),
        Some("Cheney"),
        "the first address"
    );
    assert_eq!(
        find("8.8.8.255").as_deref(),
        Some("Cheney"),
        "the last address"
    );
    assert_eq!(find("8.8.9.0"), None, "past the range");
    assert_eq!(find("0.0.0.1"), None, "before every range");
    assert_eq!(find("5.0.0.1"), None, "a range DB-IP cannot place");
    assert_eq!(find("2001:4860:1::1").as_deref(), Some("Mountain View"));
    assert_eq!(find("::ffff:8.8.8.8").as_deref(), Some("Cheney"), "mapped");
    assert_eq!((db.ranges(), db.skipped(), db.date()), (4, 0, DATE));
}

#[test]
fn rows_out_of_order_or_unreadable_are_sorted_or_skipped() {
    let text = format!(
        "9.9.10.0,9.9.10.255,EU,CH,Zurich,Zurich,47.37,8.54\n2a00::,2a00::ffff,EU,DE,Hesse,Frankfurt,50.11,8.68\n{CSV}\
         not,a,row\n2.0.0.0,1.0.0.0,EU,FR,,,48.8,2.3\n3.0.0.0,3.0.0.255,EU,FR,,,95,2.3\n\
         4.0.0.0,::1,EU,FR,,,48.8,2.3\n"
    );
    let db = Database::read(text.as_bytes(), DATE).unwrap();
    assert_eq!(
        db.skipped(),
        4,
        "unreadable, reversed, past the pole, mixed families"
    );
    for (ip, city) in [
        ("1.0.0.9", "South Brisbane"),
        ("8.8.8.8", "Cheney"),
        ("9.9.10.9", "Zurich"),
        ("2a00::1", "Frankfurt"),
        ("2001:4860::1", "Mountain View"),
    ] {
        assert_eq!(
            db.find(ip.parse().unwrap()).map(|l| l.city),
            Some(city.to_string()),
            "{ip}"
        );
    }
    let error = Database::read("nothing,here\n".as_bytes(), DATE).unwrap_err();
    assert_eq!(error.status, Status::GUATIAO_ERR_BAD_VALUE);
    let error = Database::read(CSV.as_bytes(), " ").unwrap_err();
    assert_eq!(
        error.status,
        Status::GUATIAO_ERR_BAD_VALUE,
        "a date is needed"
    );
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("areyto-geoip-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_gzip_file_is_read_and_its_month_taken_from_its_name() {
    let dir = folder("open");
    let gz = dir.join("dbip-city-lite-2026-11.csv.gz");
    let mut encoder = flate2::write::GzEncoder::new(
        std::fs::File::create(&gz).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(CSV.as_bytes()).unwrap();
    encoder.finish().unwrap();
    let geoip = GeoIp::try_from(GeoIpConfig {
        database: gz.display().to_string(),
        date: String::new(),
    })
    .unwrap();
    assert_eq!(geoip.database().via(), "geoip:dbip-lite@2026-11");
    assert_eq!(geoip.database().ranges(), 4);

    let plain = dir.join("cities.csv");
    std::fs::write(&plain, CSV).unwrap();
    let config = |date: &str| GeoIpConfig {
        database: plain.display().to_string(),
        date: date.to_string(),
    };
    let error = GeoIp::try_from(config("")).unwrap_err();
    assert_eq!(
        error.status,
        Status::GUATIAO_ERR_BAD_VALUE,
        "no month in the name"
    );
    assert_eq!(
        GeoIp::try_from(config("2026-10"))
            .unwrap()
            .database()
            .date(),
        "2026-10"
    );
    let error = GeoIp::try_from(GeoIpConfig {
        database: dir.join("missing.csv").display().to_string(),
        date: DATE.to_string(),
    })
    .unwrap_err();
    assert_eq!(error.status, Status::GUATIAO_ERR_NOT_FOUND);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_month_is_read_from_a_file_name() {
    let month = |name: &str| date_of(std::path::Path::new(name));
    assert_eq!(
        month("dbip-city-lite-2026-12.csv.gz").as_deref(),
        Some("2026-12")
    );
    assert_eq!(
        month("/data/2026-12/dbip-city-lite-2025-01.csv").as_deref(),
        Some("2025-01"),
        "the file's own"
    );
    assert_eq!(month("dbip-city-lite-2026-13.csv"), None);
    assert_eq!(month("dbip-city-lite.csv"), None);
}
