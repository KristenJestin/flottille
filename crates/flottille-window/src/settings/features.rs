//! Features: a row each, which opens its page.

use gpui_design_system::{Icon, Skeleton, Subpage, awaiting};
use gpui_kit::{AnyElement, Context, Entity, IntoElement, px};

use super::compaction::{COMPACTION, COMPACTION_LINE, COMPACTION_ORDER};
use super::web::{WEB, WEB_LINE, WEB_ORDER};
use super::{Part, SettingsPage};
use crate::extensions::Registry;
use crate::extensions::connections;

impl SettingsPage {
    /// The rows of Features, by key and title: what the quick switcher offers a page of.
    pub fn features(
        &self,
        registry: &Entity<Registry>,
        cx: &gpui_kit::App,
    ) -> Vec<(String, String)> {
        self.feature_rows(Some(registry.clone()), cx)
            .into_iter()
            .map(|row| (row.0, row.2))
            .collect()
    }

    /// The row of a part of Flottille in Features: its key, icon, title, state tag and line.
    fn feature_rows(
        &self,
        registry: Option<Entity<Registry>>,
        cx: &gpui_kit::App,
    ) -> Vec<(String, Icon, String, String, String, u64)> {
        let mut rows = Vec::new();
        if let Some(registry) = registry {
            let registry = registry.read(cx);
            for listed in registry.rows() {
                let on = registry.switch_on(&listed.name, None);
                // Connections says how many of its servers are on.
                let count = match listed.name == connections::NAME {
                    true => self.connections.read(cx).on_count(),
                    false => None,
                };
                let tag = match (on, count) {
                    (false, _) => "Off".to_owned(),
                    (true, Some(count)) => format!("{count} on"),
                    (true, None) => "On".to_owned(),
                };
                rows.push((
                    listed.name.clone(),
                    crate::extensions::icon_named(&listed.icon),
                    listed.title.clone(),
                    tag,
                    listed.line.clone(),
                    listed.order,
                ));
            }
        }
        rows.push((
            WEB.to_owned(),
            crate::extensions::icon_named("globe"),
            "Web".to_owned(),
            // A key Brave refused is not asked first: DuckDuckGo answers.
            match self.web_key_state(cx) {
                "set" => "Brave Search",
                _ => "DuckDuckGo",
            }
            .to_owned(),
            WEB_LINE.to_owned(),
            WEB_ORDER,
        ));
        let on = self
            .compaction
            .as_ref()
            .is_some_and(|c| c.compactor.is_some() || c.by_agent);
        rows.push((
            COMPACTION.to_owned(),
            crate::extensions::icon_named("shrink"),
            "Compaction".to_owned(),
            if on { "On" } else { "Off" }.to_owned(),
            COMPACTION_LINE.to_owned(),
            COMPACTION_ORDER,
        ));
        rows.sort_by_key(|row| row.5);
        rows
    }

    /// The Features tab: a list of rows that opens the page of one in its place.
    pub(super) fn features_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let registry = self.registry(cx);
        let rows = self.feature_rows(registry.clone(), cx);
        let known = self.compaction.is_some()
            && registry
                .as_ref()
                .is_none_or(|registry| registry.read(cx).is_known());
        let open = self
            .feature
            .clone()
            .filter(|key| rows.iter().any(|row| &row.0 == key));
        let this = cx.entity().downgrade();
        let mut subpage = Subpage::new("features", "Features")
            .open(open.as_deref())
            .on_open(move |key, _, cx| {
                this.update(cx, |this, cx| {
                    this.set_feature(key.map(|key| key.to_string()), cx)
                })
                .ok();
            });
        for (key, icon, title, tag, line, _) in rows {
            subpage = subpage.entry(key, icon, title, tag, line);
        }
        if let Some(key) = open {
            subpage = subpage.page(self.part_view(Part::Feature(key), cx));
        }
        awaiting(
            "features-waiting",
            !known,
            Skeleton::new("features-skeleton").h(px(120.)),
            subpage,
        )
        .into_any_element()
    }
}
