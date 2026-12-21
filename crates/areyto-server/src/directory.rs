//! The LDAP directory `[access.ldap]` names, as coqui-access's LDAP accounts: it finds a person under the search base
//! with the search account, then binds as them with the password they gave.

use std::path::PathBuf;

use areyto_api::guatiao::schema::SchemaRef;
use areyto_api::guatiao::{FromValue as _, Map, Schema, Value};
use coqui_access_ldap::{LdapAccounts, LdapAccountsConfig};
use guatiao_builder::Described;

/// The key naming the file that holds the search account's password, which `areyto.cfg` never holds itself.
pub const PASSWORD_FILE: &str = "bind_password_file";

/// The provider's keys that name files, taken from the configuration file's folder.
const FILES: [&str; 3] = ["ca_file", "client_cert", "client_key"];

/// The accounts of the directory `settings` describe: coqui-access-ldap's settings (`LdapAccountsConfig`), every key
/// it documents, except that the search account's password is read from the file [`PASSWORD_FILE`] names (only its
/// owner may open it; trimmed) and is refused inline. `resolve` makes a file name a path, as the configuration's
/// other files are. Nothing is asked of the directory yet.
///
/// # Errors
///
/// Why the settings are refused (an unknown key, a URL that would carry passwords in clear text, a filter that is not
/// one, a file that cannot be read), never the password.
pub fn open(settings: &Map, resolve: impl Fn(&str) -> PathBuf) -> Result<LdapAccounts, String> {
    if settings.contains_key("bind_password") {
        return Err(format!(
            "`bind_password` is never written here: name a file holding it as `{PASSWORD_FILE}`"
        ));
    }
    // The provider drops a key it does not know; its schema is sealed, so it names every key it takes.
    let schema = <Described<LdapAccountsConfig> as Schema>::schema().map_err(|e| e.to_string())?;
    let known: Vec<&str> = SchemaRef::new(&schema)
        .map(|schema| schema.fields().map(|field| field.key()).collect())
        .unwrap_or_default();
    if let Some(key) = settings
        .keys()
        .find(|key| *key != PASSWORD_FILE && !known.contains(key))
    {
        return Err(format!("`{key}` is not a setting of the directory"));
    }
    let mut settings = settings.clone();
    let text = |key: &str, value: &Value| {
        String::from_value(value).map_err(|_| format!("`{key}` is a file name"))
    };
    for key in FILES {
        if let Some(value) = settings.get(key) {
            let path = resolve(&text(key, value)?).display().to_string();
            settings.set(key, Value::from(path));
        }
    }
    if let Some(value) = settings.remove(PASSWORD_FILE) {
        let password = crate::tls::read_private(&resolve(&text(PASSWORD_FILE, &value)?))?;
        settings.set("bind_password", Value::from(password.trim()));
    }
    let config = Described::<LdapAccountsConfig>::from_value(&Value::from(settings))
        .map_err(|e| e.to_string())?
        .0;
    LdapAccounts::new(config)
}
