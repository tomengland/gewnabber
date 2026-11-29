use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const CALLBACK: u32 = WM_APP + 39;
const ICON_ID: u32 = 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn add(hwnd: HWND) -> bool {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = CALLBACK;
    let mut tip = [0u16; 128];
    for (slot, unit) in tip.iter_mut().zip("Gewnabber".encode_utf16()) {
        *slot = unit;
    }
    data.szTip = tip;
    // LR_SHARED keeps this resource valid for the lifetime of the process.
    unsafe {
        data.hIcon = LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            1usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        ) as HICON;
        if data.hIcon.is_null() {
            return false;
        }
        Shell_NotifyIconW(NIM_ADD, &data) != 0
    }
}

pub fn install(cc: &eframe::CreationContext<'_>) -> bool {
    let Ok(handle) = cc.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return false;
    };
    let hwnd = window.hwnd.get() as HWND;
    // Install and remove the subclass on the window's own UI thread.
    unsafe {
        let restart = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        if !add(hwnd) {
            return false;
        }
        if SetWindowSubclass(hwnd, Some(window_proc), ICON_ID as usize, restart as usize) == 0 {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            return false;
        }
    }
    true
}

pub(crate) fn restore(hwnd: HWND) {
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

fn remove(hwnd: HWND) {
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
        RemoveWindowSubclass(hwnd, Some(window_proc), ICON_ID as usize);
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            restore(hwnd);
            return;
        }
        AppendMenuW(popup, MF_STRING, OPEN, wide("Open Gewnabber").as_ptr());
        AppendMenuW(popup, MF_STRING, QUIT, wide("Quit Gewnabber").as_ptr());
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(popup);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match choice as usize {
            OPEN => restore(hwnd),
            QUIT => {
                remove(hwnd);
                restore(hwnd);
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    restart: usize,
) -> LRESULT {
    match message {
        WM_CLOSE => {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            return 0;
        }
        CALLBACK if wp == ICON_ID as usize => {
            match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT => restore(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            return 0;
        }
        WM_NCDESTROY => remove(hwnd),
        m if restart != 0 && m == restart as u32 => {
            if !add(hwnd) {
                remove(hwnd);
                restore(hwnd);
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}
