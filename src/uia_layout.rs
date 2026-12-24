#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::util::*;

#[derive(Default, Clone)]
pub(crate) struct Layout {
    pub(crate) taskbar: RECT,
    pub(crate) icon_cluster: Option<RECT>,
    pub(crate) obstacles: Vec<RECT>,
    pub(crate) has_tray: bool,
}

impl Layout {
    pub(crate) fn vertical(&self) -> bool {
        (self.taskbar.bottom - self.taskbar.top) > (self.taskbar.right - self.taskbar.left)
    }
}

pub(crate) const MAX_ICON_CLUSTER_RATIO: f32 = 0.6;

// ---------------------------------------------------------------------------
// UIA 后台探测的状态（跨线程共享）
// ---------------------------------------------------------------------------

pub(crate) type ProbeResult = Option<(Option<RECT>, Vec<RECT>)>;

/// (taskbar 句柄值, 探测时刻 ms, 探测结果)。只对同一个任务栏窗口有效。
/// 缓存现在允许重复读取（带 TTL），否则每轮重排都会重新探测，
/// 在 UIA 可用的平台上等于每 150ms 起一个后台线程。
pub(crate) static UIA_CACHE: std::sync::Mutex<Option<(usize, u64, ProbeResult)>> =
    std::sync::Mutex::new(None);
pub(crate) static UIA_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// UIA 结果复用时长。配合 500ms 轮询，按钮增减最多 600ms 内被发现。
pub(crate) const UIA_CACHE_TTL_MS: u64 = 600;

pub(crate) fn uia_in_flight() -> bool {
    UIA_IN_FLIGHT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn mark_uia_in_flight(v: bool) {
    UIA_IN_FLIGHT.store(v, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn store_uia_cache(hwnd_val: usize, r: ProbeResult) {
    if let Ok(mut g) = UIA_CACHE.lock() {
        *g = Some((hwnd_val, now_ms(), r));
    }
}

/// 任务栏事件突发时作废旧缓存：按钮增减后下一轮重排必须重新测量，
/// 不能吃 TTL 内的旧簇宽度。
pub(crate) fn invalidate_uia_cache() {
    if let Ok(mut g) = UIA_CACHE.lock() {
        *g = None;
    }
}

/// 读缓存。句柄匹配且在 TTL 内才返回，避免 Explorer 重启后用到旧数据。
pub(crate) fn read_uia_cache(taskbar: HWND) -> Option<ProbeResult> {
    let g = UIA_CACHE.lock().ok()?;
    let (h, at, r) = g.as_ref()?;
    if *h == taskbar.0 as usize && now_ms().saturating_sub(*at) < UIA_CACHE_TTL_MS {
        Some(r.clone())
    } else {
        None
    }
}

pub(crate) const DEEP_BLOCK_TTL_SECS: u64 = 60;

/// 深扫失败时间。必须在探测线程写、主线程读，所以用全局原子量而不是 thread_local。
pub(crate) static DEEP_BLOCKED_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn uia_state_is_deep_blocked() -> bool {
    let at = DEEP_BLOCKED_AT.load(std::sync::atomic::Ordering::Relaxed);
    at != 0 && now_secs().saturating_sub(at) < DEEP_BLOCK_TTL_SECS
}

pub(crate) fn mark_deep_blocked() {
    DEEP_BLOCKED_AT.store(now_secs(), std::sync::atomic::Ordering::Relaxed);
    trace("UIA: TaskbarFrame 深扫失败，60 秒内改用浅扫");
}

pub(crate) fn uia_client() -> Option<IUIAutomation> {
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() }
}

/// 两个矩形是否"基本重合"（留 2px 容差，给图标边缘量测误差）。
/// 用来判断 SystemTrayIcon 元素是不是落在 TrayNotifyWnd 通知区域矩形内——
/// 是的话说明已经被 measure() 里那条 obstacle 盖住了，不用再重复计入一次。
pub(crate) fn rect_mostly_inside(inner: RECT, outer: RECT) -> bool {
    const SLOP: i32 = 2;
    inner.left >= outer.left - SLOP
        && inner.top >= outer.top - SLOP
        && inner.right <= outer.right + SLOP
        && inner.bottom <= outer.bottom + SLOP
}

/// 通过 UIA 测量任务栏：图标簇 + 需要避让的元素。
/// `tray_rect` 是 measure() 已经量到的 TrayNotifyWnd 矩形（没找到就是 None），
/// 用来给下面的 SystemTrayIcon 去重。
pub(crate) fn uia_probe(
    taskbar: HWND,
    taskbar_rect: RECT,
    tray_rect: Option<RECT>,
) -> Option<(Option<RECT>, Vec<RECT>)> {
    unsafe {
        let automation: IUIAutomation = uia_client()?;

        // Win10 经典任务栏：按钮是 Explorer 自绘的（MSTaskListWClass 没有
        // 子窗口，实测 buttons=0），但 UIA 暴露了它们（读屏器靠这个）。
        // 只扫 list 的第一层子元素，子树小、毫秒级，不走 TaskbarFrame 深扫。
        let rebar = FindWindowExW(Some(taskbar), None, w!("ReBarWindow32"), PCWSTR::null()).ok();
        if let Some(rb) = rebar {
            let list = FindWindowExW(Some(rb), None, w!("MSTaskSwWClass"), PCWSTR::null())
                .ok()
                .and_then(|sw| {
                    FindWindowExW(Some(sw), None, w!("MSTaskListWClass"), PCWSTR::null()).ok()
                })
                .or_else(|| {
                    FindWindowExW(Some(rb), None, w!("MSTaskListWClass"), PCWSTR::null()).ok()
                });
            if let Some(l) = list {
                let root: IUIAutomationElement = automation.ElementFromHandle(l).ok()?;
                let cond = automation.CreateTrueCondition().ok()?;
                let all = root.FindAll(TreeScope_Children, &cond).ok()?;
                let n = all.Length().unwrap_or(0);
                let mut cluster: Option<RECT> = None;
                for i in 0..n {
                    let Ok(el) = all.GetElement(i) else { continue };
                    let Ok(r) = el.CurrentBoundingRectangle() else { continue };
                    if r.right <= r.left || r.bottom <= r.top {
                        continue;
                    }
                    cluster = Some(match cluster {
                        None => r,
                        Some(c) => RECT {
                            left: c.left.min(r.left),
                            top: c.top.min(r.top),
                            right: c.right.max(r.right),
                            bottom: c.bottom.max(r.bottom),
                        },
                    });
                }
                trace(&format!("uia-classic: list children={n} cluster={cluster:?}"));
                return Some((cluster, Vec::new()));
            }
        }

        // Win11 XAML 任务栏：找 TaskbarFrame。Win10 走到这里说明 ReBar 树
        // 不完整，深扫代价高，用 DEEP_BLOCKED 节流。
        let root: IUIAutomationElement = automation.ElementFromHandle(taskbar).ok()?;

        // 找 TaskbarFrame。Win11 才有这个 automationId；Win10 传统任务栏没有。
        // 关键：TreeScope_Descendants 要 UIA 跨进程遍历整棵子树，Win10 下
        // 找不到元素时必须扫完全树，实测 ~4s。所以先用 Children 快速试，
        // 失败才退到 Descendants，并把这个代价记录到 UIA_STATE 里做节流。
        let cond = automation
            .CreatePropertyCondition(UIA_AutomationIdPropertyId, &bstr_prop("TaskbarFrame"))
            .ok()?;
        let found = root.FindFirst(TreeScope_Children, &cond).ok();
        let frame = match found {
            Some(f) => Some(f),
            None => {
                if uia_state_is_deep_blocked() {
                    // 上次深扫已经证明这里没有 TaskbarFrame，别再付 4 秒
                    None
                } else {
                    let r = root.FindFirst(TreeScope_Descendants, &cond).ok();
                    if r.is_none() {
                        mark_deep_blocked();
                    }
                    r
                }
            }
        };

        let vertical = (taskbar_rect.bottom - taskbar_rect.top) > (taskbar_rect.right - taskbar_rect.left);
        let long_side = if vertical {
            (taskbar_rect.bottom - taskbar_rect.top) as f32
        } else {
            (taskbar_rect.right - taskbar_rect.left) as f32
        };
        let max_dim = long_side * MAX_ICON_CLUSTER_RATIO;

        let mut obstacles = Vec::new();
        let mut cluster: Option<RECT> = None;

        if let Some(frame) = frame {
            let all = automation
                .CreateTrueCondition()
                .ok()
                .and_then(|c| frame.FindAll(TreeScope_Children, &c).ok());
            if let Some(all) = all {
                let n = all.Length().unwrap_or(0);
                for i in 0..n {
                    let Ok(child) = all.GetElement(i) else { continue };
                    let Ok(r) = child.CurrentBoundingRectangle() else { continue };
                    if r.right <= r.left || r.bottom <= r.top {
                        continue;
                    }
                    let id: String = child
                        .CurrentAutomationId()
                        .map(|b| String::from_utf16_lossy(&b))
                        .unwrap_or_default();

                    if id == "SystemTrayIcon" || id == "WidgetsButton" {
                        // 已经落在通知区域矩形内的托盘图标别重复计入
                        // （measure() 已经把 TrayNotifyWnd 整块推过一次）。
                        let dup = id == "SystemTrayIcon"
                            && tray_rect.is_some_and(|t| rect_mostly_inside(r, t));
                        if !dup {
                            obstacles.push(r);
                        }
                        continue;
                    }
                    let dim = if vertical {
                        r.bottom - r.top
                    } else {
                        r.right - r.left
                    } as f32;
                    if dim <= max_dim {
                        cluster = Some(match cluster {
                            None => r,
                            Some(c) => RECT {
                                left: c.left.min(r.left),
                                top: c.top.min(r.top),
                                right: c.right.max(r.right),
                                bottom: c.bottom.max(r.bottom),
                            },
                        });
                    }
                }
            }
        }

        // tray 图标也可能在 frame 之外，补一遍
        let tray_cond = automation
            .CreatePropertyCondition(UIA_AutomationIdPropertyId, &bstr_prop("SystemTrayIcon"))
            .ok();
        if let Some(c) = tray_cond {
            if let Ok(list) = root.FindAll(TreeScope_Descendants, &c) {
                let n = list.Length().unwrap_or(0);
                for i in 0..n {
                    if let Ok(el) = list.GetElement(i) {
                        if let Ok(r) = el.CurrentBoundingRectangle() {
                            let dup = tray_rect.is_some_and(|t| rect_mostly_inside(r, t));
                            if r.right > r.left && r.bottom > r.top && !dup {
                                obstacles.push(r);
                            }
                        }
                    }
                }
            }
        }

        Some((cluster, obstacles))
    }
}

pub(crate) fn bstr_prop(s: &str) -> VARIANT {
    // UIA 的 AutomationId 是 BSTR
    let b = windows::core::BSTR::from(s);
    let mut v = VARIANT::default();
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_BSTR;
        inner.Anonymous.bstrVal = std::mem::ManuallyDrop::new(b);
    }
    v
}

pub(crate) fn measure(taskbar: HWND) -> Layout {
    let mut layout = Layout::default();
    unsafe {
        if GetWindowRect(taskbar, &mut layout.taskbar).is_err() {
            return layout;
        }
    }

    // 通知区域：普通窗口查询，立即返回
    let mut tray_rect: Option<RECT> = None;
    unsafe {
        if let Ok(tray) = FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), PCWSTR::null()) {
            let mut r = RECT::default();
            if GetWindowRect(tray, &mut r).is_ok() && r.right > r.left && r.bottom > r.top {
                layout.has_tray = true;
                layout.obstacles.push(r);
                tray_rect = Some(r);
            }
        }
    }

    // UIA 测量图标簇：Win10 走 MSTaskListWClass 子元素快路径（毫秒级），
    // Win11 走 TaskbarFrame 深扫（带节流）。把 tray_rect 传下去，
    // 让 Win11 分支跳过已经落在通知区域矩形内的 SystemTrayIcon，不重复计入障碍物。
    if let Some((cluster, extra)) = uia_probe_async(taskbar, layout.taskbar, tray_rect) {
        layout.icon_cluster = cluster;
        layout.obstacles.extend(extra);
    }

    layout
}

/// UIA 探测的超时上限
pub(crate) const UIA_TIMEOUT_MS: u64 = 800;

/// 后台探测 UIA。超时返回 None（调用方走降级），结果缓存供下一轮使用。
pub(crate) fn uia_probe_async(
    taskbar: HWND,
    taskbar_rect: RECT,
    tray_rect: Option<RECT>,
) -> Option<(Option<RECT>, Vec<RECT>)> {
    use std::sync::mpsc;

    // 已经有结论说这个平台没有 TaskbarFrame（= Win10 传统任务栏），
    // 直接跳过，不做任何 UIA 调用。60 秒后自然解禁，兼容 Explorer 重启。
    if uia_state_is_deep_blocked() {
        return None;
    }

    // 已有缓存就在 TTL 内复用。注意 read_uia_cache 返回 Option<ProbeResult>：
    // 外层 None = 没有有效缓存，内层 None = 探测过但失败。
    if let Some(cached) = read_uia_cache(taskbar) {
        return cached;
    }
    if uia_in_flight() {
        return None;
    }

    let (tx, rx) = mpsc::channel();
    mark_uia_in_flight(true);
    let hwnd_val = taskbar.0 as usize;
    // HWND 内部是 *mut c_void，不实现 Send。跨线程只传句柄数值，
    // 线程内再还原成 HWND —— 句柄值本身在进程内唯一且稳定。
    std::thread::spawn(move || {
        let taskbar = HWND(hwnd_val as *mut core::ffi::c_void);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let r = uia_probe(taskbar, taskbar_rect, tray_rect);
        unsafe {
            CoUninitialize();
        }
        store_uia_cache(hwnd_val, r);
        mark_uia_in_flight(false);
        let _ = tx.send(());
    });

    // 主线程只等有限时间，不阻塞消息循环
    let _ = rx.recv_timeout(std::time::Duration::from_millis(UIA_TIMEOUT_MS));
    read_uia_cache(taskbar).flatten()
}

// ---------------------------------------------------------------------------
// 落位：任务栏最左侧
// ---------------------------------------------------------------------------

/// 任务栏左侧系统段的右边界（屏幕坐标，沿任务栏主轴）：
/// 任务栏直接子窗口中位于 ReBar 左侧者（Start / 搜索 / 任务视图等）。
/// 任务按钮簇不在这里——由 UIA 测量（icon_cluster）单独提供。
/// 没有 ReBar（Win11 XAML 任务栏）时返回 i32::MIN。
pub(crate) unsafe fn left_content_end(taskbar: HWND, vertical: bool) -> i32 {
    let rebar = FindWindowExW(Some(taskbar), None, w!("ReBarWindow32"), PCWSTR::null()).ok();
    let Some(rb) = rebar else {
        return i32::MIN;
    };
    let tray = FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), PCWSTR::null()).ok();
    let mut rb_rect = RECT::default();
    if GetWindowRect(rb, &mut rb_rect).is_err() {
        return i32::MIN;
    }
    let rebar_start = if vertical { rb_rect.top } else { rb_rect.left };

    let mut end = i32::MIN;
    let mut child = FindWindowExW(Some(taskbar), None, None, PCWSTR::null()).ok();
    while let Some(c) = child {
        child = FindWindowExW(Some(taskbar), Some(c), None, PCWSTR::null()).ok();
        if Some(c) == tray || !IsWindowVisible(c).as_bool() {
            continue;
        }
        let mut r = RECT::default();
        if GetWindowRect(c, &mut r).is_err() {
            continue;
        }
        let s = if vertical { r.top } else { r.left };
        let e = if vertical { r.bottom } else { r.right };
        if s <= rebar_start && e <= rebar_start + 2 {
            end = end.max(e);
        }
    }
    end
}

/// 找到任务按钮自绘窗口：ReBar → MSTaskSwWClass → MSTaskListWClass。
/// 返回 (list, 父窗口)——SetWindowPos 子窗口用父客户区坐标，必须拿父窗口做转换。
pub(crate) unsafe fn find_task_list(taskbar: HWND) -> Option<(HWND, HWND)> {
    let rb = FindWindowExW(Some(taskbar), None, w!("ReBarWindow32"), PCWSTR::null()).ok()?;
    let sw = FindWindowExW(Some(rb), None, w!("MSTaskSwWClass"), PCWSTR::null()).ok();
    let list = sw
        .and_then(|s| FindWindowExW(Some(s), None, w!("MSTaskListWClass"), PCWSTR::null()).ok())
        .or_else(|| FindWindowExW(Some(rb), None, w!("MSTaskListWClass"), PCWSTR::null()).ok())?;
    Some((list, sw.unwrap_or(rb)))
}

/// 挤占：把任务按钮窗口整体右移（竖直则下移），右/下缘保持不变，
/// 在按钮区头部让出我们的槽位。实测 Explorer 不会主动重置这个位置，
/// 只在它自己重排（开关窗口等）后漂回，由轮询/事件检测漂移后重施加。
/// 关键坑：SetWindowPos 对子窗口用的是父窗口客户区坐标，传屏幕坐标
/// 会把按钮区甩到屏幕外（实测 y≈2080）。
pub(crate) unsafe fn squeeze_task_buttons(taskbar: HWND, vertical: bool, start_screen: i32, restore: bool) {
    let Some((list, parent)) = find_task_list(taskbar) else {
        return;
    };
    let mut lr = RECT::default();
    let mut hr = RECT::default();
    if GetWindowRect(list, &mut lr).is_err() || GetWindowRect(parent, &mut hr).is_err() {
        return;
    }
    let (cur, target, far) = if vertical {
        (lr.top, if restore { hr.top } else { start_screen }, lr.bottom)
    } else {
        (lr.left, if restore { hr.left } else { start_screen }, lr.right)
    };
    let size = far - target;
    if cur == target && size == far - cur {
        return;
    }
    if size <= 0 {
        return;
    }
    // 屏幕坐标 → 父窗口客户区坐标
    let mut p = POINT {
        x: if vertical { lr.left } else { target },
        y: if vertical { target } else { lr.top },
    };
    let _ = ScreenToClient(parent, &mut p);
    let (w, h) = if vertical {
        (lr.right - lr.left, size)
    } else {
        (size, lr.bottom - lr.top)
    };
    let _ = SetWindowPos(list, None, p.x, p.y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    trace(&format!(
        "squeeze: list {} {cur} -> {target} (restore={restore})",
        if vertical { "top" } else { "left" }
    ));
}

/// 返回 (起点, 宽度)，任务栏客户区坐标。
/// Win10 经典任务栏：挤占模式——按钮簇被我们右移让位，起点只看系统段右缘。
/// Win11：落在已有内容（系统按钮 + 图标簇）右边，不覆盖任何图标。
pub(crate) fn solve_left(layout: &Layout, taskbar: HWND, dpi: u32, button_size: i32) -> Option<(i32, i32)> {
    let tb = layout.taskbar;
    if tb.right <= tb.left || tb.bottom <= tb.top {
        return None;
    }
    let vertical = layout.vertical();
    let padding = scale(PADDING_DIP, dpi);

    let content_end = unsafe { left_content_end(taskbar, vertical) };
    let classic = content_end > i32::MIN;
    let mut start_edge = content_end;
    // Win11：UIA 量到的图标簇右缘作为起点参考。
    // Win10 经典任务栏不用簇——簇已被挤占右移，起点只认系统段。
    if !classic {
        if let Some(c) = layout.icon_cluster {
            start_edge = start_edge.max(if vertical { c.bottom } else { c.right });
        }
    }
    let start_edge = if start_edge > i32::MIN {
        start_edge
    } else if vertical {
        tb.top
    } else {
        tb.left
    };

    // 屏幕坐标 -> 任务栏客户区坐标
    let mut p = POINT {
        x: if vertical { 0 } else { start_edge },
        y: if vertical { start_edge } else { 0 },
    };
    unsafe {
        let _ = ScreenToClient(taskbar, &mut p);
    }
    let cs = if vertical { p.y } else { p.x };
    let extent = if vertical { tb.bottom - tb.top } else { tb.right - tb.left };
    let start = cs + padding;

    // 收口：不能侵入通知区域
    let mut cap = extent - padding;
    for o in &layout.obstacles {
        let mut q = POINT {
            x: if vertical { 0 } else { o.left },
            y: if vertical { o.top } else { 0 },
        };
        unsafe {
            let _ = ScreenToClient(taskbar, &mut q);
        }
        cap = cap.min(if vertical { q.y } else { q.x } - padding);
    }
    if start + button_size > cap {
        return None;
    }
    Some((start, button_size))
}

// ---------------------------------------------------------------------------
// 挂载
// ---------------------------------------------------------------------------

