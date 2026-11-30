//! Opt-in desktop release-profile smoke test using the native renderer and synthetic messages.
use super::*;
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindowAsync};
#[cfg(windows)]
use winit::platform::windows::EventLoopBuilderExtWindows;
#[cfg(target_os = "linux")]
use winit::platform::x11::EventLoopBuilderExtX11;

static FETCHES: AtomicUsize = AtomicUsize::new(0);

fn fixture(_: &str, gif: bool) -> Option<Preview> {
    FETCHES.fetch_add(1, Ordering::Relaxed);
    if !gif {
        return Some(Preview::Card(
            "Fleet bulletin".into(),
            "Updated fleet schedule".into(),
        ));
    }
    static BYTES: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let mut data = Vec::new();
        {
            let mut enc =
                gif::Encoder::new(&mut data, 720, 640, &[0, 20, 40, 230, 160, 90]).unwrap();
            for index in [0, 1, 0, 1] {
                enc.write_frame(&gif::Frame {
                    width: 720,
                    height: 640,
                    delay: 8,
                    dispose: gif::DisposalMethod::Previous,
                    buffer: vec![index; 720 * 640].into(),
                    ..Default::default()
                })
                .unwrap();
            }
        }
        data.resize(1_900_000, 0);
        data
    });
    let data: Arc<[u8]> = BYTES.as_slice().into();
    let (image, _) = Animation::new(data.clone())?.frame()?;
    Some(Preview::Gif(data, image))
}

struct Profile {
    app: crate::App,
    start: Instant,
    duration: Duration,
    #[cfg(windows)]
    hwnd: isize,
    hid: bool,
    restored: bool,
    animated: bool,
    cache_peak: usize,
}
impl eframe::App for Profile {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        crate::session::limit_texture_size(input);
        let t = self.start.elapsed().as_secs_f32();
        input.focused = !(8.0..9.0).contains(&t);
        if (1.0..7.0).contains(&t) {
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(470., 260.)));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., 36.),
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let t = self.start.elapsed().as_secs_f32();
        self.app.selected = Some(if (4.0..7.0).contains(&t) { 1 } else { 0 });
        self.app.update(ctx, frame);
        let media = &self.app.media;
        self.animated |= media.player.as_ref().is_some_and(|p| p.frames > 1);
        self.cache_peak = self
            .cache_peak
            .max(media.cache.values().map(|c| c.content.bytes()).sum());
        if t >= 8.0 && !self.hid {
            self.hid = true;
            #[cfg(windows)]
            let hwnd = self.hwnd;
            #[cfg(target_os = "linux")]
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            #[cfg(windows)]
            unsafe {
                ShowWindowAsync(hwnd as _, SW_HIDE);
            }
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                #[cfg(target_os = "linux")]
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                #[cfg(windows)]
                unsafe {
                    ShowWindowAsync(hwnd as _, SW_SHOWNOACTIVATE);
                }
                ctx.request_repaint();
            });
        }
        if t >= 9.1 {
            self.restored = true;
        }
        if self.start.elapsed() >= self.duration {
            assert!(self.hid && self.restored && self.animated);
            assert!(self.cache_peak > 4 * 1024 * 1024 && self.cache_peak <= CACHE_LIMIT);
            println!(
                "Preview requests: {}, peak preview cache: {} bytes",
                FETCHES.load(Ordering::Relaxed),
                self.cache_peak
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(40));
    }
}

#[test]
#[ignore = "opens a native window for release memory profiling"]
fn native_preview_memory() {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([920., 620.])
            .with_active(false),
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "Gewnabber preview memory check",
        opts,
        Box::new(|_cc| {
            let mut app = crate::App {
                online: true,
                ..Default::default()
            };
            app.media.fixture = Some(fixture);
            for r in 0..crate::LIMIT {
                let jid = crate::address(&format!("fleet{r}"), "conference.example.org").unwrap();
                let i = app.chat(jid, true).unwrap();
                for n in 0..crate::storage::BUFFER_LIMIT {
                    let ext = if n % 3 == 0 { "html" } else { "gif" };
                    app.chats[i].append(
                        Some("Pilot".into()),
                        format!(
                            "Fleet update {} https://example.org/{r}/{n}.{ext}",
                            "readback ".repeat(20)
                        ),
                    );
                }
                app.chats[i].ready = true;
            }
            #[cfg(windows)]
            let RawWindowHandle::Win32(w) = _cc.window_handle()?.as_raw() else {
                unreachable!()
            };
            Ok(Box::new(Profile {
                app,
                start: Instant::now(),
                duration: Duration::from_secs(
                    std::env::var("GEWNABBER_PROFILE_SECONDS")
                        .ok()
                        .and_then(|seconds| seconds.parse::<u64>().ok())
                        .unwrap_or(11)
                        .max(11),
                ),
                #[cfg(windows)]
                hwnd: w.hwnd.get(),
                hid: false,
                restored: false,
                animated: false,
                cache_peak: 0,
            }))
        }),
    )
    .unwrap();
}
