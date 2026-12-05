//! Samples of a server's load: what `agent metrics` prints on the server and
//! what the footer of the attached terminal draws.
//!
//! The wire form is one ASCII line per sample:
//! `1;cpus;cpu_permille;mem_used;mem_total;disk_used;disk_total`. It is text
//! another program reads, so its layout is protocol and must not change.
use std::{
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

/// How often the server samples.
pub const INTERVAL: Duration = Duration::from_secs(2);
/// The longest line a sample takes; anything longer is not one.
pub const LINE_LIMIT: usize = 160;
/// Samples that may fail in a row before the stream gives up.
const MAX_FAILURES: u32 = 5;
/// A stream that is never read to its end stops anyway after this long.
pub const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// One sample. Memory and disk are in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub cpus: u32,
    /// How busy the processors were since the previous sample, in tenths of
    /// a percent.
    pub cpu_permille: u16,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
}

impl Metrics {
    /// Whether the numbers can be drawn: something to divide by, nothing
    /// used beyond the whole.
    pub fn valid(&self) -> bool {
        self.cpus >= 1
            && self.cpu_permille <= 1000
            && self.mem_total > 0
            && self.disk_total > 0
            && self.mem_used <= self.mem_total
            && self.disk_used <= self.disk_total
    }
    pub fn line(&self) -> String {
        format!(
            "1;{};{};{};{};{};{}\n",
            self.cpus,
            self.cpu_permille,
            self.mem_used,
            self.mem_total,
            self.disk_used,
            self.disk_total
        )
    }
    /// Reads a line as [`Metrics::line`] writes it, with or without its
    /// newline. Anything else, or numbers that cannot be drawn, is `None`.
    pub fn parse(line: &str) -> Option<Self> {
        if line.len() > LINE_LIMIT {
            return None;
        }
        let mut fields = line.strip_suffix('\n').unwrap_or(line).split(';');
        if fields.next()? != "1" {
            return None;
        }
        let mut number = || -> Option<u64> {
            let field = fields.next()?;
            // Plain digits only: no sign, no spaces, no empty field.
            if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            field.parse().ok()
        };
        let metrics = Self {
            cpus: u32::try_from(number()?).ok()?,
            cpu_permille: u16::try_from(number()?).ok()?,
            mem_used: number()?,
            mem_total: number()?,
            disk_used: number()?,
            disk_total: number()?,
        };
        if fields.next().is_some() || !metrics.valid() {
            return None;
        }
        Some(metrics)
    }
}

/// `used` as tenths of a percent of `total`, without overflow; 0 when there
/// is no total.
pub fn permille(used: u64, total: u64) -> u16 {
    if total == 0 {
        return 0;
    }
    let ratio = u128::from(used.min(total)) * 1000 / u128::from(total);
    u16::try_from(ratio).unwrap_or(1000)
}

/// Time the processors spent, from the aggregate line of `/proc/stat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTimes {
    busy: u64,
    total: u64,
}

/// The aggregate times and the number of processors in `/proc/stat`.
pub fn cpu_times(stat: &str) -> Option<(CpuTimes, u32)> {
    let mut lines = stat.lines();
    let aggregate = lines.next()?;
    let mut fields = aggregate.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // user nice system idle iowait irq softirq steal; the guest times that
    // follow are already counted in user and nice.
    let times: Vec<u64> = fields
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if times.len() < 4 {
        return None;
    }
    let total = times.iter().try_fold(0u64, |sum, &t| sum.checked_add(t))?;
    let idle = times[3].checked_add(times.get(4).copied().unwrap_or(0))?;
    let cpus = lines
        .filter(|line| {
            line.strip_prefix("cpu")
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .count();
    Some((
        CpuTimes {
            busy: total.saturating_sub(idle),
            total,
        },
        u32::try_from(cpus).ok()?.max(1),
    ))
}

/// How busy the processors were between two readings, in tenths of a percent.
pub fn busy_permille(before: CpuTimes, after: CpuTimes) -> u16 {
    let total = after.total.saturating_sub(before.total);
    let busy = after.busy.saturating_sub(before.busy);
    permille(busy, total)
}

/// Memory in use and in all, in bytes, from `/proc/meminfo`: what is not
/// available to start new programs counts as used.
pub fn memory(meminfo: &str) -> Option<(u64, u64)> {
    let field = |name: &str| -> Option<u64> {
        let line = meminfo.lines().find(|line| line.starts_with(name))?;
        let kib: u64 = line[name.len()..]
            .trim()
            .strip_suffix("kB")?
            .trim()
            .parse()
            .ok()?;
        kib.checked_mul(1024)
    };
    let total = field("MemTotal:")?;
    let available = field("MemAvailable:")?.min(total);
    Some((total - available, total))
}

/// Prints a sample every [`INTERVAL`] until `out` is closed. Off Linux it
/// prints nothing and returns at once.
pub fn stream(out: &mut impl Write, home: &Path) -> anyhow::Result<()> {
    // What /proc holds is Linux's layout; elsewhere it may be another one.
    if !cfg!(target_os = "linux") {
        return Ok(());
    }
    let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
        return Ok(());
    };
    let Some((mut before, _)) = cpu_times(&stat) else {
        return Ok(());
    };
    let started = Instant::now();
    // The first sample comes sooner, so the footer fills in quickly.
    let mut wait = Duration::from_millis(500);
    // Only a write notices that nobody reads any more, so a server that
    // keeps failing to sample stops instead of lingering unread.
    let mut failures = 0;
    while started.elapsed() < LIFETIME {
        std::thread::sleep(wait);
        wait = INTERVAL;
        let Some(sample) = sample(&mut before, home) else {
            failures += 1;
            if failures >= MAX_FAILURES {
                return Ok(());
            }
            continue;
        };
        failures = 0;
        if out
            .write_all(sample.line().as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            // Nobody reads any more: the connection is gone.
            return Ok(());
        }
    }
    Ok(())
}

fn sample(before: &mut CpuTimes, home: &Path) -> Option<Metrics> {
    let (after, cpus) = cpu_times(&std::fs::read_to_string("/proc/stat").ok()?)?;
    let cpu_permille = busy_permille(*before, after);
    *before = after;
    let (mem_used, mem_total) = memory(&std::fs::read_to_string("/proc/meminfo").ok()?)?;
    let (disk_used, disk_total) = crate::platform::filesystem_usage(home)
        .or_else(|| crate::platform::filesystem_usage(Path::new("/")))?;
    let metrics = Metrics {
        cpus,
        cpu_permille,
        mem_used,
        mem_total,
        disk_used,
        disk_total,
    };
    metrics.valid().then_some(metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 5 50 800 20 3 2 0 7 0\n\
                        cpu0 50 2 25 400 10 1 1 0 3 0\n\
                        cpu1 50 3 25 400 10 2 1 0 4 0\n\
                        intr 12345\nctxt 999\n";

    #[test]
    fn processors_and_their_busy_time_come_from_proc_stat() {
        let (times, cpus) = cpu_times(STAT).unwrap();
        assert_eq!(cpus, 2);
        // Guest time is already inside user time and is not added again.
        assert_eq!(
            times,
            CpuTimes {
                busy: 160,
                total: 980
            }
        );
        let later = "cpu  200 5 100 850 30 3 2 0 7 0\ncpu0 1 1 1 1\n";
        let (after, _) = cpu_times(later).unwrap();
        // 150 busy out of 210 elapsed.
        assert_eq!(busy_permille(times, after), 714);
        // No time elapsed, or counters that went back: nothing busy, no panic.
        assert_eq!(busy_permille(after, after), 0);
        assert_eq!(busy_permille(after, times), 0);
        for broken in ["", "intr 1\n", "cpu  a b c d\n", "cpu  1 2\n"] {
            assert_eq!(cpu_times(broken), None, "{broken:?}");
        }
        // A machine whose stat lists no single processor still has one.
        assert_eq!(cpu_times("cpu  1 1 1 1\n").unwrap().1, 1);
    }

    #[test]
    fn memory_in_use_is_what_is_not_available() {
        let meminfo = "MemTotal:        8000000 kB\nMemFree:          100000 kB\n\
                       MemAvailable:    3000000 kB\nBuffers: 1 kB\n";
        assert_eq!(memory(meminfo), Some((5_000_000 * 1024, 8_000_000 * 1024)));
        // More available than there is: nothing in use, no underflow.
        let odd = "MemTotal: 10 kB\nMemAvailable: 20 kB\n";
        assert_eq!(memory(odd), Some((0, 10 * 1024)));
        assert_eq!(memory("MemTotal: 10 kB\n"), None);
        assert_eq!(memory("MemTotal: x kB\nMemAvailable: 1 kB\n"), None);
        let huge = format!("MemTotal: {} kB\nMemAvailable: 1 kB\n", u64::MAX);
        assert_eq!(memory(&huge), None);
    }

    #[test]
    fn a_sample_survives_the_wire_and_nothing_else_passes_for_one() {
        let sample = Metrics {
            cpus: 8,
            cpu_permille: 355,
            mem_used: 3 << 30,
            mem_total: 8 << 30,
            disk_used: 41 << 30,
            disk_total: 80 << 30,
        };
        assert_eq!(Metrics::parse(&sample.line()), Some(sample));
        let biggest = Metrics {
            cpus: u32::MAX,
            cpu_permille: 1000,
            mem_used: u64::MAX,
            mem_total: u64::MAX,
            disk_used: u64::MAX,
            disk_total: u64::MAX,
        };
        assert!(biggest.line().len() <= LINE_LIMIT);
        assert_eq!(Metrics::parse(&biggest.line()), Some(biggest));
        for hostile in [
            "",
            "\n",
            "2;8;355;1;2;1;2",
            "1;8;355;1;2;1",
            "1;8;355;1;2;1;2;3",
            "1;0;355;1;2;1;2",
            "1;8;1001;1;2;1;2",
            "1;8;355;3;2;1;2",
            "1;8;355;1;0;0;0",
            "1;8;355;1;2;1;0",
            "1;8;355;-1;2;1;2",
            "1;8;355;+1;2;1;2",
            "1;8;355; 1;2;1;2",
            "1;8;355;1;2;1;18446744073709551616",
            "1;4294967296;1;1;2;1;2",
            "1;8;65536;1;2;1;2",
            "1;8;355;1;2;1;2\r",
            "\x1b[31m1;8;355;1;2;1;2",
        ] {
            assert_eq!(Metrics::parse(hostile), None, "{hostile:?}");
        }
        let long = format!("1;8;355;1;2;1;{}", "0".repeat(LINE_LIMIT));
        assert_eq!(Metrics::parse(&long), None);
    }

    #[test]
    fn shares_never_overflow() {
        assert_eq!(permille(0, 0), 0);
        assert_eq!(permille(5, 0), 0);
        assert_eq!(permille(1, 3), 333);
        assert_eq!(permille(u64::MAX, u64::MAX), 1000);
        assert_eq!(permille(u64::MAX - 1, u64::MAX), 999);
        assert_eq!(permille(u64::MAX, 1), 1000);
    }

    #[test]
    fn a_stream_with_nobody_reading_ends() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // On Linux the first write fails and it returns; elsewhere there is
        // no /proc and it returns at once. Either way it does not hang.
        stream(&mut Closed, Path::new("/")).unwrap();
    }
}
