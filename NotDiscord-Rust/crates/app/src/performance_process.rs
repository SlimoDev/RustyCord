use std::{
    collections::HashMap,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{Mutex, MutexGuard},
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, WAIT_TIMEOUT},
        System::{
            JobObjects::{IsProcessInJob, JobObjectBasicProcessIdList, QueryInformationJobObject},
            ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
                PROCESS_MEMORY_COUNTERS_EX2,
            },
            Threading::{
                ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess, GetProcessTimes,
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
        },
    },
    core::BOOL,
};

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub(crate) struct ProcessMetrics {
    pub private_working_set_bytes: Option<u64>,
    pub private_commit_bytes: Option<u64>,
    pub working_set_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub(crate) struct ProcessSample {
    pub client: ProcessMetrics,
    pub media: ProcessMetrics,
    pub media_processes: usize,
    /// Whether the media group was observed in full. Each counter can still be unavailable.
    pub media_complete: bool,
}

#[derive(Default)]
pub(crate) struct ProcessSampler {
    client_cpu: Option<CpuCounter>,
    media_cpu: Option<HashMap<ProcessIdentity, CpuCounter>>,
    active_processors: u32,
}

// Each entry is the original handle owned by a MediaJob, borrowed under this
// lock. The sampler never extends the lifetime of a kill-on-close job.
static MEDIA_JOBS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn media_jobs() -> MutexGuard<'static, Vec<usize>> {
    MEDIA_JOBS.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) struct MediaJob(OwnedHandle);

impl MediaJob {
    pub(crate) fn register(handle: OwnedHandle) -> Self {
        media_jobs().push(handle.as_raw_handle() as usize);
        Self(handle)
    }
}

impl Drop for MediaJob {
    fn drop(&mut self) {
        // Removal waits for any ongoing observation before OwnedHandle closes.
        media_jobs().retain(|&job| job != self.0.as_raw_handle() as usize);
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct ProcessIdentity {
    pid: u32,
    created: u64,
}

#[derive(Clone, Copy)]
struct CpuCounter {
    at: Instant,
    ticks: u64,
}

impl CpuCounter {
    fn percent_since(self, previous: Self, processors: u32) -> Option<f64> {
        let elapsed = self.at.checked_duration_since(previous.at)?.as_secs_f64();
        if elapsed == 0.0 || processors == 0 {
            return None;
        }
        let ticks = self.ticks.checked_sub(previous.ticks)?;
        // GetProcessTimes returns 100 ns ticks summed across all threads.
        Some(ticks as f64 / (elapsed * 100_000.0 * f64::from(processors)))
    }
}

struct Observation {
    memory: ProcessMetrics,
    cpu: CpuCounter,
}

impl ProcessSampler {
    /// Run on the sampling worker. The client's egui overlay is in this process.
    pub(crate) fn sample(&mut self) -> ProcessSample {
        let processors = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        let normalization = if processors == self.active_processors {
            processors
        } else {
            0
        };
        self.active_processors = processors;

        let client = self.sample_client(normalization);
        let (media, media_complete) = observe_media();
        ProcessSample {
            client,
            media: self.sample_media(&media, media_complete, normalization),
            media_processes: media.len(),
            media_complete,
        }
    }

    fn sample_client(&mut self, processors: u32) -> ProcessMetrics {
        let process = unsafe { GetCurrentProcess() };
        let mut metrics = process_memory(process);
        let current = process_cpu(process).map(|(_, counter)| counter);
        metrics.cpu_percent = current
            .zip(self.client_cpu)
            .and_then(|(now, before)| now.percent_since(before, processors))
            .map(|percent| percent.min(100.0));
        self.client_cpu = current;
        metrics
    }

    fn sample_media(
        &mut self,
        observations: &HashMap<ProcessIdentity, Observation>,
        complete: bool,
        processors: u32,
    ) -> ProcessMetrics {
        let previous = self.media_cpu.take();
        if !complete {
            return ProcessMetrics::default();
        }

        let cpu_percent = if observations.is_empty() {
            Some(0.0)
        } else {
            previous
                .filter(|before| before.len() == observations.len())
                .and_then(|before| {
                    observations.iter().try_fold(0.0, |total, (id, row)| {
                        Some(total + row.cpu.percent_since(*before.get(id)?, processors)?)
                    })
                })
                .map(|percent| percent.min(100.0))
        };
        self.media_cpu = Some(
            observations
                .iter()
                .map(|(&id, row)| (id, row.cpu))
                .collect(),
        );

        ProcessMetrics {
            private_working_set_bytes: observations.values().try_fold(0u64, |bytes, row| {
                bytes.checked_add(row.memory.private_working_set_bytes?)
            }),
            private_commit_bytes: observations.values().try_fold(0u64, |bytes, row| {
                bytes.checked_add(row.memory.private_commit_bytes?)
            }),
            working_set_bytes: match observations.len() {
                0 => Some(0),
                1 => observations
                    .values()
                    .next()
                    .and_then(|row| row.memory.working_set_bytes),
                // Working sets can contain the same shared pages.
                _ => None,
            },
            cpu_percent,
        }
    }
}

// The bridge already admits one primary and one receiver job. Bound each query
// even if a job has an unexpected number of members. A truncated list is unknown.
const MAX_JOB_PROCESSES: usize = 64;

#[repr(C)]
struct JobProcessIds {
    assigned: u32,
    written: u32,
    ids: [usize; MAX_JOB_PROCESSES],
}

fn job_process_ids(job: HANDLE) -> Option<Vec<u32>> {
    let mut list = JobProcessIds {
        assigned: 0,
        written: 0,
        ids: [0; MAX_JOB_PROCESSES],
    };
    unsafe {
        QueryInformationJobObject(
            Some(job),
            JobObjectBasicProcessIdList,
            std::ptr::from_mut(&mut list).cast(),
            size_of::<JobProcessIds>() as u32,
            None,
        )
    }
    .ok()?;
    if list.assigned != list.written {
        return None;
    }
    let mut ids = list
        .ids
        .get(..list.written as usize)?
        .iter()
        .map(|&pid| u32::try_from(pid).ok())
        .collect::<Option<Vec<_>>>()?;
    ids.sort_unstable();
    Some(ids)
}

fn observe_media() -> (HashMap<ProcessIdentity, Observation>, bool) {
    let jobs = media_jobs();
    let mut observations = HashMap::new();
    let mut complete = true;
    let mut inventories = Vec::with_capacity(jobs.len());
    for &raw in jobs.iter() {
        let job = HANDLE(raw as _);
        let Some(ids) = job_process_ids(job) else {
            complete = false;
            continue;
        };
        for &pid in &ids {
            if let Some((identity, row)) = observe_job_process(job, pid) {
                observations.insert(identity, row);
            } else {
                complete = false;
            }
        }
        inventories.push((job, ids));
    }
    // Detect churn during a sample, including after another job was inspected.
    complete &= inventories
        .into_iter()
        .all(|(job, ids)| job_process_ids(job).as_deref() == Some(ids.as_slice()));
    (observations, complete)
}

fn observe_job_process(job: HANDLE, pid: u32) -> Option<(ProcessIdentity, Observation)> {
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .ok()?;
    let handle = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let process = HANDLE(handle.as_raw_handle());
    let mut member = BOOL::default();
    // A PID from the list can have been reused while opening it.
    unsafe { IsProcessInJob(process, Some(job), &mut member) }.ok()?;
    if !member.as_bool() {
        return None;
    }
    let memory = process_memory(process);
    let (created, cpu) = process_cpu(process)?;
    if unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT {
        return None;
    }
    Some((
        ProcessIdentity { pid, created },
        Observation { memory, cpu },
    ))
}

fn filetime_ticks(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}

fn process_cpu(process: HANDLE) -> Option<(u64, CpuCounter)> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    let ticks = filetime_ticks(kernel).checked_add(filetime_ticks(user))?;
    Some((
        filetime_ticks(created),
        CpuCounter {
            at: Instant::now(),
            ticks,
        },
    ))
}

fn process_memory(process: HANDLE) -> ProcessMetrics {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    if unsafe {
        GetProcessMemoryInfo(
            process,
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    }
    .is_ok()
    {
        return ProcessMetrics {
            private_working_set_bytes: Some(counters.PrivateWorkingSetSize as u64),
            private_commit_bytes: Some(counters.PrivateUsage as u64),
            working_set_bytes: Some(counters.WorkingSetSize as u64),
            ..Default::default()
        };
    }

    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    if unsafe {
        GetProcessMemoryInfo(
            process,
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    }
    .is_ok()
    {
        return ProcessMetrics {
            private_commit_bytes: Some(counters.PrivateUsage as u64),
            working_set_bytes: Some(counters.WorkingSetSize as u64),
            ..Default::default()
        };
    }
    ProcessMetrics::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::System::JobObjects::CreateJobObjectW;

    fn media_row(at: Instant, ticks: u64, private_working_set_bytes: Option<u64>) -> Observation {
        Observation {
            memory: ProcessMetrics {
                private_working_set_bytes,
                private_commit_bytes: Some(128),
                working_set_bytes: Some(256),
                cpu_percent: None,
            },
            cpu: CpuCounter { at, ticks },
        }
    }

    #[test]
    fn process_metrics_add_private_bytes_and_keep_shared_working_sets_separate() {
        let at = Instant::now();
        let a = ProcessIdentity {
            pid: 100,
            created: 10,
        };
        let b = ProcessIdentity {
            pid: 200,
            created: 20,
        };
        let mut rows = HashMap::from([
            (a, media_row(at, 0, Some(32))),
            (b, media_row(at, 0, Some(64))),
        ]);
        let mut sampler = ProcessSampler::default();
        let first = sampler.sample_media(&rows, true, 4);
        assert_eq!(first.private_working_set_bytes, Some(96));
        assert_eq!(first.private_commit_bytes, Some(256));
        assert_eq!(first.working_set_bytes, None);
        assert_eq!(first.cpu_percent, None);

        let at = at + Duration::from_secs(2);
        rows.insert(a, media_row(at, 10_000_000, Some(32)));
        rows.insert(b, media_row(at, 20_000_000, None));
        let next = sampler.sample_media(&rows, true, 4);
        assert_eq!(next.cpu_percent, Some(37.5));
        assert_eq!(next.private_working_set_bytes, None);
        assert_eq!(next.private_commit_bytes, Some(256));
    }

    #[test]
    fn process_metrics_discard_cpu_baselines_on_pid_reuse_exit_or_partial_inventory() {
        let at = Instant::now();
        let old = ProcessIdentity {
            pid: 100,
            created: 10,
        };
        let replacement = ProcessIdentity {
            pid: 100,
            created: 20,
        };
        let other = ProcessIdentity {
            pid: 200,
            created: 30,
        };
        let mut sampler = ProcessSampler::default();
        let mut rows = HashMap::from([
            (old, media_row(at, 4_000_000, Some(64))),
            (other, media_row(at, 0, Some(64))),
        ]);
        assert_eq!(sampler.sample_media(&rows, true, 4).cpu_percent, None);

        let at = at + Duration::from_secs(1);
        rows.remove(&old);
        rows.insert(replacement, media_row(at, 5_000_000, Some(32)));
        rows.insert(other, media_row(at, 700_000, Some(64)));
        assert_eq!(sampler.sample_media(&rows, true, 4).cpu_percent, None);

        let at = at + Duration::from_secs(1);
        rows.remove(&other);
        rows.insert(replacement, media_row(at, 7_000_000, Some(32)));
        let after_exit = sampler.sample_media(&rows, true, 4);
        assert_eq!(after_exit.cpu_percent, None);
        assert_eq!(after_exit.working_set_bytes, Some(256));

        let partial = sampler.sample_media(&rows, false, 4);
        assert_eq!(partial.cpu_percent, None);
        assert_eq!(partial.private_working_set_bytes, None);
        let at = at + Duration::from_secs(1);
        rows.insert(replacement, media_row(at, 12_000_000, Some(32)));
        assert_eq!(sampler.sample_media(&rows, true, 4).cpu_percent, None);

        rows.clear();
        let empty = sampler.sample_media(&rows, true, 4);
        assert_eq!(empty.cpu_percent, Some(0.0));
        assert_eq!(empty.private_working_set_bytes, Some(0));
        assert_eq!(empty.private_commit_bytes, Some(0));
        assert_eq!(empty.working_set_bytes, Some(0));
    }

    #[test]
    fn process_metrics_measures_only_a_live_member_of_the_job() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;
        const HELPER: &str = "NOTDISCORD_TEST_WAIT_IN_JOB";
        if std::env::var_os(HELPER).is_some() {
            use std::io::Read;
            let _ = std::io::stdin().read(&mut [0u8; 1]);
            return;
        }
        let job = unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) }.unwrap();
        let owner = unsafe { OwnedHandle::from_raw_handle(job.0) };
        let job = HANDLE(owner.as_raw_handle());
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("process_metrics_measures_only_a_live_member_of_the_job")
            .env(HELPER, "yes")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) }.unwrap();
        let pid = child.id();
        assert_eq!(job_process_ids(job), Some(vec![pid]));
        assert!(observe_job_process(job, std::process::id()).is_none());
        let (_, row) =
            observe_job_process(job, pid).expect("read counters of the owned test child");
        assert!(row.memory.private_commit_bytes.is_some());
        if process_memory(unsafe { GetCurrentProcess() })
            .private_working_set_bytes
            .is_some()
        {
            assert!(row.memory.private_working_set_bytes.is_some());
        }
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert!(observe_job_process(job, pid).is_none());
    }

    #[test]
    fn process_metrics_sample_the_current_test_binary_and_an_empty_owned_job() {
        let job = unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) }.unwrap();
        let job = MediaJob::register(unsafe { OwnedHandle::from_raw_handle(job.0) });
        let raw_job = job.0.as_raw_handle() as usize;
        assert!(media_jobs().contains(&raw_job));
        // Membership is verified on the opened process handle before observing it.
        assert!(observe_job_process(HANDLE(raw_job as _), std::process::id()).is_none());

        let mut sampler = ProcessSampler::default();
        let initial = sampler.sample();
        assert!(
            initial
                .client
                .private_commit_bytes
                .is_some_and(|value| value > 0)
        );
        assert!(
            initial
                .client
                .working_set_bytes
                .is_some_and(|value| value > 0)
        );
        if let Some(private) = initial.client.private_working_set_bytes {
            assert!(private > 0);
            assert!(private <= initial.client.working_set_bytes.unwrap());
        }
        assert_eq!(initial.client.cpu_percent, None);
        assert!(initial.media_complete);
        assert_eq!(initial.media_processes, 0);
        assert_eq!(initial.media.private_commit_bytes, Some(0));
        std::thread::sleep(Duration::from_millis(40));
        let next = sampler.sample();
        assert!(
            next.client
                .cpu_percent
                .is_some_and(|value| (0.0..=100.0).contains(&value))
        );
        drop(job);
        assert!(!media_jobs().contains(&raw_job));
    }
}
