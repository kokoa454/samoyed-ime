use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub(crate) const INSTALL_BUTTON_ID: usize = 1001;

pub(crate) const UNINSTALL_BUTTON_ID: usize = 1002;

pub(crate) const OPERATION_COMPLETE: u32 = WM_APP + 1;

pub(crate) const OPERATION_PROGRESS: u32 = WM_APP + 2;

pub(crate) const PROGRESS_TIMER_ID: usize = 1;

pub(crate) const PROGRESS_TIMER_INTERVAL_MS: u32 = 16;

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) const WINDOW_WIDTH: i32 = 780;

pub(crate) const WINDOW_HEIGHT: i32 = 530;
