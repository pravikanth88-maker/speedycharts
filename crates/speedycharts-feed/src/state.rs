//! Whether data may be shown as live. A chart never draws stale data as if it were
//! live: the badge and the last-price tag say what the data is.

/// What kind of stream feeds a chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedKind {
    /// Real-time data.
    Live,
    /// Real-time data the source delivers late on purpose (e.g. 15-minute delayed).
    Delayed,
    /// A recorded or synthetic stream played back.
    Replay,
}

/// The host's view of a stream. Times are in the host's clock (milliseconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeedStatus {
    pub kind: FeedKind,
    pub connected: bool,
    /// When the last message (tick or heartbeat) arrived.
    pub last_message_ms: f64,
    /// No message for this long means stale.
    pub stale_after_ms: f64,
}

/// What the chart shows about its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataState {
    Live,
    Delayed,
    Replay,
    /// Connected, but nothing has arrived for too long.
    Stale,
    Disconnected,
}

impl DataState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Live => "LIVE",
            Self::Delayed => "DELAYED",
            Self::Replay => "REPLAY",
            Self::Stale => "STALE",
            Self::Disconnected => "DISCONNECTED",
        }
    }

    /// Whether the newest bar may be drawn as current.
    pub fn is_current(self) -> bool {
        matches!(self, Self::Live | Self::Delayed | Self::Replay)
    }
}

impl FeedStatus {
    pub fn state(&self, now_ms: f64) -> DataState {
        if !self.connected {
            DataState::Disconnected
        } else if now_ms - self.last_message_ms > self.stale_after_ms {
            DataState::Stale
        } else {
            match self.kind {
                FeedKind::Live => DataState::Live,
                FeedKind::Delayed => DataState::Delayed,
                FeedKind::Replay => DataState::Replay,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let s = FeedStatus {
            kind: FeedKind::Live,
            connected: true,
            last_message_ms: 1000.0,
            stale_after_ms: 5000.0,
        };
        assert_eq!(s.state(2000.0), DataState::Live);
        assert_eq!(s.state(7000.0), DataState::Stale);
        assert!(!DataState::Stale.is_current());
        let off = FeedStatus {
            connected: false,
            ..s
        };
        assert_eq!(off.state(1000.0), DataState::Disconnected);
        let d = FeedStatus {
            kind: FeedKind::Delayed,
            ..s
        };
        assert_eq!(d.state(1500.0), DataState::Delayed);
    }
}
