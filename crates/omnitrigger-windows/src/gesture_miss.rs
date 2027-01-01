use omnitrigger_core::GestureMiss;
use std::{
    fmt,
    sync::{Arc, Mutex},
    time::Instant,
};

type Latest = (Instant, GestureMiss);

/// 一批监听配置只保留最近一次未命中的中键手势。克隆句柄共享同一份结果。
#[derive(Clone, Default)]
pub struct GestureMissInbox(Arc<Mutex<Option<Latest>>>);

impl fmt::Debug for GestureMissInbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GestureMissInbox").finish_non_exhaustive()
    }
}

impl GestureMissInbox {
    /// 取走松手时刻和归一化结果。没有新笔迹或正写入时返回 None。
    pub fn take(&self) -> Option<(Instant, GestureMiss)> {
        self.0.try_lock().ok()?.take()
    }

    #[cfg(windows)]
    pub(crate) fn offer(&self, miss: GestureMiss) {
        // UI 恰好在取上一笔时允许略过本次诊断，Hook 不等待也不向动作队列投递。
        if let Ok(mut slot) = self.0.try_lock() {
            *slot = Some((Instant::now(), miss));
        }
    }
}
