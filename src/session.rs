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
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        limit_texture_size(input);
    }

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

pub(crate) fn limit_texture_size(input: &mut egui::RawInput) {
    // egui sizes its font atlas from the renderer's largest supported texture.
    // Our inline images and icon fit within 2048 even on high-DPI displays.
    if let Some(side) = &mut input.max_texture_side {
        *side = (*side).min(2048);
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
            let mut retry_at: Option<std::time::Instant> = None;
            loop {
                if let Some(next) = retry_at {
                    let wait = next.saturating_duration_since(std::time::Instant::now());
                    if matches!(
                        rx.recv_timeout(wait),
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                    ) {
                        break;
                    }
                } else if rx.recv().is_err() {
                    break;
                }
                let Some(state) = weak.upgrade() else { break };
                let ctx = state.window.lock().unwrap().clone();
                let mut app = state.app.lock().unwrap();
                app.drain_updates(&ctx);
                if app
                    .retry_at
                    .is_some_and(|deadline| std::time::Instant::now() >= deadline)
                {
                    let jid = app.account.parse().expect("validated session JID");
                    app.notice = "Reconnecting...".into();
                    app.start_attempt(jid, &ctx);
                }
                retry_at = app.retry_at;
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
