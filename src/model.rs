#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::util::*;
use crate::order::*;

pub(crate) struct Item {
    pub(crate) target: String,
    pub(crate) args: String,
    pub(crate) label: String,
    pub(crate) icon: Option<windows::Win32::UI::WindowsAndMessaging::HICON>,
}

pub(crate) fn default_items() -> Vec<Item> {
    let mk = |label: &str, target: &str| Item {
        label: label.into(),
        target: target.into(),
        args: String::new(),
        icon: None,
    };
    vec![
        mk("记事本", "notepad.exe"),
        mk("计算器", "calc.exe"),
        mk("画图", "mspaint.exe"),
        mk("命令提示符", "cmd.exe"),
        mk("资源管理器", "explorer.exe"),
        mk("PowerShell", "powershell.exe"),
        mk("设置", "ms-settings:"),
        mk("控制面板", "control.exe"),
        mk("任务管理器", "taskmgr.exe"),
        mk("注册表", "regedit.exe"),
        mk("写字板", "write.exe"),
        mk("远程桌面", "mstsc.exe"),
    ]
}

/// 桌面目录：先用 %USERPROFILE%\Desktop 这个最常见的路径。
/// 没处理 OneDrive 重定向 / KnownFolder 的情况，先验证"工具栏=文件夹"这条链路。
pub(crate) fn desktop_path() -> Option<String> {
    std::env::var("USERPROFILE").ok().map(|u| format!("{u}\\Desktop"))
}

/// 读一个真实目录的直接子项，生成按钮列表。
/// 文件夹排前面，按名称（忽略大小写）排序；跳过隐藏/系统属性文件
/// 和 desktop.ini。子文件夹暂时也当普通按钮处理（点击用 ShellExecute
/// "open" 动词——对目录会用资源管理器打开），多级文件夹菜单是下一步。
pub(crate) fn scan_folder(dir: &str) -> Vec<Item> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
    entries.sort_by(|a, b| {
        let ad = a.path().is_dir();
        let bd = b.path().is_dir();
        bd.cmp(&ad).then_with(|| {
            a.file_name()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&b.file_name().to_string_lossy().to_lowercase())
        })
    });
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        if let Ok(meta) = e.metadata() {
            use std::os::windows::fs::MetadataExt;
            let attrs = meta.file_attributes();
            if attrs & 0x2 != 0 || attrs & 0x4 != 0 {
                continue;
            }
        }
        let path = e.path();
        let target = path.to_string_lossy().to_string();
        let label = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(name);
        out.push(Item {
            label,
            target,
            args: String::new(),
            icon: None,
        });
    }
    out
}

/// 文件名（不含目录路径），用于匹配持久化的自定义顺序列表。
pub(crate) fn item_filename(it: &Item) -> String {
    std::path::Path::new(&it.target)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| it.target.clone())
}

/// 按目录扫描并套用持久化的自定义顺序：顺序文件里登记过的文件名按登记顺序
/// 排在前面，没登记过的（新增文件）按 scan_folder 的默认排序追加在后面。
/// 拖放排序落盘后，轮询 / 实时监控再次扫描都走这条路径，不会把手动调整过的
/// 顺序冲回默认字母序。
pub(crate) fn scan_folder_ordered(dir: &str) -> Vec<Item> {
    let mut items = scan_folder(dir);
    let order = load_order(dir);
    if order.is_empty() {
        return items;
    }
    let mut ordered: Vec<Item> = Vec::with_capacity(items.len());
    for name in &order {
        if let Some(pos) = items.iter().position(|it| &item_filename(it) == name) {
            ordered.push(items.remove(pos));
        }
    }
    ordered.append(&mut items);
    ordered
}

/// 用 SHGetFileInfo 拿系统真实图标。注意不能带 SHGFI_USEFILEATTRIBUTES：
/// 那会让 shell 不访问文件、只按扩展名给通用图标。
/// 先 SearchPath 解析全路径（notepad.exe 这类裸名不在当前目录）。
/// UWP 别名（calc）和 URI（ms-settings:）拿不到时返回 None，绘制退化为字符瓦片。
pub(crate) fn load_icon(target: &str) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    if target.ends_with(':') || target.contains("://") {
        return None;
    }
    let name = wide(target);
    let mut buf = [0u16; 512];
    let n = unsafe {
        SearchPathW(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            PCWSTR::null(),
            Some(&mut buf),
            None,
        )
    } as usize;
    let path: Vec<u16> = if n > 0 && n < buf.len() {
        buf[..n].to_vec()
    } else {
        name[..name.len() - 1].to_vec()
    };
    let mut full = path;
    full.push(0);
    let mut info = SHFILEINFOW::default();
    let r = unsafe {
        SHGetFileInfoW(
            PCWSTR(full.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if r != 0 && !info.hIcon.is_invalid() {
        Some(info.hIcon)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------

pub(crate) struct Dock {
    pub(crate) items: Vec<Item>,
    pub(crate) taskbar: HWND,
    pub(crate) hook: Option<HWINEVENTHOOK>,
    /// 多事件监听：位置变化 + 创建/销毁/显示/隐藏。
    /// 任务按钮增减不改变窗口位置，只靠 LOCATIONCHANGE 收不到。
    pub(crate) hooks: Vec<HWINEVENTHOOK>,
    pub(crate) main: HWND,
    pub(crate) hover: Option<usize>,
    pub(crate) pressed: Option<usize>,
    pub(crate) dpi: u32,
    pub(crate) last: Option<(i32, i32, i32, i32)>,
    /// 本轮事件突发的起始时刻（ms）。0 表示当前没有待处理的重排。
    pub(crate) burst_start: u64,
    /// true = 使用独立 topmost 窗口跟随任务栏（Win10 验证模式）。
    pub(crate) floating: bool,
    /// 图标面板窗口（独立 topmost 弹出窗）
    pub(crate) panel: HWND,
    pub(crate) panel_hover: Option<usize>,
    pub(crate) panel_pressed: Option<usize>,
    /// 面板最近一次收起的时刻。防止“点按钮时面板先失焦收起、
    /// 随后按钮的 LBUTTONUP 又把它打开”的抖动。
    pub(crate) panel_hidden_at: u64,
    /// 上一次量到的按钮簇。探测线程在飞/超时时沿用它，
    /// 避免位置瞬间降级回系统图标边而盖住按钮。
    pub(crate) last_cluster: Option<RECT>,
    /// 子菜单栈：支持任意深度递归展开。menu_stack[0] 是一级面板点开文件夹后
    /// 弹出的第一层子菜单，再点里面的文件夹就往栈里多推一层，每层独立窗口
    /// （复用 TLBxPanel 这个窗口类），按深度懒创建、隐藏后复用，不频繁销毁。
    pub(crate) menu_stack: Vec<MenuLevel>,
    /// 文件夹变更通知 debounce 的突发起始时刻（ms）。0 表示当前没有待处理的刷新。
    /// 用法镜像 burst_start：防止变更持续不断时无限期推迟刷新。
    pub(crate) folder_burst_start: u64,
    /// 撕出的独立悬浮窗口列表。每个都是独立窗口 + 独立条目副本（图标重新加载，
    /// 不与主面板/子菜单共享 HICON），不受失焦/鼠标移出自动收起逻辑影响。
    pub(crate) torn: Vec<TornPanel>,
    /// 主面板格子拖放排序状态（范围先限于主面板/桌面项；子菜单栈和撕出窗口
    /// 的拖放排序留作后续步骤）：drag_from 是拖拽起点格子索引，drag_over 是
    /// 当前悬停的目标格子，drag_start 是按下时的客户区坐标（用于判定是否
    /// 超过拖拽阈值），dragging 表示是否已经真正进入拖拽态（超过阈值才算，
    /// 避免把手抖几像素的普通点击误判成拖拽）。
    pub(crate) drag_from: Option<usize>,
    pub(crate) drag_over: Option<usize>,
    pub(crate) drag_start: Option<(i32, i32)>,
    pub(crate) dragging: bool,
}

/// 子菜单栈的一层。
pub(crate) struct MenuLevel {
    pub(crate) hwnd: HWND,
    pub(crate) items: Vec<Item>,
    pub(crate) hover: Option<usize>,
    pub(crate) pressed: Option<usize>,
    /// 这一层展示的文件夹路径（目前只用于诊断日志，后续子菜单刷新可能用到）。
    pub(crate) dir: String,
}

/// 撕出的独立悬浮窗口：从主面板或子菜单栈某一层"撕"出来的独立副本，
/// 不受父级收起逻辑影响，可拖动、可手动关闭。items 是独立拷贝（图标用
/// load_icon 重新加载，不与来源共享 HICON）。
pub(crate) struct TornPanel {
    pub(crate) hwnd: HWND,
    pub(crate) items: Vec<Item>,
    pub(crate) hover: Option<usize>,
    pub(crate) pressed: Option<usize>,
}

impl Dock {
    pub(crate) fn button_size(&self, taskbar_thickness: i32) -> i32 {
        let margin = (taskbar_thickness as f32 * BUTTON_H_MARGIN_FRACTION).round() as i32;
        let dpi_scale = self.dpi as f32 / 96.0;
        let min = (MIN_BUTTON_SIZE_DIP as f32 * dpi_scale) as i32;
        let max = (MAX_BUTTON_SIZE_DIP as f32 * dpi_scale) as i32;
        (taskbar_thickness - 2 * margin).clamp(min, max)
    }
}

thread_local! {
    pub(crate) static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
}

pub(crate) fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    DOCK.with(|d| d.borrow_mut().as_mut().map(f))
}

// ---------------------------------------------------------------------------
// 工具
// ---------------------------------------------------------------------------

