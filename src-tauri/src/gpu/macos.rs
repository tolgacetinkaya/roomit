//! Optional Apple GPU driver counters. No privileged API or system-wide
//! utilization is substituted for a missing application measurement.
use super::{EngineSample, Frame, Status};
use plist::Value;
use std::{collections::{HashMap, HashSet}, time::Instant};

#[derive(Default)]
struct Clients {
    queues: usize,
    nanos: u64,
    incomplete: bool,
}

#[derive(Default)]
struct Observation {
    processes: HashMap<u32, Clients>,
    shared: Option<u64>,
}

fn observation(bytes: &[u8]) -> Option<Observation> {
    let value = Value::from_reader_xml(bytes).ok()?;
    let devices = value.as_array()?;
    // Do not silently combine independent GPU devices.
    if devices.len() != 1 { return None; }
    let device = devices[0].as_dictionary()?;
    let mut result = Observation::default();
    result.shared = device.get("PerformanceStatistics").and_then(Value::as_dictionary)
        .and_then(|stats| stats.get("In use system memory")).and_then(Value::as_unsigned_integer);
    if let Some(children) = device.get("IORegistryEntryChildren").and_then(Value::as_array) {
        for child in children.iter().filter_map(Value::as_dictionary) {
            let Some(creator) = child.get("IOUserClientCreator").and_then(Value::as_string) else { continue };
            let Some(pid) = creator.strip_prefix("pid ").and_then(|v| v.split_once(','))
                .and_then(|(id,_)| id.trim().parse::<u32>().ok()).filter(|id| *id > 0) else { continue };
            let Some(queues) = child.get("AppUsage").and_then(Value::as_array) else { continue };
            let client = result.processes.entry(pid).or_default();
            for usage in queues {
                let time = usage.as_dictionary().and_then(|q| q.get("accumulatedGPUTime"))
                    .and_then(Value::as_unsigned_integer);
                if let Some(total) = time.and_then(|t| client.nanos.checked_add(t)) {
                    client.nanos = total;
                    client.queues += 1;
                } else { client.incomplete = true; }
            }
        }
    }
    Some(result)
}

#[derive(Default)]
pub(crate) struct Collector {
    last: Option<(Instant,Observation)>,
}

impl Collector {
    pub fn shared(&self) -> Option<u64> { self.last.as_ref()?.1.shared }

    pub fn dedicated(&self) -> HashMap<u32, Option<u64>> { HashMap::new() }

    pub fn sample(&mut self) -> Frame {
        let current = crate::mac_probe::output("/usr/sbin/ioreg",
            &["-a", "-r", "-l", "-d", "2", "-c", "AGXAccelerator"])
            .and_then(|data| observation(&data));
        self.observe(current, Instant::now())
    }

    fn observe(&mut self, current: Option<Observation>, now: Instant) -> Frame {
        let previous = self.last.take();
        let Some(current) = current else {
            return Frame::unavailable(Status::Unavailable, "Apple GPU driver data is unavailable.");
        };
        self.last = Some((now, current));
        let current = &self.last.as_ref().unwrap().1;
        if current.processes.is_empty() {
            return Frame::unavailable(Status::NoCounter, "No per-process Apple GPU time counters.");
        }
        let Some((before, previous)) = previous.filter(|(then,_)| {
            (0.2..=15.0).contains(&now.duration_since(*then).as_secs_f64())
        }) else {
            return Frame::unavailable(Status::WarmingUp, "Waiting for another Apple GPU sample.");
        };
        let elapsed = now.duration_since(before).as_nanos() as f64;
        let mut samples = vec![];
        let mut invalid = HashSet::new();
        for (&pid, next) in &current.processes {
            let Some(old) = previous.processes.get(&pid) else { continue; };
            if next.queues == 0 || next.queues != old.queues || old.incomplete || next.incomplete { continue; }
            let Some(delta) = next.nanos.checked_sub(old.nanos) else { continue; };
            let percent = 100.0 * delta as f64 / elapsed;
            if percent > 100.0 { invalid.insert(pid); continue; }
            samples.push(EngineSample {pid, engine:"apple-gpu-time".into(), percent});
        }
        let mut frame = Frame::ready(samples,invalid);
        frame.reason = "Apple GPU · estimated from observed queue time".into();
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn record(time: u64) -> Option<Observation> {
        observation(format!(r#"<plist version="1.0"><array><dict>
          <key>PerformanceStatistics</key><dict><key>In use system memory</key><integer>4096</integer></dict>
          <key>IORegistryEntryChildren</key><array><dict>
          <key>IOUserClientCreator</key><string>pid 42, hidden</string>
          <key>AppUsage</key><array><dict><key>accumulatedGPUTime</key><integer>{time}</integer></dict></array>
          </dict></array></dict></array></plist>"#).as_bytes())
    }

    #[test]
    fn shared_memory_is_separate_from_pid_time_and_resets_stay_unknown() {
        let mut reader = Collector::default();
        let start = Instant::now();
        assert_eq!(reader.observe(record(100), start).status, Status::WarmingUp);
        assert_eq!(reader.shared(), Some(4096));
        let next = reader.observe(record(500_000_100),start + Duration::from_secs(2));
        assert_eq!(next.reading(&[42], &HashSet::from([42])).percent,Some(25.0));
        assert_eq!(next.reading(&[42], &HashSet::new()).percent,None);
        let reset = reader.observe(record(0), start + Duration::from_secs(4));
        assert!(reset.samples.is_empty());
        assert_eq!(reader.observe(observation(b"invalid"), start + Duration::from_secs(6)).status,Status::Unavailable);
        assert_eq!(reader.shared(),None);
    }

    #[test]
    fn no_time_or_unstable_queue_set_never_becomes_idle() {
        let mut reader = Collector::default();
        let start = Instant::now();
        reader.observe(record(30),start);
        let mut changed = record(50).unwrap();
        changed.processes.get_mut(&42).unwrap().queues += 1;
        assert!(reader.observe(Some(changed), start + Duration::from_secs(1)).samples.is_empty());
        assert!(reader.observe(record(55), start + Duration::from_secs(30)).samples.is_empty());
    }
}
