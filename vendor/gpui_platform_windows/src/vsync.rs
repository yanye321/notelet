use std::{
    sync::{Condvar, LazyLock, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use gpui::FrameRequestSource;
use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo},
    System::Performance::QueryPerformanceFrequency,
};

static QPC_TICKS_PER_SECOND: LazyLock<u64> = LazyLock::new(|| {
    let mut frequency = 0;
    // On systems that run Windows XP or later, the function will always succeed and
    // will thus never return zero.
    unsafe { QueryPerformanceFrequency(&mut frequency).unwrap() };
    frequency as u64
});

const VSYNC_INTERVAL_THRESHOLD: Duration = Duration::from_millis(1);
const DEFAULT_VSYNC_INTERVAL: Duration = Duration::from_micros(16_666); // ~60Hz

/// How many vsyncs the thread keeps invalidating windows after the last frame
/// request before it parks. A short grace period absorbs requests that land
/// just after a vsync and keeps steady animations from parking and waking on
/// every frame.
pub(crate) const IDLE_VSYNCS_BEFORE_PARK: u32 = 2;

/// While parked, the vsync thread still wakes this often to notice windows
/// being cloaked or uncloaked, which sends no window message.
pub(crate) const PARKED_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Frame demand shared by every window, so the vsync thread can sleep while
/// no window needs to draw or present.
pub(crate) struct FrameDemand {
    pending: Mutex<bool>,
    wake: Condvar,
}

pub(crate) static FRAME_DEMAND: FrameDemand = FrameDemand::new();

/// Asks the vsync thread to invalidate the windows on the next vsync, waking it
/// if it is parked.
pub(crate) fn request_vsync() {
    FRAME_DEMAND.request();
}

impl FrameDemand {
    pub(crate) const fn new() -> Self {
        Self {
            pending: Mutex::new(false),
            wake: Condvar::new(),
        }
    }

    pub(crate) fn request(&self) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        *pending = true;
        self.wake.notify_one();
    }

    /// Clears the demand and reports whether there was any.
    pub(crate) fn take(&self) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *pending)
    }

    /// Blocks until there is demand or `timeout` passes, and reports whether
    /// there is demand. The demand stays set for the next `take`.
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let (pending, _) = self
            .wake
            .wait_timeout_while(pending, timeout, |pending| !*pending)
            .unwrap_or_else(|e| e.into_inner());
        *pending
    }
}

pub(crate) struct VSyncProvider {
    interval: Duration,
    f: Box<dyn Fn() -> bool>,
}

impl VSyncProvider {
    pub(crate) fn new() -> Self {
        let interval = get_dwm_interval()
            .context("Failed to get DWM interval")
            .log_err()
            .unwrap_or(DEFAULT_VSYNC_INTERVAL);
        let f = Box::new(|| unsafe { DwmFlush().is_ok() });
        Self { interval, f }
    }

    pub(crate) fn wait_for_vsync(&self) -> FrameRequestSource {
        let vsync_start = Instant::now();
        let wait_succeeded = (self.f)();
        let elapsed = vsync_start.elapsed();
        // DwmFlush and DCompositionWaitForCompositorClock returns very early
        // instead of waiting until vblank when the monitor goes to sleep or is
        // unplugged (nothing to present due to desktop occlusion). We use 1ms as
        // a threshold for the duration of the wait functions and fallback to
        // Sleep() if it returns before that. This could happen during normal
        // operation for the first call after the vsync thread becomes non-idle,
        // but it shouldn't happen often.
        if !wait_succeeded || elapsed < VSYNC_INTERVAL_THRESHOLD {
            log::trace!("VSyncProvider::wait_for_vsync() took less time than expected");
            std::thread::sleep(self.interval);
            FrameRequestSource::LocalSchedule
        } else {
            FrameRequestSource::NativeCallback
        }
    }
}

fn get_dwm_interval() -> Result<Duration> {
    let mut timing_info = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing_info) }?;
    let interval = retrieve_duration(timing_info.qpcRefreshPeriod, *QPC_TICKS_PER_SECOND);
    // Check for interval values that are impossibly low. A 29 microsecond
    // interval was seen (from a qpcRefreshPeriod of 60).
    if interval < VSYNC_INTERVAL_THRESHOLD {
        Ok(retrieve_duration(
            timing_info.rateRefresh.uiDenominator as u64,
            timing_info.rateRefresh.uiNumerator as u64,
        ))
    } else {
        Ok(interval)
    }
}

#[inline]
fn retrieve_duration(counts: u64, ticks_per_second: u64) -> Duration {
    let ticks_per_microsecond = ticks_per_second / 1_000_000;
    Duration::from_micros(counts / ticks_per_microsecond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_compositor_wait_reports_native_callback() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                true
            }),
        };

        assert_eq!(
            provider.wait_for_vsync(),
            FrameRequestSource::NativeCallback
        );
    }

    #[test]
    fn failed_compositor_wait_reports_local_schedule_even_after_threshold() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                false
            }),
        };

        assert_eq!(provider.wait_for_vsync(), FrameRequestSource::LocalSchedule);
    }

    #[test]
    fn frame_demand_wait_times_out_without_request() {
        let demand = FrameDemand::new();

        assert!(!demand.wait(Duration::from_millis(5)));
        assert!(!demand.take());
    }

    #[test]
    fn frame_demand_survives_wait_until_taken() {
        let demand = FrameDemand::new();
        demand.request();

        assert!(demand.wait(Duration::ZERO));
        assert!(demand.take());
        assert!(!demand.take());
    }

    #[test]
    fn frame_demand_request_wakes_waiting_thread() {
        let demand = std::sync::Arc::new(FrameDemand::new());
        let waiter = std::thread::spawn({
            let demand = demand.clone();
            move || demand.wait(Duration::from_secs(10))
        });
        std::thread::sleep(Duration::from_millis(20));
        let requested_at = Instant::now();
        demand.request();

        assert!(waiter.join().unwrap());
        assert!(requested_at.elapsed() < Duration::from_secs(5));
    }
}
