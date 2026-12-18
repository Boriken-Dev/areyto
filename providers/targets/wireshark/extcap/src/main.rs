//! `areyto-extcap`: Wireshark's extcap program for areyto. Placed in Wireshark's extcap folder, it
//! lists the person's captures as interfaces and, when one is started, writes it into the fifo
//! Wireshark names, paced as recorded.
//!
//! It asks the node at [`URL_ENV`] with the key in [`KEY_ENV`]: Wireshark starts it with its own
//! environment, and passes no options when it lists interfaces.

#![forbid(unsafe_code)]

use core::sync::atomic::AtomicBool;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::process::ExitCode;

use areyto_target_wireshark::{Pace, stream};

/// The node's address, `http://host:port`.
const URL_ENV: &str = "AREYTO_URL";

/// The key areyto-extcap signs in with; never printed.
const KEY_ENV: &str = "AREYTO_KEY";

/// The prefix of every interface this program lists, before the item's id.
const PREFIX: &str = "areyto-";

/// The largest list of captures read: a node answering more is refused.
const MAX_LIST: u64 = 16 * 1024 * 1024;

#[derive(Default)]
struct Args {
    interfaces: bool,
    dlts: bool,
    config: bool,
    capture: bool,
    interface: Option<String>,
    fifo: Option<String>,
    pace: Option<String>,
}

fn args(list: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut list = list.peekable();
    while let Some(arg) = list.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (arg, None),
        };
        let mut value = |name: &str| {
            inline
                .clone()
                .or_else(|| list.next())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match name.as_str() {
            "--extcap-interfaces" => a.interfaces = true,
            "--extcap-dlts" => a.dlts = true,
            "--extcap-config" => a.config = true,
            "--capture" => a.capture = true,
            "--extcap-interface" => a.interface = Some(value("--extcap-interface")?),
            "--fifo" => a.fifo = Some(value("--fifo")?),
            "--pace" => a.pace = Some(value("--pace")?),
            // Taken and not used: the capture is a file, and Wireshark's filter applies after.
            "--extcap-version" | "--extcap-capture-filter" => {
                if inline.is_none() && list.peek().is_some_and(|v| !v.starts_with("--")) {
                    list.next();
                }
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(a)
}

/// Text Wireshark reads between braces: no braces, no line breaks.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '{' | '}' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// `text` as a URL path segment or query value: unreserved characters kept, the rest escaped.
fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

struct Node {
    url: String,
    key: Option<String>,
}

impl Node {
    fn from_env() -> Result<Node, String> {
        let url = std::env::var(URL_ENV)
            .map_err(|_| format!("{URL_ENV} does not name the areyto node to ask"))?;
        let key = std::env::var(KEY_ENV).ok().filter(|k| !k.is_empty());
        Ok(Node {
            url: url.trim_end_matches('/').to_string(),
            key,
        })
    }

    fn get(&self, path: &str) -> Result<impl Read + Send + 'static + use<>, String> {
        areyto_kit::fetch::open(&format!("{}{path}", self.url), self.key.as_deref())
            .map_err(|e| e.to_string())
    }

    /// The person's captures: (ref, title); the title is the item's id when it has none.
    fn captures(&self) -> Result<Vec<(String, String)>, String> {
        let body = self.get(&format!("/api/v1/items?q={}", escape("kind:capture")))?;
        let mut text = Vec::new();
        body.take(MAX_LIST + 1)
            .read_to_end(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_LIST {
            return Err(format!("the list of captures is past {MAX_LIST} bytes"));
        }
        let list: serde_json::Value =
            serde_json::from_slice(&text).map_err(|e| format!("the list of captures: {e}"))?;
        let items = list
            .get("items")
            .and_then(serde_json::Value::as_array)
            .ok_or("the list of captures has no `items`")?;
        Ok(items
            .iter()
            .filter_map(|item| {
                let item_ref = item.get("ref")?.as_str()?.to_string();
                let title = item
                    .get("title")
                    .or_else(|| item.get("id"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&item_ref)
                    .to_string();
                Some((item_ref, title))
            })
            .collect())
    }
}

fn item_of(args: &Args) -> Result<String, String> {
    args.interface
        .as_deref()
        .and_then(|i| i.strip_prefix(PREFIX))
        .filter(|id| !id.is_empty())
        .map(String::from)
        .ok_or_else(|| format!("--extcap-interface must name an interface starting '{PREFIX}'"))
}

fn run(args: &Args, out: &mut impl Write) -> Result<(), String> {
    let say =
        |out: &mut dyn Write, line: String| writeln!(out, "{line}").map_err(|e| e.to_string());
    if args.interfaces {
        say(
            out,
            format!(
                "extcap {{version={}}}{{help=https://github.com/Boriken-Dev/areyto}}",
                env!("CARGO_PKG_VERSION")
            ),
        )?;
        for (id, title) in Node::from_env()?.captures()? {
            say(
                out,
                format!(
                    "interface {{value={PREFIX}{}}}{{display=areyto: {}}}",
                    plain(&id),
                    plain(&title)
                ),
            )?;
        }
        return Ok(());
    }
    if args.dlts {
        item_of(args)?;
        // The fifo carries a capture file, whose own header states its link types.
        return say(
            out,
            "dlt {number=1}{name=EN10MB}{display=Ethernet}".to_string(),
        );
    }
    if args.config {
        item_of(args)?;
        say(out, "arg {number=0}{call=--pace}{display=Timing}{tooltip=Frames as recorded, or as fast as Wireshark reads}{type=selector}".to_string())?;
        say(
            out,
            "value {arg=0}{value=original}{display=As recorded}{default=true}".to_string(),
        )?;
        return say(
            out,
            "value {arg=0}{value=none}{display=At once}{default=false}".to_string(),
        );
    }
    if args.capture {
        let item = item_of(args)?;
        let fifo = args.fifo.as_deref().ok_or("--capture needs --fifo")?;
        let pace =
            Pace::parse(args.pace.as_deref().unwrap_or("original")).map_err(|e| e.to_string())?;
        let body = Node::from_env()?.get(&format!("/api/v1/items/{}/stream", escape(&item)))?;
        let mut pipe = OpenOptions::new()
            .write(true)
            .open(fifo)
            .map_err(|e| format!("{fifo}: {e}"))?;
        stream(body, pace, &mut pipe, &AtomicBool::new(false)).map_err(|e| e.to_string())?;
        return Ok(());
    }
    Err(
        "nothing asked: --extcap-interfaces, --extcap-dlts, --extcap-config or --capture"
            .to_string(),
    )
}

fn main() -> ExitCode {
    let outcome =
        args(std::env::args().skip(1)).and_then(|a| run(&a, &mut std::io::stdout().lock()));
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("areyto-extcap: {why}");
            ExitCode::FAILURE
        }
    }
}
