//! The window and the native controller share the application thread. A wake
//! carries no pointers or state, so a closed window can safely miss updates.
use super::app::{self, Registration, UpdateState};
use crate::{
    logging::Logger,
    model::{Command, Rect, placement},
    settings::Settings,
};
use gpui_kit::{
    AnyWindowHandle, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, Hsla,
    KeyDownEvent, QuitMode, Role, ScrollHandle, TitlebarOptions, WeakEntity, Window, WindowBounds,
    WindowOptions,
    component::{
        ActiveTheme, Disableable, IconName, Selectable, Theme,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::ScrollableElement,
        switch::Switch,
    },
    div,
    prelude::*,
    px, relative, rgb, size,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) const TITLE: &str = "PaneShift — Settings";

pub(super) struct Snapshot {
    pub update: UpdateState,
    pub settings: Settings,
    pub statuses: HashMap<Command, Registration>,
    pub recovery: Option<String>,
    pub status: String,
    pub logger: Rc<RefCell<Logger>>,
}

pub(super) enum Action {
    CheckUpdate,
    InstallUpdate,
    Restart,
    Set(Command, String),
    Defaults,
    Startup,
    Retry,
    Diagnostic(bool),
    Folder,
    OpenFailed,
}

pub(super) fn run(events: async_channel::Receiver<()>) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.spawn(async move |cx| {
                let mut current: Option<(AnyWindowHandle, WeakEntity<Preferences>)> = None;
                while events.recv().await.is_ok() {
                    let open = app::take_open_request();
                    if let Some((handle, weak)) = &current
                        && let Some(view) = weak.upgrade()
                        && handle
                            .update(cx, |_, window, cx| {
                                view.update(cx, |view, cx| view.refresh(window, cx));
                                if open {
                                    window.activate_window();
                                }
                            })
                            .is_ok()
                    {
                        continue;
                    }
                    current = None;
                    if open {
                        let result = cx
                            .update(|cx| {
                                let options =
                                    WindowOptions {
                                        window_bounds: Some(WindowBounds::Windowed(
                                            Bounds::centered(None, size(px(860.), px(710.)), cx),
                                        )),
                                        window_min_size: Some(size(px(720.), px(560.))),
                                        titlebar: Some(TitlebarOptions {
                                            title: Some(TITLE.into()),
                                            ..Default::default()
                                        }),
                                        ..Default::default()
                                    };
                                gpui_kit::open_window(options, cx, |window, cx| {
                                    Theme::sync_system_appearance(Some(window), cx);
                                    cx.new(|cx| Preferences::new(window, cx))
                                })
                            })
                            .await;
                        match result {
                            Ok((handle, view)) => current = Some((handle, view.downgrade())),
                            Err(_) => {
                                app::perform(Action::OpenFailed);
                            }
                        }
                    }
                }
            })
            .detach();
        });
}

struct Preferences {
    state: Snapshot,
    selected: usize,
    list_focus: FocusHandle,
    scroll: ScrollHandle,
    shortcut: Entity<InputState>,
    logs: bool,
    viewer: Entity<TextareaState>,
    shown: u64,
    evicted: u64,
}

fn binding(settings: &Settings, command: Command) -> String {
    settings
        .shortcut(command)
        .map(|h| h.label())
        .unwrap_or_default()
}

impl Preferences {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = app::snapshot();
        let shortcut = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Ctrl+Alt+Left")
                .default_value(binding(&state.settings, Command::ALL[0]))
        });
        let viewer = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(false));
        let list_focus = cx.focus_handle().tab_stop(true);
        window.focus(&list_focus, cx);
        cx.subscribe_in(
            &shortcut,
            window,
            |view, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    view.apply(window, cx);
                }
            },
        )
        .detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
        })
        .detach();
        Self {
            state,
            shortcut,
            viewer,
            list_focus,
            scroll: ScrollHandle::default(),
            selected: 0,
            logs: false,
            shown: 0,
            evicted: 0,
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = app::snapshot();
        if self.logs {
            let logger = self.state.logger.borrow();
            let total = logger.evicted + logger.history.len() as u64;
            if total != self.shown {
                let removed = (logger.evicted - self.evicted) as usize;
                self.viewer.update(cx, |field, cx| {
                    let text = logger
                        .history
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join("\n");
                    update_history(field, text, removed, window, cx);
                });
                self.evicted = logger.evicted;
                self.shown = total;
            }
        }
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let value = binding(&self.state.settings, Command::ALL[index]);
        self.shortcut
            .update(cx, |field, cx| field.set_value(value, window, cx));
        self.scroll.scroll_to_item(index);
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = Command::ALL[self.selected];
        let value = self.shortcut.read(cx).value().to_string();
        let saved = app::perform(Action::Set(cmd, value));
        self.refresh(window, cx);
        // Keep invalid input available for correction.
        if saved {
            self.select(self.selected, window, cx);
        }
    }

    fn navigate(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = Command::ALL.len() - 1;
        let next = match event.keystroke.key.as_str() {
            "up" => self.selected.saturating_sub(1),
            "down" => (self.selected + 1).min(last),
            "home" => 0,
            "end" => last,
            "enter" if self.state.recovery.is_none() => {
                self.shortcut.update(cx, |field, cx| {
                    field.focus(window, cx);
                    field.select_all(window, cx);
                });
                return;
            }
            _ => return,
        };
        self.select(next, window, cx);
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        row()
            .h(px(64.))
            .px_6()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .child(logo())
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mr_5()
                    .child("PaneShift"),
            )
            .children(
                [
                    (false, "Settings", IconName::Settings),
                    (true, "Logs", IconName::FileText),
                ]
                .into_iter()
                .map(|(logs, title, icon)| {
                    Button::new(title)
                        .ghost()
                        .icon(icon)
                        .label(title)
                        .selected(self.logs == logs)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.logs = logs;
                            view.refresh(window, cx);
                            if !logs {
                                window.focus(&view.list_focus, cx);
                            }
                        }))
                }),
            )
            .child(div().flex_1())
            .child(
                Switch::new("startup")
                    .label("Start at login")
                    .checked(self.state.settings.startup)
                    .disabled(self.state.recovery.is_some())
                    .on_change(|_, _, _| {
                        app::perform(Action::Startup);
                    }),
            )
    }

    fn updates(&self, cx: &Context<Self>) -> impl IntoElement {
        use UpdateState::*;
        let (message, label) = match &self.state.update {
            Idle => ("".into(), "Check for updates"),
            Checking => ("Checking GitHub…".into(), "Check for updates"),
            Current => ("Up to date".into(), "Check for updates"),
            Available(release) => (
                format!("Version {} available", release.version),
                "Install update",
            ),
            Installing => ("Downloading and verifying…".into(), "Install update"),
            Installed(version) => (format!("Version {version} installed"), "Restart PaneShift"),
            Failed(error) => (error.clone(), "Try again"),
        };
        let install = matches!(self.state.update, Available(_));
        let restart = matches!(self.state.update, Installed(_));
        row()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .py_2()
            .text_sm()
            .child(concat!("PaneShift ", env!("CARGO_PKG_VERSION")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .id("update-status")
                    .role(Role::Status)
                    .aria_label(message.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(message),
            )
            .child(
                Button::new("update")
                    .label(label)
                    .disabled(matches!(self.state.update, Checking | Installing))
                    .on_click(move |_, _, _| {
                        app::perform(if restart {
                            Action::Restart
                        } else if install {
                            Action::InstallUpdate
                        } else {
                            Action::CheckUpdate
                        });
                    }),
            )
    }

    fn shortcuts(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let blocked = self.state.recovery.is_some();
        let help = if blocked {
            "Editing and startup changes are disabled until you restore defaults."
        } else {
            "Type a shortcut such as Ctrl+Alt+Left or Win+Shift+F2. Press Enter to save."
        };
        let count = self
            .state
            .statuses
            .values()
            .filter(|s| matches!(s, Registration::Registered(_)))
            .count();
        let cmd = Command::ALL[self.selected];
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .gap_4()
            .px_6()
            .pt_5()
            .child(
                row()
                    .gap_2()
                    .child(heading("Keyboard shortcuts"))
                    .child(div().text_color(muted).child(format!("{count} registered")))
                    .child(div().flex_1())
                    .child(
                        Button::new("retry")
                            .icon(IconName::RefreshCw)
                            .label("Retry registration")
                            .on_click(|_, _, _| {
                                app::perform(Action::Retry);
                            }),
                    )
                    .child(
                        Button::new("restore")
                            .label("Restore defaults")
                            .on_click(cx.listener(|view, _, window, cx| {
                                app::perform(Action::Defaults);
                                view.refresh(window, cx);
                                view.select(view.selected, window, cx);
                            })),
                    ),
            )
            .when_some(self.state.recovery.clone(), |el, warning| {
                el.child(
                    div()
                        .flex_none()
                        .p_3()
                        .rounded_md()
                        .bg(theme.warning.opacity(0.14))
                        .id("recovery")
                        .role(Role::Alert)
                        .aria_label(warning.clone())
                        .child(warning),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(theme.border)
                    .rounded_lg()
                    .overflow_hidden()
                    .child(
                        row()
                            .px_4()
                            .h(px(34.))
                            .bg(theme.muted)
                            .text_color(muted)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().w(relative(0.35)).child("Command"))
                            .child(div().flex_1().child("Shortcut"))
                            .child(div().w(px(188.)).child("Status")),
                    )
                    .child(
                        div()
                            .id("commands")
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .track_focus(&self.list_focus)
                            .on_key_down(cx.listener(Self::navigate))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(
                                Command::ALL
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, cmd)| self.command(i, cmd, cx)),
                            )
                            .vertical_scrollbar(&self.scroll),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .child(
                        div()
                            .w(px(168.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(cmd.label()),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.shortcut)
                                .aria_label(if blocked {
                                    "Shortcut (disabled)"
                                } else {
                                    "Shortcut"
                                })
                                .disabled(blocked),
                        ),
                    )
                    .child(
                        Button::new("set")
                            .primary()
                            .label("Set shortcut")
                            .disabled(blocked)
                            .on_click(cx.listener(|view, _, window, cx| view.apply(window, cx))),
                    )
                    .child(
                        Button::new("clear")
                            .label("Clear")
                            .disabled(blocked)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                app::perform(Action::Set(cmd, String::new()));
                                view.refresh(window, cx);
                                view.select(view.selected, window, cx);
                            })),
                    ),
            )
            .child(div().flex_none().text_sm().text_color(muted).child(help))
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(theme.border)
                    .pt_2()
                    .text_sm()
                    .id("status")
                    .role(Role::Status)
                    .aria_label(self.state.status.clone())
                    .child(self.state.status.clone()),
            )
            .child(self.updates(cx))
    }

    fn command(&self, index: usize, cmd: Command, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let hover = theme.muted;
        let selected = self.selected == index;
        let accent = if theme.is_dark() {
            rgb(0x82afff)
        } else {
            rgb(0x2859ce)
        };
        let status = &self.state.statuses[&cmd];
        let color = match status {
            Registration::Registered(_) => theme.success,
            Registration::Unassigned => theme.muted_foreground.opacity(0.5),
            Registration::Duplicate | Registration::Unavailable(_) => theme.danger,
        };
        let keys = binding(&self.state.settings, cmd);
        row()
            .id(("command", index))
            .cursor_pointer()
            .px_4()
            .h(px(40.))
            .role(Role::Button)
            .aria_label(if keys.is_empty() {
                format!("{}, {status}", cmd.label())
            } else {
                format!("{}, {keys}, {status}", cmd.label())
            })
            .border_b_1()
            .border_color(theme.border.opacity(0.65))
            .when(selected, |el| el.bg(Hsla::from(accent).opacity(0.13)))
            .when(!selected, |el| el.hover(move |style| style.bg(hover)))
            .child(
                row()
                    .w(relative(0.35))
                    .gap_3()
                    .when(selected, |el| {
                        el.text_color(accent).font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(preview(
                        cmd,
                        if selected {
                            accent.into()
                        } else {
                            theme.muted_foreground
                        },
                    ))
                    .child(cmd.label()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .gap_1()
                    .when(keys.is_empty(), |el| {
                        el.text_color(theme.muted_foreground).child("—")
                    })
                    .children(keys.split('+').filter(|key| !key.is_empty()).map(|key| {
                        div()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(theme.border)
                            .px_1p5()
                            .py_px()
                            .text_xs()
                            .bg(theme.background)
                            .child(key.to_owned())
                    })),
            )
            .child(
                row()
                    .w(px(188.))
                    .gap_2()
                    .text_sm()
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .child(status.to_string()),
            )
            .on_click(cx.listener(move |view, _, window, cx| view.select(index, window, cx)))
    }

    fn history(&self, cx: &Context<Self>) -> impl IntoElement {
        let logger = self.state.logger.borrow();
        let source = self.state.logger.clone();
        let theme = cx.theme();
        let health = logger.failure.as_deref().unwrap_or("File logging active");
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .gap_4()
            .px_6()
            .py_5()
            .child(
                row()
                    .gap_2()
                    .child(heading("Session logs"))
                    .child(div().flex_1())
                    .child(
                        Button::new("copy")
                            .label("Copy all")
                            .icon(IconName::Copy)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    source.borrow().text(),
                                ))
                            }),
                    )
                    .child(
                        Button::new("folder")
                            .label("Open log folder")
                            .icon(IconName::FolderOpen)
                            .disabled(logger.folder.is_none())
                            .on_click(|_, _, _| {
                                app::perform(Action::Folder);
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family("Consolas")
                    .text_sm()
                    .child(
                        Textarea::new(&self.viewer)
                            .h(relative(1.))
                            .aria_label("Session log (read-only)")
                            .readonly(true),
                    ),
            )
            .child(
                row()
                    .justify_between()
                    .child(
                        Switch::new("diagnostics")
                            .label("Diagnostic logging (this run)")
                            .checked(logger.diagnostic)
                            .on_change(|value, _, _| {
                                app::perform(Action::Diagnostic(*value));
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} entries  ·  {} removed  ·  {} file entries lost",
                                logger.history.len(),
                                logger.evicted,
                                logger.dropped
                            )),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(if logger.failure.is_some() {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    })
                    .id("health")
                    .role(Role::Status)
                    .aria_label(health.to_owned())
                    .child(health.to_owned()),
            )
    }
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(self.header(cx))
            .child(if self.logs {
                self.history(cx).into_any_element()
            } else {
                self.shortcuts(cx).into_any_element()
            })
    }
}

fn row() -> Div {
    div().flex().items_center().flex_none()
}

fn heading(label: &'static str) -> Div {
    div()
        .text_xl()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

fn logo() -> Div {
    let pane = || div().w(px(9.)).rounded(px(2.));
    row()
        .justify_center()
        .gap(px(3.))
        .size(px(32.))
        .rounded_lg()
        .bg(rgb(0x364fcb))
        .child(pane().h(px(21.)).bg(rgb(0xffffff)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(pane().h(px(9.)).bg(rgb(0x4af2d2)))
                .child(pane().h(px(9.)).bg(rgb(0x9bcfff))),
        )
}

fn preview(cmd: Command, color: Hsla) -> Div {
    let icon = match cmd {
        Command::PreviousMonitor => Some(IconName::ArrowLeft),
        Command::NextMonitor => Some(IconName::ArrowRight),
        Command::Undo => Some(IconName::Undo),
        _ => None,
    };
    let frame = row()
        .relative()
        .justify_center()
        .w(px(24.))
        .h(px(18.))
        .text_color(color);
    if let Some(icon) = icon {
        return frame.child(icon);
    }
    let r = placement(cmd, Rect::new(0, 0, 18, 12), Rect::new(4, 3, 10, 6));
    frame.border_1().border_color(color).rounded(px(3.)).child(
        div()
            .absolute()
            .rounded(px(1.))
            .bg(color)
            .left(px(2. + r.x as f32))
            .top(px(2. + r.y as f32))
            .w(px(r.w as f32))
            .h(px(r.h as f32)),
    )
}

fn update_history(
    field: &mut TextareaState,
    text: String,
    removed: usize,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) {
    // GPUI selections use UTF-8 byte offsets, unlike native edit controls.
    let old = field.value();
    let bytes: usize = old.split_inclusive('\n').take(removed).map(str::len).sum();
    let selection = field.selected_range();
    let reversed = field.is_selection_reversed();
    let mut offset = field.scroll_offset();
    let height = field.line_height().unwrap_or_default();
    let follow = old.is_empty()
        || field
            .visible_row_range()
            .is_none_or(|range| range.end >= old.lines().count());
    offset.y = if follow {
        px(-1.0e9)
    } else {
        (offset.y + height * removed as f32).min(px(0.))
    };
    field.set_value(text, window, cx);
    field.set_selected_range_with_direction(
        selection.start.saturating_sub(bytes)..selection.end.saturating_sub(bytes),
        reversed,
        cx,
    );
    field.set_scroll_offset(offset, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, point, test::TestWindowExt};

    struct Viewer(Entity<TextareaState>);

    impl Render for Viewer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .child(Textarea::new(&self.0).h(px(140.)).readonly(true))
        }
    }

    #[gpui_kit::test]
    fn logs_follow_then_preserve_selection_and_scroll_on_eviction(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            Viewer(cx.new(|cx| TextareaState::new(window, cx).soft_wrap(false)))
        });
        let field = view.read_with(cx, |view, _| view.0.clone());
        let lines = (0..82)
            .map(|n| format!("行 {n} {}", "long message ".repeat(12)))
            .collect::<Vec<_>>();
        cx.update(|window, cx| {
            let refresh = |text, removed, window: &mut Window, cx: &mut gpui_kit::App| {
                field.update(cx, |state, cx| {
                    update_history(state, text, removed, window, cx)
                });
                window.render_frame(cx);
            };
            refresh(lines[..80].join("\n"), 0, window, cx);
            let bottom = field.read(cx).scroll_offset().y;
            assert!(bottom < px(-100.), "{bottom:?}");
            refresh(lines[..81].join("\n"), 0, window, cx);
            assert!(field.read(cx).scroll_offset().y < bottom);
            let start = lines[..10].join("\n").len() + 1;
            field.update(cx, |state, cx| {
                state.set_selected_range_with_direction(start..start + 6, true, cx);
                state.set_scroll_offset(point(px(-54.), px(-175.)), cx);
            });
            window.render_frame(cx);
            let before = field.read(cx).scroll_offset();
            let height = field.read(cx).line_height().unwrap();
            assert!(before.x < px(0.));
            refresh(lines[1..].join("\n"), 1, window, cx);
            let state = field.read(cx);
            assert_eq!(state.selected_value().as_ref(), "行 10");
            assert!(state.is_selection_reversed());
            assert_eq!(state.scroll_offset(), point(before.x, before.y + height));
        });
    }
}
