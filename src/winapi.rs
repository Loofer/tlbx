#![allow(unused_imports)]

pub use std::cell::RefCell;
pub use std::ffi::OsStr;
pub use std::os::windows::ffi::OsStrExt;

pub use windows::core::{w, PCWSTR};
pub use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
pub use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush,
    DeleteObject, DrawTextW, EndPaint, GetMonitorInfoW, GetStockObject, InvalidateRect,
    MonitorFromWindow, RoundRect, ScreenToClient, SelectObject, SetBkMode, SetTextColor,
    SetWindowRgn,
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, NULL_BRUSH, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
pub use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
pub use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
pub use windows::Win32::UI::Accessibility::{
    SetWinEventHook, UnhookWinEvent, CUIAutomation, IUIAutomation, IUIAutomationElement,
    TreeScope_Children, TreeScope_Descendants, UIA_AutomationIdPropertyId, HWINEVENTHOOK,
    WINEVENTPROC,
};
pub use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
pub use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, TrackMouseEvent, MOD_ALT, MOD_CONTROL, MOD_SHIFT, TME_LEAVE,
    TRACKMOUSEEVENT, VK_ESCAPE, ReleaseCapture, SetCapture,
};
pub use windows::Win32::Storage::FileSystem::{SearchPathW, FILE_ATTRIBUTE_NORMAL};
pub use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
pub use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
pub use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject, INFINITE};
pub use windows::Win32::UI::Shell::{
    ShellExecuteW, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
};
pub use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx,
    FindWindowExW,
    FindWindowW, GetAncestor, GetClientRect, GetMessageW, GetParent,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, KillTimer,
    LoadCursorW, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetForegroundWindow, SetParent, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage,
    DI_NORMAL, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, GA_ROOT, GWL_EXSTYLE, GWL_STYLE,
    HTCAPTION, HTCLIENT,
    HWND_TOPMOST, IDC_ARROW,
    MB_OK, MSG, OBJID_WINDOW, SWP_NOACTIVATE, WS_EX_TOPMOST,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNORMAL, SW_SHOWNOACTIVATE, WA_INACTIVE,
    WINEVENT_OUTOFCONTEXT,
    WM_ACTIVATE, WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_CHILD,
    WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};
pub use windows::Win32::System::LibraryLoader::GetModuleHandleW;
