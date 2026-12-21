//! TLS on the server's own listener: the certificate chain and key `[server] tls` names, under coqui-peer-tls's
//! default policy (TLS 1.2 and 1.3, no resumption).
//!
//! The listener asks for no client certificate: a certificate sign-in is the one a trusted proxy forwards
//! ([`crate::caller`]).

extern crate alloc;

use alloc::sync::Arc;
use core::net::SocketAddr;
use core::time::Duration;
use std::path::Path;

use axum::serve::Listener;
use coqui_peer_tls::{Alpn, ClientAuth, Identity, ServerBuilder};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::server::TlsStream;

/// How long a client may take over its handshake.
pub const HANDSHAKE: Duration = Duration::from_secs(10);
/// The most handshakes in progress at once; past it a new connection waits to be accepted.
pub const HANDSHAKES: usize = 512;

/// What a listener presents: a certificate chain and its key, read and checked.
#[derive(Debug, Clone)]
pub struct Tls {
    config: Arc<ServerConfig>,
}

impl Tls {
    /// Reads the PEM chain in `certificate` (the server's certificate, then its intermediates) and the PEM private
    /// key in `key`.
    ///
    /// # Errors
    ///
    /// Why, naming the file: one that cannot be read, a key others than its owner can open (Unix), or a key that is
    /// not the first certificate's. Never a file's contents.
    pub fn read(certificate: &Path, key: &Path) -> Result<Tls, String> {
        let refused = |why: String| format!("{}: {why}", certificate.display());
        let chain = std::fs::read_to_string(certificate).map_err(|e| refused(e.to_string()))?;
        let secret = read_private(key)?;
        let identity = Identity::from_pem_chain(&format!("{chain}\n{secret}")).map_err(|_| {
            refused(format!(
                "not a PEM certificate chain whose first certificate's key is {}",
                key.display()
            ))
        })?;
        let http = "http/1.1"
            .parse::<Alpn>()
            .map_err(|e| refused(e.to_string()))?;
        let built = ServerBuilder::new()
            .identity(&identity)
            .client_auth(ClientAuth::None)
            .alpn(vec![http])
            .build()
            .map_err(|e| refused(e.to_string()))?;
        Ok(Tls {
            config: Arc::new(built.config),
        })
    }
}

/// The text of a file holding a secret, refused on Unix when its group or others may open it. Windows has no such
/// mode bits: there the folder's permissions are the operator's to set.
///
/// # Errors
///
/// Why, naming the file, never its contents.
pub fn read_private(path: &Path) -> Result<String, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "{}: others than its owner can open it (mode {:03o}); make it 600",
                path.display(),
                mode & 0o777
            ));
        }
    }
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A TCP listener whose connections are answered once their TLS handshake is done. Handshakes run beside each other,
/// so a client that stalls holds up nobody else.
#[derive(Debug)]
pub(crate) struct TlsListener {
    addr: SocketAddr,
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    accepting: tokio::task::JoinHandle<()>,
}

impl TlsListener {
    /// Accepts on `tcp` from now on; called inside a runtime.
    pub(crate) fn new(mut tcp: TcpListener, tls: &Tls) -> std::io::Result<TlsListener> {
        let addr = tcp.local_addr()?;
        let acceptor = TlsAcceptor::from(Arc::clone(&tls.config));
        let places = Arc::new(Semaphore::new(HANDSHAKES));
        let (done, ready) = mpsc::channel(1);
        let accepting = tokio::spawn(async move {
            while let Ok(place) = Arc::clone(&places).acquire_owned().await {
                let (stream, from) = Listener::accept(&mut tcp).await;
                let _ = stream.set_nodelay(true);
                let (acceptor, done) = (acceptor.clone(), done.clone());
                tokio::spawn(async move {
                    let shaken = tokio::time::timeout(HANDSHAKE, acceptor.accept(stream)).await;
                    drop(place);
                    // A client that fails its handshake is dropped without a log line anyone could fill the log with.
                    if let Ok(Ok(stream)) = shaken {
                        let _ = done.send((stream, from)).await;
                    }
                });
            }
        });
        Ok(TlsListener {
            addr,
            ready,
            accepting,
        })
    }
}

impl Drop for TlsListener {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(ready) => ready,
            // The accepting task ends only with the runtime.
            None => core::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}
