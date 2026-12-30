//! A certificate pinned before pins named their owner signs its own account in, and nobody else.

use std::path::PathBuf;

use areyto_core::{DbStore, Settings};
use areyto_server::access::{Access, Judged};
use areyto_server::caller::Presented;
use coqui_db::Location;
use coqui_db::testing::TestSchema;
use coqui_peer_tls::{CertificateFields, Identity};

/// A catalog for one test: a file, or a schema of the test PostgreSQL.
struct Catalog {
    file: PathBuf,
    schema: Option<TestSchema>,
}

impl Catalog {
    fn new(name: &str) -> Catalog {
        let file = std::env::temp_dir().join(format!(
            "areyto-unowned-pins-{}-{name}.db",
            std::process::id()
        ));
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
