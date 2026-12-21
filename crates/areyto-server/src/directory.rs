//! The LDAP directory `[access.ldap]` names, as coqui-access's LDAP accounts: it finds a person under the search base
//! with the search account, then binds as them with the password they gave.

use areyto_api::guatiao::{FromValue as _, Map, Value};
use coqui_access_ldap::{LdapAccounts, LdapAccountsConfig};
use guatiao_builder::Described;

use crate::config::Ldap;

/// The accounts of the directory `settings` describe; `ca_file` and the search account's `password` as the
/// configuration resolved and read them. Nothing is asked of the directory yet.
///
/// # Errors
///
/// Why the settings are refused (a URL that would carry passwords in clear text, a filter that is not one, a CA file
/// that cannot be read), never the password.
pub fn open(
    settings: &Ldap,
    ca_file: Option<String>,
    password: Option<String>,
) -> Result<LdapAccounts, String> {
    if settings.bind.is_some() != password.is_some() {
        return Err("`bind` and `bind_password_file` are given together".to_owned());
    }
    let mut map = Map::new();
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            map.set(key, value);
        }
    };
    let text = |value: &Option<String>| value.as_deref().map(Value::from);
    set("url", Some(Value::from(settings.url.as_str())));
    set("base", Some(Value::from(settings.base.as_str())));
    set("start_tls", Some(Value::from(settings.start_tls)));
    set("nested_groups", Some(Value::from(settings.nested_groups)));
    set("ca_file", ca_file.as_deref().map(Value::from));
    set("bind", text(&settings.bind));
    set("bind_password", password.as_deref().map(Value::from));
    set("user_filter", text(&settings.user_filter));
    set("object_filter", text(&settings.object_filter));
    set("name_attribute", text(&settings.name_attribute));
    set("group_attribute", text(&settings.group_attribute));
    set("group_filter", text(&settings.group_filter));
    set("group_base", text(&settings.group_base));
    set(
        "timeout_seconds",
        settings
            .timeout_s
            .map(|seconds| Value::from(i64::from(seconds))),
    );
    let config = Described::<LdapAccountsConfig>::from_value(&Value::from(map))
        .map_err(|e| e.to_string())?
        .0;
    LdapAccounts::new(config)
}
