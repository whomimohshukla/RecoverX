use crate::modules::quick_scanner::ScanProgress;

/// Cancellation and progress sink shared by all scanning implementations.
/// Scanners must stop promptly when `is_cancelled` returns true and report
/// only real, measured progress.
pub trait ScanControl: Send + Sync {
    fn is_cancelled(&self) -> bool;
    fn report_progress(&self, progress: ScanProgress);
}

/// A simple control implementation used by callers that do not stream
/// progress. `cancel` can be flipped via an atomic flag.
#[derive(Debug, Default)]
pub struct BasicScanControl {
    cancelled: std::sync::atomic::AtomicBool,
}

impl BasicScanControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl ScanControl for BasicScanControl {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn report_progress(&self, _progress: ScanProgress) {}
}
