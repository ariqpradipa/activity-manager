//! Ultra-fast intelligent process query parser and matcher.
//!
//! Supports both free-text fuzzy/substring search and structured tokens mixed in any order:
//! - `pid:123`            — PID prefix/exact match
//! - `user:root`          — username substring match
//! - `arch:rosetta|apple|intel`
//! - `kind:app|bg|system`
//! - `state:running|paused|sleeping`
//! - `cpu>10` / `cpu>=5`  — CPU % threshold
//! - `mem>500m` / `mem>1g` — Memory footprint threshold
//! - `disk>1m`            — Disk throughput threshold (bytes/sec)
//! - `is:windowed` / `is:restricted` / `is:rosetta`

use crate::system::process::{ProcessArch, ProcessInfo, ProcessKind, ProcessStatus};

#[derive(Clone, Debug, Default)]
pub struct ParsedQuery {
    pub raw: String,
    pub terms: Vec<String>,
    pub pid_filter: Option<String>,
    pub user_filter: Option<String>,
    pub arch_filter: Option<ProcessArch>,
    pub kind_filter: Option<ProcessKind>,
    pub status_filter: Option<ProcessStatus>,
    pub min_cpu: Option<f32>,
    pub min_mem_bytes: Option<u64>,
    pub min_disk_bps: Option<f64>,
    pub min_net_bps: Option<f64>,
    pub min_net_total_bytes: Option<u64>,
    pub only_windowed: bool,
    pub only_restricted: bool,
}

impl ParsedQuery {
    pub fn parse(input: &str) -> Self {
        let mut q = Self {
            raw: input.trim().to_string(),
            ..Default::default()
        };
        if q.raw.is_empty() {
            return q;
        }

        for token in q.raw.split_whitespace() {
            let lower = token.to_ascii_lowercase();
            if let Some(val) = lower.strip_prefix("pid:") {
                if !val.is_empty() {
                    q.pid_filter = Some(val.to_string());
                    continue;
                }
            } else if let Some(val) = lower.strip_prefix("user:") {
                if !val.is_empty() {
                    q.user_filter = Some(val.to_string());
                    continue;
                }
            } else if let Some(val) = lower.strip_prefix("arch:") {
                q.arch_filter = match val {
                    "rosetta" => Some(ProcessArch::Rosetta),
                    "apple" | "arm" | "arm64" | "aarch64" => Some(ProcessArch::AppleSilicon),
                    "intel" | "x64" | "x86_64" | "amd64" => Some(ProcessArch::Intel),
                    "x86" | "i386" | "wow64" | "32bit" => Some(ProcessArch::X86),
                    _ => None,
                };
                if q.arch_filter.is_some() {
                    continue;
                }
            } else if let Some(val) = lower.strip_prefix("kind:") {
                q.kind_filter = match val {
                    "app" | "apps" => Some(ProcessKind::App),
                    "bg" | "background" | "agent" => Some(ProcessKind::Background),
                    "sys" | "system" | "daemon" => Some(ProcessKind::System),
                    _ => None,
                };
                if q.kind_filter.is_some() {
                    continue;
                }
            } else if let Some(val) = lower.strip_prefix("state:") {
                q.status_filter = match val {
                    "run" | "running" => Some(ProcessStatus::Running),
                    "stop" | "stopped" | "paused" => Some(ProcessStatus::Stopped),
                    "sleep" | "sleeping" => Some(ProcessStatus::Sleeping),
                    _ => None,
                };
                if q.status_filter.is_some() {
                    continue;
                }
            } else if let Some(val) = lower.strip_prefix("is:") {
                match val {
                    "windowed" | "window" => {
                        q.only_windowed = true;
                        continue;
                    }
                    "restricted" | "protected" => {
                        q.only_restricted = true;
                        continue;
                    }
                    "rosetta" => {
                        q.arch_filter = Some(ProcessArch::Rosetta);
                        continue;
                    }
                    _ => {}
                }
            } else if let Some(val) = lower
                .strip_prefix("cpu>=")
                .or_else(|| lower.strip_prefix("cpu>"))
            {
                if let Ok(v) = val.trim_end_matches('%').parse::<f32>() {
                    q.min_cpu = Some(v);
                    continue;
                }
            } else if let Some(val) = lower
                .strip_prefix("mem>=")
                .or_else(|| lower.strip_prefix("mem>"))
            {
                if let Some(bytes) = parse_size_bytes(val) {
                    q.min_mem_bytes = Some(bytes);
                    continue;
                }
            } else if let Some(val) = lower
                .strip_prefix("disk>=")
                .or_else(|| lower.strip_prefix("disk>"))
                && let Some(bytes) = parse_size_bytes(val)
            {
                q.min_disk_bps = Some(bytes as f64);
                continue;
            } else if let Some(val) = lower
                .strip_prefix("net>=")
                .or_else(|| lower.strip_prefix("net>"))
                && let Some(bytes) = parse_size_bytes(val)
            {
                q.min_net_bps = Some(bytes as f64);
                continue;
            } else if let Some(val) = lower
                .strip_prefix("nettotal>=")
                .or_else(|| lower.strip_prefix("nettotal>"))
                && let Some(bytes) = parse_size_bytes(val)
            {
                q.min_net_total_bytes = Some(bytes);
                continue;
            }

            q.terms.push(lower);
        }

        q
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
            && self.pid_filter.is_none()
            && self.user_filter.is_none()
            && self.arch_filter.is_none()
            && self.kind_filter.is_none()
            && self.status_filter.is_none()
            && self.min_cpu.is_none()
            && self.min_mem_bytes.is_none()
            && self.min_disk_bps.is_none()
            && self.min_net_bps.is_none()
            && self.min_net_total_bytes.is_none()
            && !self.only_windowed
            && !self.only_restricted
    }

    /// Returns `Some(score)` if the process matches all filters and terms; higher score = closer match.
    pub fn match_score(&self, p: &ProcessInfo) -> Option<u32> {
        if let Some(ref pid_q) = self.pid_filter {
            let pid_str = p.pid.to_string();
            if !pid_str.starts_with(pid_q.as_str()) {
                return None;
            }
        }
        if let Some(ref u) = self.user_filter
            && !contains_ascii_ci(&p.user, u)
        {
            return None;
        }
        if let Some(arch) = self.arch_filter
            && p.arch != arch
        {
            return None;
        }
        if let Some(kind) = self.kind_filter
            && p.kind != kind
        {
            return None;
        }
        if let Some(status) = self.status_filter
            && p.status != status
        {
            return None;
        }
        if let Some(min_cpu) = self.min_cpu
            && p.cpu_pct.unwrap_or(-1.0) < min_cpu
        {
            return None;
        }
        if let Some(min_mem) = self.min_mem_bytes
            && p.memory_footprint.unwrap_or(0) < min_mem
        {
            return None;
        }
        if let Some(min_disk) = self.min_disk_bps
            && p.disk_total_bps().unwrap_or(0.0) < min_disk
        {
            return None;
        }
        if let Some(min_net) = self.min_net_bps
            && p.net_total_bps().unwrap_or(0.0) < min_net
        {
            return None;
        }
        if let Some(min_net_total) = self.min_net_total_bytes
            && p.net_total_bytes().unwrap_or(0) < min_net_total
        {
            return None;
        }
        if self.only_windowed && !p.has_window {
            return None;
        }
        if self.only_restricted && !p.is_restricted {
            return None;
        }

        if self.terms.is_empty() {
            return Some(1);
        }

        let mut total_score = 0u32;
        let pid_str = p.pid.to_string();

        for term in &self.terms {
            let mut best = 0u32;

            // Exact/prefix/substring match on process name
            if p.name.eq_ignore_ascii_case(term) {
                best = best.max(100);
            } else if starts_with_ascii_ci(&p.name, term) {
                best = best.max(85);
            } else if contains_ascii_ci(&p.name, term) {
                best = best.max(65);
            }

            // Bundle name
            if let Some(ref b) = p.bundle_name {
                if starts_with_ascii_ci(b, term) {
                    best = best.max(80);
                } else if contains_ascii_ci(b, term) {
                    best = best.max(60);
                }
            }

            // PID direct match when user types digits
            if pid_str == *term {
                best = best.max(95);
            } else if pid_str.starts_with(term.as_str()) {
                best = best.max(70);
            }

            // User name
            if contains_ascii_ci(&p.user, term) {
                best = best.max(45);
            }

            // Executable path / command line
            if let Some(ref path) = p.exe_path
                && contains_ascii_ci(path, term)
            {
                best = best.max(40);
            }
            if let Some(ref cmd) = p.command_line
                && contains_ascii_ci(cmd, term)
            {
                best = best.max(35);
            }

            // Glossary label/summary (e.g., searching "rosetta" finds `oahd`!)
            if let Some(g) = p.glossary
                && (contains_ascii_ci(g.label, term)
                    || contains_ascii_ci(g.category, term)
                    || contains_ascii_ci(g.summary, term))
            {
                best = best.max(50);
            }

            // Subsequence fuzzy fallback on name for quick abbreviations (e.g., "ws" -> WindowServer)
            if best == 0 && term.len() >= 2 && fuzzy_subsequence_ci(&p.name, term) {
                best = 25;
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }

        Some(total_score)
    }
}

fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    let (num_str, mult): (&str, f64) =
        if let Some(n) = s.strip_suffix("gb").or_else(|| s.strip_suffix('g')) {
            (n, 1024.0 * 1024.0 * 1024.0)
        } else if let Some(n) = s.strip_suffix("mb").or_else(|| s.strip_suffix('m')) {
            (n, 1024.0 * 1024.0)
        } else if let Some(n) = s.strip_suffix("kb").or_else(|| s.strip_suffix('k')) {
            (n, 1024.0)
        } else {
            (s.as_str(), 1.0)
        };
    let val = num_str.parse::<f64>().ok()?;
    if val.is_finite() && val >= 0.0 {
        Some((val * mult) as u64)
    } else {
        None
    }
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    hb.len() >= nb.len() && hb[..nb.len()].eq_ignore_ascii_case(nb)
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    let first = nb[0];
    for i in 0..=hb.len() - nb.len() {
        if hb[i].to_ascii_lowercase() == first && hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return true;
        }
    }
    false
}

#[inline]
fn fuzzy_subsequence_ci(haystack: &str, needle_lower: &str) -> bool {
    let mut ni = needle_lower.as_bytes().iter().copied();
    let Some(mut target) = ni.next() else {
        return true;
    };
    for b in haystack.as_bytes() {
        if b.to_ascii_lowercase() == target {
            match ni.next() {
                Some(next) => target = next,
                None => return true,
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::glossary;

    fn sample_proc(pid: u32, name: &str, cpu: f32, mem_mb: u64, arch: ProcessArch) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid: 1,
            uid: 501,
            user: "encore".into(),
            name: name.into(),
            bundle_name: Some("Google Chrome".into()),
            exe_path: Some("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into()),
            command_line: Some("--type=renderer".into()),
            status: ProcessStatus::Running,
            kind: ProcessKind::App,
            arch,
            has_window: true,
            is_restricted: false,
            nice: 0,
            start_time_us: 1000,
            cpu_pct: Some(cpu),
            cpu_time_ns: Some(500_000_000),
            memory_footprint: Some(mem_mb * 1024 * 1024),
            memory_peak: Some(mem_mb * 1024 * 1024),
            memory_rss: Some(mem_mb * 1024 * 1024),
            memory_virtual: Some(mem_mb * 2 * 1024 * 1024),
            disk_read_bps: Some(0.0),
            disk_write_bps: Some(0.0),
            disk_read_total: Some(0),
            disk_write_total: Some(0),
            net_rx_bps: Some(150_000.0),
            net_tx_bps: Some(25_000.0),
            net_rx_total: Some(25 * 1024 * 1024),
            net_tx_total: Some(5 * 1024 * 1024),
            idle_wakeups_ps: Some(0.0),
            threads: Some(12),
            open_fds: Some(40),
            page_faults: Some(100),
            context_switches: Some(200),
            glossary: glossary::lookup(name),
        }
    }

    #[test]
    fn structured_and_fuzzy_queries() {
        let chrome = sample_proc(
            4210,
            "Google Chrome Helper",
            24.5,
            650,
            ProcessArch::AppleSilicon,
        );
        let oahd = sample_proc(91, "oahd", 1.2, 20, ProcessArch::Rosetta);

        assert!(
            ParsedQuery::parse("chrome cpu>20 mem>500m")
                .match_score(&chrome)
                .is_some()
        );
        assert!(
            ParsedQuery::parse("chrome cpu>50")
                .match_score(&chrome)
                .is_none()
        );
        assert!(ParsedQuery::parse("pid:421").match_score(&chrome).is_some());
        assert!(
            ParsedQuery::parse("arch:rosetta")
                .match_score(&oahd)
                .is_some()
        );
        assert!(
            ParsedQuery::parse("arch:rosetta")
                .match_score(&chrome)
                .is_none()
        );
        // Searching glossary text "rosetta" finds oahd!
        assert!(ParsedQuery::parse("rosetta").match_score(&oahd).is_some());
        // Fuzzy subsequence "gch" finds "Google Chrome Helper"
        assert!(ParsedQuery::parse("gch").match_score(&chrome).is_some());
        // Network live throughput & cumulative filters
        assert!(
            ParsedQuery::parse("net>100k")
                .match_score(&chrome)
                .is_some()
        );
        assert!(ParsedQuery::parse("net>1m").match_score(&chrome).is_none());
        assert!(
            ParsedQuery::parse("nettotal>20m")
                .match_score(&chrome)
                .is_some()
        );
    }
}
