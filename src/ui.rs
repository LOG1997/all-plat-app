//! The application UI: a simple device list with actions.
//!
//! Layout, top to bottom: a header (title, platform badge, add/settings),
//! a virtualized device-card list, a transient status line, and sheets for
//! adding/editing devices and configuring the backend proxy URL. Selecting a
//! card opens its wake/probe/edit/delete actions in a modal dialog.

use nsh_base::{dialog, theme};
use nsh_core::element::input;
use nsh_core::prelude::*;
use nsh_core::{element::desktop::window as app_window, shader::UniformValue::Color};

use wol_core::device::{Device, DeviceId, DeviceStatus, ProbeConfig, ProbeMethod};

use crate::wol::AppState;

/// The application's root component.
#[component]
pub fn App() -> impl IntoElement {
    let state = AppState::new();
    let editing: Signal<Option<Device>> = signal(None);
    let selected_device: Signal<Option<DeviceId>> = signal(None);
    let show_add = signal(false);
    let show_settings = signal(false);
    let initial_probe = state;
    spawn(async move { initial_probe.probe_all().await });

    app_window().id("main").content(move || {
        view()
            .flex_1()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(
                view().flex_1().p_safe_area().child(
                    view()
                        .flex_1()
                        .flex_col()
                        .child(header(state, show_add, show_settings))
                        .child(device_list(state, selected_device))
                        .child(status_line(state))
                        .child(add_sheet(state, show_add))
                        .child(edit_sheet(state, editing))
                        .child(settings_sheet(show_settings))
                        .child(device_actions_dialog(state, selected_device, editing)),
                ),
            )
    })
}

/// The top bar: title, platform badge, add and settings buttons.
fn header(
    state: AppState,
    show_add: Signal<bool>,
    show_settings: Signal<bool>,
) -> impl IntoElement {
    let _ = state;
    view()
        .px_4()
        .py_3()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            text("WOL 设备管理")
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(spacer())
        .child(platform_badge())
        .child(action_button("设置", move || show_settings.set(true)))
        .child(action_button("添加", move || show_add.set(true)))
}

/// A small badge showing whether this build can send UDP directly.
fn platform_badge() -> impl IntoElement {
    let (label, is_web) = if crate::adapter::is_web() {
        ("Web · 走代理", true)
    } else {
        ("原生 UDP", false)
    };
    view()
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(move || theme().muted)
        .child(text(label).text_size(px(11.0)).text_color(move || {
            if is_web {
                theme().muted_foreground
            } else {
                theme().primary
            }
        }))
}

/// The virtualized device list.
fn device_list(state: AppState, selected_device: Signal<Option<DeviceId>>) -> impl IntoElement {
    each(
        state.devices,
        move |d: &Device| d.id.clone(),
        move |device: ReadSignal<Device>, _idx: ReadSignal<usize>| {
            device_row(device, selected_device)
        },
    )
}

/// One device row.
fn device_row(
    device: ReadSignal<Device>,
    selected_device: Signal<Option<DeviceId>>,
) -> impl IntoElement {
    let id = device.get().id;
    view()
        .w_full()
        .my_2()
        .px_4()
        .py_3()
        .rounded(px(12.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().muted)
        .on_press(move || selected_device.set(Some(id.clone())))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(move || device.get().name.clone())
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(status_badge(device))
                .child(spacer())
                .child(
                    text("操作 ›")
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(
            view()
                .mt_2()
                .flex_col()
                .gap_1()
                .child(
                    text(move || format!("目标  {}", device.get().broadcast_ip))
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || format!("MAC  {}", device.get().mac))
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(when(
                    move || !device.get().notes.is_empty(),
                    move || {
                        text(move || device.get().notes.clone())
                            .text_size(px(12.0))
                            .text_color(move || theme().muted_foreground)
                    },
                )),
        )
}

/// The colored status badge next to a device name.
fn status_badge(device: ReadSignal<Device>) -> impl IntoElement {
    view()
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(move || match device.get().status {
            DeviceStatus::Online => theme().primary,
            DeviceStatus::Timeout => theme().accent,
            DeviceStatus::Offline | DeviceStatus::Unknown => theme().muted,
        })
        .child(
            text(move || device.get().status.label().to_owned())
                .text_size(px(11.0))
                .text_color(move || match device.get().status {
                    DeviceStatus::Online => theme().primary_foreground,
                    DeviceStatus::Offline => theme().muted_foreground,
                    DeviceStatus::Timeout => theme().foreground,
                    DeviceStatus::Unknown => theme().muted_foreground,
                }),
        )
}

/// Actions for the selected device, presented in a native modal dialog.
fn device_actions_dialog(
    state: AppState,
    selected_device: Signal<Option<DeviceId>>,
    editing: Signal<Option<Device>>,
) -> impl IntoElement {
    when(
        move || selected_device.get().is_some(),
        move || {
            let id = selected_device
                .get()
                .expect("dialog is shown only for a selected device");
            let device = state
                .devices
                .get()
                .into_iter()
                .find(|device| device.id == id)
                .expect("selected device remains in the list");
            let for_edit = device.clone();
            let title = format!("{} 的设备操作", device.name);

            dialog()
                .label(title)
                .on_cancel(move || selected_device.set(None))
                .child(
                    view()
                        .w_full()
                        .max_w(px(360.0))
                        .p_4()
                        .rounded(px(14.0))
                        .border_1()
                        .border_color(move || theme().border)
                        .bg(move || theme().background)
                        .flex_col()
                        .gap_3()
                        .child(
                            text(device.name.clone())
                                .text_size(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            text(format!("MAC  {}", device.mac))
                                .text_size(px(12.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(format!("目标  {}", device.broadcast_ip))
                                .text_size(px(12.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(prominent_button("唤醒", {
                                    let id = id.clone();
                                    move || {
                                        let id = id.clone();
                                        spawn(async move { state.wake(id).await });
                                    }
                                }))
                                .child(action_button("探测", {
                                    let id = id.clone();
                                    move || {
                                        let id = id.clone();
                                        spawn(async move { state.probe(id).await });
                                    }
                                })),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(action_button("编辑", move || {
                                    editing.set(Some(for_edit.clone()));
                                    selected_device.set(None);
                                }))
                                .child(delete_button(state, id, selected_device)),
                        )
                        .child(
                            text(move || state.message.get().clone())
                                .text_size(px(12.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(action_button("关闭", move || selected_device.set(None))),
                )
        },
    )
}

fn delete_button(
    state: AppState,
    id: DeviceId,
    selected_device: Signal<Option<DeviceId>>,
) -> impl IntoElement {
    view()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(move || theme().destructive)
        .text_color(move || theme().background)
        .active(|s| s.opacity(0.6))
        .on_press(move || {
            if let Err(e) = state.remove(&id) {
                state.message.set(format!("删除失败：{e}"));
            } else {
                state.message.set("已删除".into());
            }
            selected_device.set(None);
        })
        .child(text("删除").text_size(px(13.0)))
}

/// The transient status line.
fn status_line(state: AppState) -> impl IntoElement {
    view().px_4().py_2().child(
        text(move || state.message.get().clone())
            .text_size(px(12.0))
            .text_color(move || theme().muted_foreground),
    )
}

/// The "add device" sheet.
fn add_sheet(state: AppState, show_add: Signal<bool>) -> impl IntoElement {
    when(show_add, move || {
        let name = signal(String::new());
        let mac = signal(String::new());
        let ip = signal(String::new());
        let notes = signal(String::new());
        let method = signal(ProbeMethod::TcpPort);
        let port = signal(String::from("22"));

        sheet("添加设备", move || {
            view()
                .flex_col()
                .gap_3()
                .child(field("设备名", name, "NAS / 客厅电脑"))
                .child(field("MAC 地址", mac, "aa:bb:cc:dd:ee:ff"))
                .child(field(
                    "广播 IP / 主机",
                    ip,
                    "192.168.1.255 或 192.168.1.10/24",
                ))
                .child(field("备注", notes, "可选"))
                .child(probe_fields(method, port))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button("取消", move || show_add.set(false)))
                        .child(prominent_button("保存", move || {
                            let port_num: u16 = port.get().parse().unwrap_or(22);
                            let probe = ProbeConfig {
                                method: method.get(),
                                port: port_num,
                                ..Default::default()
                            };
                            match crate::wol::build_device(
                                &name.get(),
                                &mac.get(),
                                &ip.get(),
                                &notes.get(),
                                probe,
                            ) {
                                Ok(d) => match state.add(d) {
                                    Ok(()) => {
                                        state.message.set("已添加设备".into());
                                        show_add.set(false);
                                    }
                                    Err(e) => state.message.set(format!("保存失败：{e}")),
                                },
                                Err(e) => state.message.set(format!("输入错误：{e}")),
                            }
                        })),
                )
        })
    })
}

/// The "edit device" sheet, pre-filled from `editing`.
fn edit_sheet(state: AppState, editing: Signal<Option<Device>>) -> impl IntoElement {
    when(
        move || editing.get().is_some(),
        move || {
            let device = editing.get().expect("editing is Some");
            let name = signal(device.name.clone());
            let mac = signal(device.mac.clone());
            let ip = signal(device.broadcast_ip.clone());
            let notes = signal(device.notes.clone());
            let method = signal(device.probe.method);
            let port = signal(device.probe.port.to_string());
            let id = device.id.clone();

            sheet("编辑设备", move || {
                view()
                    .flex_col()
                    .gap_3()
                    .child(field("设备名", name, "NAS / 客厅电脑"))
                    .child(field("MAC 地址", mac, "aa:bb:cc:dd:ee:ff"))
                    .child(field(
                        "广播 IP / 主机",
                        ip,
                        "192.168.1.255 或 192.168.1.10/24",
                    ))
                    .child(field("备注", notes, "可选"))
                    .child(probe_fields(method, port))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(action_button("取消", move || editing.set(None)))
                            .child(prominent_button("保存", {
                                let id = id.clone();
                                move || {
                                    let port_num: u16 = port.get().parse().unwrap_or(22);
                                    let probe = ProbeConfig {
                                        method: method.get(),
                                        port: port_num,
                                        ..Default::default()
                                    };
                                    let result = Device::new(
                                        name.get().clone(),
                                        mac.get().clone(),
                                        ip.get().clone(),
                                        notes.get().clone(),
                                        probe,
                                    );
                                    match result {
                                        Ok(mut d) => {
                                            d.id = id.clone();
                                            match state.update(&id, d) {
                                                Ok(()) => {
                                                    state.message.set("已保存".into());
                                                    editing.set(None);
                                                }
                                                Err(e) => {
                                                    state.message.set(format!("保存失败：{e}"))
                                                }
                                            }
                                        }
                                        Err(e) => state.message.set(format!("输入错误：{e}")),
                                    }
                                }
                            })),
                    )
            })
        },
    )
}

/// Probe-method picker and port field.
fn probe_fields(method: Signal<ProbeMethod>, port: Signal<String>) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .child(
            text("探测方式")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(choice("TCP 端口", method, ProbeMethod::TcpPort))
                .child(choice("Ping", method, ProbeMethod::Ping))
                .child(choice("HTTP", method, ProbeMethod::Http))
                .child(choice("手动", method, ProbeMethod::Manual)),
        )
        .child(field("探测端口", port, "22 / 3389"))
}

/// A single-choice toggle in the probe picker.
fn choice(
    label: &'static str,
    method: Signal<ProbeMethod>,
    value: ProbeMethod,
) -> impl IntoElement {
    view()
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(move || {
            if method.get() == value {
                theme().primary
            } else {
                theme().muted
            }
        })
        .text_color(move || {
            if method.get() == value {
                theme().primary_foreground
            } else {
                theme().foreground
            }
        })
        .on_press(move || method.set(value))
        .child(text(label).text_size(px(12.0)))
}

/// The settings sheet: backend proxy URL (web builds).
fn settings_sheet(show_settings: Signal<bool>) -> impl IntoElement {
    when(show_settings, move || {
        let url = signal(crate::adapter::get_proxy_url());
        sheet("设置", move || {
            view()
                .flex_col()
                .gap_3()
                .child(
                    text("后端代理地址（Web 端必须，用于转发 UDP 唤醒包）")
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(field("代理 URL", url, "http://192.168.1.10:8787"))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button("取消", move || show_settings.set(false)))
                        .child(prominent_button("保存", move || {
                            crate::adapter::set_proxy_url(url.get().trim());
                            show_settings.set(false);
                        })),
                )
        })
    })
}

// --- Small styling helpers ------------------------------------------------

fn spacer() -> impl IntoElement {
    view().flex_1()
}

fn sheet(title: &'static str, content: impl Fn() -> View + 'static) -> View {
    view()
        .border_t_1()
        .border_color(move || theme().border)
        .px_4()
        .py_3()
        .bg(move || theme().background)
        .child(
            view()
                .flex_col()
                .gap_3()
                .child(
                    text(title)
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(content()),
        )
}

fn field(
    label: &'static str,
    value: Signal<String>,
    placeholder: &'static str,
) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            input()
                .value(move || value.get().clone())
                .placeholder(placeholder.to_owned())
                .on_change(move |text: &str| value.set(text.to_owned()))
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().muted),
        )
}

fn action_button(label: &'static str, on_press: impl Fn() + 'static) -> impl IntoElement {
    view()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(move || theme().muted)
        .active(|s| s.opacity(0.6))
        .on_press(move || on_press())
        .child(text(label).text_size(px(13.0)))
}

fn prominent_button(label: &'static str, on_press: impl Fn() + 'static) -> impl IntoElement {
    view()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(move || theme().primary)
        .text_color(move || theme().primary_foreground)
        .active(|s| s.opacity(0.6))
        .on_press(move || on_press())
        .child(text(label).text_size(px(13.0)))
}
