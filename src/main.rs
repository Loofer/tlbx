//! TLB-Next P1 原型 —— 任务栏内嵌（Taskbar Docking）
//!
//! 思路来源：EverythingToolbar 的 TaskbarWindow + TaskbarLayoutProbe
//!   - SetParent 到 Shell_TrayWnd，把窗口变成任务栏的子窗口
//!   - 用 UI Automation 测量任务栏内部：图标簇（TaskbarFrame 的子项）与障碍物（tray / widgets）
//!   - 在内核簇与障碍物之间求空隙，塞进去，并让出通知区域
//!   - SetWinEventHook 监听任务栏重排，150ms 合并 + settle 窗口
//!
//! 验收：
//!   1. 任务栏最左侧出现一个自绘按钮（Win10 在开始按钮右侧）
//!   2. 点击按钮弹出图标面板（类似 EverythingToolbar），点图标启动程序
//!   3. 面板失焦 / Esc 自动收起
//!   4. Explorer 重启后自动重新挂载
//!
//! 运行：tlbx.exe
//! 退出：Ctrl+Alt+Shift+Q，或任务管理器结束进程

#![windows_subsystem = "windows"]

mod winapi;
mod consts;
mod model;
mod util;
mod uia_layout;
mod taskbar_dock;
mod panel;
mod dock_wndproc;
mod fs_watch;
mod order;

use winapi::*;
use consts::*;
use model::*;
use util::*;
use taskbar_dock::*;
use panel::*;
use dock_wndproc::*;
use fs_watch::*;
use order::*;

fn main() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinstance = unsafe { GetModuleHandleW(None) }.unwrap();
    let class_name = w!("TLBxDock");

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return;
    }

    let panel_class = w!("TLBxPanel");
    let wc_panel = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(panel_proc),
        hInstance: hinstance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: panel_class,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc_panel) } == 0 {
        return;
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("TLB-Next"),
            WS_POPUP,
            0, 0, 200, 40,
            None, None, Some(hinstance.into()), None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    let panel = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            panel_class,
            w!("TLB-Next Panel"),
            WS_POPUP,
            0, 0, 324, 248,
            None, None, Some(hinstance.into()), None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    DOCK.with(|d| {
        *d.borrow_mut() = Some(Dock {
            items: desktop_path()
                .map(|p| scan_folder(&p))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(default_items),
            taskbar: HWND::default(),
            hook: None,
            hooks: Vec::new(),
            main: hwnd,
            hover: None,
            pressed: None,
            dpi: 96,
            last: None,
            burst_start: 0,
            floating: false,
            panel,
            panel_hover: None,
            panel_pressed: None,
            panel_hidden_at: 0,
            last_cluster: None,
            menu_stack: Vec::new(),
            folder_burst_start: 0,
            torn: Vec::new(),
            drag_from: None,
            drag_over: None,
            drag_start: None,
            dragging: false,
        })
    });

    // 拿系统真实图标（STA 已初始化，SHGetFileInfo 需要 COM）
    with_dock(|d| {
        for it in &mut d.items {
            it.icon = load_icon(&it.target);
        }
    });

    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        with_dock(|d| d.dpi = dpi);

        if !attach(hwnd) {
            let msg = wide("未找到 Shell_TrayWnd（任务栏）。\n请确认 Explorer 正在运行。");
            MessageBoxW(Some(hwnd), PCWSTR(msg.as_ptr()), w!("TLB-Next"), MB_OK);
            return;
        }

        // Ctrl+Alt+Shift+Q 退出
        let _ = RegisterHotKey(
            Some(hwnd),
            HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            'Q' as u32,
        );

        apply_layout(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        // 等任务栏稳定后再修正一次
        let _ = SetTimer(Some(hwnd), TIMER_SETTLE, 600, None);
        // 自绘按钮增减无窗口事件，低频轮询兜底
        let _ = SetTimer(Some(hwnd), TIMER_POLL, POLL_INTERVAL_MS, None);
        // 文件夹内容变化：实时推送为主（见 start_desktop_watcher），
        // 这里只挂一个低频兜底轮询，防止监控线程没启动成功时完全没反应。
        let _ = SetTimer(Some(hwnd), TIMER_FOLDER_FALLBACK, FOLDER_FALLBACK_POLL_MS, None);
    }
    start_desktop_watcher(hwnd);

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 == 0 || r.0 == -1 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    stop_desktop_watcher();
    detach(hwnd);
    with_dock(|d| {
        for it in &d.items {
            if let Some(h) = it.icon {
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
        for lvl in &d.menu_stack {
            for it in &lvl.items {
                if let Some(h) = it.icon {
                    unsafe {
                        let _ = DestroyIcon(h);
                    }
                }
            }
        }
        if !d.panel.0.is_null() {
            unsafe {
                let _ = DestroyWindow(d.panel);
            }
        }
        for lvl in &d.menu_stack {
            if !lvl.hwnd.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(lvl.hwnd);
                }
            }
        }
        for t in &d.torn {
            for it in &t.items {
                if let Some(h) = it.icon {
                    unsafe {
                        let _ = DestroyIcon(h);
                    }
                }
            }
            if !t.hwnd.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(t.hwnd);
                }
            }
        }
    });
}
