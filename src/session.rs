use eframe::egui;

// Tray windows can stop receiving frames while XMPP events continue arriving.
pub fn background_app(
    app: crate::App,
    ctx: &egui::Context,
) -> std::io::Result<impl eframe::App + use<>> {
    use std::sync::{Arc, Mutex, mpsc::sync_channel};
    struct Shared(Arc<Mutex<crate::App>>, egui::Context);
    impl Drop for Shared {
        fn drop(&mut self) {
            self.1.data_mut(|d| {
                d.remove::<std::sync::mpsc::SyncSender<()>>(egui::Id::new("session-network-wake"))
            });
        }
    }
    impl eframe::App for Shared {
        fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
            crate::network::disconnect();
            #[cfg(target_os = "linux")]
            crate::desktop::remove_wayland();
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
        .name("chat-session".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let Some(app) = weak.upgrade() else { break };
                app.lock().unwrap().drain_updates(&worker_ctx);
            }
        })?;
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("session-network-wake"), tx));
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
