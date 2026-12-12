use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rayon::{ThreadPool, ThreadPoolBuilder};

pub(super) fn workers() -> Option<&'static ThreadPool> {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        ThreadPoolBuilder::new()
            .num_threads(cpus.clamp(1, 4))
            .thread_name(|i| format!("ZipLit-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

// 실제 파일 작업의 지연과 시스템 CPU 여유를 일정 간격으로 확인한다.
pub(super) struct Budget {
    pub width: usize,
    max: usize,
    since: Instant,
    cpu: Option<(u64, u64)>,
    busy_samples: usize,
    samples: usize,
    quiet: usize,
}

impl Budget {
    pub fn new(max: usize) -> Self {
        let limit = if max == 1 {
            1
        } else {
            workers().map_or(1, |p| p.current_num_threads()).min(max)
        };
        Self {
            width: limit.min(2),
            max: limit,
            since: Instant::now(),
            cpu: if limit > 1 { cpu_times() } else { None },
            busy_samples: 0,
            samples: 0,
            quiet: 0,
        }
    }

    pub fn observe(&mut self, io: Duration) {
        self.samples += 1;
        self.busy_samples += usize::from(io >= Duration::from_millis(12));
        if self.since.elapsed() < Duration::from_millis(250) {
            return;
        }
        let current = cpu_times();
        let cpu_busy =
            self.cpu
                .zip(current)
                .is_some_and(|((idle, total), (now_idle, now_total))| {
                    let elapsed = now_total.saturating_sub(total);
                    elapsed > 0 && now_idle.saturating_sub(idle) * 10 < elapsed
                });
        self.adjust(cpu_busy || self.busy_samples * 5 >= self.samples);
        self.since = Instant::now();
        self.cpu = current;
        self.busy_samples = 0;
        self.samples = 0;
    }
    fn adjust(&mut self, busy: bool) {
        if busy {
            self.width = (self.width / 2).max(1);
            self.quiet = 0;
        } else {
            self.quiet += 1;
            if self.quiet >= 2 {
                self.width = (self.width + 1).min(self.max);
                self.quiet = 0;
            }
        }
    }
}

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let mut times = [FILETIME::default(); 3];
    let [idle, kernel, user] = &mut times;
    // 각 포인터는 호출 동안 유효한 서로 다른 출력 슬롯이다.
    if unsafe { GetSystemTimes(idle, kernel, user) } == 0 {
        return None;
    }
    let [idle, kernel, user] =
        times.map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime));
    Some((idle, kernel + user))
}
#[cfg(not(windows))]
fn cpu_times() -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pressure_reduces_width_and_recovery_needs_two_quiet_intervals() {
        let mut budget = Budget::new(1);
        budget.max = 4;
        budget.width = 4;
        budget.adjust(true);
        assert_eq!(budget.width, 2);
        budget.adjust(true);
        budget.adjust(true);
        assert_eq!(budget.width, 1);
        budget.adjust(false);
        assert_eq!(budget.width, 1);
        budget.adjust(false);
        assert_eq!(budget.width, 2);
        for _ in 0..10 {
            budget.adjust(false);
        }
        assert_eq!(budget.width, 4);
    }
}
