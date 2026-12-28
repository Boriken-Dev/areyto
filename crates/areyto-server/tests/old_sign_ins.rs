//! Sign-ins given out by an earlier build stand: a key, a password account, a certificate account, their sessions and a
//! ticket, read from the records as that build wrote them.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use core::time::Duration;

use areyto_api::guatiao::Value;
use areyto_core::{DbStore, Settings, Store as _};
use areyto_server::access::{Access, Judged};
use areyto_server::caller::Presented;
use areyto_server::negotiate::Format;
use areyto_server::signins::{Lasting, Proof, SignIns};
use areyto_server::tickets::{KEY, SECRET, Tickets};
use coqui_db::{Database, Location, Value as Column};
use coqui_peer_tls::CertificateFields;

const DAY: i64 = 24 * 60 * 60;
const IDLE: i64 = 30 * DAY;
const PHRASE: &str = "a long secret phrase";

/// What the build at commit 63a15bdf kept, of a catalog made for this test: the accounts `ana` (a password, and a
/// certificate pinned) and `robot` (a key), four sign-ins of `ana` made at `made_unix` (`fixed` before any limit was set,
/// the others idle for thirty days), and a ticket for `item:1` under `program`'s session. Each record is the JSON this
/// server answers of the value the database held, which gives the same bytes back.
const OLD: &str = r#"
{
  "bearer": "ck_eWjBzDqOk0UNEFEnDL2DNzyWjTLnzXUqkh9CCalumls",
  "certificate": "d6021f25663528b14b6b010de3147a14.ZxaOft8Dx2AzOw2tBHOf0SHNMDcFuvH_wno-n16D154",
  "certificate_der": "3082017c30820122a00302010202147e8fc9f2f0074ff93c733bb50d6049276df2f19a300a06082a8648ce3d04030230153113301106035504030c0a636f7175692d706565723020170d3735303130313030303030305a180f34303936303130313030303030305a30153113301106035504030c0a636f7175692d706565723059301306072a8648ce3d020106082a8648ce3d030107034200049c9a6635f835ec1105da7695a60fda7ac963662bc11c7a24d5a89f5ab39e4002c1ce6c1d5f6416fdcd9ac1395aded8ef7aee149b70c8527cd6260701a21e9ebfa34e304c301d0603551d11041630148212636f7175692d706565722e696e76616c6964301d0603551d0e041604140fbb86dbef0caed85fb8f05e2e1551113eeeb739300c0603551d130101ff04023000300a06082a8648ce3d04030203480030450221008743162cdb53526788f7bac783fe7b810551145c5a3a0923979eee5c2f4d6a7d02201833721adfdfb9ff0570434147093a65b13e377855a851592584cff43eb4f2d6",
  "fixed": "4f04f0302ec055fce548a256a42b931a.f1AsSqngnc-velC0iDpWrPivWHiTLJs_yzRgZOE7ZSk",
  "made_unix": 1790000000,
  "page": "34a4c9e78ff1ea712e3c21064debf873.lq5qfwtDsNizlE8dV54irZDUmSZbNu4ujD-sdF7IXYs",
  "program": "f5f666a75600046da5671721928d6a19.JesjTKt4p96oRgDeD7lYhLg8lnVDOzBP9nKxbHnhVAA",
  "revisions": [
    {
      "kind": "certificate",
      "revision": 1
    },
    {
      "kind": "grant",
      "revision": 1
    },
    {
      "kind": "key",
      "revision": 1
    },
    {
      "kind": "password",
      "revision": 1
    },
    {
      "kind": "sign_in",
      "revision": 4
    },
    {
      "kind": "sign_in_note",
      "revision": 4
    }
  ],
  "rows": [
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "ana",
      "kind": "certificate",
      "record": "{\"id\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"certificate\":\"sha256:7c51fbd98f030d2eea5c64d49e6d773025472b26fd6ee781518a367762248b26\",\"made_unix\":1798485848,\"owner\":\"79765c244d639069a43d9b35a333e078\"}"
    },
    {
      "account": null,
      "key": "group:admin",
      "kind": "grant",
      "record": "{\"subject\":\"group:admin\",\"rights\":[\"full\"]}"
    },
    {
      "account": "robot",
      "key": "robot",
      "kind": "key",
      "record": "{\"id\":\"aba5dee16a883edc3c511213cc23bcd8\",\"name\":\"robot\",\"hash\":\"sha256:a9596e711252ed2cc4c068e58ee7acdb86602f4b30e11de8900cdeb16d730d12\",\"groups\":[\"staff\"],\"made_unix\":1798485848}"
    },
    {
      "account": "ana",
      "key": "ana",
      "kind": "password",
      "record": "{\"id\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"password_hash\":\"$argon2id$v=19$m=19456,t=2,p=1$ahmL17zesGtfd4DhcNZ7bg$AmHTL/vkCkk71/1EgGyO+Co31ej7vW4zzNlCgF1BxNg\",\"groups\":[\"staff\"],\"made_unix\":1798485848}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "34a4c9e78ff1ea712e3c21064debf873",
      "kind": "sign_in",
      "record": "{\"id\":\"34a4c9e78ff1ea712e3c21064debf873\",\"secret_hash\":\"e08bcb71f006d66732cea92b3a42ee27fb151622e400665ca01ce292ae18b0d4\",\"signed_in\":{\"person\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"steps\":[{\"method\":\"password\",\"person\":\"79765c244d639069a43d9b35a333e078\"}],\"marks\":{\"password_at\":1790000000,\"origin\":\"Firefox on Linux\"}},\"issued\":1790000000,\"seen\":1790000000,\"order\":1798485848784436915}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "4f04f0302ec055fce548a256a42b931a",
      "kind": "sign_in",
      "record": "{\"id\":\"4f04f0302ec055fce548a256a42b931a\",\"secret_hash\":\"cb4508f9f7eea89368a5fef70f5e06c9b4d4ba9a92cd98d54119f03b1098f677\",\"signed_in\":{\"person\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"steps\":[{\"method\":\"password\",\"person\":\"79765c244d639069a43d9b35a333e078\"}],\"marks\":{\"password_at\":1790000000,\"origin\":\"Firefox on Linux\"},\"program\":true},\"issued\":1790000000,\"seen\":1790000000,\"until\":1790043200,\"order\":1798485848779793279}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "d6021f25663528b14b6b010de3147a14",
      "kind": "sign_in",
      "record": "{\"id\":\"d6021f25663528b14b6b010de3147a14\",\"secret_hash\":\"199967c27730ac578ed344a3e006b53f19eeea0fb44ca0c25e788203e5fe8594\",\"signed_in\":{\"person\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"steps\":[{\"method\":\"certificate\",\"person\":\"79765c244d639069a43d9b35a333e078\"}],\"marks\":{\"certificate\":\"sha256:7c51fbd98f030d2eea5c64d49e6d773025472b26fd6ee781518a367762248b26\",\"certificate_pinned\":true,\"origin\":\"Firefox on Linux\"}},\"issued\":1790000000,\"seen\":1790000000,\"order\":1798485848786619217}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "f5f666a75600046da5671721928d6a19",
      "kind": "sign_in",
      "record": "{\"id\":\"f5f666a75600046da5671721928d6a19\",\"secret_hash\":\"94e067275aa7b1e768660d4219fc177a0e665bf4c298167a063d7e96f312a0ee\",\"signed_in\":{\"person\":\"79765c244d639069a43d9b35a333e078\",\"name\":\"ana\",\"steps\":[{\"method\":\"password\",\"person\":\"79765c244d639069a43d9b35a333e078\"}],\"marks\":{\"password_at\":1790000000,\"origin\":\"Firefox on Linux\"},\"program\":true},\"issued\":1790000000,\"seen\":1790000000,\"order\":1798485848781769524}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "34a4c9e78ff1ea712e3c21064debf873",
      "kind": "sign_in_note",
      "record": "{\"session\":\"34a4c9e78ff1ea712e3c21064debf873\",\"person\":\"79765c244d639069a43d9b35a333e078\",\"made_from\":\"10.0.0.2\",\"used_from\":\"10.0.0.2\",\"used_unix\":1790000000}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "4f04f0302ec055fce548a256a42b931a",
      "kind": "sign_in_note",
      "record": "{\"session\":\"4f04f0302ec055fce548a256a42b931a\",\"person\":\"79765c244d639069a43d9b35a333e078\",\"made_from\":\"10.0.0.2\",\"used_from\":\"10.0.0.2\",\"used_unix\":1790000000}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "d6021f25663528b14b6b010de3147a14",
      "kind": "sign_in_note",
      "record": "{\"session\":\"d6021f25663528b14b6b010de3147a14\",\"person\":\"79765c244d639069a43d9b35a333e078\",\"made_from\":\"10.0.0.2\",\"used_from\":\"10.0.0.2\",\"used_unix\":1790000000,\"certificate_until\":4000000000}"
    },
    {
      "account": "79765c244d639069a43d9b35a333e078",
      "key": "f5f666a75600046da5671721928d6a19",
      "kind": "sign_in_note",
      "record": "{\"session\":\"f5f666a75600046da5671721928d6a19\",\"person\":\"79765c244d639069a43d9b35a333e078\",\"made_from\":\"10.0.0.2\",\"used_from\":\"10.0.0.2\",\"used_unix\":1790000000}"
    }
  ],
  "ticket": "AgAAAajQQCwArxskreiyM0KsuvsLVcKfRiBmNWY2NjZhNzU2MDAwNDZkYTU2NzE3MjE5MjhkNmExOTc5NzY1YzI0NGQ2MzkwNjlhNDNkOWIzNWEzMzNlMDc4S-mzGhgGiS-qkm0pJPMr36uet6isI13RyCnhJMmFtNU",
  "ticket_key": "4b7bdc2f5b312ecb3506ebd15688bbfc42323b8facdc2e280e63fb4f07dfffdc"
}
"#;

struct Old {
    all: serde_json::Value,
    folder: support::Folder,
}

impl Old {
    /// A catalog holding those records, byte for byte.
    fn new(name: &str) -> Old {
        let old = Old {
            all: serde_json::from_str(OLD).expect("the records"),
            folder: support::Folder::new(name),
        };
        drop(old.open());
        let raw = Database::builder(old.location())
            .open()
            .expect("a database");
        for row in old.all["rows"].as_array().expect("rows") {
            let record: Value = Format::Json
                .read(row["record"].as_str().expect("a record").as_bytes())
                .expect("a value");
            let columns = [
                Column::Text(row["kind"].as_str().expect("a kind").to_owned()),
                Column::Text(row["key"].as_str().expect("a key").to_owned()),
                Column::Bytes(areyto_core::wire::encode(&record).expect("bytes")),
                row["account"]
                    .as_str()
                    .map_or(Column::Null, |account| Column::Text(account.to_owned())),
            ];
            raw.write(|tx| {
                tx.execute(
                    "INSERT INTO access_records (kind, \"key\", record, account, coqui_db_revision) \
                     VALUES ($1, $2, $3, $4, 1)",
                    &columns,
                )
            })
            .expect("a record");
        }
        for row in old.all["revisions"].as_array().expect("revisions") {
            let columns = [
                Column::Text(row["kind"].as_str().expect("a kind").to_owned()),
                Column::Int(row["revision"].as_i64().expect("a number")),
            ];
            raw.write(|tx| {
                tx.execute(
                    "INSERT INTO access_revisions (kind, revision, coqui_db_revision) VALUES ($1, $2, 1)",
                    &columns,
                )
            })
            .expect("a revision");
        }
        let key = Value::from(old.text("ticket_key"));
        assert!(
            old.open()
                .add_setting(SECRET, KEY, &key)
                .expect("the tickets' key")
        );
        old
    }

    fn location(&self) -> Location {
        Location::file(&self.folder.0.join("catalog.db"))
    }

    fn open(&self) -> DbStore {
        DbStore::open(self.location(), Settings::default()).expect("the catalog")
    }

    fn text(&self, name: &str) -> &str {
        self.all[name].as_str().expect("text")
    }

    fn made(&self) -> i64 {
        self.all["made_unix"].as_i64().expect("a time")
    }

    /// The certificate `ana` had pinned, as a proxy would forward it.
    fn certificate(&self) -> Presented {
        let hex = self.text("certificate_der");
        let der: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
            .collect();
        Presented {
            leaf: CertificateFields::parse(&der).expect("a certificate"),
            chain: vec![der],
            verified: false,
        }
    }
}

#[test]
fn the_accounts_an_earlier_build_kept_sign_in() {
    let old = Old::new("old-accounts");
    let access = Access::open(old.open(), None).expect("people");
    assert!(
        access
            .accounts()
            .expect("the accounts")
            .iter()
            .all(|account| account.unreadable_reason.is_none())
    );
    let ana = access
        .by_password("ana", PHRASE)
        .expect("read")
        .expect("ana");
    assert_eq!(ana.groups, ["staff"]);
    let robot = access
        .by_key(old.text("bearer"))
        .expect("read")
        .expect("robot");
    assert_eq!(
        (robot.name.as_str(), &robot.groups[..]),
        ("robot", &["staff".to_owned()][..])
    );
    let shown = old.certificate();
    assert_eq!(
        access.by_certificate(&shown, None),
        Ok(Judged::Account(ana.clone()))
    );
    assert_eq!(
        access.holds_certificate(&ana.person, &shown.fingerprint()),
        Ok(true)
    );
}

#[test]
fn the_sign_ins_an_earlier_build_gave_out_stand_as_long_as_they_did() {
    let old = Old::new("old-sessions");
    let made = old.made();
    let access = Arc::new(Access::open(old.open(), None).expect("people"));
    let ana = access
        .by_password("ana", PHRASE)
        .expect("read")
        .expect("ana");
    let fingerprint = old.certificate().fingerprint();
    // A server started at `now`: it knows of each session what the catalog says and nothing of a visit since.
    let started = |now: i64| {
        let ins = SignIns::new(Arc::clone(&access));
        ins.set_lasting(Lasting {
            most: None,
            idle: Some(Duration::from_secs(u64::try_from(IDLE).expect("seconds"))),
        });
        ins.set_clock(Arc::new(move || now));
        ins
    };
    let signed = |ins: &SignIns, token: &str| {
        let (standing, note) = ins.check(token).expect("read")?;
        ins.sign_in(&standing, note.as_ref())
    };

    // A minute before thirty days without a visit, each sign-in of thirty days still stands, and the visit gives it
    // thirty more.
    for (name, proof) in [
        ("program", Proof::Password),
        ("page", Proof::Password),
        ("certificate", Proof::Certificate(fingerprint)),
    ] {
        let ins = started(made + IDLE - 60);
        let sign_in = signed(&ins, old.text(name)).unwrap_or_else(|| panic!("{name} stands"));
        assert_eq!(sign_in.person, ana.person, "{name}");
        assert_eq!(sign_in.proof, proof, "{name}");
        assert_eq!(
            sign_in.left,
            Duration::from_secs(u64::try_from(IDLE).expect("seconds")),
            "{name}"
        );
        assert_eq!(
            ins.who(&sign_in.person).expect("read"),
            Some(ana.clone()),
            "{name}"
        );
        let id = sign_in.session.expect("a session");
        assert!(ins.standing(&id).expect("read").is_some(), "{name}");
        // And thirty days after it was made with no visit, it has ended.
        let ins = started(made + IDLE + 1);
        assert!(signed(&ins, old.text(name)).is_none(), "{name} has ended");
    }

    // The one made with a fixed end of twelve hours keeps that end, whatever is set now.
    let ins = started(made + DAY / 2 - 60);
    let sign_in = signed(&ins, old.text("fixed")).expect("the fixed one stands");
    assert_eq!(sign_in.left, Duration::from_secs(60));
    let ins = started(made + DAY / 2 + 1);
    assert!(signed(&ins, old.text("fixed")).is_none());

    let tickets = Tickets::default();
    tickets.set_clock(Arc::new(move || made + DAY));
    let ticket = tickets
        .check(&old.open(), old.text("ticket"), "item:1")
        .expect("the ticket");
    assert_eq!(ticket.person, ana.person);
    let ins = started(made + DAY);
    let session = signed(&ins, old.text("program")).expect("stands").session;
    assert_eq!(ticket.session, session);
}

#[test]
fn a_key_and_a_cookie_an_earlier_build_gave_out_are_taken_by_the_api() {
    let old = Old::new("old-requests");
    let made = old.made();
    let lab = support::Lab::over(
        "old-requests-node",
        Access::open(old.open(), None).expect("people"),
    );
    lab.node.sign_ins.set_lasting(Lasting {
        most: None,
        idle: Some(Duration::from_secs(u64::try_from(IDLE).expect("seconds"))),
    });
    lab.node.set_clock(Arc::new(move || made + DAY));

    let answer = lab.get_as("/api/v1/account", Some(old.text("bearer")), &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json()["name"], "robot");
    for name in ["program", "page"] {
        let answer = lab.get_as("/api/v1/account", Some(old.text(name)), &[]);
        assert_eq!(answer.status, 200, "{name}: {}", answer.text());
        assert_eq!(answer.json()["name"], "ana", "{name}");
    }
    let cookie = format!("__Host-areyto={}", old.text("page"));
    let answer = lab.get_as("/api/v1/account", None, &[("Cookie", &cookie)]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json()["name"], "ana");
    // What is left of the thirty days, a day after it was made, or all of them once the visits above are noted.
    let left = answer.json()["seconds"].as_i64().expect("seconds");
    assert!((IDLE - DAY..=IDLE).contains(&left), "{left}");
}
