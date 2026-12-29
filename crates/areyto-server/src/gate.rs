//! What stands between a request and the accounts: which proxies' word is taken for who it comes from, how a person
//! there may sign in, and how often they may try.
//!
//! How often is coqui-access-kit's throttle, asked before any account or directory is; once the node keys it
//! ([`Gate::over`]) it names accounts by digests under a key of the catalog's, counts on a table of the catalog when
//! several processes share it, and knows the devices a person signed in from before, whose tries count apart.
//!
//! The rules are coqui-access's sign-in rules. They are asked before a sign-in, for the methods to offer; after one,
//! for whether it is enough for the person it named; and at each request a sign-in's token makes, so a sign-in good
//! enough inside a network ends when it is used from outside.

extern crate alloc;

use alloc::sync::Arc;
use core::net::IpAddr;
use core::time::Duration;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use coqui_access::{Factor, Person, SignInContext, SignInPolicy as _, methods, purposes};
use coqui_access_kit::table::{Table, unix_now};
use coqui_access_kit::throttle::{Device, Tries};
use coqui_access_kit::{Devices, Throttle, ThrottleLimits};
use coqui_access_signin::{Offered, RuleDef, SignInRules};

use crate::access::Who;
use crate::caller::{self, Proxies};
use crate::config;

/// How long a known device's mark lasts after the sign-in that made it: ninety days.
pub const DEVICE_LASTS: Duration = Duration::from_secs(90 * 24 * 60 * 60);

/// The networks a password signs in from unless `[access] sign_in_rules` say otherwise: 10.0.0.0/8 and this machine.
pub const INSIDE: [&str; 3] = ["10.0.0.0/8", "127.0.0.0/8", "::1"];

/// The sign-in methods there are.
pub const METHODS: [&str; 2] = [methods::PASSWORD, methods::CERTIFICATE];

/// One of `[[access.sign_in_rules]]`. The first rule whose conditions hold decides; when none does, nothing is
/// allowed.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct Rule {
    /// The methods that sign in, each alone: `password`, `certificate`.
    pub allow: Vec<String>,
    /// The client networks or addresses it holds for; everywhere when empty. An address that is not known is in none.
    #[map(default)]
    pub networks: Vec<String>,
    /// Who it holds for: `account:<name>`, `group:<name>` or `person:<id>`; everyone when empty.
    #[map(default)]
    pub subjects: Vec<String>,
    /// What it holds for: `sign_in`, `resume` (each later request) and `enrol` (pinning a certificate of one's own);
    /// `sign_in` and `resume` when absent.
    pub purposes: Option<Vec<String>>,
}

/// Who requests come from and how they may sign in, as `[access]` says.
#[derive(Debug)]
pub struct Gate {
    proxies: Proxies,
    rules: SignInRules,
    limits: ThrottleLimits,
    throttle: Throttle,
    /// Known devices' marks, once [`Gate::over`] gave a key.
    devices: Option<Devices>,
}

impl Default for Gate {
    /// No proxy trusted, the default rules and the default limits, counted in this process under no key.
    fn default() -> Gate {
        Gate {
            proxies: caller::nobody(),
            rules: compile(&default_rules()).unwrap_or_default(),
            limits: ThrottleLimits::DEFAULT,
            throttle: Throttle::new(ThrottleLimits::DEFAULT),
            devices: None,
        }
    }
}

/// Inside [`INSIDE`], a password or a certificate; elsewhere a certificate; and a certificate is pinned with a password
/// inside.
fn default_rules() -> Vec<Rule> {
    let rule = |allow: &[&str], networks: &[&str], purposes: Option<&[&str]>| {
        let owned = |list: &[&str]| list.iter().map(ToString::to_string).collect();
        Rule {
            allow: owned(allow),
            networks: owned(networks),
            subjects: Vec::new(),
            purposes: purposes.map(owned),
        }
    };
    vec![
        rule(&METHODS, &INSIDE, None),
        rule(&[methods::CERTIFICATE], &[], None),
        rule(&[methods::PASSWORD], &INSIDE, Some(&[purposes::ENROL])),
    ]
}

fn compile(rules: &[Rule]) -> Result<SignInRules, String> {
    let mut built = SignInRules::builder();
    for rule in rules {
        if let Some(other) = rule.allow.iter().find(|m| !METHODS.contains(&m.as_str())) {
            return Err(format!(
                "`sign_in_rules`: `{other}` is no method; there are {}",
                METHODS.join(" and ")
            ));
        }
        let mut def = RuleDef::new(rule.allow.iter().map(|method| [method.as_str()]))
            .networks(rule.networks.iter().cloned())
            .subjects(rule.subjects.iter().cloned());
        if let Some(purposes) = &rule.purposes {
            def = def.purposes(purposes.iter().cloned());
        }
        built = built.rule(def);
    }
    built.build().map_err(|e| format!("`sign_in_rules`: {e}"))
}

impl Gate {
    /// The gate `access` describes.
    ///
    /// # Errors
    ///
    /// Why, naming the key.
    pub fn new(access: &config::Access) -> Result<Gate, String> {
        Ok(Gate {
            proxies: caller::proxies(
                &access.trusted_proxies,
                access.client_address_header.as_deref(),
                access.certificate_header.as_deref(),
                access.certificate_verified,
            )?,
            rules: match &access.sign_in_rules {
                Some(rules) => compile(rules)?,
                None => compile(&default_rules())?,
            },
            limits: access.throttle.0,
            throttle: Throttle::new(access.throttle.0),
            devices: None,
        })
    }

    /// The same, counting tries with names digested under `names` (32 bytes or more), on `tries` when several
    /// processes share them, and knowing devices by marks made under `devices`; nothing counted before is kept.
    ///
    /// # Errors
    ///
    /// When a key is too short.
    pub fn over(
        mut self,
        names: &[u8],
        devices: &[u8],
        tries: Option<Arc<dyn Table<Tries>>>,
    ) -> Result<Gate, String> {
        let throttle = match tries {
            Some(tries) => Throttle::new(self.limits).shared(tries),
            None => Throttle::new(self.limits),
        };
        self.throttle = throttle
            .keyed(names)
            .map_err(|e| format!("the throttle's key: {e}"))?;
        self.devices = Some(
            Devices::new(devices, DEVICE_LASTS).map_err(|e| format!("the devices' key: {e}"))?,
        );
        Ok(self)
    }

    /// The device `mark` (from an earlier sign-in) is, for the account `name` at `generation`: `None` when it is no
    /// mark of this node's, is another account's or another generation's, or has expired.
    pub fn known(&self, mark: &str, name: &str, generation: u64) -> Option<Device> {
        self.devices
            .as_ref()?
            .known(mark, name, generation, unix_now())
    }

    /// A new mark of the device a full sign-in as `name` at `generation` came from; `None` before [`Gate::over`].
    pub fn mark(&self, name: &str, generation: u64) -> Option<String> {
        Some(self.devices.as_ref()?.mark(name, generation, unix_now()))
    }

    /// The proxies whose headers are believed.
    pub fn proxies(&self) -> &Proxies {
        &self.proxies
    }

    /// How often a sign-in may be tried. A bearer key is no sign-in and is never counted.
    pub fn throttle(&self) -> &Throttle {
        &self.throttle
    }

    /// Whether there is any way for `method` to be presented: a certificate comes through a trusted proxy alone.
    fn there_is(&self, method: &str) -> bool {
        method != methods::CERTIFICATE || self.proxies.forwards_certificates()
    }

    /// The methods someone at `address` may present for `purpose` (`coqui_access::purposes`), before anyone is named.
    pub fn offers(&self, purpose: &str, address: Option<IpAddr>) -> Vec<String> {
        self.offered(purpose, address).methods
    }

    /// [`Gate::offers`], as a sign-in that begins answers it.
    pub fn offered(&self, purpose: &str, address: Option<IpAddr>) -> Offered {
        let context = SignInContext {
            purpose: purpose.to_owned(),
            address: address.map(|address| address.to_string()),
            ..SignInContext::default()
        };
        // Rules that cannot be asked offer nothing.
        let decision = self.rules.decide(context).unwrap_or_default();
        Offered::first(&decision, |offer| self.there_is(&offer.method))
    }

    /// Whether `method`, having named `who`, is enough for `purpose` from `address`.
    pub fn allows(&self, purpose: &str, method: &str, address: Option<IpAddr>, who: &Who) -> bool {
        let context = SignInContext {
            purpose: purpose.to_owned(),
            done: vec![Factor {
                method: method.to_owned(),
                person: Some(who.person.clone()),
                ..Factor::default()
            }],
            address: address.map(|address| address.to_string()),
            person: Some(Person {
                id: who.person.clone(),
                name: who.name.clone(),
                groups: who.groups.clone(),
                ..Person::default()
            }),
            ..SignInContext::default()
        };
        self.there_is(method)
            && self
                .rules
                .decide(context)
                .is_ok_and(|decision| decision.complete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSIDE: &str = "10.1.2.3";
    const OUTSIDE: &str = "203.0.113.9";

    fn access() -> config::Access {
        config::Access {
            trusted_proxies: vec!["192.0.2.1".to_owned()],
            certificate_header: Some("X-Client-Cert".to_owned()),
            ..config::Access::default()
        }
    }

    fn from(text: &str) -> Option<IpAddr> {
        Some(text.parse().expect("an address"))
    }

    fn who(groups: &[&str]) -> Who {
        Who {
            person: "p-1".to_owned(),
            name: "ana".to_owned(),
            groups: groups.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn by_default_a_password_is_for_inside_and_a_certificate_for_anywhere() {
        let gate = Gate::new(&access()).expect("a gate");
        for inside in [INSIDE, "127.0.0.1", "::1"] {
            assert_eq!(gate.offers(purposes::SIGN_IN, from(inside)), METHODS);
            assert_eq!(gate.offers(purposes::ENROL, from(inside)), ["password"]);
        }
        for outside in [from(OUTSIDE), from("192.168.1.4"), None] {
            assert_eq!(gate.offers(purposes::SIGN_IN, outside), ["certificate"]);
            assert!(gate.offers(purposes::ENROL, outside).is_empty());
            for purpose in [purposes::SIGN_IN, purposes::RESUME, purposes::ENROL] {
                assert!(!gate.allows(purpose, "password", outside, &who(&[])));
            }
            assert!(gate.allows(purposes::RESUME, "certificate", outside, &who(&[])));
        }
        assert!(gate.allows(purposes::RESUME, "password", from(INSIDE), &who(&[])));
        assert!(!gate.allows(purposes::ENROL, "certificate", from(INSIDE), &who(&[])));
    }

    #[test]
    fn no_certificate_is_offered_while_no_proxy_forwards_one() {
        let gate = Gate::default();
        assert_eq!(gate.offers(purposes::SIGN_IN, from(INSIDE)), ["password"]);
        assert!(gate.offers(purposes::SIGN_IN, from(OUTSIDE)).is_empty());
        assert!(!gate.allows(purposes::RESUME, "certificate", from(INSIDE), &who(&[])));
    }

    fn rule(allow: &[&str]) -> Rule {
        Rule {
            allow: allow.iter().map(ToString::to_string).collect(),
            networks: Vec::new(),
            subjects: Vec::new(),
            purposes: None,
        }
    }

    #[test]
    fn a_rule_about_a_group_decides_once_the_person_is_named() {
        let mut access = access();
        access.sign_in_rules = Some(vec![
            Rule {
                subjects: vec!["group:admin".to_owned()],
                ..rule(&["certificate"])
            },
            rule(&["password"]),
        ]);
        let gate = Gate::new(&access).expect("a gate");
        let mut offered = gate.offers(purposes::SIGN_IN, None);
        offered.sort();
        assert_eq!(offered, ["certificate", "password"], "nobody is named yet");
        assert!(gate.allows(purposes::SIGN_IN, "password", None, &who(&[])));
        assert!(!gate.allows(purposes::SIGN_IN, "password", None, &who(&["admin"])));
        assert!(gate.allows(purposes::SIGN_IN, "certificate", None, &who(&["admin"])));
    }

    #[test]
    fn rules_that_say_nothing_sensible_are_refused_by_the_key() {
        for bad in [
            rule(&["passkey"]),
            rule(&[]),
            Rule {
                networks: vec!["the lan".to_owned()],
                ..rule(&["password"])
            },
            Rule {
                purposes: Some(vec!["sign in".to_owned()]),
                ..rule(&["password"])
            },
        ] {
            let mut access = access();
            access.sign_in_rules = Some(vec![bad]);
            let why = Gate::new(&access).expect_err("refused");
            assert!(why.contains("sign_in_rules"), "{why}");
        }
        let mut access = access();
        access.sign_in_rules = Some(Vec::new());
        let gate = Gate::new(&access).expect("no rule");
        assert!(gate.offers(purposes::SIGN_IN, from(INSIDE)).is_empty());
    }
}
