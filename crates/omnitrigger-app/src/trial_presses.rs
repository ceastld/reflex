//! 试用盘收起与拖拽识别分属不同的 UI 轮询。同一次按下不能先取消试用再打开日常盘。
use omnitrigger_core::{DragEvent, DragPhase};

#[derive(Default)]
pub(super) struct TrialPresses {
    // 编号在同一个监听器内递增。回放队列可让较早的 Started 晚于新的按下通知。
    through: Option<(u64, u64)>,
    cancelled_hit: Option<u64>,
}

#[derive(PartialEq, Eq, Debug)]
pub(super) enum Start {
    Forward,
    Cancel,
    CloseTrial,
}

impl TrialPresses {
    pub(super) fn during_trial(&mut self, press: u64, generation: u64) {
        if self.through.is_none_or(|(last, _)| press > last) {
            self.through = Some((press, generation));
        }
    }

    pub(super) fn classify(&mut self, event: &DragEvent, press: u64, generation: u64) -> Start {
        if event.phase != DragPhase::Started {
            return Start::Forward;
        }
        self.cancelled_hit = None;
        if press == 0 {
            self.cancelled_hit = Some(event.id);
            return Start::Cancel;
        }
        let Some((last, trial)) = self.through else {
            return Start::Forward;
        };
        if press > last {
            return Start::Forward;
        }
        self.cancelled_hit = Some(event.id);
        if trial == generation && press == last {
            Start::CloseTrial
        } else {
            Start::Cancel
        }
    }

    pub(super) fn skip_cancelled_hit(&mut self, id: u64) -> bool {
        // 拖拽认领后还会按序交付一次同一绑定的 Triggered，仅丢弃这一条。
        self.cancelled_hit.take() == Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn start(session: u64) -> DragEvent {
        DragEvent {
            id: 17,
            session,
            phase: DragPhase::Started,
            origin: (-100, 70),
            position: (-76, 70),
        }
    }

    #[test]
    fn closing_trial_and_dragging_in_separate_polls_never_runs_the_old_wheel() {
        let mut presses = TrialPresses::default();
        assert_eq!(presses.classify(&start(1), 12, 8), Start::Forward);
        presses.during_trial(13, 8);
        // 窗外按下先关闭试用。下一轮才达到阈值，此时已经没有试用记录。
        assert_eq!(presses.classify(&start(2), 13, 9), Start::Cancel);
        assert!(presses.skip_cancelled_hit(17));
        assert!(!presses.skip_cancelled_hit(17));
        let release = DragEvent {
            phase: DragPhase::Ended,
            ..start(2)
        };
        assert_eq!(presses.classify(&release, 0, 9), Start::Forward);
        // 新按压可以使用同一键、同一绑定与同一坐标。
        assert_eq!(presses.classify(&start(3), 14, 9), Start::Forward);
        assert!(!presses.skip_cancelled_hit(17));
    }

    #[test]
    fn unverified_start_cancels_even_before_the_first_trial() {
        let mut presses = TrialPresses::default();
        assert_eq!(presses.classify(&start(1), 0, 0), Start::Cancel);
        assert!(presses.skip_cancelled_hit(17));
        assert_eq!(presses.classify(&start(2), 1, 0), Start::Forward);
    }

    #[test]
    fn same_poll_can_close_the_trial_but_a_late_drag_cannot_close_a_new_one() {
        let mut presses = TrialPresses::default();
        presses.during_trial(101, 42);
        assert_eq!(presses.classify(&start(3), 101, 42), Start::CloseTrial);
        assert!(!presses.skip_cancelled_hit(111));
        presses.during_trial(103, 44);
        presses.during_trial(101, 44);
        assert_eq!(presses.classify(&start(4), 101, 44), Start::Cancel);
        assert_eq!(presses.classify(&start(5), 103, 46), Start::Cancel);
        assert_eq!(presses.classify(&start(6), 104, 46), Start::Forward);
        assert!(!presses.skip_cancelled_hit(17));
    }
}
