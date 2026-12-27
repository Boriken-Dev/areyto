//! The item's details as its type lays them out.

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::FromValue;
use areyto_api::kinds::content_type::{Page, PageItem, PageLine, PageSection};
use areyto_core::registry::Providers;

pub(super) fn of(providers: &Providers, values: &[FacetValue], input: PageItem) -> Page {
    let Some(kind) = providers.content_type(&input.item.content_type) else {
        return Page::default();
    };
    let layout = kind
        .info
        .item_kinds
        .iter()
        .find(|k| k.id == input.item.item_kind);
    let mut page = kind.provider.page(input).unwrap_or_default();
    if !page.sections.is_empty() {
        return page;
    }
    let Some(layout) = layout else {
        return page;
    };
    let mut lines = Vec::new();
    for id in &layout.detail {
        let definition = kind.info.facets.iter().find(|facet| facet.id == *id);
        let label = definition.map_or(id.as_str(), |facet| facet.title.as_str());
        let unit = definition.and_then(|facet| facet.unit.as_deref());
        for value in values.iter().filter(|value| value.facet == *id) {
            let mut text = match String::from_value(&value.value) {
                Ok(text) => text,
                Err(_) => match crate::negotiate::Format::Json.render(&value.value) {
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(_) => continue,
                },
            };
            if let Some(unit) = unit {
                text.push(' ');
                text.push_str(unit);
            }
            lines.push(PageLine {
                label: label.to_string(),
                text,
            });
        }
    }
    if !lines.is_empty() {
        page.sections.push(PageSection {
            title: layout.title.clone(),
            lines,
        });
    }
    page
}
