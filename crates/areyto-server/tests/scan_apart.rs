//! A scan that takes its time does not hold up anyone else: items are listed and a person's state is kept while an
//! enricher the scan started is still at work.

extern crate alloc;

mod support;

use core::time::Duration;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::enricher::{
    EnrichInput, Enricher, EnricherInfo, Enrichment, Job as EnrichJob,
};
use areyto_api::testing::mocks::MockEnricher;
use support::Lab;

/// How long anything here is waited for.
const PATIENCE: Duration = Duration::from_secs(20);

/// Whether the enricher is at work, and whether it may finish.
static GATE: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());

/// An enricher that works until it is let go.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Enricher, crate = ::areyto_api::guatiao, id = "test_slow_words", name = "Slow words")]
struct SlowWords;

impl Enricher for SlowWords {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        MockEnricher.describe()
    }
    fn enrich(
        &self,
        job: EnrichJob,
        input: &mut dyn EnrichInput,
    ) -> Result<Enrichment, ProviderError> {
        let (state, changed) = &GATE;
        let mut at = state.lock().expect("the gate");
        at.0 = true;
        changed.notify_all();
        let (at, _) = changed
            .wait_timeout_while(at, PATIENCE, |(_, go)| !*go)
            .expect("the gate");
        drop(at);
        MockEnricher.enrich(job, input)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-scan-apart-tests",
    version = "0.0.0",
    providers = [SlowWords]
);

#[test]
fn the_catalog_answers_while_a_scan_is_at_work() {
    let lab = Lab::scanning_apart("scan-apart", |host| {
        host.register_local("scan-apart-tests", library)
            .expect("linked");
    });
    lab.library(&[("one.pcap", &support::capture(false))]);
    let (state, changed) = &GATE;
    std::thread::scope(|scope| {
        let scan = scope.spawn(|| lab.scan());
        let at = state.lock().expect("the gate");
        let (at, late) = changed
            .wait_timeout_while(at, PATIENCE, |(working, _)| !*working)
            .expect("the gate");
        drop(at);
        assert!(!late.timed_out(), "the scan never reached the enricher");
        let asked = Instant::now();
        let listed = lab.get("/api/v1/items?q=kind:capture");
        let item = listed.json()["items"][0]["ref"]
            .as_str()
            .expect("the item the scan has kept already")
            .to_string();
        let kept = lab.put(
            &format!("/api/v1/items/{item}/state"),
            &serde_json::json!({ "played": 1, "favourite": true, "hidden": false }),
        );
        let took = asked.elapsed();
        state.lock().expect("the gate").1 = true;
        changed.notify_all();
        assert_eq!((listed.status, kept.status), (200, 200), "{}", kept.text());
        assert!(took < PATIENCE / 2, "it waited for the scan: {took:?}");
        assert_eq!(scan.join().expect("the scan")["jobs"]["failed"], 0);
    });
}
