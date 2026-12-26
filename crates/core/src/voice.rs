//! Deciding whether Discord is in a voice call from its audio sessions.
//!
//! The microphone consent store alone misses the common case: muted in a
//! voice channel, Discord releases the capture stream, so Windows reports
//! the microphone as not in use while the call is very much live. What stays
//! open for the whole call is an audio session — render (hearing the
//! channel) and usually capture too. A notification ping also opens a
//! session, but only briefly, so a session must be seen active across a few
//! seconds before it counts as a call, and gone for a few seconds before
//! the call counts as over.

/// Seconds a session must stay active (or inactive) before the verdict flips.
pub const SETTLE: u64 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Voice {
    /// The settled verdict: in a call.
    pub in_call: bool,
    /// When the raw reading last disagreed with the verdict, if it does.
    since: Option<u64>,
}

impl Voice {
    /// Feed one raw reading ("a Discord audio session is active") taken at
    /// `now` seconds. Returns the settled verdict.
    pub fn see(&mut self, active: bool, now: u64) -> bool {
        if active == self.in_call {
            self.since = None;
        } else {
            let since = *self.since.get_or_insert(now);
            if now.saturating_sub(since) >= SETTLE {
                self.in_call = active;
                self.since = None;
            }
        }
        self.in_call
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_ping_is_not_a_call() {
        let mut v = Voice::default();
        assert!(!v.see(true, 0));
        assert!(!v.see(true, 1));
        assert!(!v.see(false, 2), "gone before settling");
        assert!(!v.see(false, 10));
    }

    #[test]
    fn a_muted_call_still_counts_and_ends_cleanly() {
        let mut v = Voice::default();
        assert!(!v.see(true, 0));
        assert!(v.see(true, SETTLE), "session held open: in call, muted or not");
        assert!(v.see(true, 600));
        assert!(v.see(false, 601), "brief dropout does not end it");
        assert!(v.see(true, 602));
        assert!(v.see(false, 700));
        assert!(!v.see(false, 700 + SETTLE), "left the channel");
    }
}
