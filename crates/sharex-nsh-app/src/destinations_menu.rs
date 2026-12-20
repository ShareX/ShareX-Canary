//! Canary's flat Destinations menu, built from configured instances and URL services.

use sharex_core::{
    destinations::{DestinationList, URL_SHARING_SERVICES, URL_SHORTENERS},
    destinations_menu::DestinationSectionKind,
};
use sharex_l10n::{Key, main as m, tr};
use sharex_uploaders::{
    CustomUploaderDestinationType, FileTypeRef, PremadeFileType, UploadersConfig,
    routes::FileTypeRouteTable,
};

use crate::{destination_settings::configured_shorteners, store::AppStore};

pub(crate) struct DestinationItem {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) selected: bool,
}

pub(crate) struct DestinationSection {
    pub(crate) kind: DestinationSectionKind,
    pub(crate) header: String,
    pub(crate) items: Vec<DestinationItem>,
}

pub(crate) fn route_file_type(kind: DestinationSectionKind) -> Option<FileTypeRef> {
    use DestinationSectionKind::*;
    Some(FileTypeRef::Premade(match kind {
        Image => PremadeFileType::Images,
        Text => PremadeFileType::Text,
        File => PremadeFileType::OtherFiles,
        UrlShortener | UrlSharing => return None,
    }))
}

fn route_section(
    table: &FileTypeRouteTable,
    kind: DestinationSectionKind,
    file_type: FileTypeRef,
    header: Key,
) -> DestinationSection {
    let other = FileTypeRef::Premade(PremadeFileType::OtherFiles);
    let explicit = table
        .routes
        .iter()
        .find(|route| route.file_type == file_type);
    let active = explicit.or_else(|| table.routes.iter().find(|route| route.file_type == other));
    let items = table
        .compatible_instances_for(&file_type)
        .into_iter()
        .map(|instance| DestinationItem {
            label: instance.name.clone(),
            value: instance.id.clone(),
            selected: active.is_some_and(|route| route.instance_id == instance.id),
        })
        .collect();
    section(kind, header, items)
}

fn section(
    kind: DestinationSectionKind,
    header: Key,
    items: Vec<DestinationItem>,
) -> DestinationSection {
    let active = items.iter().find(|item| item.selected).map_or_else(
        || tr(m::HotkeySettingsWindow_NotConfigured),
        |item| item.label.as_str(),
    );
    DestinationSection {
        kind,
        header: tr(header).replace("{0}", active),
        items,
    }
}

fn url_items(
    list: &DestinationList,
    selected: &str,
    configured: impl Fn(&str) -> bool,
) -> Vec<DestinationItem> {
    list.names()
        .filter(|name| configured(name))
        .map(|name| DestinationItem {
            label: list.describe(name).into(),
            value: name.into(),
            selected: name == selected,
        })
        .collect()
}

pub(crate) fn destinations_menu_model(
    table: &FileTypeRouteTable,
    uploaders: &UploadersConfig,
    shortener: &str,
    sharing: &str,
) -> Vec<DestinationSection> {
    use DestinationSectionKind::*;
    let configured = configured_shorteners(uploaders);
    let custom_shortener = uploaders.custom_uploaders_list.iter().any(|item| {
        item.destination_type
            .contains(CustomUploaderDestinationType::URLShortener)
    });
    let shorteners = url_items(&URL_SHORTENERS, shortener, |name| {
        let page = match name {
            "BITLY" => "bitly",
            "YOURLS" => "yourls",
            "Polr" => "polr",
            "FirebaseDynamicLinks" => "firebase",
            "Kutt" => "kutt",
            "ZeroWidthShortener" => "zero-width",
            "CustomURLShortener" => return custom_shortener,
            _ => return false,
        };
        configured.contains(&page)
    });

    let mut sections = [
        (
            Image,
            PremadeFileType::Images,
            m::TaskSettingsForm_UpdateUploaderMenuNames_Image_uploader___0_,
        ),
        (
            Text,
            PremadeFileType::Text,
            m::TaskSettingsForm_UpdateUploaderMenuNames_Text_uploader___0_,
        ),
        (
            File,
            PremadeFileType::OtherFiles,
            m::TaskSettingsForm_UpdateUploaderMenuNames_File_uploader___0_,
        ),
    ]
    .into_iter()
    .map(|(kind, file_type, header)| {
        route_section(table, kind, FileTypeRef::Premade(file_type), header)
    })
    .collect::<Vec<_>>();
    sections.push(section(
        UrlShortener,
        m::TaskSettingsForm_UpdateUploaderMenuNames_URL_shortener___0_,
        shorteners,
    ));
    sections.push(DestinationSection {
        kind: UrlSharing,
        header: tr(m::TaskSettingsForm_UpdateUploaderMenuNames_URL_sharing_service___0_)
            .replace("{0}", URL_SHARING_SERVICES.describe(sharing)),
        items: url_items(&URL_SHARING_SERVICES, sharing, |_| true),
    });
    sections
}

pub(crate) fn menu_sections(store: AppStore) -> Vec<DestinationSection> {
    let table = store.routes_snapshot();
    let uploaders = store.destination_uploaders();
    destinations_menu_model(
        &table,
        &uploaders,
        &store.shortener_dest.get(),
        &store.sharing_dest.get(),
    )
}

pub(crate) fn pick_menu_destination(store: AppStore, kind: DestinationSectionKind, value: &str) {
    match kind {
        DestinationSectionKind::UrlShortener | DestinationSectionKind::UrlSharing => {
            store.pick_destination(kind, value, false);
        }
        _ => store.pick_route_destination(kind, value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_uploaders::{CustomUploaderItem, DestinationInstance};

    fn instance(
        id: &str,
        name: &str,
        uploader: &str,
        accepts: Vec<PremadeFileType>,
    ) -> DestinationInstance {
        DestinationInstance {
            id: id.into(),
            name: name.into(),
            uploader: uploader.into(),
            settings: Default::default(),
            accepts,
            secret_ref: None,
        }
    }

    fn labels(section: &DestinationSection) -> Vec<(&str, bool)> {
        section
            .items
            .iter()
            .map(|item| (item.label.as_str(), item.selected))
            .collect()
    }

    #[test]
    fn instance_selection_respects_explicit_routes_fallback_and_narrowed_accepts() {
        use PremadeFileType::{Images, OtherFiles, Text};
        let mut table = FileTypeRouteTable {
            instances: vec![
                instance(
                    "archive",
                    "Office archive",
                    "AmazonS3",
                    vec![Images, Text, OtherFiles],
                ),
                instance("pictures", "Image host", "Imgur", vec![Images]),
            ],
            ..Default::default()
        };
        table
            .set_destination_route(FileTypeRef::Premade(Images), "pictures")
            .unwrap();
        table
            .set_destination_route(FileTypeRef::Premade(OtherFiles), "archive")
            .unwrap();

        let uploaders = UploadersConfig::default();
        let model = destinations_menu_model(&table, &uploaders, "BITLY", "Email");
        assert_eq!(
            labels(&model[0]),
            [("Office archive", false), ("Image host", true)]
        );
        assert_eq!(model[0].items[1].value, "pictures");
        assert!(model[0].header.contains("Image host"));
        assert_eq!(labels(&model[1]), [("Office archive", true)]);
        assert_eq!(labels(&model[2]), [("Office archive", true)]);

        table.instances[0].accepts = vec![OtherFiles];
        let model = destinations_menu_model(&table, &uploaders, "BITLY", "Email");
        assert_eq!(labels(&model[0]), [("Image host", true)]);
        assert!(model[1].items.is_empty());
        assert!(
            model[1]
                .header
                .contains(tr(m::HotkeySettingsWindow_NotConfigured))
        );
    }

    #[test]
    fn only_configured_url_shorteners_appear_with_the_active_one_checked() {
        let mut uploaders = UploadersConfig {
            yourls_api_url: "https://example.com/yourls-api.php".into(),
            ..Default::default()
        };
        uploaders.custom_uploaders_list.push(CustomUploaderItem {
            destination_type: CustomUploaderDestinationType::URLShortener
                | CustomUploaderDestinationType::TextUploader,
            ..Default::default()
        });
        let table = FileTypeRouteTable::default();
        let model = destinations_menu_model(&table, &uploaders, "BITLY", "Email");
        let shorteners = &model[3];
        assert_eq!(
            shorteners
                .items
                .iter()
                .map(|item| item.value.as_str())
                .collect::<Vec<_>>(),
            ["YOURLS", "CustomURLShortener"]
        );
        assert!(shorteners.items.iter().all(|item| !item.selected));
        assert!(
            shorteners
                .header
                .contains(tr(m::HotkeySettingsWindow_NotConfigured))
        );

        let model = destinations_menu_model(&table, &uploaders, "YOURLS", "Email");
        assert!(model[3].items[0].selected);
        assert!(model[3].header.contains(URL_SHORTENERS.describe("YOURLS")));
        assert_eq!(model[4].items.len(), URL_SHARING_SERVICES.names().count());
    }

    #[test]
    fn empty_configuration_keeps_categories_with_no_uploader_choices() {
        let model = destinations_menu_model(
            &FileTypeRouteTable::default(),
            &UploadersConfig::default(),
            "BITLY",
            "Email",
        );
        for section in &model[..4] {
            assert!(section.items.is_empty());
            assert!(
                section
                    .header
                    .contains(tr(m::HotkeySettingsWindow_NotConfigured))
            );
        }
    }
}
