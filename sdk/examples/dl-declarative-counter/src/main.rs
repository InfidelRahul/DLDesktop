// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declarative UI example built with `dl_kit::sdk::declarative` atop the single
//! authoritative `dl_kit::sdk::app::ComponentTree`.

use dl_kit::sdk::app::{ComponentTree, Environment, State, UiNode};
use dl_kit::sdk::declarative::{
    for_each, heading, primary_button, run_preview, text, toggle_switch, v_stack, when,
    EnvironmentValues, PreviewConfig, View, ViewContext, ViewHost,
};
use dl_kit::sdk::geometry::Size;
use dl_kit::sdk::theme::ThemeMode;

struct CounterView {
    count: State<i32>,
    show_items: State<bool>,
    items: State<Vec<String>>,
}

impl View for CounterView {
    fn build(&self, _ctx: &ViewContext<'_>) -> UiNode {
        let count_val = self.count.get();
        let show = self.show_items.get();
        let list = self.items.get();
        let mut children = vec![
            heading(format!("Counter: {count_val}"), 20.0).key("title"),
            primary_button("Increment", {
                let c = self.count.clone();
                move || c.update(|v| *v += 1)
            })
            .key("inc"),
            toggle_switch("Show Items", self.show_items.binding()).key("toggle"),
            when(
                show,
                || text("Dynamic list active").key("status"),
                || text("Dynamic list hidden").key("status"),
            ),
        ];
        if show {
            children.extend(for_each(
                &list,
                |s| format!("item-{s}"),
                |s| text(s.clone()),
            ));
        }
        v_stack(10, children).key("root")
    }
}

fn main() {
    let view = CounterView {
        count: State::new(0),
        show_items: State::new(true),
        items: State::new(vec!["First".into(), "Second".into(), "Third".into()]),
    };
    let mut tree = ComponentTree::new(Environment::default());
    let mut host = ViewHost::new(view, EnvironmentValues::default());
    host.mount(&mut tree).expect("mount declarative counter");
    let preview = run_preview(
        CounterView {
            count: State::new(3),
            show_items: State::new(true),
            items: State::new(vec!["First".into(), "Second".into()]),
        },
        PreviewConfig {
            label: "desktop-dark".into(),
            size: Size::new(640, 480),
            theme_mode: ThemeMode::Dark,
            touch_first: false,
        },
    )
    .expect("preview render");
    println!(
        "dl-declarative-counter: nodes={} a11y={} layout_passes={}",
        preview.node_count, preview.a11y_nodes, preview.layout_passes
    );
}
