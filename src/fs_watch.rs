#![allow(unused_imports)]
use crate::winapi::*;
use crate::consts::*;
use crate::model::*;
use crate::util::*;

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

/// 桌面目录变更通知到达时投递给主窗口的自定义消息。
/// 主窗口收到后只做 debounce 限流，真正的刷新仍由 refresh_folder 完成
/// （它自己会比对内容，没真变化就什么也不做，所以这里不解析具体是哪个文件变了）。
pub(crate) const WM_APP_FOLDER_CHANGED: u32 = 0x8000 + 2;

/// 监控线程当前持有的目录句柄，存成裸 isize 供主线程 stop 时取消/关闭。
/// 0 表示当前没有监控线程在跑。
static WATCH_HANDLE: AtomicIsize = AtomicIsize::new(0);
/// 主线程请求监控线程退出的信号。
static WATCH_STOP: AtomicBool = AtomicBool::new(false);

/// 启动桌面目录的实时变更监控（ReadDirectoryChangesW，独立后台线程）。
/// 失败（比如句柄打不开）只记日志、静默放弃：上层还有 TIMER_FOLDER_FALLBACK
/// 低频轮询兜底，不会导致"文件夹内容变化"这个功能完全失效。
pub(crate) fn start_desktop_watcher(hwnd: HWND) {
    let Some(dir) = desktop_path() else {
        trace("watch: desktop_path 不可用，跳过实时监控，依赖兜底轮询");
        return;
    };
    WATCH_STOP.store(false, Ordering::SeqCst);
    let hwnd_raw = hwnd.0 as isize;
    let spawned = std::thread::Builder::new()
        .name("tlbx-fs-watch".into())
        .spawn(move || watch_loop(dir, hwnd_raw))
        .is_ok();
    if !spawned {
        trace("watch: 监控线程启动失败，依赖兜底轮询");
    }
}

/// 请求监控线程优雅退出：先置退出标志，再对它还握着的句柄发 CancelIoEx + CloseHandle，
/// 把线程正阻塞等待的那次 ReadDirectoryChangesW 唤醒并结束。
/// 不直接从外部 CloseHandle 一个另一线程正阻塞使用的句柄——那样不保证安全；
/// CancelIoEx 才是官方认可的取消未决异步 I/O 的方式。进程退出前调用一次即可。
pub(crate) fn stop_desktop_watcher() {
    WATCH_STOP.store(true, Ordering::SeqCst);
    let raw = WATCH_HANDLE.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let handle = HANDLE(raw as *mut core::ffi::c_void);
            let _ = CancelIoEx(handle, None);
            let _ = CloseHandle(handle);
        }
    }
}

/// 监控线程主体：阻塞式地反复发起 overlapped ReadDirectoryChangesW，
/// 每次完成就给主窗口投一条 WM_APP_FOLDER_CHANGED，主线程负责 debounce。
/// 只看桌面目录的直接子项（bWatchSubtree=false），跟 scan_folder 的范围一致。
fn watch_loop(dir: String, hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let wide_dir = wide(&dir);

    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide_dir.as_ptr()),
            0x0001, // FILE_LIST_DIRECTORY：监控目录变更所需的最小访问权限
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    };
    let handle = match handle {
        Ok(h) => h,
        Err(e) => {
            trace(&format!("watch: 打开桌面目录失败，依赖兜底轮询: {e:?}"));
            return;
        }
    };
    WATCH_HANDLE.store(handle.0 as isize, Ordering::SeqCst);

    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
    let event = match event {
        Ok(h) => h,
        Err(e) => {
            trace(&format!("watch: CreateEventW 失败，依赖兜底轮询: {e:?}"));
            WATCH_HANDLE.store(0, Ordering::SeqCst);
            unsafe {
                let _ = CloseHandle(handle);
            }
            return;
        }
    };

    let mut overlapped = OVERLAPPED::default();
    overlapped.hEvent = event;
    let mut buf = [0u8; 8192];

    trace("watch: 桌面目录实时监控已启动");
    loop {
        if WATCH_STOP.load(Ordering::SeqCst) {
            break;
        }
        // 手动重置事件：上一轮的信号必须清掉，否则下一次 WaitForSingleObject
        // 会被旧信号骗过去，误以为新变更到了。
        unsafe {
            let _ = ResetEvent(event);
        }

        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
                None,
                Some(&mut overlapped as *mut OVERLAPPED),
                None,
            )
        };
        if ok.is_err() {
            trace("watch: ReadDirectoryChangesW 投递失败，监控线程退出，依赖兜底轮询");
            break;
        }

        let wait = unsafe { WaitForSingleObject(event, INFINITE) };
        if WATCH_STOP.load(Ordering::SeqCst) {
            break;
        }
        if wait != WAIT_OBJECT_0 {
            trace("watch: WaitForSingleObject 异常返回，监控线程退出，依赖兜底轮询");
            break;
        }

        let mut transferred = 0u32;
        let got = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, false) };
        if got.is_err() {
            // 常见于 stop_desktop_watcher 的 CancelIoEx/CloseHandle 把这次等待唤醒，
            // 属于正常收尾路径，不是真的出错。
            trace("watch: GetOverlappedResult 失败（多半是正常收尾），监控线程退出");
            break;
        }

        // 不解析 FILE_NOTIFY_INFORMATION 具体内容（缓冲区溢出时 transferred 也可能是 0）：
        // 收到通知就触发一次 debounce 刷新，真正"要不要重建"交给 refresh_folder 自己
        // 比对，这样即使变更细节丢失也不会漏刷新。
        trace("watch: 检测到桌面目录变化，投递 WM_APP_FOLDER_CHANGED");
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_FOLDER_CHANGED, WPARAM(0), LPARAM(0));
        }
    }

    WATCH_HANDLE.store(0, Ordering::SeqCst);
    unsafe {
        let _ = CloseHandle(handle);
        let _ = CloseHandle(event);
    }
    trace("watch: 监控线程已退出");
}

