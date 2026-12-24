#![allow(unused_imports)]

pub(crate) const BUTTON_H_MARGIN_FRACTION: f32 = 0.094;
pub(crate) const MIN_BUTTON_SIZE_DIP: i32 = 20;
pub(crate) const MAX_BUTTON_SIZE_DIP: i32 = 48;
pub(crate) const PADDING_DIP: i32 = 8;
pub(crate) const REPOSITION_INTERVAL_MS: u32 = 150;

/// 事件突发最长等待。超过就强制执行一次重排，避免 debounce 被无限推迟。
pub(crate) const MAX_DEBOUNCE_MS: u64 = 1200;
pub(crate) const TIMER_SETTLE: usize = 1;
/// 轮询重排：Win10 任务按钮是 Explorer 自绘的，增减不产生任何窗口事件，
/// WinEventHook 收不到，只能低频轮询 UIA 快测兜底。
pub(crate) const TIMER_POLL: usize = 2;
pub(crate) const POLL_INTERVAL_MS: u32 = 500;
/// 文件夹内容变化：主路径是 ReadDirectoryChangesW 实时推送（见 fs_watch.rs），
/// 这个定时器只用作收到通知后的一次性 debounce（到点后自己 KillTimer，不循环）。
pub(crate) const TIMER_FOLDER: usize = 3;
pub(crate) const FOLDER_DEBOUNCE_MS: u32 = 300;
/// 兜底慢轮询：万一监控线程没启动成功或意外退出（比如桌面目录句柄打不开），
/// 靠这个低频定时器兜底，不至于完全没反应。
pub(crate) const TIMER_FOLDER_FALLBACK: usize = 5;
pub(crate) const FOLDER_FALLBACK_POLL_MS: u32 = 15000;
pub(crate) const TIMER_HOVER: usize = 4;
pub(crate) const HOVER_EXPAND_MS: u32 = 400; // 悬停展开子菜单的延迟（对齐系统菜单的典型手感）
pub(crate) const HOTKEY_ID: i32 = 0xA311;
pub(crate) const WM_MOUSELEAVE: u32 = 0x02A3;

// 面板网格参数（DIP）
pub(crate) const PANEL_COLS: usize = 4;
pub(crate) const PANEL_CELL_DIP: i32 = 76;
pub(crate) const PANEL_PAD_DIP: i32 = 10;
pub(crate) const PANEL_ICON_DIP: i32 = 32;
pub(crate) const PANEL_GAP_DIP: i32 = 8;
// 表头带（撕出图钉 / 关闭图标）
pub(crate) const PANEL_HEADER_DIP: i32 = 20;
pub(crate) const PANEL_HEADER_ICON_DIP: i32 = 14;

// ---------------------------------------------------------------------------
// 模型
// ---------------------------------------------------------------------------

