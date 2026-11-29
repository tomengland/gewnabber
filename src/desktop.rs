use eframe::egui::{self, ViewportCommand};
use std::sync::atomic::{AtomicBool, Ordering};

static QUITTING: AtomicBool = AtomicBool::new(false);

pub fn quit(ctx: &egui::Context) {
    QUITTING.store(true, Ordering::Release);
    restore(ctx);
    ctx.send_viewport_cmd(ViewportCommand::Close);
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    unsafe extern "C" {
        fn gewnabber_install_status(view: *mut std::ffi::c_void, png: *const u8, length: usize);
        fn gewnabber_hide();
        fn gewnabber_restore();
    }

    pub struct Tray;
    impl Tray {
        pub fn install(cc: &eframe::CreationContext<'_>) -> Self {
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::AppKit(window) = handle.as_raw()
            {
                let png = include_bytes!("../docs/icon.png");
                unsafe {
                    gewnabber_install_status(window.ns_view.as_ptr(), png.as_ptr(), png.len())
                };
            }
            Self
        }

        pub fn close_window(&self, ctx: &egui::Context) {
            if !QUITTING.load(Ordering::Acquire) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                unsafe { gewnabber_hide() };
            }
        }
    }
    pub fn restore(ctx: &egui::Context) {
        unsafe { gewnabber_restore() };
        ctx.request_repaint();
    }
}

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use ksni::blocking::TrayMethods;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::Arc;

    static HIDDEN: AtomicBool = AtomicBool::new(false);

    struct Indicator {
        wayland: bool,
        ctx: egui::Context,
        online: Arc<AtomicBool>,
    }
    impl ksni::Tray for Indicator {
        fn id(&self) -> String {
            "gewnabber".into()
        }
        fn title(&self) -> String {
            "Gewnabber".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let mut icon = crate::app_icon();
            for pixel in icon.rgba.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            vec![ksni::Icon {
                width: icon.width as i32,
                height: icon.height as i32,
                data: icon.rgba,
            }]
        }
        fn activate(&mut self, _: i32, _: i32) {
            restore(&self.ctx);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::StandardItem;
            vec![
                StandardItem {
                    label: "Open Gewnabber".into(),
                    activate: Box::new(|s: &mut Self| restore(&s.ctx)),
                    ..Default::default()
                }
                .into(),
                ksni::MenuItem::Separator,
                StandardItem {
                    label: "Quit Gewnabber".into(),
                    activate: Box::new(|s: &mut Self| {
                        // A compositor may withhold frames and activation indefinitely.
                        // Explicit tray Quit must still exit a minimized Wayland client.
                        if s.wayland && HIDDEN.load(Ordering::Acquire) {
                            std::process::exit(0);
                        }
                        quit(&s.ctx);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
        fn watcher_online(&self) {
            self.online.store(true, Ordering::Release);
        }
        fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
            self.online.store(false, Ordering::Release);
            if HIDDEN.swap(false, Ordering::AcqRel) {
                restore(&self.ctx);
            }
            true
        }
    }
    pub struct Tray {
        indicator: Option<ksni::blocking::Handle<Indicator>>,
        online: Arc<AtomicBool>,
        wayland: bool,
    }
    impl Tray {
        pub fn install(cc: &eframe::CreationContext<'_>) -> Self {
            let wayland = cc
                .window_handle()
                .is_ok_and(|w| matches!(w.as_raw(), RawWindowHandle::Wayland(_)));
            if wayland {
                wayland::install(cc);
            }
            let online = Arc::new(AtomicBool::new(true));
            let indicator = Indicator {
                wayland,
                ctx: cc.egui_ctx.clone(),
                online: online.clone(),
            }
            .assume_sni_available(true)
            .spawn()
            .ok();
            Self {
                indicator,
                online,
                wayland,
            }
        }
        pub fn uses_wayland(&self) -> bool {
            self.wayland
        }
        pub fn close_window(&self, ctx: &egui::Context) {
            if QUITTING.load(Ordering::Acquire) {
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            HIDDEN.store(true, Ordering::Release);
            // Wayland controls mapping and minimization. Keep a task-switcher entry
            // there, and on X11 desktops without a notification-area host.
            if self.wayland
                || self
                    .indicator
                    .as_ref()
                    .is_none_or(|handle| handle.is_closed())
                || !self.online.load(Ordering::Acquire)
            {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }
    }
    impl Drop for Tray {
        fn drop(&mut self) {
            wayland::remove();
        }
    }
    pub fn restore(ctx: &egui::Context) {
        HIDDEN.store(false, Ordering::Release);
        wayland::activate(ksni::current_xdg_activation_token());
        for cmd in [
            ViewportCommand::Visible(true),
            ViewportCommand::Minimized(false),
            ViewportCommand::Focus,
            ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
        ] {
            ctx.send_viewport_cmd(cmd);
        }
    }
}

pub use platform::{Tray, restore};

// Minimized Wayland surfaces can stop receiving frame callbacks entirely.
// Drain XMPP events independently so a busy room cannot fill the bounded
// queue and block the network worker before the next directorbot ping.
#[cfg(target_os = "linux")]
pub fn wayland_app(
    app: crate::App,
    ctx: &egui::Context,
) -> std::io::Result<impl eframe::App + use<>> {
    use std::sync::{Arc, Mutex, mpsc::sync_channel};
    struct Shared(Arc<Mutex<crate::App>>, egui::Context);
    impl Drop for Shared {
        fn drop(&mut self) {
            self.1.data_mut(|d| {
                d.remove::<std::sync::mpsc::SyncSender<()>>(egui::Id::new("wayland-network-wake"))
            });
        }
    }
    impl eframe::App for Shared {
        fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
            wayland::remove();
        }

        fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            self.0.lock().unwrap().update(ctx, frame);
        }
    }
    let shared = Shared(Arc::new(Mutex::new(app)), ctx.clone());
    let weak = Arc::downgrade(&shared.0);
    let (tx, rx) = sync_channel::<()>(1);
    let worker_ctx = ctx.clone();
    std::thread::Builder::new()
        .name("wayland-session".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let Some(app) = weak.upgrade() else { break };
                app.lock().unwrap().drain_updates(&worker_ctx);
            }
        })?;
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("wayland-network-wake"), tx));
    wake_session(ctx);
    Ok(shared)
}

#[cfg(target_os = "linux")]
pub fn wake_session(ctx: &egui::Context) {
    if let Some(tx) = ctx.data(|d| {
        d.get_temp::<std::sync::mpsc::SyncSender<()>>(egui::Id::new("wayland-network-wake"))
    }) {
        let _ = tx.try_send(());
    }
}
