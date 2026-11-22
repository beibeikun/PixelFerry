use anyhow::{ensure, Context, Result};
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::Path,
    ptr,
    sync::mpsc::{channel, Receiver, Sender},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW, NIF_ICON,
            NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        },
        WindowsAndMessaging::*,
    },
};

const TRAY_MESSAGE: u32 = WM_APP + 37;
const OPEN: usize = 1;
const QUIT: usize = 2;

#[derive(Debug)]
pub(super) enum Event {
    Save,
    Quit,
}

pub(super) struct Tray {
    hwnd: HWND,
    state: Box<State>,
    pub events: Receiver<Event>,
}

struct State {
    signal: Sender<Event>,
    property: Vec<u16>,
    taskbar_created: u32,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn property(root: &Path) -> Vec<u16> {
    wide(&format!("PixelFerryEditor:{}", crate::ipc::pipe_name(root)))
}

pub(super) fn window_id(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

impl Tray {
    pub fn new(window: &Window, root: &Path) -> Result<Self> {
        let hwnd = window_id(window).context("无法访问主窗口")? as HWND;
        let (signal, events) = channel();
        let state = Box::new(State {
            signal,
            property: property(root),
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        });
        unsafe {
            ensure!(
                SetPropW(hwnd, state.property.as_ptr(), hwnd) != 0,
                "无法注册 PixelFerry 窗口"
            );
            if SetWindowSubclass(
                hwnd,
                Some(window_proc),
                1,
                (&*state as *const State) as usize,
            ) == 0
            {
                RemovePropW(hwnd, state.property.as_ptr());
                anyhow::bail!("无法注册托盘消息");
            }
        }
        let tray = Self {
            hwnd,
            state,
            events,
        };
        ensure!(notify_icon(hwnd, NIM_ADD), "无法创建 PixelFerry 托盘图标");
        Ok(tray)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        notify_icon(self.hwnd, NIM_DELETE);
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(window_proc), 1);
            RemovePropW(self.hwnd, self.state.property.as_ptr());
        }
    }
}

fn notify_icon(hwnd: HWND, op: u32) -> bool {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    let name = wide("PixelFerry · 像素渡轮");
    data.szTip[..name.len()].copy_from_slice(&name);
    unsafe {
        data.hIcon = LoadIconW(GetModuleHandleW(ptr::null()), ptr::without_provenance(1));
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        Shell_NotifyIconW(op, &data) != 0
    }
}

pub(crate) fn activate_existing(root: &Path) {
    unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> i32 {
        if unsafe { GetPropW(hwnd, data as *const u16) }.is_null() {
            return 1;
        }
        unsafe {
            ShowWindowAsync(hwnd, SW_SHOW);
            ShowWindowAsync(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        0
    }
    let name = property(root);
    unsafe { EnumWindows(Some(find), name.as_ptr() as LPARAM) };
}

fn hide(hwnd: HWND) {
    unsafe { ShowWindow(hwnd, SW_HIDE) };
}

fn open(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    state: usize,
) -> LRESULT {
    // The subclass is installed and removed on the GPUI window's thread.
    let state = unsafe { &*(state as *const State) };
    if state.taskbar_created != 0 && msg == state.taskbar_created {
        notify_icon(hwnd, NIM_ADD);
    } else if msg == WM_CLOSE {
        hide(hwnd);
        let _ = state.signal.send(Event::Save);
        return 0;
    } else if msg == TRAY_MESSAGE {
        match l as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => open(hwnd),
            WM_RBUTTONUP | WM_CONTEXTMENU => match tray_menu(hwnd) {
                OPEN => open(hwnd),
                QUIT => {
                    let _ = state.signal.send(Event::Quit);
                }
                _ => {}
            },
            _ => {}
        }
        return 0;
    } else if msg == WM_NCDESTROY {
        notify_icon(hwnd, NIM_DELETE);
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_proc), 1);
            RemovePropW(hwnd, state.property.as_ptr());
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

fn tray_menu(hwnd: HWND) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        AppendMenuW(menu, MF_STRING, OPEN, wide("打开 PixelFerry").as_ptr());
        AppendMenuW(menu, MF_STRING, QUIT, wide("完全退出").as_ptr());
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        command as usize
    }
}

pub(super) fn apply_titlebar(window: &Window, light: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

    if let Some(hwnd) = window_id(window) {
        let dark = i32::from(!light);
        unsafe {
            DwmSetWindowAttribute(
                hwnd as HWND,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast(),
                std::mem::size_of_val(&dark) as u32,
            );
        }
    }
}

pub(super) fn visible(window: &Window) -> bool {
    window_id(window).is_some_and(|hwnd| unsafe {
        IsWindowVisible(hwnd as HWND) != 0 && IsIconic(hwnd as HWND) == 0
    })
}
