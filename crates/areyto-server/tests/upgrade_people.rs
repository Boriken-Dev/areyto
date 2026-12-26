//! A catalog whose people's records were kept before they said whose they are (records version 10: `(kind, key) ->
//! record` and `kind -> revision`, no `account`) opens upgraded with its accounts, keys, pins and grants as they were,
//! and an account removed from it takes all of them with it.

use std::path::PathBuf;

use areyto_core::{DbStore, Settings};
use areyto_server::access::{Access, Judged, Pinned, rights};
use areyto_server::caller::Presented;
use coqui_db::testing::TestSchema;
use coqui_db::{Database, Location};
use coqui_peer_tls::{CertificateFields, Identity};

/// The version of the records a catalog opened by this build is at.
const RECORDS: i64 = 14;

/// A catalog for one test: a file, or a schema of the test PostgreSQL.
struct Catalog {
    file: PathBuf,
    schema: Option<TestSchema>,
}

impl Catalog {
    fn new(name: &str) -> Catalog {
        let file =
            std::env::temp_dir().join(format!("areyto-upgrade-{}-{name}.db", std::process::id()));
        let schema = std::env::var("AREYTO_TEST_POSTGRES_URL")
            .ok()
            .filter(|url| !url.is_empty())
            .map(|url| TestSchema::create(&url).expect("a test schema"));
        let catalog = Catalog { file, schema };
        catalog.remove();
        catalog
    }

    fn location(&self) -> Location {
        match &self.schema {
            Some(schema) => schema.location(),
            None => Location::file(&self.file),
        }
    }

    fn open(&self) -> DbStore {
        DbStore::open(self.location(), Settings::default()).expect("the catalog opens")
    }

    /// The same database through coqui-db alone, with no schema of the store's.
    fn raw(&self) -> Database {
        Database::builder(self.location())
            .open()
            .expect("a database")
    }

    /// The version the catalog's records are at, and whether the people's records say whose they are.
    fn records(&self) -> (i64, bool) {
        let raw = self.raw();
        let number = |sql: &str| -> i64 {
            raw.read_one(sql, &[]).expect("an answer")[0]
                .int(0)
                .expect("a number")
        };
        let version = number("SELECT version FROM coqui_db_schema WHERE name = 'areyto-catalog'");
        let columns = if self.schema.is_some() {
            "SELECT count(*) FROM information_schema.columns WHERE table_schema = current_schema() \
             AND table_name = 'access_records' AND column_name = 'account'"
        } else {
            "SELECT count(*) FROM pragma_table_xinfo('access_records') WHERE name = 'account'"
        };
        (version, number(columns) > 0)
    }

    /// The catalog as version 10 left it: the people's records without `account` (nor its index), and the items
    /// without what version 12 added (their visibility, `veils`), at that version.
    fn back_to_version_10(&self) {
        let raw = self.raw();
        let names = |sql: &str| -> Vec<String> {
            raw.read_one(sql, &[])
                .expect("the names")
                .into_iter()
                .map(|row| row.text(0).expect("a name").to_string())
                .collect()
        };
        let visibility = if self.schema.is_some() {
            names(
                "SELECT column_name FROM information_schema.columns WHERE table_schema = current_schema() \
                 AND table_name = 'items' AND (column_name LIKE 'visibility%' OR column_name = 'out_of_view')",
            )
        } else {
            // SQLite drops no column an index names.
            let indexes = names(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND \
                 ((tbl_name = 'access_records' AND sql LIKE '%account%') OR \
                 (tbl_name = 'items' AND (sql LIKE '%visibility%' OR sql LIKE '%out_of_view%')))",
            );
            for name in indexes {
                raw.write(|tx| tx.batch(&format!("DROP INDEX \"{name}\"")))
                    .expect("dropped");
            }
            names(
                "SELECT name FROM pragma_table_xinfo('items') \
                 WHERE name LIKE 'visibility%' OR name = 'out_of_view'",
            )
        };
        assert!(!visibility.is_empty(), "the items' visibility columns");
        for column in visibility {
            raw.write(|tx| tx.batch(&format!("ALTER TABLE items DROP COLUMN \"{column}\"")))
                .expect("dropped");
        }
        // The jobs as versions 10 to 13 kept them (none here): what a job needs a column per field, no lane, its times
        // whole milliseconds. SQLite drops the lane's index first; PostgreSQL drops it with the column.
        if self.schema.is_none() {
            let lane = names(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'jobs' AND sql LIKE '%lane%'",
            );
            for name in lane {
                raw.write(|tx| tx.batch(&format!("DROP INDEX \"{name}\"")))
                    .expect("dropped");
            }
        }
        let bytes = if self.schema.is_some() {
            "BYTEA"
        } else {
            "BLOB"
        };
        raw.write(|tx| {
            tx.batch(&format!(
                "ALTER TABLE jobs DROP COLUMN lane; \
                 ALTER TABLE jobs DROP COLUMN lease_until_nsec; \
                 ALTER TABLE jobs DROP COLUMN not_before_nsec; \
                 ALTER TABLE jobs ADD COLUMN needs_devices {bytes}; \
                 ALTER TABLE jobs ADD COLUMN needs_source TEXT; \
                 ALTER TABLE jobs ADD COLUMN needs_interface TEXT; \
                 ALTER TABLE jobs ADD COLUMN needs_network TEXT; \
                 ALTER TABLE jobs ADD COLUMN needs_converter TEXT"
            ))
        })
        .expect("the jobs as version 10 left them");
        raw.write(|tx| {
            tx.batch(
                "ALTER TABLE access_records DROP COLUMN account; \
                 DROP TABLE veils; \
                 DELETE FROM coqui_db_revisions WHERE tbl = 'veils'; \
                 UPDATE coqui_db_schema SET version = 10 WHERE name = 'areyto-catalog'",
            )
        })
        .expect("the records as version 10 left them");
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.file.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.remove();
    }
}

fn presented(identity: &Identity) -> Presented {
    let der = identity.certificate_der().to_vec();
    Presented {
        leaf: CertificateFields::parse(&der).expect("a certificate"),
        chain: vec![der],
        verified: false,
    }
}

#[test]
fn a_catalog_made_before_the_account_column_keeps_its_people_and_rights() {
    // The records as this build makes them, whose values are what version 10 kept too; then taken back to version 10.
    let catalog = Catalog::new("old");
    let access = Access::open(catalog.open(), None).expect("people");
    let key = access.add_key("robot", &["staff"]).expect("a key");
    access
        .add_password("ana", "a long phrase", &["staff"])
        .expect("an account");
    let identity = Identity::generate().expect("a certificate");
    let shown = presented(&identity);
    access.pin("ana", &shown.fingerprint()).expect("pinned");
    access
        .grant("account:ana", &[rights::MANAGE])
        .expect("granted");
    let robot = access.by_key(&key).expect("read").expect("the robot");
    access
        .grant(&format!("person:{}", robot.person), &[rights::DOWNLOAD])
        .expect("granted");
    drop(access);
    assert_eq!(catalog.records(), (RECORDS, true));
    catalog.back_to_version_10();
    assert_eq!(catalog.records(), (10, false), "taken back");

    let access = Access::open(catalog.open(), None).expect("upgraded");
    assert_eq!(catalog.records(), (RECORDS, true), "upgraded");
    let robot = access
        .by_key(&key)
        .expect("read")
        .expect("the key signs in");
    assert!(
        access.rights(&robot).contains(&rights::DOWNLOAD.to_owned()),
        "its grant stands"
    );
    let ana = access
        .by_password("ana", "a long phrase")
        .expect("read")
        .expect("the password signs in");
    assert!(access.allows(&ana, rights::MANAGE));
    assert_eq!(
        access.by_certificate(&shown, None),
        Ok(Judged::Account(ana.clone()))
    );
    assert_eq!(
        access.pins(Some("ana")).expect("the pins"),
        [Pinned {
            name: "ana".to_owned(),
            fingerprint: shown.fingerprint(),
        }]
    );
    assert_eq!(access.grants().len(), 3, "the first grant, and both made");

    // Records kept before they said whose they are still go with their account.
    assert!(access.remove("ana").expect("removed"));
    assert!(access.remove("robot").expect("removed"));
    access
        .add_password("ana", "another phrase", &[])
        .expect("made again");
    let again = access
        .by_password("ana", "another phrase")
        .expect("read")
        .expect("signs in");
    assert!(!access.allows(&again, rights::MANAGE));
    assert_eq!(access.pins(None).expect("the pins"), []);
    assert_eq!(access.by_certificate(&shown, None), Ok(Judged::Unpinned));
    assert_eq!(access.grants().len(), 1, "the first grant alone");
}

/// Every certificate pin in the catalog as a build before pins named their owner kept it: no `owner`.
fn unowned_pins(catalog: &Catalog) {
    use coqui_access_kit::table::Table as _;
    let people = catalog.open().into_people();
    let table = people
        .tables()
        .table::<coqui_access_mtls::PeerRecord>("certificate");
    for mut record in table.load().expect("the pins").records {
        assert!(record.owner.is_some(), "this build names the owner");
        record.owner = None;
        table.replace(record).expect("kept");
    }
}

#[test]
fn a_certificate_pinned_before_pins_named_their_owner_signs_its_own_account_in_and_nobody_else() {
    let catalog = Catalog::new("owners");
    let access = Access::open(catalog.open(), None).expect("people");
    access
        .add_password("ana", "a long phrase", &[])
        .expect("ana");
    access
        .add_password("bea", "a long phrase", &[])
        .expect("bea");
    let ana_shown = presented(&Identity::generate().expect("a certificate"));
    let gone_shown = presented(&Identity::generate().expect("a certificate"));
    let bea_shown = presented(&Identity::generate().expect("a certificate"));
    access.pin("ana", &ana_shown.fingerprint()).expect("pinned");
    // A pin of an account since removed, kept under a name another account has now.
    access.add_password("cy", "a long phrase", &[]).expect("cy");
    access.pin("cy", &gone_shown.fingerprint()).expect("pinned");
    let ana = access
        .by_password("ana", "a long phrase")
        .expect("read")
        .expect("ana");
    drop(access);
    unowned_pins(&catalog);
    {
        use coqui_access_kit::table::Table as _;
        let people = catalog.open().into_people();
        let pins = people
            .tables()
            .table::<coqui_access_mtls::PeerRecord>("certificate");
        let mut record = pins.get("cy").expect("read").expect("cy's pin");
        record.id = "0123456789abcdef0123456789abcdef".to_owned();
        pins.replace(record).expect("kept");
    }

    // Two processes starting at once both claim; neither is refused.
    let (one, two) = std::thread::scope(|scope| {
        let one = scope.spawn(|| Access::open(catalog.open(), None).expect("upgraded"));
        let two = scope.spawn(|| Access::open(catalog.open(), None).expect("upgraded"));
        (one.join().expect("one"), two.join().expect("two"))
    });
    for access in [&one, &two] {
        assert_eq!(
            access.by_certificate(&ana_shown, None),
            Ok(Judged::Account(ana.clone())),
            "ana's own certificate lets her in as before"
        );
        assert_eq!(
            access.by_certificate(&gone_shown, None),
            Ok(Judged::Unpinned)
        );
        assert_eq!(
            access.by_certificate(&bea_shown, None),
            Ok(Judged::Unpinned)
        );
        assert!(
            access
                .holds_certificate(&ana.person, &ana_shown.fingerprint())
                .expect("read")
        );
    }
    drop((one, two));

    // Opened again it changes nothing, and a pin made now names its owner and signs in.
    let access = Access::open(catalog.open(), None).expect("again");
    assert_eq!(
        access.by_certificate(&ana_shown, None),
        Ok(Judged::Account(ana.clone()))
    );
    let bea = access
        .by_password("bea", "a long phrase")
        .expect("read")
        .expect("bea");
    access.pin("bea", &bea_shown.fingerprint()).expect("pinned");
    assert_eq!(
        access.by_certificate(&bea_shown, None),
        Ok(Judged::Account(bea.clone()))
    );

    // A pin that names another account its owner opens neither.
    {
        use coqui_access_kit::table::Table as _;
        let people = catalog.open().into_people();
        let pins = people
            .tables()
            .table::<coqui_access_mtls::PeerRecord>("certificate");
        let mut record = pins.get("bea").expect("read").expect("bea's pin");
        record.owner = Some(ana.person.clone());
        pins.replace(record).expect("kept");
    }
    assert_eq!(
        access.by_certificate(&bea_shown, None),
        Ok(Judged::Unpinned)
    );
    assert!(
        !access
            .holds_certificate(&bea.person, &bea_shown.fingerprint())
            .expect("read")
    );
    assert!(
        access
            .unpin("ana", Some(&ana_shown.fingerprint()))
            .expect("unpinned")
    );
    assert_eq!(
        access.by_certificate(&ana_shown, None),
        Ok(Judged::Unpinned)
    );
}
