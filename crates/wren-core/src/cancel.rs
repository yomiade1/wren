use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::WrenError;

/// A cheap, cloneable flag that asks long-running work to stop.
///
/// Every stage that can take noticeable time (capture, decoding a file, recognition) takes a
/// token and checks it between units of work, so Esc or "Cancel" stops it promptly. Clones
/// share the flag; cancelling one cancels all.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the work to stop. Idempotent.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// `Err(WrenError::Cancelled)` once [`CancelToken::cancel`] has been called.
    pub fn check(&self) -> Result<(), WrenError> {
        if self.is_cancelled() {
            Err(WrenError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_the_flag() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(a.check().is_ok());
        b.cancel();
        assert!(a.is_cancelled());
        assert!(matches!(a.check(), Err(WrenError::Cancelled)));
    }
}
