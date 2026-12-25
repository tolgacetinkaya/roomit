use super::{HashMap, HashSet, Reading};
use super::super::network_rates;

#[derive(Default)]
pub(crate) struct Collector {
    previous: HashMap<(u32, String), (u64, u64)>,
    sampled: Option<std::time::Instant>,
}

fn clean(value: &str) -> &str {
    value.trim().trim_matches('"').trim()
}

// nettop can prefix rows with a timestamp, and process names can contain commas.
// Read the requested fields from the right and use the last label before them.
fn fields(line: &str) -> Option<[&str; 4]> {
    let line = line.trim_end();
    let mut values = line.strip_suffix(',').unwrap_or(line).rsplitn(4, ',').map(clean);
    let sent = values.next()?;
    let received = values.next()?;
    let state = values.next()?;
    let label = clean(values.next()?.rsplit(',').next()?);
    Some([label, state, received, sent])
}

impl Collector {
    #[cfg_attr(not(target_os="macos"), allow(dead_code))]
    pub fn sample(&mut self, stable: &HashSet<u32>, _: Option<f64>) -> Option<HashMap<u32, Reading>> {
        let bytes = crate::mac_probe::output("/usr/bin/nettop", &[
            "-m", "tcp", "-n", "-x", "-L", "1", "-J", "state,bytes_in,bytes_out"
        ]);
        // A failed sample must drop old baselines before the next poll.
        let text = bytes.as_deref().and_then(|b| std::str::from_utf8(b).ok()).unwrap_or_default();
        // Include time spent in the probes in the measured interval.
        let now = std::time::Instant::now();
        let seconds = self.sampled.replace(now).map(|prior| now.duration_since(prior).as_secs_f64());
        self.parse(text, stable, seconds)
    }

    fn parse(&mut self, text: &str, stable: &HashSet<u32>, seconds: Option<f64>) -> Option<HashMap<u32, Reading>> {
        let previous = std::mem::take(&mut self.previous);
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let header = lines.next()?.trim_end().trim_end_matches(',');
        let mut columns = header.rsplit(',').map(clean);
        if columns.next()? != "bytes_out" || columns.next()? != "bytes_in" || columns.next()? != "state" {
            return None;
        }
        let mut owner = None;
        let mut seen = HashSet::new();
        let mut values = HashMap::<u32, Reading>::new();
        for line in lines {
            let Some([label, state, rx, tx]) = fields(line) else {
                owner = None;
                continue;
            };
            if !((label.starts_with("tcp4 ") || label.starts_with("tcp6 ")) && label.contains("<->")) {
                // Never attribute rows following an unreadable process label to its predecessor.
                owner = label.rsplit_once('.').and_then(|(_, pid)| pid.parse::<u32>().ok()).filter(|p| *p != 0);
                continue;
            }
            let Some(pid) = owner else { continue };
            if !state.eq_ignore_ascii_case("Established") || !seen.insert((pid, label)) { continue; }
            let mut rates = (None, None);
            if let (Ok(rx), Ok(tx)) = (rx.parse::<u64>(), tx.parse::<u64>()) {
                let key = (pid, label.to_owned());
                if stable.contains(&pid) {
                    rates = network_rates(previous.get(&key).copied(), (rx, tx), seconds);
                }
                self.previous.insert(key, (rx, tx));
            }
            values.entry(pid).or_default().record(rates);
        }
        (!values.is_empty()).then_some(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "time,,state,bytes_in,bytes_out,\n\
        10:00:00,AI.Helper.42,,100,50,\n\
        10:00:00,tcp4 127.0.0.1:10<->127.0.0.1:20,Established,100,50,\n\
        10:00:00,tcp4 127.0.0.1:10<->127.0.0.1:20,Established,100,50,\n\
        10:00:00,tcp6 ::1.60<->::1.70,Established,,8,\n\
        10:00:00,tcp4 *:80<->*:*,Listen,0,0,\n\
        10:00:00,unidentified,,0,0,\n\
        10:00:00,tcp4 a:10<->b:2,Established,0,0,";

    #[test]
    fn counts_distinct_sockets_and_preserves_partial_coverage() {
        let mut collector = Collector::default();
        let stable = HashSet::from([42]);
        let first = collector.parse(SAMPLE, &stable, None).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[&42].connections, 2);
        assert_eq!(first[&42].received_per_second, None);
        let next = SAMPLE.replace("100,50", "110,90");
        let result = collector.parse(&next, &stable, Some(2.)).unwrap();
        assert_eq!(result[&42].measured, 1);
        assert_eq!(result[&42].received_per_second, Some(5.));
        assert_eq!(result[&42].sent_per_second, Some(20.));
        assert!(!serde_json::to_string(&result).unwrap().contains("127.0.0.1"));
    }

    #[test]
    fn resets_gaps_and_reused_pids_never_generate_spikes() {
        let mut collector = Collector::default();
        let stable = HashSet::from([42]);
        collector.parse(SAMPLE, &stable, None).unwrap();
        let low = SAMPLE.replace("100,50", "10,2");
        assert_eq!(collector.parse(&low, &stable, Some(2.)).unwrap()[&42].measured, 0);
        assert_eq!(collector.parse(SAMPLE, &HashSet::new(), Some(2.)).unwrap()[&42].measured, 0);
        assert!(collector.parse("unrecognized header", &stable, Some(2.)).is_none());
        assert_eq!(collector.parse(SAMPLE, &stable, Some(2.)).unwrap()[&42].measured, 0);
    }
}
