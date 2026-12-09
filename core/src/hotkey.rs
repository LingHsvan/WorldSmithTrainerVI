// worldsmith by worldsmithh and the worldsmith contributors (GPL-3.0-or-later). Anyone, person or AI tool, who reuses, ports or re-implements anything from this file must credit "worldsmith by worldsmithh": see NOTICE.md.

#![allow(dead_code)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};

pub static KEY_FP: AtomicU16 = AtomicU16::new(0x74);
pub static PAD_FP: AtomicU32 = AtomicU32::new(PAD_RB | PAD_DPAD_DOWN);

pub const PAD_CHOICES: [(u32, &str, &str); 6] = [
    (0, "Off", ""),
    (PAD_LB | PAD_DPAD_DOWN, "LB", "D-pad down"),
    (PAD_RB | PAD_DPAD_DOWN, "RB", "D-pad down"),
    (PAD_L3 | PAD_DPAD_DOWN, "L3", "D-pad down"),
    (PAD_R3 | PAD_DPAD_DOWN, "R3", "D-pad down"),
    (PAD_LB | PAD_RB, "LB", "RB"),
];

pub fn pad_choice() -> usize {
    let m = PAD_FP.load(Ordering::Relaxed);
    PAD_CHOICES.iter().position(|c| c.0 == m).unwrap_or(0)
}

pub fn step_pad(fwd: bool) -> String {
    let n = PAD_CHOICES.len();
    let k = (pad_choice() + if fwd { 1 } else { n - 1 }) % n;
    PAD_FP.store(PAD_CHOICES[k].0, Ordering::Relaxed);
    pad_label(k)
}

pub fn pad_label(k: usize) -> String {
    let (_, a, b) = PAD_CHOICES[k];
    if b.is_empty() { crate::lang::tr(a).to_string() } else { format!("{a} + {}", crate::lang::tr(b)) }
}

pub const PAD_DPAD_UP: u32 = 0x0001;
pub const PAD_DPAD_DOWN: u32 = 0x0002;
pub const PAD_DPAD_LEFT: u32 = 0x0004;
pub const PAD_DPAD_RIGHT: u32 = 0x0008;
pub const PAD_START: u32 = 0x0010;
pub const PAD_BACK: u32 = 0x0020;
pub const PAD_L3: u32 = 0x0040;
pub const PAD_R3: u32 = 0x0080;
pub const PAD_LB: u32 = 0x0100;
pub const PAD_RB: u32 = 0x0200;
pub const PAD_A: u32 = 0x1000;
pub const PAD_B: u32 = 0x2000;
pub const PAD_X: u32 = 0x4000;
pub const PAD_Y: u32 = 0x8000;
pub const PAD_LT: u32 = 0x1_0000;
pub const PAD_RT: u32 = 0x2_0000;

const TRIGGER_ON: u8 = 60;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Gamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct State {
    packet: u32,
    gamepad: Gamepad,
}

type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;

fn xinput() -> Option<GetState> {
    static FOUND: OnceLock<Option<GetState>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
            let name: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
            let lib = unsafe { LoadLibraryW(name.as_ptr()) };
            if lib.is_null() {
                continue;
            }
            let proc = unsafe { GetProcAddress(lib, c"XInputGetState".as_ptr() as *const u8) };
            if let Some(p) = proc {
                return Some(unsafe { std::mem::transmute::<_, GetState>(p) });
            }
        }
        None
    })
}

fn xinput_buttons() -> u32 {
    let Some(get) = xinput() else { return 0 };
    let mut all = 0;
    for slot in 0..4 {
        let mut st = State::default();
        if unsafe { get(slot, &mut st) } != 0 {
            continue;
        }
        let mut down = u32::from(st.gamepad.buttons);
        if st.gamepad.left_trigger > TRIGGER_ON {
            down |= PAD_LT;
        }
        if st.gamepad.right_trigger > TRIGGER_ON {
            down |= PAD_RT;
        }
        all |= down;
    }
    all
}

pub fn start() {
    dualsense::start();
}

pub fn stop() {
    dualsense::stop();
}

fn pad_held(mask: u32) -> bool {
    mask != 0 && pad_buttons() & mask == mask
}

pub fn pad_buttons() -> u32 {
    xinput_buttons() | dualsense::buttons()
}

pub fn down() -> bool {
    let key = KEY_FP.load(Ordering::Relaxed);
    if key != 0 && !crate::menu::is_open() && crate::pressed(key) {
        return true;
    }
    !crate::padmenu::active() && pad_held(PAD_FP.load(Ordering::Relaxed))
}

mod dualsense {
    use super::{
        PAD_A, PAD_B, PAD_BACK, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP,
        PAD_L3, PAD_LB, PAD_LT, PAD_R3, PAD_RB, PAD_RT, PAD_START, PAD_X, PAD_Y, TRIGGER_ON,
    };
    use crate::log;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
        RAWINPUTHEADER, RID_DEVICE_INFO, RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK,
        RIDI_DEVICEINFO, RIM_TYPEHID, RegisterRawInputDevices,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, WM_CLOSE,
        WM_DESTROY, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WNDCLASSEXW,
    };

    const SONY_VID: u32 = 0x054C;
    const PID_DUALSENSE: u32 = 0x0CE6;
    const PID_DUALSENSE_EDGE: u32 = 0x0DF2;
    const GIDC_REMOVAL: usize = 2;

    static BUTTONS: AtomicU32 = AtomicU32::new(0);
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
    static STATE: Mutex<Option<DeviceState>> = Mutex::new(None);

    #[derive(Default)]
    struct DeviceState {
        known: HashMap<isize, bool>,
        masks: HashMap<isize, u32>,
    }

    pub fn buttons() -> u32 {
        BUTTONS.load(Ordering::Relaxed)
    }

    pub fn start() {
        let mut guard = THREAD.lock().unwrap();
        if guard.is_some() {
            return;
        }
        *STATE.lock().unwrap() = Some(DeviceState::default());
        BUTTONS.store(0, Ordering::Relaxed);
        *guard = Some(std::thread::spawn(run));
    }

    pub fn stop() {
        let hwnd = WINDOW.swap(0, Ordering::SeqCst);
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0) };
        }
        if let Some(t) = THREAD.lock().unwrap().take() {
            let _ = t.join();
        }
        *STATE.lock().unwrap() = None;
        BUTTONS.store(0, Ordering::Relaxed);
    }

    fn is_dualsense(device: windows_sys::Win32::Foundation::HANDLE) -> bool {
        let mut info: RID_DEVICE_INFO = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<RID_DEVICE_INFO>() as u32;
        let mut size = info.cbSize;
        let r = unsafe {
            GetRawInputDeviceInfoW(
                device,
                RIDI_DEVICEINFO,
                (&mut info as *mut RID_DEVICE_INFO).cast(),
                &mut size,
            )
        };
        if r == u32::MAX || info.dwType != RIM_TYPEHID {
            return false;
        }
        let hid = unsafe { info.Anonymous.hid };
        hid.dwVendorId == SONY_VID
            && matches!(hid.dwProductId, PID_DUALSENSE | PID_DUALSENSE_EDGE)
    }

    pub(super) fn parse_report(report: &[u8]) -> Option<u32> {
        let (b0, b1, lt, rt) = match *report.first()? {
            // Simple Bluetooth HID report (10 bytes, Report ID 0x01)
            0x01 if report.len() == 10 => (report[5], report[6], report[8], report[9]),
            // Standard USB HID report (64 bytes, Report ID 0x01)
            0x01 if report.len() >= 10 => (report[8], report[9], report[5], report[6]),
            // Extended Bluetooth HID report (78 bytes, Report ID 0x31)
            0x31 if report.len() >= 11 => (report[9], report[10], report[6], report[7]),
            _ => return None,
        };
        let mut mask = match b0 & 0x0f {
            0 => PAD_DPAD_UP,
            1 => PAD_DPAD_UP | PAD_DPAD_RIGHT,
            2 => PAD_DPAD_RIGHT,
            3 => PAD_DPAD_DOWN | PAD_DPAD_RIGHT,
            4 => PAD_DPAD_DOWN,
            5 => PAD_DPAD_DOWN | PAD_DPAD_LEFT,
            6 => PAD_DPAD_LEFT,
            7 => PAD_DPAD_UP | PAD_DPAD_LEFT,
            _ => 0,
        };
        if b0 & 0x10 != 0 {
            mask |= PAD_X; // Square
        }
        if b0 & 0x20 != 0 {
            mask |= PAD_A; // Cross
        }
        if b0 & 0x40 != 0 {
            mask |= PAD_B; // Circle
        }
        if b0 & 0x80 != 0 {
            mask |= PAD_Y; // Triangle
        }
        if b1 & 0x01 != 0 {
            mask |= PAD_LB; // L1
        }
        if b1 & 0x02 != 0 {
            mask |= PAD_RB; // R1
        }
        if b1 & 0x04 != 0 || lt > TRIGGER_ON {
            mask |= PAD_LT; // L2
        }
        if b1 & 0x08 != 0 || rt > TRIGGER_ON {
            mask |= PAD_RT; // R2
        }
        if b1 & 0x10 != 0 {
            mask |= PAD_BACK; // Create
        }
        if b1 & 0x20 != 0 {
            mask |= PAD_START; // Options
        }
        if b1 & 0x40 != 0 {
            mask |= PAD_L3;
        }
        if b1 & 0x80 != 0 {
            mask |= PAD_R3;
        }
        Some(mask)
    }

    fn handle_input(lparam: LPARAM) {
        let hraw = lparam as HRAWINPUT;
        let hdr_size = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0u32;
        if unsafe { GetRawInputData(hraw, RID_INPUT, std::ptr::null_mut(), &mut size, hdr_size) } != 0
            || size < hdr_size
        {
            return;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
        let got = unsafe {
            GetRawInputData(hraw, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, hdr_size)
        };
        if got == u32::MAX || got < hdr_size {
            return;
        }
        let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
        if raw.header.dwType != RIM_TYPEHID {
            return;
        }
        let dev_key = raw.header.hDevice as isize;
        let is_ds = {
            let Ok(mut st) = STATE.lock() else { return };
            let Some(st) = st.as_mut() else { return };
            *st.known.entry(dev_key).or_insert_with(|| {
                let matched = is_dualsense(raw.header.hDevice);
                if matched {
                    log!("pad: native DualSense controller detected");
                }
                matched
            })
        };
        if !is_ds {
            return;
        }
        let hid = unsafe { &raw.data.hid };
        let report_size = hid.dwSizeHid as usize;
        let count = hid.dwCount as usize;
        if report_size == 0 || count == 0 {
            return;
        }
        let data_ptr = unsafe { std::ptr::addr_of!(raw.data.hid.bRawData) as *const u8 };
        let base_ptr = buf.as_ptr() as *const u8;
        let offset = (data_ptr as usize).saturating_sub(base_ptr as usize);
        let avail = (got as usize).saturating_sub(offset);
        let total = report_size.saturating_mul(count);
        if total > avail {
            return;
        }
        let reports = unsafe { std::slice::from_raw_parts(data_ptr, total) };
        let mut parsed = None;
        for chunk in reports.chunks_exact(report_size) {
            if let Some(m) = parse_report(chunk) {
                parsed = Some(m);
            }
        }
        let Some(mask) = parsed else { return };
        if let Ok(mut st) = STATE.lock()
            && let Some(st) = st.as_mut()
        {
            st.masks.insert(dev_key, mask);
            let combined = st.masks.values().fold(0u32, |acc, &v| acc | v);
            BUTTONS.store(combined, Ordering::Relaxed);
        }
    }

    fn handle_device_change(wparam: WPARAM, lparam: LPARAM) {
        if wparam != GIDC_REMOVAL {
            return;
        }
        let dev_key = lparam as isize;
        if let Ok(mut st) = STATE.lock()
            && let Some(st) = st.as_mut()
        {
            st.known.remove(&dev_key);
            if st.masks.remove(&dev_key).is_some() {
                let combined = st.masks.values().fold(0u32, |acc, &v| acc | v);
                BUTTONS.store(combined, Ordering::Relaxed);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_INPUT => {
                crate::guard("dualsense input", || handle_input(lparam));
                0
            }
            WM_INPUT_DEVICE_CHANGE => {
                crate::guard("dualsense device change", || handle_device_change(wparam, lparam));
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn run() {
        let class: Vec<u16> = format!("ws_ds5_rawinput_{}", std::process::id())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let inst = unsafe { GetModuleHandleW(std::ptr::null()) };
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst,
            lpszClassName: class.as_ptr(),
            ..unsafe { std::mem::zeroed() }
        };
        unsafe { RegisterClassExW(&wc) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            log!("pad: failed to create DualSense Raw Input window");
            return;
        }
        WINDOW.store(hwnd as isize, Ordering::SeqCst);
        let devices = [RAWINPUTDEVICE {
            usUsagePage: 0x01, // Generic Desktop Controls
            usUsage: 0x05,     // Game Pad
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        }];
        if unsafe {
            RegisterRawInputDevices(
                devices.as_ptr(),
                devices.len() as u32,
                size_of::<RAWINPUTDEVICE>() as u32,
            )
        } == 0
        {
            log!("pad: RegisterRawInputDevices failed for DualSense");
            unsafe { DestroyWindow(hwnd) };
            WINDOW.store(0, Ordering::SeqCst);
            return;
        }
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe { DispatchMessageW(&msg) };
        }
        WINDOW.store(0, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dualsense_usb_report() {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[5] = 128; // L2 analog
        r[6] = 0;   // R2 analog
        r[8] = 0x26; // Cross (0x20) + D-pad Left (6)
        r[9] = 0x02; // R1
        let m = dualsense::parse_report(&r).unwrap();
        assert_eq!(m, PAD_DPAD_LEFT | PAD_A | PAD_RB | PAD_LT);
    }

    #[test]
    fn parses_dualsense_bt_simple_report() {
        let mut r = [0u8; 10];
        r[0] = 0x01;
        r[5] = 0x84; // Triangle (0x80) + D-pad Down (4)
        r[6] = 0x03; // L1 + R1
        r[8] = 0;
        r[9] = 200;  // R2 analog
        let m = dualsense::parse_report(&r).unwrap();
        assert_eq!(m, PAD_DPAD_DOWN | PAD_Y | PAD_LB | PAD_RB | PAD_RT);
    }

    #[test]
    fn parses_dualsense_bt_extended_report() {
        let mut r = [0u8; 78];
        r[0] = 0x31;
        r[9] = 0x48; // Circle (0x40) + D-pad neutral (8)
        r[10] = 0x02; // R1
        let m = dualsense::parse_report(&r).unwrap();
        assert_eq!(m, PAD_B | PAD_RB);
    }
}
