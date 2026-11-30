use eframe::egui::{self, ViewportCommand};
use std::sync::atomic::{AtomicBool, Ordering};

static QUITTING: AtomicBool = AtomicBool::new(false);

pub fn quit(ctx: &egui::Context) {
    QUITTING.store(true, Ordering::Release);
    #[cfg(target_os = "linux")]
    if platform::quit_hidden_or_close_current(ctx) {
        return;
    }
    #[cfg(target_os = "macos")]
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

    // A native Wayland toplevel can be closed and mapped again without needing
    // the compositor to grant focus to a minimized, existing surface.
    struct WindowCycle {
        closed_to_tray: bool,
        open_requested: bool,
        size: [f32; 2],
        current: Option<egui::Context>,
    }
    static WINDOW: std::sync::Mutex<WindowCycle> = std::sync::Mutex::new(WindowCycle {
        closed_to_tray: false,
        open_requested: false,
        size: [920., 620.],
        current: None,
    });
    static OPEN: std::sync::Condvar = std::sync::Condvar::new();

    pub fn window_size() -> [f32; 2] {
        WINDOW.lock().unwrap().size
    }
    pub fn waiting_for_window() -> bool {
        WINDOW.lock().unwrap().closed_to_tray
    }
    pub fn wait_for_open() -> bool {
        let window = WINDOW.lock().unwrap();
        if !window.closed_to_tray {
            return false;
        }
        let mut window = OPEN.wait_while(window, |w| !w.open_requested).unwrap();
        window.closed_to_tray = false;
        window.open_requested = false;
        !QUITTING.load(Ordering::Acquire)
    }

    pub fn quit_hidden_or_close_current(ctx: &egui::Context) -> bool {
        let mut window = WINDOW.lock().unwrap();
        if window.closed_to_tray {
            window.open_requested = true;
            OPEN.notify_one();
            return true;
        }
        let current = window.current.clone();
        drop(window);
        if let Some(current) = current {
            current.send_viewport_cmd(ViewportCommand::Close);
            return true;
        }
        restore(ctx);
        false
    }

    static HIDDEN: AtomicBool = AtomicBool::new(false);

    struct Indicator {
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
                    activate: Box::new(|s: &mut Self| quit(&s.ctx)),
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
                WINDOW.lock().unwrap().current = Some(cc.egui_ctx.clone());
                wayland::install(cc);
            }
            let online = Arc::new(AtomicBool::new(true));
            let indicator = Indicator {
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
        pub fn attach_window(&self, cc: &eframe::CreationContext<'_>) {
            WINDOW.lock().unwrap().current = Some(cc.egui_ctx.clone());
            wayland::install(cc);
        }
        pub fn close_window(&self, ctx: &egui::Context) {
            if QUITTING.load(Ordering::Acquire) {
                return;
            }
            let hosted = self.online.load(Ordering::Acquire)
                && self.indicator.as_ref().is_some_and(|h| !h.is_closed());
            if self.wayland && hosted {
                let size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size().into()));
                let mut window = WINDOW.lock().unwrap();
                if let Some(size) = size {
                    window.size = size;
                }
                window.closed_to_tray = true;
                HIDDEN.store(true, Ordering::Release);
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            HIDDEN.store(true, Ordering::Release);
            if !hosted {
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
        let current = {
            let mut window = WINDOW.lock().unwrap();
            if window.closed_to_tray {
                window.open_requested = true;
                OPEN.notify_one();
                return;
            }
            window.current.clone()
        };
        let ctx = current.as_ref().unwrap_or(ctx);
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

#[cfg(target_os = "linux")]
pub use platform::{wait_for_open, waiting_for_window, window_size};
#[cfg(target_os = "linux")]
pub use wayland::remove as remove_wayland;

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "C" fn gewnabber_disconnect() {
    crate::network::disconnect();
}

// winit defers Wayland toplevel destruction until the event loop runs again.
// Finish that work before sleeping in the tray, so the shell drops the dock entry.
#[cfg(target_os = "linux")]
pub fn finish_window_close(
    events: &mut winit::event_loop::EventLoop<eframe::UserEvent>,
) -> eframe::Result<()> {
    use winit::{
        application::ApplicationHandler, event::WindowEvent, event_loop::ActiveEventLoop,
        platform::run_on_demand::EventLoopExtRunOnDemand, window::WindowId,
    };
    struct Closing;
    impl ApplicationHandler<eframe::UserEvent> for Closing {
        fn resumed(&mut self, _: &ActiveEventLoop) {}
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, events: &ActiveEventLoop) {
            events.exit();
        }
    }
    events.run_app_on_demand(&mut Closing)?;
    Ok(())
}
