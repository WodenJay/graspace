use super::Desktop;
use gpui_kit::*;
use std::{collections::HashMap, sync::LazyLock};

type Icons = HashMap<&'static str, [&'static str; 2]>;
static INDEX: LazyLock<HashMap<&str, Icons>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../file-icons/index.json")).expect("file icon theme")
});

impl Desktop {
    pub(in crate::sidebar) fn entry_icon(
        &self,
        name: &str,
        folder: bool,
        expanded: bool,
    ) -> impl IntoElement + Styled + use<> {
        let name = name.to_lowercase();
        let icons = if !folder {
            &INDEX["files"]
        } else if expanded {
            &INDEX["expanded"]
        } else {
            &INDEX["folders"]
        };
        let mut found = icons.get(name.as_str());
        if !folder && found.is_none() {
            // Check compound endings (d.ts) before shorter ones (ts).
            let suffixes = &INDEX["suffixes"];
            found = name
                .match_indices('.')
                .find_map(|(i, _)| suffixes.get(&name[i + 1..]));
        }
        let light = self.settings.active_theme(self.system_light).light();
        let asset = found.unwrap_or_else(|| &icons[""])[usize::from(light)];
        img(SharedString::from(format!("file-icons/{asset}")))
            .id(asset)
            .test_support()
            .size(px(16.))
            .flex_none()
    }
}
