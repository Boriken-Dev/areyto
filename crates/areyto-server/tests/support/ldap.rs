//! A directory stand-in on a loopback socket: just enough LDAP to answer a bind and a search over the people it
//! holds, counting the binds made as each. No test asks a real directory.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::thread;

extern crate alloc;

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

const BIND: u8 = 0x60;
const SEARCH_REQUEST: u8 = 0x63;
const UNBIND: u8 = 0x42;
const INVALID_CREDENTIALS: u8 = 49;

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
}

#[derive(Default)]
struct Shared {
    people: Mutex<Vec<Entry>>,
    /// The name bound as, for every bind.
    binds: Mutex<Vec<String>>,
    open: Mutex<Vec<TcpStream>>,
    stop: AtomicBool,
}

/// The stand-in; dropped, it closes every connection and stops listening.
pub struct Directory {
    port: u16,
    shared: Arc<Shared>,
    accepting: Option<thread::JoinHandle<()>>,
}

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Directory {
    pub fn start(people: &[Entry]) -> Directory {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("its address").port();
        let shared = Arc::new(Shared::default());
        *held(&shared.people) = people.to_vec();
        let serving = Arc::clone(&shared);
        let accepting = thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if serving.stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok(clone) = stream.try_clone() {
                    held(&serving.open).push(clone);
                }
                let shared = Arc::clone(&serving);
                thread::spawn(move || serve(&shared, stream));
            }
        });
        Directory {
            port,
            shared,
            accepting: Some(accepting),
        }
    }

    pub fn url(&self) -> String {
        format!("ldap://127.0.0.1:{}", self.port)
    }

    pub fn set_people(&self, people: &[Entry]) {
        *held(&self.shared.people) = people.to_vec();
    }

    /// How many binds were made as `dn`: what a real directory counts toward a lockout.
    pub fn binds_as(&self, dn: &str) -> usize {
        held(&self.shared.binds).iter().filter(|b| *b == dn).count()
    }

    /// The binds made as anyone but the search account.
    pub fn people_bound(&self) -> usize {
        held(&self.shared.binds)
            .iter()
            .filter(|b| *b != SEARCH.0)
            .count()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // Wakes the accepting thread, which then sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        for stream in held(&self.shared.open).drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn serve(shared: &Shared, mut stream: TcpStream) {
    while let Some((id, operation, content)) = request(&mut stream) {
        let answered = match operation {
            BIND => {
                let (dn, password) = credentials(&content);
                let right = (dn.as_str(), password.as_str()) == SEARCH
                    || held(&shared.people)
                        .iter()
                        .any(|p| p.dn() == dn && p.password == password);
                held(&shared.binds).push(dn);
                let code = if right { 0 } else { INVALID_CREDENTIALS };
                result(&id, 0x61, code)
            }
            SEARCH_REQUEST => {
                let asked = String::from_utf8_lossy(&content).into_owned();
                let mut out = Vec::new();
                for person in held(&shared.people).iter() {
                    if asked.contains(person.name) {
                        out.extend(entry(&id, person));
                    }
                }
                out.extend(result(&id, 0x65, 0));
                out
            }
            UNBIND => return,
            _ => continue,
        };
        if stream.write_all(&answered).is_err() {
            return;
        }
    }
}

/// One BER element.
fn element(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = u16::try_from(content.len()).expect("a short message");
    if length < 0x80 {
        out.push(length.to_be_bytes()[1]);
    } else {
        out.push(0x82);
        out.extend(length.to_be_bytes());
    }
    out.extend(content);
    out
}

fn message(id: &[u8], operation: u8, content: &[u8]) -> Vec<u8> {
    let mut body = element(0x02, id);
    body.extend(element(operation, content));
    element(0x30, &body)
}

fn result(id: &[u8], operation: u8, code: u8) -> Vec<u8> {
    message(id, operation, &[0x0a, 0x01, code, 0x04, 0x00, 0x04, 0x00])
}

fn entry(id: &[u8], person: &Entry) -> Vec<u8> {
    let attribute = |name: &str, value: &str| {
        let mut out = element(0x04, name.as_bytes());
        out.extend(element(0x31, &element(0x04, value.as_bytes())));
        element(0x30, &out)
    };
    let mut attributes = attribute("sAMAccountName", person.name);
    attributes.extend(attribute(
        "memberOf",
        &format!("cn={},ou=groups,{BASE}", person.group),
    ));
    let mut content = element(0x04, person.dn().as_bytes());
    content.extend(element(0x30, &attributes));
    message(id, 0x64, &content)
}

/// The next element's tag and content.
fn read(stream: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut head = [0_u8; 2];
    stream.read_exact(&mut head).ok()?;
    let length = if head[1] < 0x80 {
        usize::from(head[1])
    } else {
        let mut long = vec![0_u8; usize::from(head[1] & 0x7f)];
        stream.read_exact(&mut long).ok()?;
        long.iter().fold(0, |all, b| all << 8 | usize::from(*b))
    };
    let mut content = vec![0_u8; length];
    stream.read_exact(&mut content).ok()?;
    Some((head[0], content))
}

/// The element at the start of `bytes`: its tag, its content and what follows it.
fn split(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = bytes.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let (long, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
        let length = long.iter().fold(0, |all, b| all << 8 | usize::from(*b));
        (length, rest)
    };
    let (content, rest) = rest.split_at_checked(length)?;
    Some((tag, content, rest))
}

/// A request's id, operation and content.
fn request(stream: &mut TcpStream) -> Option<(Vec<u8>, u8, Vec<u8>)> {
    let (_, body) = read(stream)?;
    let (_, id, rest) = split(&body)?;
    let (operation, content, _) = split(rest)?;
    Some((id.to_vec(), operation, content.to_vec()))
}

/// A simple bind's name and password.
fn credentials(content: &[u8]) -> (String, String) {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let read = || {
        let (_, _, rest) = split(content)?;
        let (_, dn, rest) = split(rest)?;
        let (_, password, _) = split(rest)?;
        Some((text(dn), text(password)))
    };
    read().unwrap_or_default()
}
