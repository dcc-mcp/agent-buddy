//! Keep native window creation and compositing off the IPC acknowledgement path.
//! Only presentation snapshots may be conflated. The reducer retains every
//! event, and a capture yield always requires a real renderer acknowledgement.
use super::*;
use crate::reducer::PresentationContext;
use std::sync::{Condvar, mpsc};
use std::thread::{self, JoinHandle};

struct Handoff {
    hwnd: Option<u64>,
    deadline: Instant,
    answer: mpsc::SyncSender<bool>,
}

#[derive(Default)]
struct Pending {
    view: Option<(DaemonSnapshot, PresentationContext)>,
    restore: bool,
    handoff: Option<Handoff>,
    closed: bool,
}

#[derive(Default)]
struct Mailbox {
    pending: Mutex<Pending>,
    wake: Condvar,
}

impl Mailbox {
    fn run(&self, renderer: &dyn OverlayRenderer) {
        loop {
            let (restore, handoff, view) = {
                let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                while !pending.closed
                    && pending.view.is_none()
                    && !pending.restore
                    && pending.handoff.is_none()
                {
                    pending = self.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
                }
                if pending.closed {
                    return;
                }
                let restore = std::mem::take(&mut pending.restore);
                let handoff = pending.handoff.take();
                // A queued view must not race a hide request or repaint before
                // a pending restore. Native renderers track per-window yields.
                let view = if handoff.is_none() {
                    pending.view.take()
                } else {
                    None
                };
                (restore, handoff, view)
            };
            if restore {
                renderer.restore_overlay();
            }
            if let Some(request) = handoff {
                let remaining = request.deadline.saturating_duration_since(Instant::now());
                let hidden =
                    !remaining.is_zero() && renderer.yield_overlay(request.hwnd, remaining);
                let _ = request.answer.try_send(hidden);
            }
            if let Some((snapshot, context)) = view {
                renderer.on_presentation(&snapshot, &context);
            }
        }
    }
}

pub(super) struct PresentationWorker {
    mailbox: Arc<Mailbox>,
    worker: Option<JoinHandle<()>>,
}

impl PresentationWorker {
    pub(super) fn start(renderer: Arc<dyn OverlayRenderer>) -> io::Result<Self> {
        let mailbox = Arc::new(Mailbox::default());
        let shared = Arc::clone(&mailbox);
        let worker = thread::Builder::new()
            .name("buddy-presentation".into())
            .spawn(move || shared.run(renderer.as_ref()))?;
        Ok(Self {
            mailbox,
            worker: Some(worker),
        })
    }
}

impl Drop for PresentationWorker {
    fn drop(&mut self) {
        {
            let mut pending = self
                .mailbox
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            pending.closed = true;
        }
        self.mailbox.wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OverlayRenderer for PresentationWorker {
    fn is_headless(&self) -> bool {
        false
    }
    fn on_snapshot(&self, snapshot: &DaemonSnapshot) {
        self.on_presentation(snapshot, &PresentationContext::default());
    }
    fn on_presentation(&self, snapshot: &DaemonSnapshot, context: &PresentationContext) {
        let view = (snapshot.clone(), context.clone());
        self.mailbox
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .view = Some(view);
        self.mailbox.wake.notify_one();
    }
    fn yield_overlay(&self, hwnd: Option<u64>, budget: Duration) -> bool {
        let Some(deadline) = Instant::now().checked_add(budget) else {
            return false;
        };
        let (answer, ack) = mpsc::sync_channel(1);
        {
            let mut pending = self
                .mailbox
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // Publication serializes requests. An outstanding request can
            // only be replaced after its caller's deadline.
            if pending
                .handoff
                .as_ref()
                .is_some_and(|h| h.deadline > Instant::now())
            {
                return false;
            }
            pending.handoff = Some(Handoff {
                hwnd,
                deadline,
                answer,
            });
        }
        self.mailbox.wake.notify_one();
        ack.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(false)
    }
    fn restore_overlay(&self) {
        let mut pending = self
            .mailbox
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pending.restore = true;
        pending.handoff.take();
        pending.view = None;
        self.mailbox.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct SlowRenderer {
        presented: mpsc::Sender<u64>,
        unblock: Mutex<mpsc::Receiver<()>>,
    }
    impl OverlayRenderer for SlowRenderer {
        fn is_headless(&self) -> bool {
            false
        }
        fn on_snapshot(&self, snapshot: &DaemonSnapshot) {
            self.presented.send(snapshot.seq).unwrap();
            if snapshot.seq == 1 {
                self.unblock
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(4))
                    .unwrap();
            }
        }
        fn yield_overlay(&self, hwnd: Option<u64>, _: Duration) -> bool {
            hwnd == Some(42)
        }
        fn restore_overlay(&self) {
            let _ = self.presented.send(0);
        }
    }
    #[test]
    fn blocked_window_start_keeps_latest_view_without_false_capture_ack() {
        let (presented, seen) = mpsc::channel();
        let (release, unblock) = mpsc::channel();
        let worker = PresentationWorker::start(Arc::new(SlowRenderer {
            presented,
            unblock: Mutex::new(unblock),
        }))
        .unwrap();
        let mut s = BuddyReducer::default().snapshot(100, None);
        s.seq = 1;
        worker.on_snapshot(&s);
        let wait = Duration::from_secs(2);
        assert_eq!(seen.recv_timeout(wait).unwrap(), 1);
        assert!(!worker.yield_overlay(Some(42), Duration::from_millis(10)));
        worker.restore_overlay();
        for seq in 2..=500 {
            s.seq = seq;
            worker.on_snapshot(&s);
        }
        release.send(()).unwrap();
        assert_eq!(seen.recv_timeout(wait).unwrap(), 0);
        assert_eq!(seen.recv_timeout(wait).unwrap(), 500);
        assert!(!worker.yield_overlay(Some(7), wait));
        assert!(worker.yield_overlay(Some(42), wait));
    }
}
