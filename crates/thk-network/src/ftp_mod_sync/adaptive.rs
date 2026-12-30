use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use thk_core::{ThkError, ThkResult};
use tokio::sync::{Mutex as AsyncMutex, Notify};
use tokio_util::sync::CancellationToken;

const SPEED_WINDOW: Duration = Duration::from_secs(2);
const REBALANCE_INTERVAL: Duration = Duration::from_millis(2500);
const STALL_COOLDOWN: Duration = Duration::from_secs(5);

pub struct BandwidthLimiter {
    limit_bps: AtomicU64,
    next_allowed: AsyncMutex<tokio::time::Instant>,
    limit_changed: Notify,
}

impl BandwidthLimiter {
    pub fn new(limit_bps: u64) -> Self {
        Self {
            limit_bps: AtomicU64::new(limit_bps),
            next_allowed: AsyncMutex::new(tokio::time::Instant::now()),
            limit_changed: Notify::new(),
        }
    }

    pub fn set_limit_bps(&self, limit_bps: u64) {
        let prev = self.limit_bps.swap(limit_bps, Ordering::Relaxed);
        if limit_bps == 0 || (prev > 0 && limit_bps > prev) {
            if let Ok(mut guard) = self.next_allowed.try_lock() {
                *guard = tokio::time::Instant::now();
            }
            self.limit_changed.notify_waiters();
        }
    }

    pub fn limit_bps(&self) -> u64 {
        self.limit_bps.load(Ordering::Relaxed)
    }

    pub async fn acquire(&self, bytes: usize, cancel: &CancellationToken) -> ThkResult<()> {
        if cancel.is_cancelled() {
            return Err(ThkError::Cancelled);
        }
        let bps = self.limit_bps.load(Ordering::Relaxed);
        if bps == 0 || bytes == 0 {
            return Ok(());
        }

        let step = Duration::try_from_secs_f64((bytes as f64 / bps as f64).max(0.0))
            .unwrap_or(Duration::from_secs(60))
            .min(Duration::from_secs(60));
        let wait_until = {
            let mut guard = self.next_allowed.lock().await;
            let now = tokio::time::Instant::now();
            let base = if *guard + Duration::from_millis(500) < now {
                now
            } else {
                *guard
            };
            let target = base + step;
            *guard = target;
            target
        };

        let now = tokio::time::Instant::now();
        if wait_until > now {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let mut guard = self.next_allowed.lock().await;
                    *guard = guard.checked_sub(step).unwrap_or_else(tokio::time::Instant::now);
                    return Err(ThkError::Cancelled);
                }
                _ = self.limit_changed.notified() => {}
                _ = tokio::time::sleep_until(wait_until) => {}
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct RollingSpeedMeter {
    samples: Mutex<VecDeque<(Instant, u64)>>,
}

impl RollingSpeedMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_bytes(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let now = Instant::now();
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        while let Some((ts, _)) = guard.front() {
            if now.duration_since(*ts) > SPEED_WINDOW {
                guard.pop_front();
            } else {
                break;
            }
        }
        guard.push_back((now, bytes));
    }

    pub fn bytes_per_sec(&self) -> u64 {
        let now = Instant::now();
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        while let Some((ts, _)) = guard.front() {
            if now.duration_since(*ts) > SPEED_WINDOW {
                guard.pop_front();
            } else {
                break;
            }
        }
        let Some((first_ts, _)) = guard.front() else {
            return 0;
        };
        let total: u64 = guard.iter().map(|(_, b)| *b).sum();
        let span = now.duration_since(*first_ts).as_secs_f64().clamp(0.25, 2.0);
        (total as f64 / span) as u64
    }
}

pub fn adaptive_chunk_size(bytes_per_sec: u64) -> usize {
    if bytes_per_sec < 256 * 1024 {
        32 * 1024
    } else if bytes_per_sec < 2 * 1024 * 1024 {
        64 * 1024
    } else if bytes_per_sec < 10 * 1024 * 1024 {
        128 * 1024
    } else if bytes_per_sec < 40 * 1024 * 1024 {
        256 * 1024
    } else {
        512 * 1024
    }
}

pub fn adaptive_timeouts(bytes_per_sec: u64, rtt_ms: u32) -> (Duration, Duration) {
    if (bytes_per_sec > 0 && bytes_per_sec < 256 * 1024) || rtt_ms > 200 {
        (Duration::from_secs(20), Duration::from_secs(45))
    } else if bytes_per_sec >= 5 * 1024 * 1024 && rtt_ms <= 60 {
        (Duration::from_secs(10), Duration::from_secs(20))
    } else {
        (Duration::from_secs(14), Duration::from_secs(30))
    }
}

struct AdaptiveState {
    auto_mode: bool,
    hard_cap: usize,
    prev_bps: u64,
    last_eval: Instant,
    cooldown_until: Option<Instant>,
    last_scaled_up: bool,
    stalled_since_last: bool,
}

pub struct AdaptiveConcurrencyController {
    target: AtomicUsize,
    rtt_ms: u32,
    speed: RollingSpeedMeter,
    state: Mutex<AdaptiveState>,
    notify: Notify,
}

impl AdaptiveConcurrencyController {
    pub fn new(
        user_max_connections: usize,
        hard_cap: usize,
        initial_rtt_ms: u32,
        is_lan: bool,
        total_files: usize,
    ) -> Self {
        let cap = hard_cap.clamp(1, 16);
        let file_cap = total_files.max(1).min(cap);
        let auto_mode = user_max_connections == 0;
        let initial = if auto_mode {
            let start = if is_lan || initial_rtt_ms < 30 {
                4
            } else if initial_rtt_ms <= 120 {
                3
            } else {
                2
            };
            start.clamp(1, file_cap)
        } else {
            user_max_connections.clamp(1, file_cap)
        };

        Self {
            target: AtomicUsize::new(initial),
            rtt_ms: initial_rtt_ms,
            speed: RollingSpeedMeter::new(),
            state: Mutex::new(AdaptiveState {
                auto_mode,
                hard_cap: cap,
                prev_bps: 0,
                last_eval: Instant::now(),
                cooldown_until: None,
                last_scaled_up: false,
                stalled_since_last: false,
            }),
            notify: Notify::new(),
        }
    }

    pub fn current_target(&self) -> usize {
        self.target.load(Ordering::Acquire)
    }

    pub fn hard_cap(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hard_cap
    }

    pub fn current_bps(&self) -> u64 {
        self.speed.bytes_per_sec()
    }

    pub fn current_chunk_size(&self) -> usize {
        adaptive_chunk_size(self.current_bps())
    }

    pub fn current_timeouts(&self) -> (Duration, Duration) {
        adaptive_timeouts(self.current_bps(), self.rtt_ms)
    }

    pub fn notify_bytes(&self, bytes: u64, remaining_files: usize) {
        self.speed.record_bytes(bytes);
        self.maybe_rebalance(remaining_files);
    }

    pub fn maybe_rebalance(&self, remaining_files: usize) {
        let now = Instant::now();
        let should_eval = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.auto_mode && now.duration_since(guard.last_eval) >= REBALANCE_INTERVAL {
                guard.last_eval = now;
                true
            } else {
                false
            }
        };
        if should_eval {
            let sample_bps = self.speed.bytes_per_sec();
            self.evaluate_with_bps(sample_bps, remaining_files, now);
        }
    }

    pub fn evaluate_with_bps(&self, current_bps: u64, remaining_files: usize, now: Instant) {
        let mut increased = false;
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.last_eval = now;
            if !guard.auto_mode {
                let clamped = self
                    .target
                    .load(Ordering::Acquire)
                    .min(remaining_files.max(1));
                self.target.store(clamped.max(1), Ordering::Release);
                return;
            }

            let max_allowed = guard.hard_cap.min(remaining_files.max(1)).max(1);
            let mut cur = self.target.load(Ordering::Acquire).min(max_allowed).max(1);

            if guard.stalled_since_last {
                guard.last_scaled_up = false;
            } else if guard.last_scaled_up
                && guard.prev_bps > 0
                && (current_bps as f64) < (guard.prev_bps as f64) * 0.80
            {
                cur = cur.saturating_sub(1).max(1);
                guard.cooldown_until = Some(now + STALL_COOLDOWN);
                guard.last_scaled_up = false;
            } else if guard.cooldown_until.is_none_or(|c| now >= c)
                && cur < max_allowed
                && current_bps > 0
                && (guard.prev_bps == 0 || (current_bps as f64) >= (guard.prev_bps as f64) * 1.10)
            {
                cur = (cur + 1).min(max_allowed);
                guard.last_scaled_up = true;
                increased = true;
            } else {
                guard.last_scaled_up = false;
            }

            guard.prev_bps = current_bps;
            guard.stalled_since_last = false;
            self.target.store(cur, Ordering::Release);
        }

        if increased {
            self.notify.notify_waiters();
        }
    }

    pub fn report_stall(&self) {
        let now = Instant::now();
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.auto_mode {
            return;
        }
        let cur = self.target.load(Ordering::Acquire);
        self.target
            .store(cur.saturating_sub(1).max(1), Ordering::Release);
        guard.stalled_since_last = true;
        guard.last_scaled_up = false;
        guard.cooldown_until = Some(now + STALL_COOLDOWN);
    }

    pub fn notify_slot_released(&self) {
        self.notify.notify_waiters();
    }

    pub async fn wait_for_change(&self) {
        self.notify.notified().await;
    }
}
