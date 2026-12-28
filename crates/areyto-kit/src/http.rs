//! How areyto's requests leave this machine: servers checked by the system's trust, through the proxy the system or the
//! environment names, for a `ureq` agent of the caller's settings.
//!
//! Every request asks again which way it goes: a loopback address always straight, any other as the proxy variables say,
//! else the system. A proxy is asked for a tunnel (`CONNECT`) for `http` and `https` alike, so no header of a request is
//! ever in what the proxy is asked. Inside the tunnel `https` is encrypted to the server; plain `http` is not, and a
//! proxy can read it as anyone on its way can.

use std::io;

use coqui_syshttp::Resolver;
use coqui_syshttp::tls::{ClientCertificates, Tls, Trust};
use coqui_syshttp::ureq::AgentBuilder;
use ureq::config::Config;

/// An agent with `config`'s limits and redirects that trusts the authorities the system trusts and goes through the
/// system's proxy. The proxy and TLS settings of `config` are not used.
///
/// # Errors
///
/// When the client cannot be made. A system with no authority still makes one, for plain `http`: an `https` request
/// then fails, naming the system's certificate store. There is no other trust to fall back to.
pub fn agent(config: Config) -> io::Result<ureq::Agent> {
    agent_with(config, Trust::System, Resolver::system())
}

/// [`agent`], with `trust` in place of the system's and `resolver` saying which way each request goes.
///
/// No client certificate is ever sent: the system's keystore belongs to the person at the machine, not to areyto.
///
/// # Errors
///
/// When `trust` cannot be read, or is one given here that holds no authority.
pub fn agent_with(config: Config, trust: Trust, resolver: Resolver) -> io::Result<ureq::Agent> {
    let failed = |why: &dyn core::fmt::Display| {
        io::Error::other(format!("the certificates to trust cannot be used: {why}"))
    };
    let tls = Tls::builder()
        .trust(trust)
        .client_certificates(ClientCertificates::None)
        .build()
        .map_err(|e| failed(&e))?;
    AgentBuilder::new()
        .config(config)
        .tls(tls)
        .resolver(resolver)
        .build()
        .map_err(|e| failed(&e))
}

/// Why a request failed, in plain words: never a header, nor the address, whose query may hold a ticket.
#[cfg(any(feature = "fetch", feature = "web"))]
pub(crate) fn plain(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Io(io) if io.get_ref().is_some_and(|e| e.is::<rustls::Error>()) => {
            format!("TLS: {io}")
        }
        ureq::Error::Io(io) => io.to_string(),
        ureq::Error::Tls(text) => format!("TLS: {text}"),
        ureq::Error::BadUri(_) => "not a full http:// or https:// address".to_string(),
        other => other.to_string(),
    }
}
