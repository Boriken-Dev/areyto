//! The contract suite. It calls every slot an engine offers and reports each rule it breaks; it never panics on an
//! engine's answer, so a test can assert which check failed.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::time::Duration;
use std::time::Instant;

use guatiao::Status;
use guatiao::library::ProviderError;

use super::drive;
use crate::formats::Format;
use crate::kinds::{ByteConverter, readiness};
use crate::models::Spec;
use crate::{device_kind, seek};

/// One rule an engine broke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The rule, in words: what a test matches on.
    pub check: String,
    /// What the engine did instead.
    pub detail: String,
}

/// What the suite found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    failures: Vec<Failure>,
}

impl Report {
    /// Whether the engine kept every rule.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// The rules it broke, in the order they were checked.
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }

    /// Whether a rule whose words contain `check` was broken.
    pub fn broke(&self, check: &str) -> bool {
        self.failures
            .iter()
            .any(|failure| failure.check.contains(check))
    }

    /// Panics, listing every broken rule, unless the engine kept them all.
    #[track_caller]
    pub fn assert_ok(&self) {
        if !self.is_ok() {
            let lines: Vec<String> = self
                .failures
                .iter()
                .map(|failure| format!("  {}: {}", failure.check, failure.detail))
                .collect();
            panic!("the engine breaks its contract:\n{}", lines.join("\n"));
        }
    }

    fn fail(&mut self, check: &str, detail: impl Into<String>) {
        self.failures.push(Failure {
            check: check.to_string(),
            detail: detail.into(),
        });
    }

    fn check(&mut self, ok: bool, check: &str, detail: impl FnOnce() -> String) {
        if !ok {
            self.fail(check, detail());
        }
    }
}

/// A conversion the engine under test can make, and an input for it.
#[derive(Debug, Clone)]
pub struct Case {
    /// What to open.
    pub spec: Spec,
    /// What to write in.
    pub input: Vec<u8>,
    /// How long one conversion of `input` may take.
    pub within: Duration,
}

/// The name of a limit nobody holds an output to.
pub const UNKNOWN_LIMIT: &str = "max_coqui_suite_unknown";

/// How much input a streaming session nobody reads may take before it is taken to buffer without bound.
const UNREAD_BOUND: usize = 64 * 1024 * 1024;

/// Runs every check on `engine`, converting `case`.
pub fn converter(engine: &dyn ByteConverter, case: &Case) -> Report {
    let mut report = Report::default();
    let abilities = match engine.abilities() {
        Ok(abilities) => abilities,
        Err(failed) => {
            report.fail("abilities answers", format!("{failed:?}"));
            return report;
        }
    };
    report.check(
        abilities.abilities.is_empty() == abilities.why.is_some(),
        "an engine that can do nothing says why, and only then",
        || {
            format!(
                "{} abilities, why {:?}",
                abilities.abilities.len(),
                abilities.why
            )
        },
    );
    report.check(
        !abilities.engine.is_empty(),
        "abilities name the engine",
        String::new,
    );
    for ability in &abilities.abilities {
        let at = || format!("{} -> {}", ability.from, ability.to);
        report.check(
            Format::parse(&ability.from).is_ok(),
            "an ability takes a format",
            at,
        );
        report.check(
            Format::parse(&ability.to).is_ok(),
            "an ability makes a format",
            at,
        );
        report.check(
            [seek::NONE, seek::BY_INPUT, seek::BY_TIME, seek::BY_UNITS]
                .contains(&ability.seek.as_str()),
            "an ability's seek is one of `seek`",
            || format!("{}: {}", at(), ability.seek),
        );
        let mut ids: Vec<&str> = Vec::new();
        for device in &ability.devices {
            report.check(
                [device_kind::SOFTWARE, device_kind::HARDWARE].contains(&device.kind.as_str()),
                "a device is software or hardware",
                || format!("{}: {}", device.id, device.kind),
            );
            report.check(
                !ids.contains(&device.id.as_str()),
                "an ability names a device once",
                || device.id.clone(),
            );
            ids.push(&device.id);
        }
        report.check(
            ability.limits.iter().all(|name| !name.is_empty()),
            "an ability's limits are names",
            at,
        );
    }
    match engine.notices() {
        Ok(notices) => {
            for notice in notices {
                report.check(
                    !notice.component.is_empty() && !notice.text.is_empty(),
                    "a notice names what it is about and says something",
                    || format!("{notice:?}"),
                );
            }
        }
        Err(failed) => report.fail("notices answers", format!("{failed:?}")),
    }
    if abilities.abilities.is_empty() {
        let refused = engine.open(case.spec.clone()).err();
        report.check(
            refused.is_some(),
            "an engine that can do nothing opens nothing",
            String::new,
        );
        return report;
    }

    // A limit nobody knows is refused, by its name, before anything runs.
    let mut unknown = case.spec.clone();
    unknown.limits.set(UNKNOWN_LIMIT, 1);
    match engine.open(unknown) {
        Ok(_) => report.fail("a limit nobody knows is refused", "it was opened"),
        Err(refused) => report.check(
            refused.status == Status::GUATIAO_ERR_BAD_VALUE
                && refused.message().contains(UNKNOWN_LIMIT),
            "a limit nobody knows is refused as a bad value, by its name",
            || format!("{refused:?}"),
        ),
    }
    // What is not a format is refused, not run.
    let mut garbled = case.spec.clone();
    garbled.from = "not a format".to_string();
    report.check(
        engine.open(garbled).is_err(),
        "an input that is not a format is refused",
        String::new,
    );

    // The case converts, and says what came out.
    match engine.open(case.spec.clone()) {
        Ok(mut session) => {
            match drive(&mut *session, &case.input, case.within) {
                Ok(output) => report.check(
                    !output.is_empty(),
                    "a conversion makes something",
                    String::new,
                ),
                Err(why) => report.fail("a conversion is driven to its end", why),
            }
            match session.info() {
                Ok(info) => {
                    let essence =
                        |text: &str| Format::parse(text).map(|format| format.essence().to_string());
                    report.check(
                        essence(&info.output.format).is_ok_and(|made| {
                            Format::parse(&case.spec.to)
                                .is_ok_and(|asked| asked.covers_essence(&made))
                        }),
                        "a session says it makes what it was asked for",
                        || format!("asked {}, says {}", case.spec.to, info.output.format),
                    );
                }
                Err(failed) => report.fail("info answers", format!("{failed:?}")),
            }
            report.check(session.close().is_ok(), "close answers", String::new);
            let after = session.poll(readiness::READABLE, 0);
            report.check(
                after
                    .as_ref()
                    .is_ok_and(|ready| *ready & readiness::ENDED != 0),
                "a closed session is ended",
                || format!("{after:?}"),
            );
        }
        Err(failed) => report.fail("the case opens", format!("{failed:?}")),
    }

    // A session that is dropped mid-way is let go of without a word.
    if let Ok(mut session) = engine.open(case.spec.clone()) {
        let half = &case.input[..case.input.len() / 2];
        let _ = session.write(half);
        drop(session);
    }

    // A streaming session nobody reads stops taking input: it is bounded by its reader.
    let streaming = crate::ability_for(&abilities.abilities, &case.spec)
        .is_some_and(|ability| ability.streaming);
    if streaming && !case.input.is_empty() {
        match engine.open(case.spec.clone()) {
            Ok(mut session) => {
                let deadline = Instant::now() + case.within;
                let mut taken = 0usize;
                let mut idle = 0;
                while taken < UNREAD_BOUND && Instant::now() < deadline && idle < 20 {
                    let at = taken % case.input.len();
                    match session.write(&case.input[at..]) {
                        Ok(0) => {
                            idle += 1;
                            let _ = session.poll(readiness::WRITABLE, 50);
                        }
                        Ok(took) => {
                            idle = 0;
                            taken += usize::try_from(took).unwrap_or(0);
                        }
                        Err(failed) => {
                            report.fail(
                                "a session nobody reads goes on taking input until it is full",
                                { format!("{failed:?}") },
                            );
                            break;
                        }
                    }
                }
                report.check(
                    idle >= 20,
                    "a streaming session nobody reads stops taking input",
                    || format!("{taken} bytes taken and still taking"),
                );
            }
            Err(failed) => report.fail("the case opens again", format!("{failed:?}")),
        }
    }
    report
}

/// Whether `error` is a refusal by name of the limit `name`, as [`crate::check_limits`] words it.
pub fn refuses_limit(error: &ProviderError, name: &str) -> bool {
    error.status == Status::GUATIAO_ERR_BAD_VALUE && error.message().contains(name)
}
