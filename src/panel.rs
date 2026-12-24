#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::model::*;
use crate::util::*;
use crate::uia_layout::*;
use crate::order::*;

pub(crate) fn panel_grid(dpi: u32, count: usize) -> (i32, i32, i32, i32) {
    // 返回 (cell, pad, 面板宽, 面板高)——面板高已包含顶部表头带（撕出图钉 / 关闭图标）。
    let cell = scale(PANEL_CELL_DIP, dpi);
    let pad = scale(PANEL_PAD_DIP, dpi);
    let rows = ((count + PANEL_COLS - 1) / PANEL_COLS).max(1) as i32;
    let header_h = panel_header_h(dpi);
    (cell, pad, pad * 2 + cell * PANEL_COLS as i32, header_h + pad * 2 + cell * rows)
}

/// 表头带高度（放撕出图钉 / 关闭图标）。
pub(crate) fn panel_header_h(dpi: u32) -> i32 {
    scale(PANEL_HEADER_DIP, dpi)
}

/// 计算面板几何并落位（不改变可见性）。锚定在按钮上方、任务栏外侧。
pub(crate) fn place_panel(panel: HWND) {
    let Some((main, taskbar, dpi, count)) =
        with_dock(|d| (d.main, d.taskbar, d.dpi, d.items.len()))
    else {
        return;
    };
    if count == 0 {
        return;
    }
    let (_, _, w, h) = panel_grid(dpi, count);

    unsafe {
        let mut mr = RECT::default();
        let _ = GetWindowRect(main, &mut mr);
        let mut tr = RECT::default();
        let _ = GetWindowRect(taskbar, &mut tr);
        let gap = scale(PANEL_GAP_DIP, dpi);

        let mon = MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;

        let vertical = (tr.bottom - tr.top) > (tr.right - tr.left);
        let (mut x, mut y) = if vertical {
            // 竖直任务栏：面板放在右侧，顶部对齐按钮
            (tr.right + gap, mr.top)
        } else {
            // 水平任务栏：面板放在上方，左缘对齐按钮；
            // 任务栏在屏幕顶部时改放下方
            let above = tr.top - h - gap;
            let y = if above >= wa.top { above } else { tr.bottom + gap };
            (mr.left, y)
        };
        x = x.clamp(wa.left, (wa.right - w).max(wa.left));
        y = y.clamp(wa.top, (wa.bottom - h).max(wa.top));

        let _ = SetWindowPos(panel, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, scale(12, dpi), scale(12, dpi));
        let _ = SetWindowRgn(panel, Some(rgn), true);
        trace(&format!("panel-place: ({x},{y}) {w}x{h} items={count}"));
    }
}

pub(crate) fn show_panel() {
    let panel = with_dock(|d| d.panel).unwrap_or_default();
    if panel.0.is_null() {
        return;
    }
    place_panel(panel);
    unsafe {
        // 取焦点才能收到 WM_ACTIVATE（失焦收起）和 Esc
        let _ = SetForegroundWindow(panel);
    }
    let main = with_dock(|d| d.main).unwrap_or_default();
    invalidate(main);
    trace("panel: show");
}

pub(crate) fn hide_panel() {
    close_all_submenus();
    let panel = with_dock(|d| d.panel).unwrap_or_default();
    if panel.0.is_null() {
        return;
    }
    let was_visible = unsafe { IsWindowVisible(panel).as_bool() };
    unsafe {
        let _ = ShowWindow(panel, SW_HIDE);
    }
    with_dock(|d| {
        d.panel_hover = None;
        d.panel_pressed = None;
        if was_visible {
            d.panel_hidden_at = now_ms();
        }
    });
    let main = with_dock(|d| d.main).unwrap_or_default();
    invalidate(main);
}

pub(crate) fn toggle_panel() {
    let (panel, hidden_at) = with_dock(|d| (d.panel, d.panel_hidden_at)).unwrap_or_default();
    if panel.0.is_null() {
        return;
    }
    if unsafe { IsWindowVisible(panel).as_bool() } {
        hide_panel();
    } else if now_ms().saturating_sub(hidden_at) > 250 {
        // 刚被失焦收起的 250ms 内不重开：点按钮关面板时，
        // 面板先因失焦收起，随后按钮的 LBUTTONUP 不该再把它打开。
        show_panel();
    }
}

/// 子菜单栈里 hwnd 对应第几层（0 = 第一层）；不是任何一层就说明是一级面板自己。
pub(crate) fn level_of(hwnd: HWND) -> Option<usize> {
    with_dock(|d| d.menu_stack.iter().position(|l| l.hwnd == hwnd)).flatten()
}

/// hwnd 是否属于"面板 + 整条子菜单栈 + 所有撕出窗口"这棵窗口树
/// （焦点在树内转移时不收起）。
pub(crate) fn is_in_menu_tree(hwnd: HWND) -> bool {
    with_dock(|d| {
        hwnd == d.panel
            || d.menu_stack.iter().any(|l| l.hwnd == hwnd)
            || d.torn.iter().any(|t| t.hwnd == hwnd)
    })
    .unwrap_or(false)
}

/// 收起第 depth 层及更深的所有子菜单（只隐藏，不销毁窗口，留着复用）。
pub(crate) fn close_levels_from(depth: usize) {
    with_dock(|d| {
        for lvl in d.menu_stack.iter_mut().skip(depth) {
            if !lvl.hwnd.0.is_null() {
                unsafe {
                    let _ = ShowWindow(lvl.hwnd, SW_HIDE);
                }
            }
            lvl.hover = None;
            lvl.pressed = None;
        }
    });
}

pub(crate) fn close_all_submenus() {
    close_levels_from(0);
}

/// 确保第 depth 层有窗口可用：已存在就直接复用，否则懒创建一个新的
/// TLBxPanel 弹窗压进栈尾（栈只会一层层往后长，不会跳着创建）。
pub(crate) fn ensure_menu_level(depth: usize) -> HWND {
    if let Some(h) = with_dock(|d| d.menu_stack.get(depth).map(|l| l.hwnd)).flatten() {
        return h;
    }
    let hinstance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let title = wide(&format!("TLB-Next Submenu L{}", depth + 1));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("TLBxPanel"),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0, 0, 324, 248,
            None, None, Some(hinstance.into()), None,
        )
    }
    .unwrap_or_default();
    with_dock(|d| {
        d.menu_stack.push(MenuLevel {
            hwnd,
            items: Vec::new(),
            hover: None,
            pressed: None,
            dir: String::new(),
        });
    });
    hwnd
}

/// 第 depth 层子菜单：按锚点格子旁边落位，优先放右边，放不下换左边。
pub(crate) fn place_menu_level(depth: usize, anchor_screen: RECT) {
    let Some((hwnd, dpi, count)) =
        with_dock(|d| d.menu_stack.get(depth).map(|l| (l.hwnd, d.dpi, l.items.len()))).flatten()
    else {
        return;
    };
    if count == 0 {
        return;
    }
    let (_, _, w, h) = panel_grid(dpi, count);
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let gap = scale(PANEL_GAP_DIP, dpi);

        let mut x = anchor_screen.right + gap;
        if x + w > wa.right {
            x = anchor_screen.left - gap - w;
        }
        let mut y = anchor_screen.top;
        x = x.clamp(wa.left, (wa.right - w).max(wa.left));
        y = y.clamp(wa.top, (wa.bottom - h).max(wa.top));

        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, scale(12, dpi), scale(12, dpi));
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        trace(&format!("submenu-place: depth={depth} ({x},{y}) {w}x{h} items={count}"));
    }
}

/// 在第 depth 层展开 dir 的内容，锚定在 anchor_screen 旁边。
/// depth 可以是一级面板点开的第一层（0），也可以是子菜单里再点文件夹时
/// 更深的一层——任意深度都走这一个函数，这就是递归子菜单的核心。
pub(crate) fn open_menu_level(depth: usize, dir: &str, anchor_screen: RECT) {
    let mut items = scan_folder(dir);
    if items.is_empty() {
        return;
    }
    for it in &mut items {
        it.icon = load_icon(&it.target);
    }
    // 换到这一层的新内容，说明比它更深的旧子菜单（上次点开的孙子文件夹）
    // 分支已经不对了，先收起来。
    close_levels_from(depth + 1);

    let hwnd = ensure_menu_level(depth);
    with_dock(|d| {
        let lvl = &mut d.menu_stack[depth];
        let old = std::mem::replace(&mut lvl.items, items);
        lvl.dir = dir.to_string();
        lvl.hover = None;
        lvl.pressed = None;
        for it in &old {
            if let Some(h) = it.icon {
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
    });
    place_menu_level(depth, anchor_screen);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    trace(&format!("submenu: open depth={depth}"));
}

// ---------------------------------------------------------------------------
// 撕下悬浮（Tear-off）
// ---------------------------------------------------------------------------

/// 一个 TLBxPanel 类窗口当前到底是"哪一个"：一级面板、子菜单栈的第几层，
/// 还是某个撕出的独立悬浮窗。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelRef {
    Main,
    Stack(usize),
    Torn(usize),
}

/// hwnd 在撕出窗口列表里的下标（不是就返回 None）。
pub(crate) fn torn_index_of(hwnd: HWND) -> Option<usize> {
    with_dock(|d| d.torn.iter().position(|t| t.hwnd == hwnd)).flatten()
}

/// 判定 hwnd 属于三态中的哪一态。
pub(crate) fn resolve_panel(hwnd: HWND) -> PanelRef {
    if let Some(lv) = level_of(hwnd) {
        return PanelRef::Stack(lv);
    }
    if let Some(ti) = torn_index_of(hwnd) {
        return PanelRef::Torn(ti);
    }
    PanelRef::Main
}

pub(crate) fn panel_dpi() -> u32 {
    with_dock(|d| d.dpi).unwrap_or(96)
}

/// r 当前显示的条目数。
pub(crate) fn panel_count(r: PanelRef) -> usize {
    with_dock(|d| match r {
        PanelRef::Stack(lv) => d.menu_stack.get(lv).map(|l| l.items.len()).unwrap_or(0),
        PanelRef::Torn(ti) => d.torn.get(ti).map(|t| t.items.len()).unwrap_or(0),
        PanelRef::Main => d.items.len(),
    })
    .unwrap_or(0)
}

/// 表头图标（图钉 / 关闭）在客户区的矩形，供绘制、点击命中、NCHITTEST 拖拽
/// 排除区共用，避免三处几何定义各写各的、慢慢跑偏。
pub(crate) fn header_icon_rect(dpi: u32, w: i32) -> RECT {
    let header_h = panel_header_h(dpi);
    let icon = scale(PANEL_HEADER_ICON_DIP, dpi);
    let margin = ((header_h - icon) / 2).max(0);
    let left = (w - margin - icon).max(0);
    RECT {
        left,
        top: margin,
        right: (left + icon).max(left),
        bottom: margin + icon,
    }
}

/// 把 src（一级面板或子菜单栈某一层）当前显示的内容"撕"成一个新的独立悬浮窗：
/// 不触碰 src 自身的状态机，只在它当前屏幕位置新建一份独立副本——图标用
/// load_icon 重新加载（不能和 src 共享 HICON，否则双重释放/悬挂指针）。
pub(crate) fn tear_off(src: PanelRef) {
    let src_hwnd = with_dock(|d| match src {
        PanelRef::Stack(lv) => d.menu_stack.get(lv).map(|l| l.hwnd),
        PanelRef::Main => Some(d.panel),
        PanelRef::Torn(_) => None,
    })
    .flatten();
    let Some(src_hwnd) = src_hwnd else { return };

    let targets: Vec<(String, String, String)> = with_dock(|d| match src {
        PanelRef::Stack(lv) => d
            .menu_stack
            .get(lv)
            .map(|l| {
                l.items
                    .iter()
                    .map(|it| (it.target.clone(), it.args.clone(), it.label.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        PanelRef::Main => d
            .items
            .iter()
            .map(|it| (it.target.clone(), it.args.clone(), it.label.clone()))
            .collect(),
        PanelRef::Torn(_) => Vec::new(),
    })
    .unwrap_or_default();
    if targets.is_empty() {
        return;
    }

    let mut rect = RECT::default();
    unsafe {
        let _ = GetWindowRect(src_hwnd, &mut rect);
    }

    let hinstance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("TLBxPanel"),
            w!("TLB-Next Torn"),
            WS_POPUP,
            rect.left,
            rect.top,
            (rect.right - rect.left).max(1),
            (rect.bottom - rect.top).max(1),
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    let items: Vec<Item> = targets
        .into_iter()
        .map(|(target, args, label)| Item {
            icon: load_icon(&target),
            target,
            args,
            label,
        })
        .collect();

    let idx = with_dock(|d| {
        d.torn.push(TornPanel {
            hwnd,
            items,
            hover: None,
            pressed: None,
        });
        d.torn.len() - 1
    })
    .unwrap_or(0);

    let dpi = panel_dpi();
    let (_, _, w, h) = panel_grid(dpi, panel_count(PanelRef::Torn(idx)));
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), rect.left, rect.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, scale(12, dpi), scale(12, dpi));
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        let _ = SetForegroundWindow(hwnd);
    }
    trace(&format!("tear-off: new torn window idx={idx} at ({},{}) {w}x{h}", rect.left, rect.top));
}

/// 关闭一个撕出窗口：释放其条目图标句柄、销毁窗口、从列表移除。
pub(crate) fn close_torn(ti: usize) {
    let removed = with_dock(|d| {
        if ti < d.torn.len() {
            Some(d.torn.remove(ti))
        } else {
            None
        }
    })
    .flatten();
    let Some(t) = removed else { return };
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
    trace(&format!("tear-off: closed torn window idx={ti}"));
}

pub(crate) fn panel_hit(lparam: LPARAM, dpi: u32, count: usize) -> Option<usize> {
    let (cell, pad, _, _) = panel_grid(dpi, count);
    let header_h = panel_header_h(dpi);
    let x = (lparam.0 & 0xFFFF) as i16 as i32 - pad;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 - header_h - pad;
    if x < 0 || y < 0 || cell <= 0 {
        return None;
    }
    let col = x / cell;
    let row = y / cell;
    if col >= PANEL_COLS as i32 {
        return None;
    }
    let idx = (row * PANEL_COLS as i32 + col) as usize;
    if idx < count {
        Some(idx)
    } else {
        None
    }
}

pub(crate) unsafe fn paint_panel(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }

    let r = resolve_panel(hwnd);
    let (dpi, count, hover, pressed, dragging, drag_over, drag_from) = with_dock(|d| match r {
        PanelRef::Stack(lv) => (d.dpi, d.menu_stack[lv].items.len(), d.menu_stack[lv].hover, d.menu_stack[lv].pressed, false, None, None),
        PanelRef::Torn(ti) => (d.dpi, d.torn[ti].items.len(), d.torn[ti].hover, d.torn[ti].pressed, false, None, None),
        PanelRef::Main => (d.dpi, d.items.len(), d.panel_hover, d.panel_pressed, d.dragging, d.drag_over, d.drag_from),
    })
    .unwrap_or((96, 0, None, None, false, None, None));
    let (cell, pad, _, _) = panel_grid(dpi, count);
    let header_h = panel_header_h(dpi);

    // 背景 + 边框
    let brush = unsafe { CreateSolidBrush(color(32, 32, 36)) };
    let pen = unsafe { CreatePen(PS_SOLID, 1, color(58, 58, 66)) };
    let old_brush = unsafe { SelectObject(hdc, brush.into()) };
    let old_pen = unsafe { SelectObject(hdc, pen.into()) };
    unsafe {
        let _ = RoundRect(hdc, 0, 0, rc.right, rc.bottom, scale(12, dpi), scale(12, dpi));
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        let _ = DeleteObject(pen.into());
        let _ = DeleteObject(brush.into());
    }

    // 表头分隔线（细长条，用 0 圆角的 RoundRect 当矩形画，避免额外引入 FillRect/LineTo 的导入）
    if header_h > 0 && rc.right > 0 {
        let hb = unsafe { CreateSolidBrush(color(50, 50, 56)) };
        let hp = unsafe { CreatePen(PS_SOLID, 1, color(50, 50, 56)) };
        let old_hb = unsafe { SelectObject(hdc, hb.into()) };
        let old_hp = unsafe { SelectObject(hdc, hp.into()) };
        unsafe {
            let _ = RoundRect(hdc, 0, header_h - 1, rc.right, header_h, 0, 0);
            SelectObject(hdc, old_hp);
            SelectObject(hdc, old_hb);
            let _ = DeleteObject(hp.into());
            let _ = DeleteObject(hb.into());
        }
    }

    let face = wide("Segoe UI");
    let font = unsafe {
        CreateFontW(
            -scale(11, dpi),
            0, 0, 0,
            400,
            0, 0, 0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            PCWSTR(face.as_ptr()),
        )
    };
    let old_font = unsafe { SelectObject(hdc, font.into()) };
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
    }

    // 表头图标：非撕出窗口画图钉（点击撕出独立悬浮副本），撕出窗口画关闭 ×。
    if header_h > 0 {
        let hrect = header_icon_rect(dpi, rc.right);
        let glyph = match r {
            PanelRef::Torn(_) => "\u{2715}",
            _ => "\u{1F4CC}",
        };
        let mut buf = wide(glyph);
        buf.pop();
        let mut tr = hrect;
        unsafe {
            SetTextColor(hdc, color(200, 200, 208));
            DrawTextW(hdc, &mut buf, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
    }

    let icon_size = scale(PANEL_ICON_DIP, dpi);
    for i in 0..count {
        let col = (i % PANEL_COLS) as i32;
        let row = (i / PANEL_COLS) as i32;
        let cx0 = pad + col * cell;
        let cy0 = header_h + pad + row * cell;

        // hover / pressed 高亮
        let bgc = if pressed == Some(i) {
            Some(color(78, 78, 90))
        } else if hover == Some(i) {
            Some(color(58, 58, 66))
        } else {
            None
        };
        if let Some(bgc) = bgc {
            let b = unsafe { CreateSolidBrush(bgc) };
            let old = unsafe { SelectObject(hdc, b.into()) };
            unsafe {
                let _ = RoundRect(hdc, cx0 + 2, cy0 + 2, cx0 + cell - 2, cy0 + cell - 2, scale(8, dpi), scale(8, dpi));
                SelectObject(hdc, old);
                let _ = DeleteObject(b.into());
            }
        }

        // 拖放排序视觉反馈：被拖起的原格子用暗色提示，当前悬停的目标格子画高亮边框。
        if dragging {
            if drag_from == Some(i) {
                let b = unsafe { CreateSolidBrush(color(44, 44, 50)) };
                let old = unsafe { SelectObject(hdc, b.into()) };
                unsafe {
                    let _ = RoundRect(hdc, cx0 + 2, cy0 + 2, cx0 + cell - 2, cy0 + cell - 2, scale(8, dpi), scale(8, dpi));
                    SelectObject(hdc, old);
                    let _ = DeleteObject(b.into());
                }
            }
            if drag_over == Some(i) && drag_over != drag_from {
                let pen = unsafe { CreatePen(PS_SOLID, 2, color(90, 160, 255)) };
                let old_pen = unsafe { SelectObject(hdc, pen.into()) };
                let old_brush = unsafe { SelectObject(hdc, GetStockObject(NULL_BRUSH)) };
                unsafe {
                    let _ = RoundRect(hdc, cx0 + 1, cy0 + 1, cx0 + cell - 1, cy0 + cell - 1, scale(8, dpi), scale(8, dpi));
                    SelectObject(hdc, old_pen);
                    SelectObject(hdc, old_brush);
                    let _ = DeleteObject(pen.into());
                }
            }
        }

        let (icon, label) = with_dock(|d| {
            let it = match r {
                PanelRef::Stack(lv) => d.menu_stack[lv].items.get(i),
                PanelRef::Torn(ti) => d.torn[ti].items.get(i),
                PanelRef::Main => d.items.get(i),
            };
            it.map(|it| (it.icon, it.label.clone()))
        })
        .flatten()
        .unwrap_or((None, String::new()));

        let ix = cx0 + (cell - icon_size) / 2;
        let iy = cy0 + scale(10, dpi);
        if let Some(hicon) = icon {
            unsafe {
                let _ = DrawIconEx(hdc, ix, iy, hicon, icon_size, icon_size, 0, None, DI_NORMAL);
            }
        } else {
            // 拿不到系统图标（UWP 别名 / URI）：字符瓦片兜底
            let b = unsafe { CreateSolidBrush(color(58, 58, 66)) };
            let old = unsafe { SelectObject(hdc, b.into()) };
            unsafe {
                let _ = RoundRect(hdc, ix, iy, ix + icon_size, iy + icon_size, scale(6, dpi), scale(6, dpi));
                SelectObject(hdc, old);
                let _ = DeleteObject(b.into());
            }
            let ch: String = label.chars().take(1).collect();
            let mut buf = wide(&ch);
            buf.pop(); // DrawTextW 不要结尾 NUL
            let mut tr = RECT { left: ix, top: iy, right: ix + icon_size, bottom: iy + icon_size };
            unsafe {
                SetTextColor(hdc, color(232, 232, 236));
                DrawTextW(hdc, &mut buf, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
        }

        // 标签：图标下方单行省略
        let mut buf: Vec<u16> = OsStr::new(&label).encode_wide().collect();
        let mut tr = RECT {
            left: cx0 + scale(4, dpi),
            top: iy + icon_size + scale(4, dpi),
            right: cx0 + cell - scale(4, dpi),
            bottom: cy0 + cell - scale(4, dpi),
        };
        unsafe {
            SetTextColor(hdc, color(232, 232, 236));
            DrawTextW(hdc, &mut buf, &mut tr, DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
    }

    unsafe {
        SelectObject(hdc, old_font);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(hwnd, &mut ps);
    }
}

/// 第 depth 层（None=一级面板）第 i 项如果是文件夹，就对着它的格子弹出下一层子菜单。
/// 点击展开和悬停展开共用这一个函数。
pub(crate) fn expand_item_if_dir(hwnd: HWND, depth: Option<usize>, i: usize, dpi: u32, count: usize) {
    let target = with_dock(|d| {
        let items = match depth {
            Some(lv) => &d.menu_stack[lv].items,
            None => &d.items,
        };
        items.get(i).map(|it| it.target.clone())
    })
    .flatten();
    let Some(t) = target else { return };
    if !std::path::Path::new(&t).is_dir() {
        return;
    }
    let (cell, pad, _, _) = panel_grid(dpi, count);
    let header_h = panel_header_h(dpi);
    let col = (i % PANEL_COLS) as i32;
    let row = (i / PANEL_COLS) as i32;
    let mut tl = POINT { x: pad + col * cell, y: header_h + pad + row * cell };
    let mut br = POINT { x: pad + col * cell + cell, y: header_h + pad + row * cell + cell };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut tl);
        let _ = ClientToScreen(hwnd, &mut br);
    }
    let anchor = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
    let next_depth = match depth {
        Some(lv) => lv + 1,
        None => 0,
    };
    open_menu_level(next_depth, &t, anchor);
}

pub(crate) unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            unsafe { paint_panel(hwnd) };
            LRESULT(0)
        }
        WM_NCHITTEST => {
            if let PanelRef::Torn(_) = resolve_panel(hwnd) {
                let default = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                if default.0 == HTCLIENT as isize {
                    let mut pt = POINT {
                        x: (lparam.0 & 0xFFFF) as i16 as i32,
                        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                    };
                    unsafe {
                        let _ = ScreenToClient(hwnd, &mut pt);
                    }
                    let dpi = panel_dpi();
                    let mut rc = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rc);
                    }
                    let header_h = panel_header_h(dpi);
                    let hrect = header_icon_rect(dpi, rc.right);
                    let in_header = pt.y >= 0 && pt.y < header_h;
                    let in_icon = pt.x >= hrect.left && pt.x < hrect.right && pt.y >= hrect.top && pt.y < hrect.bottom;
                    if in_header && !in_icon {
                        return LRESULT(HTCAPTION as isize);
                    }
                }
                return default;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            let r = resolve_panel(hwnd);
            let dpi = panel_dpi();
            let count = panel_count(r);
            let h = panel_hit(lparam, dpi, count);
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if matches!(r, PanelRef::Main) {
                let lbutton_down = (wparam.0 & 0x0001) != 0;
                let drag_state = with_dock(|d| (d.drag_from, d.drag_start, d.dragging));
                if let Some((Some(from), Some((sx, sy)), was_dragging)) = drag_state {
                    if !lbutton_down {
                        with_dock(|d| {
                            d.drag_from = None;
                            d.drag_over = None;
                            d.drag_start = None;
                            d.dragging = false;
                        });
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                    } else {
                        let threshold = scale(6, dpi);
                        let now_dragging =
                            was_dragging || (px - sx).abs() > threshold || (py - sy).abs() > threshold;
                        if now_dragging && !was_dragging {
                            trace(&format!("drag: start from idx={from}"));
                        }
                        let changed_over = with_dock(|d| {
                            d.dragging = now_dragging;
                            if now_dragging && d.drag_over != h {
                                d.drag_over = h;
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                        if now_dragging {
                            if changed_over {
                                invalidate(hwnd);
                            }
                            return LRESULT(0);
                        }
                    }
                }
            }
            let changed = with_dock(|d| match r {
                PanelRef::Stack(lv) => {
                    if d.menu_stack[lv].hover != h {
                        d.menu_stack[lv].hover = h;
                        true
                    } else {
                        false
                    }
                }
                PanelRef::Torn(ti) => {
                    if d.torn[ti].hover != h {
                        d.torn[ti].hover = h;
                        true
                    } else {
                        false
                    }
                }
                PanelRef::Main => {
                    if d.panel_hover != h {
                        d.panel_hover = h;
                        true
                    } else {
                        false
                    }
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
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HOVER);
                }
                // hover 真的换了格子（换到别的项，或者移出到空白处变成 None）：
                // 之前那一格如果已经展开了子菜单，这里必须收掉，不能指望"刚好换到
                // 另一个文件夹"才去关——换到非文件夹格子、或者移到面板空白处，
                // 旧的子菜单会一直挂着（这正是移出文件夹后子菜单不收起的根因）。
                // 撕出窗口不参与递归子菜单体系，这里只做 hover 高亮。
                match r {
                    PanelRef::Torn(_) => {}
                    _ => {
                        let next_level = match r {
                            PanelRef::Stack(lv) => lv + 1,
                            _ => 0,
                        };
                        close_levels_from(next_level);
                        if let Some(i) = h {
                            let is_dir = with_dock(|d| {
                                let items = match r {
                                    PanelRef::Stack(lv) => &d.menu_stack[lv].items,
                                    _ => &d.items,
                                };
                                items.get(i).map(|it| std::path::Path::new(&it.target).is_dir())
                            })
                            .flatten()
                            .unwrap_or(false);
                            if is_dir {
                                unsafe {
                                    let _ = SetTimer(Some(hwnd), TIMER_HOVER, HOVER_EXPAND_MS, None);
                                }
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HOVER);
            }
            match resolve_panel(hwnd) {
                PanelRef::Stack(lv) => with_dock(|d| d.menu_stack[lv].hover = None),
                PanelRef::Torn(ti) => with_dock(|d| d.torn[ti].hover = None),
                PanelRef::Main => with_dock(|d| d.panel_hover = None),
            };
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let r = resolve_panel(hwnd);
            let dpi = panel_dpi();
            let count = panel_count(r);
            let (_, _, w, _) = panel_grid(dpi, count);
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let hrect = header_icon_rect(dpi, w);
            if px >= hrect.left && px < hrect.right && py >= hrect.top && py < hrect.bottom {
                // 点在表头图标上：立即处理（撕出 / 关闭），不进入格子按下态。
                match r {
                    PanelRef::Torn(ti) => close_torn(ti),
                    other => tear_off(other),
                }
                return LRESULT(0);
            }
            let h = panel_hit(lparam, dpi, count);
            with_dock(|d| match r {
                PanelRef::Stack(lv) => d.menu_stack[lv].pressed = h,
                PanelRef::Torn(ti) => d.torn[ti].pressed = h,
                PanelRef::Main => d.panel_pressed = h,
            });
            // 拖放排序目前只支持主面板（桌面项）：按下非空格子时先记录拖拽起点，
            // 是否真正进入"拖拽"要等 WM_MOUSEMOVE 里移动超过阈值才算，避免把
            // 普通点击误判成拖拽。SetCapture 保证拖出窗口范围也能继续收到鼠标消息。
            if matches!(r, PanelRef::Main) && h.is_some() {
                with_dock(|d| {
                    d.drag_from = h;
                    d.drag_start = Some((px, py));
                });
                unsafe {
                    SetCapture(hwnd);
                }
            }
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let r = resolve_panel(hwnd);
            let dpi = panel_dpi();
            let count = panel_count(r);
            let h = panel_hit(lparam, dpi, count);
            let mut drag_handled = false;
            if matches!(r, PanelRef::Main) {
                let (from_opt, was_dragging) = with_dock(|d| {
                    let f = d.drag_from.take();
                    let dr = d.dragging;
                    d.drag_over = None;
                    d.drag_start = None;
                    d.dragging = false;
                    (f, dr)
                })
                .unwrap_or((None, false));
                unsafe {
                    let _ = ReleaseCapture();
                }
                if was_dragging {
                    if let (Some(from), Some(to)) = (from_opt, h) {
                        if from != to {
                            let new_names = with_dock(|d| {
                                if from < d.items.len() {
                                    let it = d.items.remove(from);
                                    let to2 = to.min(d.items.len());
                                    d.items.insert(to2, it);
                                }
                                d.items.iter().map(item_filename).collect::<Vec<String>>()
                            })
                            .unwrap_or_default();
                            if let Some(dir) = desktop_path() {
                                save_order(&dir, &new_names);
                            }
                            trace(&format!("drag: reordered idx {from}->{to}"));
                        }
                    }
                    drag_handled = true;
                    invalidate(hwnd);
                }
            }
            if drag_handled {
                return LRESULT(0);
            }
            let pressed = with_dock(|d| match r {
                PanelRef::Stack(lv) => d.menu_stack[lv].pressed.take(),
                PanelRef::Torn(ti) => d.torn[ti].pressed.take(),
                PanelRef::Main => d.panel_pressed.take(),
            })
            .flatten();
            if h == pressed {
                if let Some(i) = h {
                    let it = with_dock(|d| {
                        let src: Option<&Vec<Item>> = match r {
                            PanelRef::Stack(lv) => d.menu_stack.get(lv).map(|l| &l.items),
                            PanelRef::Torn(ti) => d.torn.get(ti).map(|t| &t.items),
                            PanelRef::Main => Some(&d.items),
                        };
                        src.and_then(|v| v.get(i)).map(|it| (it.target.clone(), it.args.clone()))
                    })
                    .flatten();
                    if let Some((t, a)) = it {
                        match r {
                            PanelRef::Torn(_) => {
                                // 撕出窗口暂不支持递归子菜单，文件夹直接按原 P1 行为
                                // 用资源管理器打开（ShellExecute "open" 动词对目录生效）。
                                launch(&t, &a);
                            }
                            PanelRef::Main | PanelRef::Stack(_) => {
                                let is_dir = std::path::Path::new(&t).is_dir();
                                if is_dir {
                                    let depth = match r {
                                        PanelRef::Stack(lv) => Some(lv),
                                        _ => None,
                                    };
                                    expand_item_if_dir(hwnd, depth, i, dpi, count);
                                } else {
                                    close_all_submenus();
                                    hide_panel();
                                    launch(&t, &a);
                                }
                            }
                        }
                    }
                }
            }
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if matches!(resolve_panel(hwnd), PanelRef::Torn(_)) {
                // 撕出窗口永远不因失焦自动收起，只能用表头 × 或 Esc 手动关闭。
                return LRESULT(0);
            }
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let activating = HWND(lparam.0 as *mut core::ffi::c_void);
                if !is_in_menu_tree(activating) {
                    // 焦点彻底跑出了"面板 + 子菜单栈 + 撕出窗口"这棵树，整棵树都收起
                    // （撕出窗口本身不受影响，上面已经提前 return 了）。
                    close_all_submenus();
                    hide_panel();
                }
                // 否则是树内部的焦点转移（比如点开了下一层子菜单，或切到了撕出窗口），
                // 各层窗口都保持展开——这里不能收起当前层，
                // 不然点子文件夹时父级子菜单会跟着消失。
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                match resolve_panel(hwnd) {
                    PanelRef::Stack(lv) => close_levels_from(lv),
                    PanelRef::Torn(ti) => close_torn(ti),
                    PanelRef::Main => hide_panel(),
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_HOVER {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HOVER);
                }
                if torn_index_of(hwnd).is_some() {
                    // 撕出窗口从不为自己排定 TIMER_HOVER（见 WM_MOUSEMOVE），
                    // 这里只是保险，正常不会走到。
                    return LRESULT(0);
                }
                let depth = level_of(hwnd);
                let (dpi, count, h) = with_dock(|d| {
                    let (n, hv) = match depth {
                        Some(lv) => (d.menu_stack[lv].items.len(), d.menu_stack[lv].hover),
                        None => (d.items.len(), d.panel_hover),
                    };
                    (d.dpi, n, hv)
                })
                .unwrap_or((96, 0, None));
                if let Some(i) = h {
                    expand_item_if_dir(hwnd, depth, i, dpi, count);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---------------------------------------------------------------------------
// 交互
// ---------------------------------------------------------------------------

pub(crate) fn launch(target: &str, args: &str) {
    let file = wide(target);
    let verb = wide("open");
    let a = wide(args);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub(crate) fn hit(lparam: LPARAM, btn: i32, count: usize) -> Option<usize> {
    if btn <= 0 {
        return None;
    }
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let idx = x / btn;
    if idx < 0 || idx as usize >= count {
        None
    } else {
        Some(idx as usize)
    }
}

pub(crate) fn client_height(hwnd: HWND) -> i32 {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    rc.bottom - rc.top
}

/// 轮询重扫文件夹（P1 简化版：先用定时器，正确做法是 ReadDirectoryChangesW，
/// 等多级菜单/拖拽都落地后再换）。只有列表真的变了才重建图标、重新落位面板。
pub(crate) fn refresh_folder(hwnd: HWND) {
    let Some(dir) = desktop_path() else {
        return;
    };
    let mut items = scan_folder_ordered(&dir);
    if items.is_empty() {
        return;
    }
    let changed = with_dock(|d| {
        !(d.items.len() == items.len()
            && d.items.iter().zip(items.iter()).all(|(a, b)| a.target == b.target))
    })
    .unwrap_or(false);
    if !changed {
        return;
    }
    for it in &mut items {
        it.icon = load_icon(&it.target);
    }
    let panel = with_dock(|d| {
        for old in &d.items {
            if let Some(h) = old.icon {
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
        d.items = items;
        d.panel
    })
    .unwrap_or_default();
    trace("folder: content changed, refreshed");
    if unsafe { IsWindowVisible(panel).as_bool() } {
        place_panel(panel);
    }
    invalidate(hwnd);
}

// ---------------------------------------------------------------------------
// 窗口过程
// ---------------------------------------------------------------------------
