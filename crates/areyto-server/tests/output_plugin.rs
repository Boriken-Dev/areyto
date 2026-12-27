//! What an output lists in pieces is handed out through an outlet loaded from its own library, here the one for HLS.
//! The output is made for the test, as are its bytes: transport packets of nothing but stuffing.

mod support;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{
    Lent, Making, Next, Offer, Offers, Output, OutputAsk, OutputInfo, OutputItem, given,
};
use areyto_server::plugins::PluginHost;
use cibucan::Signal;
use cibucan::outlet::{Item, Listing, Piece, Pieces, Rendition};
use support::Lab;

const PIECES: u64 = 3;
const PACKET: &str = "video/mp2t";

/// Two stuffing packets, their counters saying which piece they are of.
fn bytes_of(number: u64) -> Vec<u8> {
    (0..2)
        .flat_map(|at| {
            let mut packet = [0xff; 188];
            packet[..4].copy_from_slice(&[0x47, 0x1f, 0xff, 0x10 | (number * 2 + at) as u8]);
            packet
        })
        .collect()
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "test_ticks", name = "Stuffing in pieces")]
struct Ticks;

impl Output for Ticks {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo {
            id: "test-ticks".to_string(),
            title: "Stuffing in pieces".to_string(),
            takes: vec!["*".to_string()],
            gives: vec![PACKET.to_string()],
            pieces: true,
            ..OutputInfo::default()
        })
    }

    fn offers(
        &self,
        _: OutputItem,
        ask: OutputAsk,
        _: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        // The key follows from whether anything was said to be taken, as a plan for codecs would.
        let key = if let Some(key) = ask.key.as_deref() {
            if !matches!(key, "ticks" | "ticks-asked") {
                return Ok(Offers::default());
            }
            key
        } else if ask.takes.is_empty() {
            "ticks"
        } else {
            "ticks-asked"
        };
        Ok(Offers {
            offers: vec![Offer {
                key: key.to_string(),
                format: PACKET.to_string(),
                how: "converted".to_string(),
                played: true,
                given: given::PIECES.to_string(),
                through: Some("cibucan_hls".to_string()),
                ..Offer::default()
            }],
            ..Offers::default()
        })
    }

    fn listing(
        &self,
        _: OutputItem,
        _: String,
        _: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        Ok(Listed.into_object())
    }

    fn make(
        &self,
        _: OutputItem,
        _: String,
        _: String,
        first: u64,
        _: Object<dyn Lent>,
        _: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        Ok(From(first).into_object())
    }
}

struct Listed;

impl Listing for Listed {
    fn item(&mut self) -> Result<Item, ProviderError> {
        Ok(Item {
            length_ms: Some(PIECES * 1500),
            renditions: vec![Rendition {
                id: "only".to_string(),
                format: PACKET.to_string(),
                ..Rendition::default()
            }],
            ..Item::default()
        })
    }

    fn pieces(&mut self, _: &str) -> Result<Pieces, ProviderError> {
        Ok(Pieces {
            pieces: (0..PIECES)
                .map(|number| Piece {
                    number,
                    start_ms: number * 1500,
                    length_ms: 1500,
                    ..Piece::default()
                })
                .collect(),
            longest_ms: Some(1500),
            ..Pieces::default()
        })
    }
}

/// The next piece to make.
struct From(u64);

impl Making for From {
    fn next(&mut self) -> Result<Next, ProviderError> {
        let number = self.0;
        if number >= PIECES {
            return Ok(Next::Ended);
        }
        self.0 += 1;
        Ok(Next::Piece {
            number,
            bytes: bytes_of(number).into(),
        })
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        self.0 = PIECES;
        Ok(())
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-output-plugin-tests",
    version = "0.0.0",
    providers = [Ticks]
);

fn link(host: &mut PluginHost) {
    host.register_local("output-plugin-tests", library)
        .expect("linked");
}

#[test]
fn a_listing_is_served_through_the_loaded_hls_outlet() {
    let lab = Lab::with_library("hls-node", "cibucan_hls_plugin", link);
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.scan();
    let id = lab.ids("kind:capture").remove(0);
    let item = format!("/api/v1/items/{}", support::item_ref(&id));

    let listed = lab.get(&format!("{item}/outputs"));
    assert_eq!(listed.status, 200, "{}", listed.text());
    let listed = listed.json();
    let offer = &listed["offers"][0];
    assert_eq!(offer["through"], "cibucan_hls", "{listed}");
    let format = offer["outlet"]["format"]
        .as_str()
        .expect("the outlet's format");
    // The address the list gives leads to the offer it was listed for.
    let followed = lab.get(offer["path"].as_str().expect("an address"));
    assert_eq!(followed.status, 303, "{}", followed.text());
    let named = followed.header("location").expect("an entry");
    assert!(named.contains("/test-ticks/ticks/"), "{named}");

    let asked = lab.get_as(
        &format!("{item}/content"),
        Some(&lab.admin),
        &[("Accept", format)],
    );
    assert_eq!(asked.status, 303, "{}", asked.text());
    let entry = asked.header("location").expect("the entry").to_string();
    let playlist = lab.get_as(&entry, None, &[]);
    assert_eq!(playlist.status, 200, "{}", playlist.text());
    assert_eq!(playlist.header("content-type"), Some(format));
    let playlist = playlist.text();
    assert!(playlist.starts_with("#EXTM3U\n"), "{playlist}");
    assert_eq!(playlist.matches("#EXTINF:1.500").count(), 3, "{playlist}");

    let folder = &entry[..=entry.rfind('/').expect("a path")];
    let names: Vec<&str> = playlist
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    assert_eq!(names.len(), 3, "{playlist}");
    let head = lab.head(&format!("{folder}{}", names[2]));
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), Some(PACKET));
    assert!(head.body.is_empty());
    for (number, name) in (0..).zip(names) {
        let piece = lab.get_as(&format!("{folder}{name}"), None, &[]);
        assert_eq!(piece.status, 200, "{name}: {}", piece.text());
        assert_eq!(piece.header("content-type"), Some(PACKET));
        assert_eq!(piece.body, bytes_of(number), "{name}");
    }
}
