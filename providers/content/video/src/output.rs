//! The item's outputs: the film in pieces, its subtitles a stretch at a time, and a picture of it or of a chapter.

use areyto_api::ByteStream;
use areyto_api::cibucan::{Signal, outlet::Listing};
use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{
    Lent, Making, Offers, Output, OutputAsk, OutputInfo, OutputItem, Wanted,
};
use areyto_content_streams::{Settings, cues, stills};

/// The stream output of the Video provider.
#[derive(Debug, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "areyto_output_video", name = "Video in pieces", config = Settings)]
pub struct StreamOutput(Settings);

impl TryFrom<Settings> for StreamOutput {
    type Error = ProviderError;

    fn try_from(settings: Settings) -> Result<Self, Self::Error> {
        Ok(Self(settings.in_order()?))
    }
}

impl Output for StreamOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(areyto_content_streams::describe(
            "areyto_output_video",
            "Video in pieces",
            "video/*",
        ))
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        areyto_content_streams::offers(super::ID, &self.0, item, ask, lent)
    }

    fn listing(
        &self,
        item: OutputItem,
        key: String,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        areyto_content_streams::listing(super::ID, &self.0, item, &key, lent)
    }

    fn make(
        &self,
        item: OutputItem,
        key: String,
        rendition: String,
        first: u64,
        lent: Object<dyn Lent>,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        areyto_content_streams::make(
            super::ID,
            &self.0,
            item,
            (&key, &rendition, first),
            lent,
            wake,
        )
    }
}

/// The subtitle tracks of the Video provider's films.
#[derive(Debug, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "areyto_output_video_cues", name = "Video subtitles")]
pub struct CueOutput;

impl Output for CueOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(cues::describe(
            "areyto_output_video_cues",
            "Video subtitles",
            "video/*",
        ))
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        cues::offers(super::ID, item, ask, lent)
    }

    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        cues::open(super::ID, item, wanted, lent)
    }
}

/// A picture of the Video provider's films, or of a stretch of one.
#[derive(Debug, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "areyto_output_video_stills", name = "Video stills")]
pub struct StillOutput;

impl Output for StillOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(stills::describe(
            "areyto_output_video_stills",
            "Video stills",
            "video/*",
        ))
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        stills::offers(super::ID, item, ask, lent)
    }

    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        stills::open(super::ID, item, wanted, lent)
    }
}
