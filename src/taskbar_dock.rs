#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::model::*;
use crate::util::*;
use crate::uia_layout::*;
use crate::panel::*;

pub(crate) fn attach(hwnd: HWND) -> bool {
    let Some(taskbar) = find_taskbar() else {
        return false;
    };

    // Win10 传统任务栏的合成层会覆盖任何普通子窗口（实测 Shell_TrayWnd
    // 和 ReBarWindow32 都挂不出来）。所以提供 float 模式：独立 topmost
    // 窗口跟随任务栏，专门用于 Win10 验证交互。
    if std::env::var("TLBX_FLOAT").ok().as_deref() == Some("1") {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_TOPMOST.0 as isize,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            trace(&format!("attach-float: taskbar={:?}", taskbar));
        }
        with_dock(|d| {
            d.taskbar = taskbar;
            d.last = None;
            d.last_cluster = None;
            d.floating = true;
        });
        return true;
    }

    // Win11 主路径：SetParent 到 Shell_TrayWnd。
    // 在 Win10 上此路径会被任务栏合成层覆盖而看不见。
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let style = (style & !(WS_POPUP.0 as isize)) | WS_CHILD.0 as isize | WS_VISIBLE.0 as isize;
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style);

        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);

        let _ = SetParent(hwnd, Some(taskbar));
    }

    with_dock(|d| {
        d.taskbar = taskbar;
        d.last = None;
        d.last_cluster = None;
        d.floating = false;
    });
    trace(&format!("attach: taskbar={:?}", taskbar));
    register_taskbar_hooks(taskbar);
    true
}

pub(crate) fn register_taskbar_hooks(taskbar: HWND) {
    // 监听任务栏布局变化。
    // 关键：不能限定 tid。任务栏按钮由 Explorer 的其他线程创建，
    // 限定 Shell_TrayWnd 所在的 tid 会把这些事件全部滤掉（实测收不到）。
    // 只限定 pid，范围是 Explorer 全部线程，开销可接受。
    // 事件类型也不止 LOCATIONCHANGE：任务按钮增减不改变任何窗口的位置，
    // 必须同时听 CREATE / SHOW / HIDE / REORDER。
    unsafe {
        let mut pid = 0u32;
        let _tid = GetWindowThreadProcessId(taskbar, Some(&mut pid));
        let cb: WINEVENTPROC = Some(on_taskbar_event);

        let mut hooks: Vec<HWINEVENTHOOK> = Vec::new();
        for ev in [
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_HIDE,
        ] {
            hooks.push(SetWinEventHook(
                ev,
                ev,
                None,
                cb,
                pid,
                0, // 不限线程
                WINEVENT_OUTOFCONTEXT,
            ));
        }
        with_dock(|d| d.hooks = hooks);
    }
}

pub(crate) fn detach(hwnd: HWND) {
    // 退出前还原被挤占的按钮区
    let taskbar = with_dock(|d| d.taskbar).unwrap_or_default();
    if !taskbar.0.is_null() {
        let mut tr = RECT::default();
        let vertical = unsafe { GetWindowRect(taskbar, &mut tr).is_ok() }
            && (tr.bottom - tr.top) > (tr.right - tr.left);
        unsafe {
            squeeze_task_buttons(taskbar, vertical, 0, true);
        }
    }
    unsafe {
        let hook = with_dock(|d| d.hook.take()).flatten();
        if let Some(h) = hook {
            let _ = UnhookWinEvent(h);
        }
        let hooks = with_dock(|d| std::mem::take(&mut d.hooks)).unwrap_or_default();
        for h in hooks {
            if !h.is_invalid() {
                let _ = UnhookWinEvent(h);
            }
        }
        let _ = SetParent(hwnd, None);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !(WS_CHILD.0 as isize)) | WS_POPUP.0 as isize);
    }
}

pub(crate) extern "system" fn on_taskbar_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    event_hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // 过滤是必须的，否则事件风暴：
    // EVENT_OBJECT_CREATE/DESTROY 会把 Explorer 里所有对象都报上来
    // （菜单、提示窗、工具栏…），实测每秒几十条，直接把重排循环打满。
    //
    // 只关心两类：
    //  1) 任务栏窗口自身（id_object == OBJID_WINDOW 且就是 taskbar）
    //  2) 任务栏的直接子窗口（任务按钮、托盘区域等）
    if id_object != OBJID_WINDOW.0 {
        return;
    }
    let Some(taskbar) = with_dock(|d| d.taskbar).filter(|t| !t.0.is_null()) else {
        return;
    };
    // 排除我们自己的窗口，否则 SetWindowPos → 事件 → 重排的闭环
    let main = with_dock(|d| d.main).unwrap_or_default();
    if event_hwnd == main || event_hwnd.0.is_null() {
        return;
    }
    // 任务按钮在 ReBar 的孙窗口层（MSTaskListWClass 的子窗口），
    // 只查直接子窗口会漏掉按钮增减事件，所以用 GA_ROOT 归到任务栏。
    let is_relevant = event_hwnd == taskbar
        || unsafe { GetAncestor(event_hwnd, GA_ROOT) } == taskbar;
    if !is_relevant {
        return;
    }

    // 回调在别的线程：PostMessage 回主线程窗口
    if !main.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(main), WM_APP_REPOSITION, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) const WM_APP_REPOSITION: u32 = 0x8000 + 1;

// ---------------------------------------------------------------------------
// 应用位置
// ---------------------------------------------------------------------------

pub(crate) fn apply_layout(hwnd: HWND) {
    let Some(taskbar) = with_dock(|d| d.taskbar).filter(|t| !t.0.is_null()) else {
        return;
    };
    let dpi = with_dock(|d| d.dpi).unwrap_or(96);

    let mut layout = measure(taskbar);
    let prev_cluster = with_dock(|d| d.last_cluster).flatten();
    if layout.icon_cluster.is_none() {
        layout.icon_cluster = prev_cluster;
    } else {
        with_dock(|d| d.last_cluster = layout.icon_cluster);
    }
    let thickness = if layout.vertical() {
        layout.taskbar.right - layout.taskbar.left
    } else {
        layout.taskbar.bottom - layout.taskbar.top
    };

    let button = with_dock(|d| d.button_size(thickness)).unwrap_or(32);
    let vertical = layout.vertical();
    let padding = scale(PADDING_DIP, dpi);
    let system_end = unsafe { left_content_end(taskbar, vertical) };
    let Some((x, width)) = solve_left(&layout, taskbar, dpi, button) else {
        trace(&format!(
            "solve_left 失败：vertical={} taskbar={:?} button={}",
            layout.vertical(),
            layout.taskbar,
            button
        ));
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            if system_end > i32::MIN {
                squeeze_task_buttons(taskbar, vertical, 0, true);
            }
        }
        return;
    };

    let height = button;
    let y = (thickness - height) / 2;
    let desired = (x, y, width, height);

    let need = with_dock(|d| {
        if d.last != Some(desired) {
            d.last = Some(desired);
            true
        } else {
            false
        }
    })
    .unwrap_or(true);

    if need {
        trace(&format!(
            "place: ({x},{y}) {width}x{height} button={button} vertical={} cluster={:?} obstacles={}",
            layout.vertical(),
            layout.icon_cluster,
            layout.obstacles.len()
        ));

        let floating = with_dock(|d| d.floating).unwrap_or(false);
        if floating {
            // 独立 topmost 跟随模式：x,y 是相对任务栏客户区坐标，
            // 需要转成屏幕坐标。大小和方向与任务栏一致。
            let (sx, sy) = unsafe {
                let mut pt = POINT { x, y };
                let _ = ClientToScreen(taskbar, &mut pt);
                (pt.x, pt.y)
            };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    sx,
                    sy,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            trace(&format!("float-place: screen=({sx},{sy}) {width}x{height}"));
        } else {
            // Win11 主路径：作为任务栏子窗口，坐标是任务栏客户区坐标。
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                );
            }
        }
        invalidate(hwnd);

        // 面板开着时跟随按钮重新落位
        let panel = with_dock(|d| d.panel).unwrap_or_default();
        if !panel.0.is_null() && unsafe { IsWindowVisible(panel).as_bool() } {
            place_panel(panel);
        }

        // 上屏后自检：确认窗口真的可见、尺寸对、父窗口正确。
        unsafe {
            let visible = IsWindowVisible(hwnd).as_bool();
            let mut wr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut wr);
            let parent = GetParent(hwnd).unwrap_or_default();
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            trace(&format!(
                "verify: visible={visible} parent_ok={} win_rect=({},{})-({},{}) client={}x{}",
                if floating { parent.0.is_null() } else { parent == taskbar },
                wr.left,
                wr.top,
                wr.right,
                wr.bottom,
                cr.right - cr.left,
                cr.bottom - cr.top
            ));
        }
    }

    // 挤占：每轮检查漂移（Explorer 重排会把按钮区重置回全幅），漂了就重施加
    if system_end > i32::MIN {
        unsafe {
            squeeze_task_buttons(taskbar, vertical, system_end + 2 * padding + button, false);
        }
    }
}

// ---------------------------------------------------------------------------
// 绘制：任务栏上的单个 launcher 按钮
// ---------------------------------------------------------------------------

pub(crate) unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }

    let (dpi, hover, pressed, panel_open) = with_dock(|d| {
        let open = !d.panel.0.is_null() && unsafe { IsWindowVisible(d.panel).as_bool() };
        (d.dpi, d.hover, d.pressed, open)
    })
    .unwrap_or((96, None, None, false));

    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;

    // 背景：hover / pressed / 面板打开时常亮
    let bgc = if pressed.is_some() {
        Some(color(78, 78, 90))
    } else if hover.is_some() || panel_open {
        Some(color(58, 58, 66))
    } else {
        None
    };
    if let Some(bgc) = bgc {
        let brush = unsafe { CreateSolidBrush(bgc) };
        let old = unsafe { SelectObject(hdc, brush.into()) };
        unsafe {
            let _ = RoundRect(hdc, 2, 2, w - 2, h - 2, scale(8, dpi), scale(8, dpi));
            SelectObject(hdc, old);
            let _ = DeleteObject(brush.into());
        }
    }

    // 字形：2×2 圆角小方块（launcher 格网意象）
    let s = scale(5, dpi).max(3);
    let gap = scale(3, dpi).max(2);
    let total = s * 2 + gap;
    let ox = (w - total) / 2;
    let oy = (h - total) / 2;
    let brush = unsafe { CreateSolidBrush(color(232, 232, 236)) };
    let old = unsafe { SelectObject(hdc, brush.into()) };
    let pen = unsafe { CreatePen(PS_SOLID, 1, color(232, 232, 236)) };
    let old_pen = unsafe { SelectObject(hdc, pen.into()) };
    for (dx, dy) in [(0, 0), (s + gap, 0), (0, s + gap), (s + gap, s + gap)] {
        unsafe {
            let _ = RoundRect(hdc, ox + dx, oy + dy, ox + dx + s, oy + dy + s, 2, 2);
        }
    }
    unsafe {
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old);
        let _ = DeleteObject(pen.into());
        let _ = DeleteObject(brush.into());
        let _ = EndPaint(hwnd, &mut ps);
    }
}

// ---------------------------------------------------------------------------
// 图标面板（类似 EverythingToolbar 的弹出窗）
// ---------------------------------------------------------------------------

