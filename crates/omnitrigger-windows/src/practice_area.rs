//! 手势练习画板只接管本窗口内的一次按压。Hook 不等待界面更新区域。

use std::sync::{
    atomic::{AtomicI32, AtomicIsize, AtomicU64, Ordering},
    Arc, Mutex, MutexGuard,
};

// 后端重建后，队列里可能还有前一个后端投递的输入。零始终表示未启用。
static NEXT_PAD: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(crate) struct PracticeArea {
    // 只有界面注册、更新和注销时使用。旧回调不能在检查归属后覆盖新画板。
    owner: Mutex<u64>,
    revision: AtomicU64,
    active: AtomicU64,
    hwnd: AtomicIsize,
    // 界面只写未发布的一组，写完再用版本号切换。Hook 始终能读到上一组完整边界。
    bounds: [[AtomicI32; 4]; 2],
}

/// 练习画板的独占注册。释放时仅撤销自己的区域。
pub struct GesturePracticePad {
    area: Arc<PracticeArea>,
    token: u64,
    hwnd: isize,
}

impl PracticeArea {
    fn owner(&self) -> MutexGuard<'_, u64> {
        self.owner.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn bind(self: &Arc<Self>, hwnd: isize) -> GesturePracticePad {
        let mut owner = self.owner();
        let token = NEXT_PAD
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .unwrap_or(0);
        self.active.store(0, Ordering::SeqCst);
        *owner = token;
        GesturePracticePad {
            area: Arc::clone(self),
            token,
            hwnd,
        }
    }

    pub(crate) fn current(&self, token: u64) -> bool {
        token != 0 && self.active.load(Ordering::SeqCst) == token
    }

    fn bounds_at(&self, revision: u64) -> [i32; 4] {
        self.bounds[(revision & 1) as usize]
            .each_ref()
            .map(|v| v.load(Ordering::SeqCst))
    }

    pub(crate) fn hit(&self, foreground: usize, point: (i32, i32)) -> Option<u64> {
        let token = self.active.load(Ordering::SeqCst);
        if token == 0 || self.hwnd.load(Ordering::SeqCst) as usize != foreground {
            return None;
        }
        let (x, y) = client_point(foreground, point)?;
        // 坐标转换期间可能已重绘。转换后取最新边界，若刚好切换则只重读一次。
        for _ in 0..2 {
            let revision = self.revision.load(Ordering::SeqCst);
            let [left, top, right, bottom] = self.bounds_at(revision);
            if !self.current(token) || self.hwnd.load(Ordering::SeqCst) as usize != foreground {
                return None;
            }
            if self.revision.load(Ordering::SeqCst) == revision {
                return ((left..right).contains(&x) && (top..bottom).contains(&y)).then_some(token);
            }
        }
        None
    }
}

impl GesturePracticePad {
    pub(crate) fn belongs_to(&self, area: &Arc<PracticeArea>) -> bool {
        Arc::ptr_eq(&self.area, area) && self.token != 0 && *area.owner() == self.token
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    pub fn accepts(&self, token: u64) -> bool {
        self.token == token && self.area.current(token)
    }

    /// 设置已裁剪的客户区物理像素范围，右边和下边不包含在内。空区域暂时停用。
    pub fn set_bounds(&self, bounds: [i32; 4]) {
        let owner = self.area.owner();
        if self.token == 0 || *owner != self.token {
            return;
        }
        let [left, top, right, bottom] = bounds;
        if self.hwnd == 0 || left >= right || top >= bottom {
            self.area.active.store(0, Ordering::SeqCst);
            return;
        }
        let revision = self.area.revision.load(Ordering::SeqCst);
        if self.area.current(self.token)
            && self.area.hwnd.load(Ordering::SeqCst) == self.hwnd
            && self.area.bounds_at(revision) == bounds
        {
            return;
        }
        let next = revision.wrapping_add(1);
        for (slot, value) in self.area.bounds[(next & 1) as usize].iter().zip(bounds) {
            slot.store(value, Ordering::SeqCst);
        }
        self.area.hwnd.store(self.hwnd, Ordering::SeqCst);
        self.area.revision.store(next, Ordering::SeqCst);
        self.area.active.store(self.token, Ordering::SeqCst);
    }
}

impl Drop for GesturePracticePad {
    fn drop(&mut self) {
        let mut owner = self.area.owner();
        if *owner == self.token {
            self.area.active.store(0, Ordering::SeqCst);
            *owner = 0;
        }
    }
}

#[cfg(not(test))]
fn client_point(window: usize, (x, y): (i32, i32)) -> Option<(i32, i32)> {
    use windows::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::ScreenToClient,
        UI::WindowsAndMessaging::{GetClientRect, GetForegroundWindow, IsIconic, IsWindowVisible},
    };
    let hwnd = HWND(window as *mut std::ffi::c_void);
    let mut point = POINT { x, y };
    let mut client = RECT::default();
    unsafe {
        if GetForegroundWindow() != hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
        {
            return None;
        }
        GetClientRect(hwnd, &mut client).ok()?;
        if !ScreenToClient(hwnd, &mut point).as_bool() {
            return None;
        }
    }
    // 窗口刚缩小而画板还没有重绘时，也不能接管客户区外的按压。
    ((client.left..client.right).contains(&point.x)
        && (client.top..client.bottom).contains(&point.y))
    .then_some((point.x, point.y))
}

#[cfg(test)]
fn client_point(window: usize, point: (i32, i32)) -> Option<(i32, i32)> {
    (window == 0x7755).then_some(point)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 0x7755;
    const BOUNDS: [i32; 4] = [10, 20, 30, 40];

    #[test]
    fn practice_area_requires_a_visible_foreground_pad_and_half_open_bounds() {
        let area = Arc::new(PracticeArea::default());
        let pad = area.bind(WINDOW as isize);
        let token = pad.token();
        assert!(!area.current(0) && !pad.accepts(token));
        assert_eq!(area.hit(WINDOW, (10, 20)), None);
        pad.set_bounds(BOUNDS);
        assert_eq!(area.hit(WINDOW, (10, 20)), Some(token));
        assert_eq!(area.hit(WINDOW, (29, 39)), Some(token));
        for point in [(9, 20), (10, 19), (30, 20), (10, 40)] {
            assert_eq!(area.hit(WINDOW, point), None);
        }
        assert_eq!(area.hit(WINDOW + 1, (10, 20)), None);
        let hidden = area.bind((WINDOW + 1) as isize);
        hidden.set_bounds(BOUNDS);
        assert_eq!(area.hit(WINDOW + 1, (10, 20)), None);
    }

    #[test]
    fn practice_area_repaint_keeps_the_last_complete_bounds_until_the_next_change() {
        let area = Arc::new(PracticeArea::default());
        let pad = area.bind(WINDOW as isize);
        pad.set_bounds(BOUNDS);
        let revision = area.revision.load(Ordering::SeqCst);
        pad.set_bounds(BOUNDS);
        assert_eq!(area.revision.load(Ordering::SeqCst), revision);
        // 模拟下一帧只写了一条边，此时旧画板的中键仍要接管。
        area.bounds[((revision ^ 1) & 1) as usize][0].store(50, Ordering::SeqCst);
        assert_eq!(area.hit(WINDOW, (10, 20)), Some(pad.token()));
        pad.set_bounds([50, 20, 70, 40]);
        assert_eq!(area.hit(WINDOW, (10, 20)), None);
        assert_eq!(area.hit(WINDOW, (50, 20)), Some(pad.token()));
    }

    #[test]
    fn practice_area_disables_an_empty_pad_without_losing_ownership() {
        let area = Arc::new(PracticeArea::default());
        let pad = area.bind(WINDOW as isize);
        let token = pad.token();
        for empty in [[10, 20, 10, 40], [10, 40, 30, 20]] {
            pad.set_bounds(BOUNDS);
            assert!(pad.accepts(token));
            pad.set_bounds(empty);
            assert!(pad.belongs_to(&area));
            assert!(!area.current(token) && !pad.accepts(token));
            assert_eq!(area.hit(WINDOW, (10, 20)), None);
        }
        pad.set_bounds(BOUNDS);
        drop(pad);
        assert!(!area.current(token));
        assert_eq!(area.hit(WINDOW, (10, 20)), None);
    }

    #[test]
    fn practice_area_rejects_late_callbacks_and_tokens_across_backends() {
        let area = Arc::new(PracticeArea::default());
        let other = Arc::new(PracticeArea::default());
        let old = area.bind(WINDOW as isize);
        old.set_bounds(BOUNDS);
        let current = area.bind(WINDOW as isize);
        let separate = other.bind(WINDOW as isize);
        assert!(!old.belongs_to(&area) && !current.belongs_to(&other));
        assert!(!old.accepts(old.token()));
        assert_eq!(area.hit(WINDOW, (10, 20)), None);
        current.set_bounds(BOUNDS);
        separate.set_bounds(BOUNDS);
        assert!(!current.accepts(old.token()) && !current.accepts(separate.token()));
        old.set_bounds([0, 0, 5, 5]);
        assert_eq!(area.hit(WINDOW, (1, 1)), None);
        drop(old);
        assert_eq!(area.hit(WINDOW, (10, 20)), Some(current.token()));
        assert!(other.current(separate.token()));
    }
}
