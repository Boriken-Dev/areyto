//! `areyto-replay`: sends the frames on its standard input onto the one network interface it was
//! started for, paced as asked. The frames come as `areyto_target_replay::wire` writes them.
//!
//! It is the only part of areyto that needs `CAP_NET_RAW` (a file capability, or the service
//! manager's ambient capabilities); the server starts it and never holds the capability itself.

#![forbid(unsafe_code)]

use std::io::{BufReader, Read};
use std::process::ExitCode;
use std::time::Instant;

use areyto_kit::capture::pace::{Pacer, Timing};
use areyto_target_replay::wire;

const USAGE: &str =
    "usage: areyto-replay --interface NAME [--timing original|top|multiplier=N|pps=N]
Sends the frames on standard input onto NAME, and only NAME.";

/// Why it stopped: exit code 2 for a usage error, 1 for anything else.
enum Failure {
    Usage(String),
    Run(String),
}

struct Args {
    interface: String,
    timing: Timing,
}

fn args(mut list: impl Iterator<Item = String>) -> Result<Args, Failure> {
    let mut interface = None;
    let mut timing = Timing::Original;
    while let Some(arg) = list.next() {
        let mut value = |name: &str| {
            list.next()
                .ok_or_else(|| Failure::Usage(format!("{name} needs a value")))
        };
        match arg.as_str() {
            "--interface" => interface = Some(value("--interface")?),
            "--timing" => {
                timing = Timing::parse(&value("--timing")?)
                    .map_err(|e| Failure::Usage(e.to_string()))?;
            }
            "--help" | "-h" => return Err(Failure::Usage(String::new())),
            other => return Err(Failure::Usage(format!("unknown argument '{other}'"))),
        }
    }
    let interface = interface
        .filter(|name| !name.is_empty())
        .ok_or_else(|| Failure::Usage("--interface is required".to_string()))?;
    Ok(Args { interface, timing })
}

#[cfg(target_os = "linux")]
mod link {
    use pnet_datalink::{Channel, Config, DataLinkSender};

    /// A sender on one interface.
    pub struct Link(Box<dyn DataLinkSender>);

    pub fn open(name: &str) -> Result<Link, String> {
        let interface = pnet_datalink::interfaces()
            .into_iter()
            .find(|i| i.name == name)
            .ok_or_else(|| format!("no interface '{name}'"))?;
        match pnet_datalink::channel(&interface, Config::default()) {
            Ok(Channel::Ethernet(tx, _)) => Ok(Link(tx)),
            Ok(_) => Err(format!("'{name}' is not a link this helper sends on")),
            Err(e) => Err(format!("'{name}' could not be opened: {e}")),
        }
    }

    impl Link {
        pub fn send(&mut self, frame: &[u8]) -> Result<(), String> {
            match self.0.send_to(frame, None) {
                Some(Ok(())) => Ok(()),
                Some(Err(e)) => Err(format!("a frame was not sent: {e}")),
                None => Err("the link took no frame".to_string()),
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod link {
    /// No sender: raw frames are sent only on Linux in this build.
    pub struct Link;

    pub fn open(name: &str) -> Result<Link, String> {
        Err(format!(
            "'{name}': areyto-replay sends frames only on Linux"
        ))
    }

    impl Link {
        pub fn send(&mut self, _: &[u8]) -> Result<(), String> {
            Err("areyto-replay sends frames only on Linux".to_string())
        }
    }
}

fn replay(args: &Args, input: impl Read) -> Result<u64, Failure> {
    let mut link = link::open(&args.interface).map_err(Failure::Run)?;
    let mut input = BufReader::new(input);
    let mut pacer = Pacer::new(args.timing);
    let mut data = Vec::new();
    let mut sent = 0_u64;
    while let Some(at) =
        wire::read(&mut input, &mut data).map_err(|e| Failure::Run(format!("frame {sent}: {e}")))?
    {
        let now = Instant::now();
        let due = pacer
            .due(at, now)
            .ok_or_else(|| Failure::Run(format!("frame {sent} is too far off to wait for")))?;
        if let Some(wait) = due.checked_duration_since(now) {
            std::thread::sleep(wait);
        }
        link.send(&data).map_err(Failure::Run)?;
        sent += 1;
    }
    Ok(sent)
}

fn main() -> ExitCode {
    let outcome = args(std::env::args().skip(1)).and_then(|a| replay(&a, std::io::stdin().lock()));
    match outcome {
        Ok(sent) => {
            eprintln!("areyto-replay: sent {sent} frames");
            ExitCode::SUCCESS
        }
        Err(Failure::Usage(why)) => {
            if !why.is_empty() {
                eprintln!("areyto-replay: {why}");
            }
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Run(why)) => {
            eprintln!("areyto-replay: {why}");
            ExitCode::from(1)
        }
    }
}
