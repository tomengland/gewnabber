//! Raise a minimized native Wayland window even when it receives no frame callbacks.
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::sync::Mutex;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1 as token, xdg_activation_v1::XdgActivationV1,
};

struct Activation {
    queue: EventQueue<TokenState>,
    protocol: Option<XdgActivationV1>,
    surface: WlSurface,
}
static WINDOW: Mutex<Option<Activation>> = Mutex::new(None);

#[derive(Default)]
struct TokenState(Option<String>);

wayland_client::delegate_noop!(TokenState: ignore XdgActivationV1);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for TokenState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<token::XdgActivationTokenV1, ()> for TokenState {
    fn event(
        state: &mut Self,
        _: &token::XdgActivationTokenV1,
        event: token::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let token::Event::Done { token } = event {
            state.0 = Some(token);
        }
    }
}

pub fn install(cc: &eframe::CreationContext<'_>) {
    let (Ok(display), Ok(window)) = (cc.display_handle(), cc.window_handle()) else {
        return;
    };
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) =
        (display.as_raw(), window.as_raw())
    else {
        return;
    };
    // eframe owns both handles. Tray::drop removes this registration before
    // eframe destroys its window; the mutex serializes removal with callbacks.
    let conn = Connection::from_backend(unsafe {
        Backend::from_foreign_display(display.display.as_ptr().cast())
    });
    let Ok(id) =
        (unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) })
    else {
        return;
    };
    let Ok(surface) = WlSurface::from_id(&conn, id) else {
        return;
    };
    let Ok((globals, queue)) = registry_queue_init::<TokenState>(&conn) else {
        return;
    };
    let protocol = globals.bind(&queue.handle(), 1..=1, ()).ok();
    *WINDOW.lock().unwrap() = Some(Activation {
        protocol,
        queue,
        surface,
    });
}

pub fn activate(provided: Option<String>) {
    let mut guard = WINDOW.lock().unwrap();
    let Some(window) = guard.as_mut() else { return };
    let Some(protocol) = &window.protocol else {
        return;
    };
    let token = provided.or_else(|| {
        let request = protocol.get_activation_token(&window.queue.handle(), ());
        request.set_app_id("gewnabber".into());
        request.set_surface(&window.surface);
        request.commit();
        let mut result = TokenState::default();
        let reply = window.queue.roundtrip(&mut result);
        request.destroy();
        reply.ok()?;
        result.0
    });
    if let Some(token) = token {
        protocol.activate(token, &window.surface);
        let _ = window.queue.flush();
    }
}
pub fn remove() {
    if let Some(window) = WINDOW.lock().unwrap().take() {
        // winit defers surface destruction until its event loop next runs.
        // Unmap after the final paint, before the main thread sleeps in the tray.
        if super::waiting_for_window() {
            window.surface.attach(None, 0, 0);
            window.surface.commit();
        }
        if let Some(protocol) = window.protocol {
            protocol.destroy();
        }
        let _ = window.queue.flush();
    }
}
