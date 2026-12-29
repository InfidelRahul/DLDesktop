// SPDX-License-Identifier: MIT OR Apache-2.0
//! Navigation stack state, sheet presentation, tab selection, deep-link routing,
//! and snapshot persistence shared by `DLKit` and `DLDeclarative`.

/// Parsed `dl://` deep link targeting an app route and optional query parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepLink {
    pub app: String,
    pub path: Vec<String>,
    pub query: Vec<(String, String)>,
}

/// Parses URIs of the form `dl://<app>/<seg1>/<seg2>?k=v&k2=v2`.
pub fn parse_deep_link(uri: &str) -> Option<DeepLink> {
    let rest = uri.strip_prefix("dl://")?;
    let (route_part, query_part) = match rest.split_once('?') {
        Some((r, q)) => (r, Some(q)),
        None => (rest, None),
    };
    let mut segs = route_part.split('/').filter(|s| !s.is_empty());
    let app = segs.next()?.to_owned();
    let path = segs.map(str::to_owned).collect();
    let query = query_part
        .map(|q| {
            q.split('&')
                .filter_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    (!k.is_empty()).then(|| (k.to_owned(), v.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(DeepLink { app, path, query })
}

/// Stateful navigation stack supporting push, pop, pop-to-root, deep-link replace,
/// active modal sheet route, and snapshot serialization/restoration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavigationStackState {
    stack: Vec<String>,
    active_sheet: Option<String>,
    active_tab: usize,
}

impl NavigationStackState {
    pub fn new(root: impl Into<String>) -> Self {
        Self {
            stack: vec![root.into()],
            active_sheet: None,
            active_tab: 0,
        }
    }

    pub fn current(&self) -> Option<&str> {
        self.stack.last().map(String::as_str)
    }

    pub fn path(&self) -> &[String] {
        &self.stack
    }

    pub fn can_pop(&self) -> bool {
        self.stack.len() > 1
    }

    pub fn push(&mut self, route: impl Into<String>) {
        self.stack.push(route.into());
    }

    pub fn pop(&mut self) -> Option<String> {
        if self.stack.len() > 1 {
            self.stack.pop()
        } else {
            None
        }
    }

    pub fn pop_to_root(&mut self) {
        self.stack.truncate(1);
    }

    pub fn present_sheet(&mut self, route: impl Into<String>) {
        self.active_sheet = Some(route.into());
    }

    pub fn dismiss_sheet(&mut self) {
        self.active_sheet = None;
    }

    pub fn active_sheet(&self) -> Option<&str> {
        self.active_sheet.as_deref()
    }

    pub fn set_tab(&mut self, index: usize) {
        self.active_tab = index;
    }

    pub fn active_tab(&self) -> usize {
        self.active_tab
    }

    /// Encodes navigation state into a compact restore string (safe for session snapshots).
    pub fn encode_snapshot(&self) -> String {
        let mut s = format!("tab={};route={}", self.active_tab, self.stack.join("/"));
        if let Some(ref sh) = self.active_sheet {
            s.push_str(";sheet=");
            s.push_str(sh);
        }
        s
    }

    pub fn decode_snapshot(raw: &str) -> Option<Self> {
        let mut st = Self::default();
        for part in raw.split(';') {
            if let Some(v) = part.strip_prefix("tab=") {
                st.active_tab = v.parse().ok()?;
            } else if let Some(v) = part.strip_prefix("route=") {
                st.stack = v
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
            } else if let Some(v) = part.strip_prefix("sheet=") {
                if !v.is_empty() {
                    st.active_sheet = Some(v.to_owned());
                }
            }
        }
        (!st.stack.is_empty()).then_some(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_stack_deep_links_and_snapshots_round_trip() {
        let dl = parse_deep_link("dl://settings/display/scaling?preset=2x").unwrap();
        assert_eq!(dl.app, "settings");
        assert_eq!(dl.path, vec!["display", "scaling"]);
        assert_eq!(dl.query, vec![("preset".into(), "2x".into())]);
        assert!(parse_deep_link("https://invalid.example").is_none());

        let mut nav = NavigationStackState::new("home");
        nav.push("appearance");
        nav.push("accent");
        nav.present_sheet("picker");
        nav.set_tab(2);
        assert_eq!(nav.current(), Some("accent"));
        let snap = nav.encode_snapshot();
        let restored = NavigationStackState::decode_snapshot(&snap).unwrap();
        assert_eq!(restored, nav);
        assert_eq!(nav.pop().as_deref(), Some("accent"));
        nav.pop_to_root();
        assert_eq!(nav.current(), Some("home"));
        assert!(nav.pop().is_none());
    }
}
