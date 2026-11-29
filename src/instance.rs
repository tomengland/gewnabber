//! Elect the owner before opening storage, the tray, or a Jabber session.
#[cfg(windows)]
mod platform {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        io,
        os::windows::io::{FromRawHandle, OwnedHandle},
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM},
            System::Threading::CreateMutexW,
            UI::{
                Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
                WindowsAndMessaging::{
                    AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowThreadProcessId,
                    PostMessageW, RemovePropW, SetPropW, WM_APP, WM_NCDESTROY,
                },
            },
        },
        core::w,
    };

    pub struct Instance {
        _mutex: OwnedHandle,
    }
    const ACTIVATE: u32 = WM_APP + 40;

    unsafe extern "system" fn activation_proc(
        hwnd: HWND,
        msg: u32,
        wp: usize,
        lp: isize,
        id: usize,
        _: usize,
    ) -> isize {
        if msg == ACTIVATE {
            crate::tray::restore(hwnd);
            if wp == 1 {
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                unsafe {
                    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
                    SetForegroundWindow(hwnd);
                    SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                }
            }
            return 0;
        }
        unsafe {
            if msg == WM_NCDESTROY {
                RemovePropW(hwnd, w!("Gewnabber.PrimaryWindow"));
                RemoveWindowSubclass(hwnd, Some(activation_proc), id);
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
    }

    unsafe extern "system" fn find_window(hwnd: HWND, result: LPARAM) -> i32 {
        unsafe {
            if !GetPropW(hwnd, w!("Gewnabber.PrimaryWindow")).is_null() {
                *(result as *mut HWND) = hwnd;
                return 0;
            }
        }
        1
    }

    pub fn restore_primary() {
        let mut window: HWND = ptr::null_mut();
        unsafe {
            EnumWindows(Some(find_window), (&raw mut window) as LPARAM);
            if !window.is_null() {
                PostMessageW(window, ACTIVATE, 1, 0);
            }
        }
    }

    impl Instance {
        pub fn acquire() -> io::Result<Option<Self>> {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                // The named object's lifetime is the election. Even an abnormal exit
                // closes its handle, so there is no stale lock to clear on restart.
                let handle =
                    unsafe { CreateMutexW(ptr::null(), 0, w!("Local\\Gewnabber.Primary")) };
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
                if !existing {
                    return Ok(Some(Self { _mutex: handle }));
                }
                drop(handle);
                let mut window: HWND = ptr::null_mut();
                unsafe {
                    EnumWindows(Some(find_window), (&raw mut window) as LPARAM);
                }
                if !window.is_null() {
                    unsafe {
                        let mut pid = 0;
                        GetWindowThreadProcessId(window, &mut pid);
                        if pid != 0 {
                            AllowSetForegroundWindow(pid);
                        }
                        if PostMessageW(window, ACTIVATE, 0, 0) != 0 {
                            return Ok(None);
                        }
                    }
                }
                // A concurrent launch may still be creating its native window.
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Gewnabber is already starting",
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }

        pub fn attach(&self, cc: &eframe::CreationContext<'_>) -> io::Result<()> {
            let RawWindowHandle::Win32(handle) =
                cc.window_handle().map_err(io::Error::other)?.as_raw()
            else {
                return Err(io::Error::other("Expected a Windows window"));
            };
            let hwnd = handle.hwnd.get() as HWND;
            if unsafe { SetWindowSubclass(hwnd, Some(activation_proc), 1, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if unsafe { SetPropW(hwnd, w!("Gewnabber.PrimaryWindow"), 1usize as _) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

#[cfg(unix)]
mod platform {
    use eframe::egui::ViewportCommand;
    use std::{
        fs::{self, File, TryLockError},
        io,
        os::unix::{fs::DirBuilderExt, net::UnixDatagram},
        thread,
        time::{Duration, Instant},
    };

    pub struct Instance {
        _lock: File,
        listener: UnixDatagram,
    }

    impl Instance {
        pub fn acquire() -> io::Result<Option<Self>> {
            let root = super::super::preference_file("")
                .ok_or_else(|| io::Error::other("Missing application directory"))?;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&root)?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(root.join("instance.lock"))?;
            let socket = root.join("activate.sock");
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match lock.try_lock() {
                    Ok(()) => {
                        // Only the lock owner may replace an endpoint left by an earlier run.
                        match fs::remove_file(&socket) {
                            Ok(()) => (),
                            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                            Err(e) => return Err(e),
                        }
                        return Ok(Some(Self {
                            _lock: lock,
                            listener: UnixDatagram::bind(&socket)?,
                        }));
                    }
                    Err(TryLockError::Error(e)) => return Err(e),
                    Err(TryLockError::WouldBlock) => (),
                }
                let sender = UnixDatagram::unbound()?;
                sender.set_nonblocking(true)?;
                match sender.send_to(b"open", &socket) {
                    Ok(_) => return Ok(None),
                    Err(e) if Instant::now() >= deadline => return Err(e),
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            }
        }

        pub fn attach(&self, cc: &eframe::CreationContext<'_>) -> io::Result<()> {
            let listener = self.listener.try_clone()?;
            let ctx = cc.egui_ctx.clone();
            thread::Builder::new()
                .name("window-activation".into())
                .spawn(move || {
                    let mut buf = [0; 8];
                    while let Ok(len) = listener.recv(&mut buf) {
                        if &buf[..len] == b"open" {
                            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                            ctx.send_viewport_cmd(ViewportCommand::Focus);
                        }
                    }
                })?;
            Ok(())
        }
    }
}

pub use platform::Instance;
#[cfg(windows)]
pub use platform::restore_primary;
