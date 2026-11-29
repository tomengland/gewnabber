use eframe::egui;
use std::sync::{
    Arc, Mutex,
    mpsc::{SyncSender, sync_channel},
};

// The chat session and tray outlive the native window while it is hidden.
#[derive(Clone)]
pub struct Shared(Arc<SessionState>);

struct SessionState {
    app: Mutex<crate::App>,
    window: Mutex<egui::Context>,
    wake: SyncSender<()>,
}

impl Shared {
    fn bind(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("session-network-wake"), self.0.wake.clone()));
        *self.0.window.lock().unwrap() = ctx.clone();
    }

    #[cfg(target_os = "linux")]
    pub fn attach_window(&self, cc: &eframe::CreationContext<'_>, logo: egui::TextureHandle) {
        let mut app = self.0.app.lock().unwrap();
        app.logo = Some(logo);
        if let Some(tray) = &app.desktop {
            tray.attach_window(cc);
        }
        self.bind(&cc.egui_ctx);
    }
}

impl eframe::App for Shared {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "linux")]
        {
            crate::desktop::remove_wayland();
            if crate::desktop::waiting_for_window() {
                let mut app = self.0.app.lock().unwrap();
                app.media.clear();
                app.logo = None;
                return;
            }
        }
        crate::network::disconnect();
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.0.app.lock().unwrap().update(ctx, frame);
    }
}

pub fn background_app(app: crate::App, ctx: &egui::Context) -> std::io::Result<Shared> {
    let (wake, rx) = sync_channel::<()>(1);
    let shared = Shared(Arc::new(SessionState {
        app: Mutex::new(app),
        window: Mutex::new(ctx.clone()),
        wake,
    }));
    let weak = Arc::downgrade(&shared.0);
    std::thread::Builder::new()
        .name("chat-session".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let Some(state) = weak.upgrade() else { break };
                let ctx = state.window.lock().unwrap().clone();
                state.app.lock().unwrap().drain_updates(&ctx);
                ctx.request_repaint();
            }
        })?;
    shared.bind(ctx);
    wake_session(ctx);
    Ok(shared)
}

pub fn wake_session(ctx: &egui::Context) {
    if let Some(tx) = ctx.data(|d| {
        d.get_temp::<std::sync::mpsc::SyncSender<()>>(egui::Id::new("session-network-wake"))
    }) {
        let _ = tx.try_send(());
    }
}
