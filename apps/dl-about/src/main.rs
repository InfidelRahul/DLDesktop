// SPDX-License-Identifier: MIT OR Apache-2.0
//! `dl-about`: system-information and licensing app powered by the retained
//! `dl-kit` application runtime, component tree, commands, and `SystemInfoService`.

use dl_kit::sdk::prelude::*;
use dl_platform_linux::services::linux_service_registry;

const CMD_TOGGLE_VIEW: &str = "about.toggle_licenses";

struct AboutApp {
    show_licenses: bool,
    info: SystemInfoSnapshot,
    toggle_btn: Option<NodeId>,
    list_node: Option<NodeId>,
    window_id: Option<WindowId>,
}

impl AboutApp {
    fn new() -> Self {
        Self {
            show_licenses: false,
            info: SystemInfoSnapshot {
                os_name: "Linux".into(),
                kernel: "unknown".into(),
                arch: std::env::consts::ARCH.to_owned(),
                cpu_model: std::env::consts::ARCH.to_owned(),
                mem_total_mib: 0,
                extra: Default::default(),
            },
            toggle_btn: None,
            list_node: None,
            window_id: None,
        }
    }

    fn rows(&self) -> Vec<(String, String)> {
        if self.show_licenses {
            vec![
                ("DLDesktop".into(), "MIT OR Apache-2.0 (Clean-room)".into()),
                ("DLKit / DLGraphics".into(), "MIT OR Apache-2.0".into()),
                (
                    "Horizon Glass Icons".into(),
                    "MIT OR Apache-2.0 (532 glyphs, 40 apps)".into(),
                ),
                ("Inter Fonts".into(), "SIL OFL-1.1 / Apache-2.0".into()),
                ("JetBrains Mono".into(), "Apache-2.0".into()),
                (
                    "Legacy Icon Atlas".into(),
                    "Bootstrap Icons 1.13.2 (MIT)".into(),
                ),
                ("Smithay / Wayland".into(), "MIT".into()),
            ]
        } else {
            let mem = if self.info.mem_total_mib > 0 {
                format!("{} MiB", self.info.mem_total_mib)
            } else {
                "unavailable".into()
            };
            let mut rows = vec![
                ("Operating System".into(), self.info.os_name.clone()),
                ("Kernel".into(), self.info.kernel.clone()),
                ("Architecture".into(), self.info.arch.clone()),
                ("Processor".into(), self.info.cpu_model.clone()),
                ("Memory".into(), mem),
                ("Framework".into(), "DLKit Retained Runtime v0.2".into()),
                (
                    "Icons".into(),
                    "Horizon Glass (532 glyphs, 40 app icons)".into(),
                ),
            ];
            if let Some(browser) = detect_installed_browser() {
                rows.push(("Browser".into(), browser.into()));
            }
            rows.push((
                "Design Reference".into(),
                dl_kit::sdk::CANONICAL_DESIGN_REFERENCE.label.into(),
            ));
            rows
        }
    }

    fn sync_ui(&mut self, ctx: &mut AppContext) {
        let Some(wid) = self.window_id else { return };
        let rows = self.rows();
        let next_label = if self.show_licenses {
            "System"
        } else {
            "Licenses"
        };
        if let Some(win) = ctx.window_mut(wid) {
            if let Some(btn) = self.toggle_btn {
                win.tree.update::<ButtonComponent, _>(
                    btn,
                    DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |b| {
                        b.label = next_label.to_owned();
                    },
                );
            }
            if let Some(list) = self.list_node {
                win.tree.update::<ListViewComponent, _>(
                    list,
                    DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::SEMANTICS,
                    |lv| {
                        lv.items = rows;
                        lv.scroll.offset_px = 0;
                    },
                );
            }
            win.mark_dirty();
        }
    }
}

impl Application for AboutApp {
    fn on_startup(&mut self, ctx: &mut AppContext) {
        if let Ok(snap) = ctx.services.system_info.snapshot() {
            self.info = snap;
        }
        ctx.commands.register_descriptor(
            CommandDescriptor::new(CMD_TOGGLE_VIEW, "Toggle Licenses")
                .category("View")
                .shortcut(Shortcut::ctrl(keycode::KEY_R, "R")),
        );
        ctx.menu_bar = MenuBarModel::new()
            .add_menu(MenuModel::new("View").push(MenuNode::action(CMD_TOGGLE_VIEW)));

        let wid = ctx.create_window(WindowOptions {
            app_id: "org.dl.about".into(),
            title: "About DLDesktop".into(),
            initial_size: Size::new(560, 480),
            min_size: Size::new(320, 280),
            restore_key: Some("about-main".into()),
            ..WindowOptions::default()
        });
        self.window_id = Some(wid);
        let initial_rows = self.rows();

        if let Some(win) = ctx.window_mut(wid) {
            let root = win
                .tree
                .insert(StackComponent::column(14).padding(InsetsPx::all(20)));
            let header = win.tree.insert(
                StackComponent::row(12)
                    .align(MainAlign::SpaceBetween, CrossAlign::Center)
                    .specs(vec![LengthSpec::Grow(1.0), LengthSpec::Hug]),
            );
            let title_col = win.tree.insert(StackComponent::column(2));
            let title = win.tree.insert(LabelComponent::heading("DLDesktop", 20.0));
            let subtitle = win
                .tree
                .insert(LabelComponent::muted("Version 0.2.0 · Horizon Glass"));
            win.tree.add_child(title_col, title);
            win.tree.add_child(title_col, subtitle);

            let btn = win.tree.insert(
                ButtonComponent::new("Licenses")
                    .icon(IconName::Information)
                    .command(CMD_TOGGLE_VIEW),
            );
            win.tree.add_child(header, title_col);
            win.tree.add_child(header, btn);

            let list = win.tree.insert_with_style(
                ListViewComponent::new(initial_rows, 42),
                LayoutStyle {
                    height: LengthSpec::Grow(1.0),
                    ..LayoutStyle::default()
                },
                Some(NodeKey("about-list".into())),
            );
            let card = win.tree.insert(GlassCard::new());
            win.tree.add_child(card, list);

            win.tree.add_child(root, header);
            win.tree.add_child(root, card);
            win.set_root(root);

            self.toggle_btn = Some(btn);
            self.list_node = Some(list);
        }
    }

    fn on_command(&mut self, ctx: &mut AppContext, _: WindowId, command: &CommandId) -> bool {
        if command.as_str() == CMD_TOGGLE_VIEW {
            self.show_licenses = !self.show_licenses;
            self.sync_ui(ctx);
            return true;
        }
        false
    }
}

fn detect_installed_browser() -> Option<&'static str> {
    let path_var = std::env::var_os("PATH")?;
    let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path_var).collect();
    for (bin, label) in [
        ("chromium", "Chromium (Installed)"),
        ("google-chrome", "Google Chrome (Installed)"),
        ("firefox", "Firefox (Installed)"),
    ] {
        for dir in &dirs {
            let candidate = dir.join(bin);
            if candidate.is_file() && is_executable(&candidate) {
                return Some(label);
            }
        }
    }
    None
}

fn is_executable(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.exists()
    }
}

fn main() {
    let runtime = AppRuntime::new(
        AboutApp::new(),
        AppConfig {
            app_id: "org.dl.about".into(),
            name: "About DLDesktop".into(),
            version: "0.2.0".into(),
            restore_session: true,
        },
        Environment::default(),
        linux_service_registry(),
    );
    if let Err(err) = dl_kit::sdk::run_application(runtime, None) {
        eprintln!("dl-about: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_platform_linux::services::{parse_cpu_model, parse_mem_total_mib, parse_os_release};

    #[test]
    fn parses_linux_proc_and_os_release_cleanly() {
        assert_eq!(
            parse_os_release("NAME=Debian\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n")
                .as_deref(),
            Some("Debian GNU/Linux 13 (trixie)")
        );
        assert_eq!(
            parse_cpu_model("processor\t: 0\nmodel name\t: ARMv9 Cortex\n").as_deref(),
            Some("ARMv9 Cortex")
        );
        assert_eq!(
            parse_mem_total_mib("MemTotal:       16384000 kB\n"),
            Some(16000)
        );
    }

    #[test]
    fn retained_about_app_switches_between_system_and_licenses_via_command() {
        let mut harness = TestHarness::new(AboutApp::new(), Size::new(560, 480));
        let wid = harness.runtime.ctx.active_window().unwrap();
        assert!(!harness.runtime.app.show_licenses);
        assert!(harness.runtime.app.on_command(
            &mut harness.runtime.ctx,
            wid,
            &CommandId::new(CMD_TOGGLE_VIEW),
        ));
        assert!(harness.runtime.app.show_licenses);
        let list_id = harness.runtime.app.list_node.unwrap();
        let list = harness
            .runtime
            .ctx
            .window(wid)
            .unwrap()
            .tree
            .get::<ListViewComponent>(list_id)
            .unwrap();
        assert!(list.items.iter().any(|(k, _)| k == "DLKit / DLGraphics"));
        assert!(!harness.render().is_empty());
    }
}
