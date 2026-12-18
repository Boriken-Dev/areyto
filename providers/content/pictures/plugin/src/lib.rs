//! `areyto-content-pictures` as a library areyto loads: the Guatiao entry point for its two
//! providers, the content type and its embedded metadata, and nothing else.

areyto_api::guatiao::providers!(
    areyto_content_pictures::Pictures,
    areyto_content_pictures::Exif
);
