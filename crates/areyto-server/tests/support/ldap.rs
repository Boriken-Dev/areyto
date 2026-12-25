//! A directory for the tests: coqui-access's stand-in on a loopback socket, holding the search account and the people
//! given. No test asks a real directory.

use coqui_access_ldap::test_support::{Entry as Held, LdapStandIn};
use core::sync::atomic::{AtomicUsize, Ordering};

/// What every distinguished name ends in.
pub const BASE: &str = "dc=example,dc=test";
/// The search account and its password.
pub const SEARCH: (&str, &str) = ("cn=search,dc=example,dc=test", "search-secret");

/// `[access.ldap]` for the directory at `url`, searched as [`SEARCH`] with the password in `search.password`.
pub fn settings(url: &str) -> areyto_api::guatiao::Map {
    let mut settings = areyto_api::guatiao::Map::new();
    settings.set("url", url);
    settings.set("base", BASE);
    settings.set("bind", SEARCH.0);
    settings.set("bind_password_file", "search.password");
    settings.set("timeout_seconds", 5_i64);
    settings
}

/// The directory at `url` as [`settings`] name it, its search password read from a file only its owner opens.
pub fn accounts(url: &str) -> coqui_access_ldap::LdapAccounts {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = super::Folder::new(&format!("ldap-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let secret = folder.file("search.password", SEARCH.1.as_bytes());
    super::mode(&secret, 0o600);
    areyto_server::directory::open(&settings(url), |file| folder.0.join(file)).expect("a directory")
}

/// Someone in the directory.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: &'static str,
    pub password: &'static str,
    pub group: &'static str,
}

impl Entry {
    pub fn dn(&self) -> String {
        format!("cn={},{BASE}", self.name)
    }

    fn held(&self) -> Held {
        Held {
            dn: self.dn(),
            password: self.password.to_owned(),
            binary: Vec::new(),
            operational: Vec::new(),
            // A person as a domain's directory holds one: what a lookup by id reads (`object_filter`'s default).
            attributes: vec![
                ("objectCategory".to_owned(), vec!["person".to_owned()]),
                ("objectClass".to_owned(), vec!["user".to_owned()]),
                ("sAMAccountName".to_owned(), vec![self.name.to_owned()]),
                (
                    "memberOf".to_owned(),
                    vec![format!("cn={},ou=groups,{BASE}", self.group)],
                ),
            ],
        }
    }
}

/// The stand-in; dropped, it closes every connection and stops listening.
pub struct Directory(LdapStandIn);

/// The search account and `people`, as the stand-in holds them.
fn held(people: &[Entry]) -> Vec<Held> {
    let search = Held {
        dn: SEARCH.0.to_owned(),
        password: SEARCH.1.to_owned(),
        attributes: Vec::new(),
        binary: Vec::new(),
        operational: Vec::new(),
    };
    core::iter::once(search)
        .chain(people.iter().map(Entry::held))
        .collect()
}

impl Directory {
    pub fn start(people: &[Entry]) -> Directory {
        Directory(LdapStandIn::with_people(held(people)))
    }

    pub fn url(&self) -> String {
        self.0.url()
    }

    pub fn set_people(&self, people: &[Entry]) {
        self.0.set_people(held(people));
    }

    /// How many binds were made as `dn`: what a real directory counts toward a lockout.
    pub fn binds_as(&self, dn: &str) -> usize {
        self.0.binds_as(dn)
    }

    /// The binds made as anyone but the search account.
    pub fn people_bound(&self) -> usize {
        self.0
            .bind_dns()
            .iter()
            .filter(|dn| !dn.eq_ignore_ascii_case(SEARCH.0))
            .count()
    }
}
