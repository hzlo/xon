use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable as _, v_flex},
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::state::XonApp;

impl XonApp {
    pub fn render_rail(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let mcp_active = self.mcp_status.enabled && self.mcp_status.listening;

        v_flex()
            .w(px(46.))
            .h_full()
            .flex_shrink_0()
            .rounded(p.r_pane)
            .bg(p.bg_rail)
            .border_1()
            .border_color(p.border)
            .shadow(crate::ui::pane_shadows(p))
            .py_2p5()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .gap_1p5()
                    .items_center()
                    .child(rail_btn(
                        "rail-services",
                        IconName::Terminal,
                        !self.aggregate_mode && self.port_modal.is_none() && self.grants_modal.is_none(),
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.aggregate_mode = false;
                            cx.notify();
                        }),
                    ))
                    .child(rail_btn(
                        "rail-ports",
                        IconName::Network,
                        self.port_modal.is_some(),
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let default_port = this
                                .selected_key
                                .as_ref()
                                .and_then(|k| this.running_by_key.get(k))
                                .and_then(|r| this.ports_by_run_id.get(&r.run_id))
                                .and_then(|ps| ps.first().copied());
                            this.open_port_modal(default_port, window, cx);
                        }),
                    ))
                    .child(rail_btn(
                        "rail-mcp",
                        IconName::Shield,
                        self.grants_modal.is_some(),
                        mcp_active,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.open_grants_modal(cx);
                        }),
                    )),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .items_center()
                    .child(rail_btn(
                        "rail-theme",
                        if p.is_light {
                            IconName::Moon
                        } else {
                            IconName::Sun
                        },
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.cycle_theme_preset(cx);
                        }),
                    ))
                    .child(rail_btn(
                        "rail-reload",
                        IconName::RefreshCw,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.reload_config_from_disk(cx);
                            this.notify("配置已重载", Some(window), cx);
                        }),
                    ))
                    .child(rail_btn(
                        "rail-settings",
                        IconName::Settings,
                        self.settings_modal.is_some(),
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.open_settings_modal("appearance", window, cx);
                        }),
                    )),
            )
    }
}

fn rail_btn(
    id: &'static str,
    icon: IconName,
    active: bool,
    green_dot: bool,
    p: crate::theme::XonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .relative()
        .flex()
        .size(px(34.))
        .rounded(px(11.))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(if active {
            p.accent_soft
        } else {
            gpui_kit::rgba(0x00000000).into()
        })
        .when(active, |el| el.border_1().border_color(p.accent_border))
        .text_color(if active { p.accent } else { p.text_muted })
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(p.bg_hover).text_color(p.text)
            }
        })
        .on_click(on_click)
        .child(Icon::new(icon).small())
        .when(green_dot, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(p.success),
            )
        })
}
