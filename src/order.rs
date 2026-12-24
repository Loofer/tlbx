#![allow(unused_imports)]
use crate::util::*;

// ---------------------------------------------------------------------------
// 自定义排序持久化
// ---------------------------------------------------------------------------
// 拖放排序需要"记住"用户手动调整过的顺序，否则下一次 scan_folder 重新扫描
// （轮询 / ReadDirectoryChangesW 变更通知触发的 refresh_folder）会按字母序
// 把顺序冲回去。这里按目录路径哈希出一个文件名，在 %LOCALAPPDATA%\tlbx\order\
// 下存一份纯文本（一行一个文件名），不引入 JSON/序列化库，保持依赖最小。
//
// 只存"文件名"不存完整路径：目录整体改名/移动不受影响；目录内某一项改名后
// 会在下次扫描里被当成"新项"追加到末尾——这是可接受的简化，先验证主链路。

fn hash_path(dir: &str) -> u64 {
    // FNV-1a 64 位，忽略大小写，避免引入哈希库依赖。
    let norm = dir.to_lowercase();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in norm.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn order_dir() -> Option<std::path::PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    let dir = std::path::PathBuf::from(base).join("tlbx").join("order");
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    Some(dir)
}

fn order_file_for(dir: &str) -> Option<std::path::PathBuf> {
    let base = order_dir()?;
    Some(base.join(format!("{:016x}.txt", hash_path(dir))))
}

/// 读取某目录已保存的自定义顺序（文件名列表）。文件不存在/读失败时返回空列表
/// （调用方会退化为 scan_folder 的默认字母序，不是错误）。
pub(crate) fn load_order(dir: &str) -> Vec<String> {
    let Some(path) = order_file_for(dir) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// 保存某目录的自定义顺序（整体覆盖写入）。
pub(crate) fn save_order(dir: &str, order: &[String]) {
    let Some(path) = order_file_for(dir) else {
        trace("order: 无法定位 LOCALAPPDATA，自定义顺序未持久化");
        return;
    };
    let text = order.join("\n");
    if let Err(e) = std::fs::write(&path, text) {
        trace(&format!("order: 写入排序文件失败: {e:?}"));
    }
}
