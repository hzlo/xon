use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use crate::model::RunResourceMetrics;

#[derive(Default)]
pub struct MetricsSampler {
    prev_cpu_100ns: HashMap<String, (u64, Instant)>,
    logical_cpus: usize,
}

impl MetricsSampler {
    pub fn new() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .max(1);
        Self {
            prev_cpu_100ns: HashMap::new(),
            logical_cpus: cpus,
        }
    }

    pub fn sample_runs(&mut self, runs: &[(String, Vec<u32>)]) -> Vec<RunResourceMetrics> {
        let now = Instant::now();
        let mut alive = HashSet::with_capacity(runs.len());
        let mut out = Vec::with_capacity(runs.len());

        for (run_id, pids) in runs {
            alive.insert(run_id.clone());
            let mut total_mem_bytes: u64 = 0;
            let mut total_cpu_100ns: u64 = 0;
            let mut count: u32 = 0;

            for &pid in pids {
                if let Some((mem, cpu)) = query_pid_usage(pid) {
                    total_mem_bytes = total_mem_bytes.saturating_add(mem);
                    total_cpu_100ns = total_cpu_100ns.saturating_add(cpu);
                    count += 1;
                }
            }

            let cpu_percent = if let Some((prev_cpu, prev_at)) = self.prev_cpu_100ns.get(run_id) {
                let elapsed_100ns = now.duration_since(*prev_at).as_nanos() / 100;
                if elapsed_100ns > 0 && total_cpu_100ns >= *prev_cpu {
                    let delta = (total_cpu_100ns - *prev_cpu) as f64;
                    let denom = (elapsed_100ns as f64) * (self.logical_cpus as f64);
                    ((delta / denom) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                }
            } else {
                0.0
            };

            self.prev_cpu_100ns
                .insert(run_id.clone(), (total_cpu_100ns, now));

            out.push(RunResourceMetrics {
                run_id: run_id.clone(),
                cpu_percent: (cpu_percent * 10.0).round() / 10.0,
                mem_mb: total_mem_bytes / (1024 * 1024),
                active_procs: count.max(pids.len() as u32),
            });
        }

        self.prev_cpu_100ns.retain(|k, _| alive.contains(k));
        out
    }
}

#[cfg(windows)]
fn query_pid_usage(pid: u32) -> Option<(u64, u64)> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut pmc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let mem = if GetProcessMemoryInfo(handle, &mut pmc, pmc.cb).is_ok() {
            pmc.WorkingSetSize as u64
        } else {
            0
        };

        let (mut creation, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let cpu = if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user).is_ok()
        {
            ft_to_u64(kernel).saturating_add(ft_to_u64(user))
        } else {
            0
        };
        let _ = CloseHandle(handle);
        Some((mem, cpu))
    }
}

#[cfg(not(windows))]
fn query_pid_usage(_pid: u32) -> Option<(u64, u64)> {
    None
}
