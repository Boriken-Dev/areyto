//! Tickets are signed with the catalog's key: any node on the catalog checks a ticket another issued, and a ticket
//! one node revokes opens nothing on the others. A tampered, expired or misdirected ticket opens nothing.

mod support;

use core::time::Duration;

use areyto_core::{DbStore, Settings, Store as _};
use areyto_server::access::Access;
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use areyto_server::tickets;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Two nodes on one SQLite catalog, as two processes would be on one PostgreSQL catalog, and the id of an account on it.
fn two_nodes(folder: &support::Folder) -> (Node, Node, String) {
    let file = folder.0.join("catalog.db");
    let store =
        || DbStore::open(coqui_db::Location::file(&file), Settings::default()).expect("a catalog");
    let open = || {
        let access = Access::open(store(), None).expect("its accounts");
        Node::new(store(), PluginHost::scan(&[]), access)
    };
    let (a, b) = (open(), open());
    a.access.add_key("ana", &[]).expect("a key");
    let ana = a.access.by_name("ana").expect("read").expect("ana").person;
    (a, b, ana)
}

#[test]
fn a_ticket_asked_with_a_key_ends_with_its_account() {
    let folder = support::Folder::new("tickets-key");
    let (a, b, ana) = two_nodes(&folder);
    let (ticket, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    let opens = |node: &Node| {
        node.check_ticket(&ticket, "lab:lab:one.pcap")
            .expect("read")
            .is_some()
    };
    assert!(opens(&a) && opens(&b));
    assert!(a.access.remove_key("ana").expect("removed"));
    assert!(!opens(&a) && !opens(&b));
}

#[test]
fn a_ticket_one_node_issues_opens_its_item_on_another() {
    let folder = support::Folder::new("tickets-shared");
    let (a, b, ana) = two_nodes(&folder);
    let (ticket, lasts) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    assert_eq!(lasts, tickets::LASTS);
    assert!(
        ticket
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "URL-safe: {ticket}"
    );
    let grant = b
        .check_ticket(&ticket, "lab:lab:one.pcap")
        .expect("read")
        .expect("accepted");
    assert_eq!(grant.item, "lab:lab:one.pcap");
    assert_eq!(grant.person, ana);
    assert!(
        b.check_ticket(&ticket, "lab:lab:two.pcap")
            .expect("read")
            .is_none(),
        "another item"
    );
    let key = b
        .store()
        .setting(tickets::SECRET, tickets::KEY)
        .expect("read")
        .expect("one key, made by the first ticket");
    let (again, _) = b
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    assert!(
        a.check_ticket(&again, "lab:lab:one.pcap")
            .expect("read")
            .is_some()
    );
    assert_eq!(
        a.store()
            .setting(tickets::SECRET, tickets::KEY)
            .expect("read"),
        Some(key),
        "the second node used the first one's key"
    );
}

#[test]
fn a_tampered_ticket_is_refused() {
    let folder = support::Folder::new("tickets-tampered");
    let (a, b, ana) = two_nodes(&folder);
    let (ticket, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    let mut wire = URL_SAFE_NO_PAD.decode(&ticket).expect("base64url");
    // The holder, right after the version, the expiry and the name.
    wire[1 + 8 + 16] ^= 1;
    let tampered = URL_SAFE_NO_PAD.encode(&wire);
    assert!(
        b.check_ticket(&tampered, "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
    let mut wire = URL_SAFE_NO_PAD.decode(&ticket).expect("base64url");
    // A later expiry.
    wire[1] = wire[1].wrapping_add(1);
    let extended = URL_SAFE_NO_PAD.encode(&wire);
    assert!(
        b.check_ticket(&extended, "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
    assert!(
        b.check_ticket("not-a-ticket", "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
    assert!(
        b.check_ticket("", "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
}

#[test]
fn an_expired_ticket_is_refused() {
    let folder = support::Folder::new("tickets-expired");
    let (a, b, ana) = two_nodes(&folder);
    a.tickets.set_lasts(Duration::from_millis(50));
    let (ticket, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    assert!(
        b.check_ticket(&ticket, "lab:lab:one.pcap")
            .expect("read")
            .is_some()
    );
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        b.check_ticket(&ticket, "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
}

#[test]
fn a_ticket_one_node_revokes_is_refused_by_the_other() {
    let folder = support::Folder::new("tickets-revoked");
    let (a, b, ana) = two_nodes(&folder);
    let (kept, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    let (revoked, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    assert!(
        b.check_ticket(&revoked, "lab:lab:one.pcap")
            .expect("read")
            .is_some()
    );
    a.revoke_ticket(&revoked, "lab:lab:one.pcap");
    assert!(
        b.check_ticket(&revoked, "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
    assert!(
        a.check_ticket(&revoked, "lab:lab:one.pcap")
            .expect("read")
            .is_none()
    );
    assert!(
        b.check_ticket(&kept, "lab:lab:one.pcap")
            .expect("read")
            .is_some(),
        "only that one"
    );
}

#[test]
fn revocations_of_expired_tickets_are_forgotten() {
    let folder = support::Folder::new("tickets-pruned");
    let (a, _, ana) = two_nodes(&folder);
    a.tickets.set_lasts(Duration::from_millis(50));
    let (short, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    a.revoke_ticket(&short, "lab:lab:one.pcap");
    assert_eq!(a.store().settings(tickets::REVOKED).expect("read").len(), 1);
    std::thread::sleep(Duration::from_millis(80));
    a.tickets.set_lasts(tickets::LASTS);
    let (long, _) = a
        .issue_ticket("lab:lab:one.pcap", &ana, None, None)
        .expect("a ticket");
    a.revoke_ticket(&long, "lab:lab:one.pcap");
    assert_eq!(
        a.store().settings(tickets::REVOKED).expect("read").len(),
        1,
        "the expired one's revocation went"
    );
}
