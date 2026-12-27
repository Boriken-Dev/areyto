//! `areyto-testing-loom` as a library areyto loads: the Guatiao entry point for its content type and its converter,
//! and nothing else.

areyto_api::guatiao::providers!(
    areyto_testing_loom::Loom,
    areyto_testing_loom::Chart,
    areyto_testing_loom::Cloth,
    areyto_testing_loom::WeavingIndex
);
