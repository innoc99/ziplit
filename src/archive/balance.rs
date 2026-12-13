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

/// 앱에서 시작한 한 작업의 병렬 처리 정책. 0은 자동 선택이에요.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(default)]
pub struct Performance {
    pub threads: usize,
    pub cpu: bool,
    pub io: bool,
    pub buffer: usize,
    pub fast: bool,
}

impl Default for Performance {
    fn default() -> Self {
        Self {
            threads: 0,
            cpu: true,
            io: true,
            buffer: 0,
            fast: false,
        }
    }
}

impl Performance {
    fn limit(self, max: usize) -> usize {
        let requested = if self.threads == 0 { max } else { self.threads };
        requested.clamp(1, max)
    }

    pub(super) fn zip_limit(self, block: usize) -> usize {
        let max = if self.fast || self.threads > 0 { 4 } else { 2 };
        let mib = match self.buffer {
            4 | 8 | 16 => self.buffer,
            _ => 16,
        };
        self.limit(max).min((mib * 1024 * 1024 / block).max(1))
    }
}

// 실제 파일 작업의 지연과 시스템 CPU 여유를 일정 간격으로 확인한다.
pub(super) struct Budget {
    policy: Performance,
    pub width: usize,
    max: usize,
    since: Instant,
    cpu: Option<(u64, u64)>,
    busy_samples: usize,
    samples: usize,
    quiet: usize,
}

impl Budget {
    pub fn new(max: usize, policy: Performance) -> Self {
        let max = policy.limit(max);
        let limit = if max == 1 {
            1
        } else {
            workers().map_or(1, |p| p.current_num_threads()).min(max)
        };
        Self {
            policy,
            width: if policy.fast || !(policy.cpu || policy.io) {
                limit
            } else {
                limit.min(2)
            },
            max: limit,
            since: Instant::now(),
            cpu: if policy.cpu && limit > 1 {
                cpu_times()
            } else {
                None
            },
            busy_samples: 0,
            samples: 0,
            quiet: 0,
        }
    }

    pub fn observe(&mut self, io: Duration) {
        if self.max == 1 || !(self.policy.cpu || self.policy.io) {
            return;
        }
        self.samples += 1;
        self.busy_samples += usize::from(io >= Duration::from_millis(12));
        if self.since.elapsed() < Duration::from_millis(250) {
            return;
        }
        let current = if self.policy.cpu { cpu_times() } else { None };
        let cpu_busy =
            self.cpu
                .zip(current)
                .is_some_and(|((idle, total), (now_idle, now_total))| {
                    let elapsed = now_total.saturating_sub(total);
                    elapsed > 0 && now_idle.saturating_sub(idle) * 10 < elapsed
                });
        self.adjust(cpu_busy || (self.policy.io && self.busy_samples * 5 >= self.samples));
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
    fn per_job_limits() {
        let block = 4 << 20;
        let mut p = Performance::default();
        assert_eq!(p.zip_limit(block), 2);
        p.fast = true;
        assert_eq!(p.zip_limit(block), 4);
        p.fast = false;
        p.cpu = false;
        p.io = false;
        p.threads = 4;
        let fixed = Budget::new(4, p);
        assert_eq!(fixed.width, fixed.max);
        p.threads = 48;
        assert_eq!(p.limit(4), 4);
        p.buffer = 4;
        assert_eq!(p.zip_limit(block), 1);
        p.threads = 1;
        assert_eq!(Budget::new(4, p).width, 1);
    }
    #[test]
    fn pressure_reduces_width_and_recovery_needs_two_quiet_intervals() {
        let mut budget = Budget::new(1, Performance::default());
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
