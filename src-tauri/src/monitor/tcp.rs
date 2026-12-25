//! Per-PID TCP data. Socket endpoints stay inside this sampler and never reach IPC.
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reading {
    pub connections: usize,
    pub measured: usize,
    pub received_per_second: Option<f64>,
    pub sent_per_second: Option<f64>,
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::Collector;

#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(target_os = "macos")]
pub(super) use macos::Collector;

#[cfg(not(any(windows, target_os = "macos")))]
#[derive(Default)]
pub(super) struct Collector;
#[cfg(not(any(windows, target_os = "macos")))]
impl Collector {
    pub fn sample(&mut self, _: &HashSet<u32>, _: Option<f64>) -> Option<HashMap<u32, Reading>> { None }
}

#[cfg(any(windows, target_os = "macos", test))]
impl Reading {
    fn record(&mut self, rates: (Option<f64>, Option<f64>)) {
        self.connections += 1;
        if let (Some(rx), Some(tx)) = rates {
            self.measured += 1;
            *self.received_per_second.get_or_insert(0.) += rx;
            *self.sent_per_second.get_or_insert(0.) += tx;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_tcp_rates_keep_connection_coverage() {
        let mut value = Reading::default();
        value.record((None, None));
        assert!(value.received_per_second.is_none());
        value.record((Some(0.), Some(10.)));
        value.record((Some(120.), Some(10.)));
        assert_eq!((value.measured, value.connections), (2, 3));
        assert_eq!(value.received_per_second, Some(120.));
        assert_eq!(value.sent_per_second, Some(20.));
    }
}
