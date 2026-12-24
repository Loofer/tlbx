#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::model::*;
use crate::util::*;
use crate::uia_layout::*;
use crate::taskbar_dock::*;
use crate::panel::*;
use crate::fs_watch::*;

pub(crate) unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => LRESULT(0),
        WM_PAINT => {
            unsafe { paint(hwnd) };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let btn = client_height(hwnd);
            let h = hit(lparam, btn, 1);
            let changed = with_dock(|d| {
                if d.hover != h {
                    d.hover = h;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if changed {
                invalidate(hwnd);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_dock(|d| d.hover = None);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let btn = client_height(hwnd);
            let h = hit(lparam, btn, 1);
            with_dock(|d| d.pressed = h);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let btn = client_height(hwnd);
            let h = hit(lparam, btn, 1);
            let pressed = with_dock(|d| d.pressed.take()).flatten();
            invalidate(hwnd);
            if h == pressed && h.is_some() {
                toggle_panel();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let msg = wide(
                "TLB-Next P1 — 任务栏内嵌验证\n\n\
                 ✓ 任务栏最左侧 launcher 按钮\n\
                 ✓ 点击弹出图标面板（失焦 / Esc 收起）\n\
                 ✓ Explorer 重启后自动重新挂载\n\n\
                 退出：Ctrl+Alt+Shift+Q",
            );
            unsafe { MessageBoxW(Some(hwnd), PCWSTR(msg.as_ptr()), w!("TLB-Next"), MB_OK) };
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                hide_panel();
                detach(hwnd);
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as u32;
            with_dock(|d| {
                d.dpi = dpi;
                d.last = None;
            });
            invalidate(hwnd);
            apply_layout(hwnd);
            LRESULT(0)
        }
        WM_APP_REPOSITION => {
            // 任务栏有变化 → 旧测量作废，settle 后重新探
            invalidate_uia_cache();
            // debounce 陷阱：SetTimer 同 ID 重复调用会重置而非叠加，
            // 任务栏持续有事件（动画、时钟刷新）时会无限推迟重排。
            // 所以记录首次事件时间，超过上限就立刻重排一次。
            let now = now_ms();
            let first = with_dock(|d| {
                if d.burst_start == 0 {
                    d.burst_start = now;
                }
                d.burst_start
            })
            .unwrap_or(now);

            if now.saturating_sub(first) >= MAX_DEBOUNCE_MS {
                with_dock(|d| d.burst_start = 0);
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
                }
                apply_layout(hwnd);
            } else {
                unsafe {
                    let _ = SetTimer(Some(hwnd), TIMER_SETTLE, REPOSITION_INTERVAL_MS, None);
                }
            }
            LRESULT(0)
        }
        WM_APP_FOLDER_CHANGED => {
            trace("notify: WM_APP_FOLDER_CHANGED 到达");
            // 目录变更通知到达：短暂 debounce 合并突发事件（比如一次性解压一堆文件），
            // 但设上限——变更持续不断也不能无限期推迟刷新（镜像 WM_APP_REPOSITION 的做法）。
            let now = now_ms();
            let first = with_dock(|d| {
                if d.folder_burst_start == 0 {
                    d.folder_burst_start = now;
                }
                d.folder_burst_start
            })
            .unwrap_or(now);

            if now.saturating_sub(first) >= MAX_DEBOUNCE_MS {
                with_dock(|d| d.folder_burst_start = 0);
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FOLDER);
                }
                refresh_folder(hwnd);
            } else {
                unsafe {
                    let _ = SetTimer(Some(hwnd), TIMER_FOLDER, FOLDER_DEBOUNCE_MS, None);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_FOLDER {
                // 一次性 debounce 到点：先停表再刷新，避免 SetTimer 的周期性语义
                // 让它无限重复触发。
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FOLDER);
                }
                with_dock(|d| d.folder_burst_start = 0);
                refresh_folder(hwnd);
                return LRESULT(0);
            }
            if wparam.0 == TIMER_FOLDER_FALLBACK {
                refresh_folder(hwnd);
                return LRESULT(0);
            }
            if wparam.0 == TIMER_POLL {
                apply_layout(hwnd);
                return LRESULT(0);
            }
            if wparam.0 == TIMER_SETTLE {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
                }
                // 任务栏可能被重建（Explorer 重启）
                let stale = with_dock(|d| {
                    match find_taskbar() {
                        Some(tb) if tb != d.taskbar => {
                            d.taskbar = tb;
                            d.last = None;
                            true
                        }
                        Some(_) => unsafe { GetParent(hwnd).unwrap_or_default() != d.taskbar },
                        None => false,
                    }
                })
                .unwrap_or(false);

                if stale {
                    detach(hwnd);
                    attach(hwnd);
                }
                with_dock(|d| d.burst_start = 0);
                apply_layout(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

