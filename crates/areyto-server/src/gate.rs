//! What stands between a request and the accounts: which proxies' word is taken for who it comes from.

use crate::caller::Proxies;
use crate::config;

/// Who requests come from, as `[access]` says.
#[derive(Debug, Default)]
pub struct Gate {
    proxies: Proxies,
}

impl Gate {
    /// The gate `access` describes.
    ///
    /// # Errors
    ///
    /// Why, naming the key.
    pub fn new(access: &config::Access) -> Result<Gate, String> {
        Ok(Gate {
            proxies: Proxies::new(
                &access.trusted_proxies,
                access.client_address_header.as_deref(),
                access.certificate_header.as_deref(),
            )?,
        })
    }

    /// The proxies whose headers are believed.
    pub fn proxies(&self) -> &Proxies {
        &self.proxies
    }
}
