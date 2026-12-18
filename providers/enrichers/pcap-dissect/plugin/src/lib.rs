//! `areyto-enricher-pcap-dissect` as a library areyto loads: the Guatiao entry point for its
//! enricher, and nothing else.

areyto_api::guatiao::providers!(areyto_enricher_pcap_dissect::Dissect);
