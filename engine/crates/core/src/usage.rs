use std::collections::{HashMap, HashSet};

pub const MAX_TREE: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub cpu_ns: u64,
    pub interrupt_wakeups: Option<u64>,
    pub pkg_idle_wakeups: Option<u64>,
    pub energy_nj: Option<u64>,
}

impl Totals {
    fn zip(self, other: Totals, f: impl Fn(u64, u64) -> u64) -> Totals {
        let both = |a: Option<u64>, b: Option<u64>| (a.is_some() || b.is_some()).then(|| f(a.unwrap_or(0), b.unwrap_or(0)));
        Totals {
            cpu_ns: f(self.cpu_ns, other.cpu_ns),
            interrupt_wakeups: both(self.interrupt_wakeups, other.interrupt_wakeups),
            pkg_idle_wakeups: both(self.pkg_idle_wakeups, other.pkg_idle_wakeups),
            energy_nj: both(self.energy_nj, other.energy_nj),
        }
    }

    pub fn since(self, earlier: Totals) -> Totals {
        self.zip(earlier, u64::saturating_sub)
    }

    pub fn add(self, other: Totals) -> Totals {
        self.zip(other, u64::saturating_add)
    }

}

#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub pid: u32,
    pub parent: u32,
    pub started: u64,
    pub rss: u64,
    pub own: Totals,
    // What the process's children used once it reaped them: work done by short-lived children the samples never saw.
    pub reaped: Totals,
}

impl Reading {
    fn total(&self) -> Totals {
        self.own.add(self.reaped)
    }
}

pub struct Usage {
    pub tree: Totals,
    // Each reading's own usage, without what it reaped.
    pub own: Vec<Totals>,
}

#[derive(Default)]
pub struct Tracker {
    previous: HashMap<u32, Reading>,
    at: Option<u64>,
}

impl Tracker {
    // fixme: placeholder copy
    /// What the tree used since the previous call; None on the first call. `clock` is `usage::clock()`, the clock `Reading::started` is on.
    /// `running` says whether a process that left the tree still runs elsewhere (reparented, or cut off at MAX_TREE).
    pub fn advance(&mut self, clock: u64, readings: &[Reading], running: impl Fn(&Reading) -> bool) -> Option<Usage> {
        let usage = self.at.map(|at| self.usage(at, readings, running));
        self.previous = readings.iter().map(|r| (r.pid, *r)).collect();
        self.at = Some(clock);
        usage
    }

    // Reaping moves a process's own + reaped into its reaper's reaped counters, so the tree's sum is conserved by reaps;
    // exited processes' last totals are subtracted from their reaper's increase so their earlier usage isn't counted twice.
    fn usage(&self, at: u64, readings: &[Reading], running: impl Fn(&Reading) -> bool) -> Usage {
        let current: HashMap<u32, u64> = readings.iter().map(|r| (r.pid, r.started)).collect();
        let same = |pid: u32, started: u64| current.get(&pid) == Some(&started);
        let mut tree = Totals::default();
        let mut own = Vec::with_capacity(readings.len());
        let mut reaped: Vec<(u32, Totals)> = Vec::new();
        for r in readings {
            match self.previous.get(&r.pid).filter(|before| before.started == r.started) {
                Some(before) => {
                    own.push(r.own.since(before.own));
                    tree = tree.add(r.own.since(before.own));
                    reaped.push((r.pid, r.reaped.since(before.reaped)));
                }
                None if r.started >= at => {
                    own.push(r.own);
                    tree = tree.add(r.total());
                }
                // It joined the tree late but was running before the last sample, so its earlier usage isn't the program's.
                None => own.push(r.own.since(r.own)),
            }
        }
        let mut exited: HashMap<u32, Vec<Totals>> = HashMap::new();
        for gone in self.previous.values().filter(|r| !same(r.pid, r.started) && !running(r)) {
            let mut ancestor = self.previous.get(&gone.parent);
            for _ in 0..self.previous.len() {
                match ancestor {
                    Some(a) if !same(a.pid, a.started) => ancestor = self.previous.get(&a.parent),
                    _ => break,
                }
            }
            if let Some(ancestor) = ancestor.filter(|a| same(a.pid, a.started)) {
                exited.entry(ancestor.pid).or_default().push(gone.total());
            }
        }
        for (pid, mut increase) in reaped {
            // A process reaped elsewhere (SIGCHLD ignored, so the kernel reaped it) never shows up here; one that doesn't fit
            // in the increase can't have been reaped by this ancestor.
            let mut gone = exited.remove(&pid).unwrap_or_default();
            gone.sort_by_key(|t| std::cmp::Reverse(t.cpu_ns));
            for before in gone {
                if before.cpu_ns <= increase.cpu_ns {
                    increase = increase.since(before);
                }
            }
            tree = tree.add(increase);
        }
        Usage { tree, own }
    }
}

pub fn tree(root: u32) -> Vec<(u32, u32)> {
    if !os::exists(root) {
        return Vec::new();
    }
    let children = os::Children::new();
    let mut pids = vec![(root, 0)];
    let mut seen = HashSet::from([root]);
    let mut next = 0;
    while next < pids.len() && pids.len() < MAX_TREE {
        let parent = pids[next].0;
        for child in children.of(parent) {
            if pids.len() >= MAX_TREE {
                break;
            }
            if seen.insert(child) {
                pids.push((child, parent));
            }
        }
        next += 1;
    }
    pids
}

pub use os::{clock, exists, name, read, zombie};

#[cfg_attr(target_os = "macos", allow(dead_code))]
struct Stat {
    ppid: u32,
    cpu_ticks: u64,
    reaped_cpu_ticks: u64,
    started: u64,
    rss_pages: u64,
}

// Like macOS's proc_name: the executable's name. comm is the main thread's name, which programs rename (node-MainThread)
// and Linux cuts to 15 bytes, so it is only the last resort.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn name_from(exe: Option<std::path::PathBuf>, cmdline: Option<Vec<u8>>, comm: Option<Vec<u8>>) -> String {
    use std::os::unix::ffi::OsStrExt;
    let base = |bytes: &[u8]| -> Option<String> {
        let name = bytes.rsplit(|b| *b == b'/').next().unwrap_or(bytes);
        (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
    };
    exe.and_then(|exe| {
        let path = exe.as_os_str().as_bytes();
        base(path.strip_suffix(b" (deleted)").unwrap_or(path))
    })
    .or_else(|| cmdline.and_then(|cmdline| base(cmdline.split(|b| *b == 0).next().unwrap_or_default())))
    .or_else(|| comm.map(|comm| String::from_utf8_lossy(comm.strip_suffix(b"\n").unwrap_or(&comm)).into_owned()).filter(|comm| !comm.is_empty()))
    .unwrap_or_else(|| "?".into())
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn parse_stat(stat: &str) -> Option<Stat> {
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let field = |index: usize| fields.get(index)?.parse::<u64>().ok();
    Some(Stat {
        ppid: field(1)? as u32,
        cpu_ticks: field(11)? + field(12)?,
        reaped_cpu_ticks: field(13)? + field(14)?,
        started: field(19)?,
        rss_pages: field(21)?,
    })
}

#[cfg(target_os = "macos")]
mod os {
    use super::{Reading, Totals, MAX_TREE};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    pub struct RusageInfoV4 {
        pub ri_uuid: [u8; 16],
        pub ri_user_time: u64,
        pub ri_system_time: u64,
        pub ri_pkg_idle_wkups: u64,
        pub ri_interrupt_wkups: u64,
        pub ri_pageins: u64,
        pub ri_wired_size: u64,
        pub ri_resident_size: u64,
        pub ri_phys_footprint: u64,
        pub ri_proc_start_abstime: u64,
        pub ri_proc_exit_abstime: u64,
        pub ri_child_user_time: u64,
        pub ri_child_system_time: u64,
        pub ri_child_pkg_idle_wkups: u64,
        pub ri_child_interrupt_wkups: u64,
        pub ri_child_pageins: u64,
        pub ri_child_elapsed_abstime: u64,
        pub ri_diskio_bytesread: u64,
        pub ri_diskio_byteswritten: u64,
        pub ri_cpu_time_qos_default: u64,
        pub ri_cpu_time_qos_maintenance: u64,
        pub ri_cpu_time_qos_background: u64,
        pub ri_cpu_time_qos_utility: u64,
        pub ri_cpu_time_qos_legacy: u64,
        pub ri_cpu_time_qos_user_initiated: u64,
        pub ri_cpu_time_qos_user_interactive: u64,
        pub ri_billed_system_time: u64,
        pub ri_serviced_system_time: u64,
        pub ri_logical_writes: u64,
        pub ri_lifetime_max_phys_footprint: u64,
        pub ri_instructions: u64,
        pub ri_cycles: u64,
        pub ri_billed_energy: u64,
        pub ri_serviced_energy: u64,
        pub ri_interval_max_phys_footprint: u64,
        pub ri_runnable_time: u64,
    }

    // rusage_info_v6 starts with every rusage_info_v4 field (v5 adds ri_flags).
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    pub struct RusageInfoV6 {
        pub v4: RusageInfoV4,
        pub ri_flags: u64,
        pub ri_user_ptime: u64,
        pub ri_system_ptime: u64,
        pub ri_pinstructions: u64,
        pub ri_pcycles: u64,
        pub ri_energy_nj: u64,
        pub ri_penergy_nj: u64,
        pub ri_secure_time_in_system: u64,
        pub ri_secure_ptime_in_system: u64,
        pub ri_neural_footprint: u64,
        pub ri_lifetime_max_neural_footprint: u64,
        pub ri_interval_max_neural_footprint: u64,
        pub ri_conclave_footprint: u64,
        pub ri_page_wait_time_mach: u64,
        pub ri_page_cache_hits: u64,
        pub ri_reserved: [u64; 6],
    }

    const RUSAGE_INFO_V4: i32 = 4;
    const RUSAGE_INFO_V6: i32 = 6;

    extern "C" {
        fn proc_listchildpids(ppid: i32, buffer: *mut libc::c_void, size: i32) -> i32;
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut libc::c_void) -> i32;
        fn proc_name(pid: i32, buffer: *mut libc::c_void, size: u32) -> i32;
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }

    static NO_V6: AtomicBool = AtomicBool::new(false);

    pub fn clock() -> u64 {
        nanos(unsafe { mach_absolute_time() })
    }

    fn nanos(mach: u64) -> u64 {
        static TIMEBASE: OnceLock<[u32; 2]> = OnceLock::new();
        let [numer, denom] = *TIMEBASE.get_or_init(|| {
            let mut timebase = [1u32, 1];
            unsafe { mach_timebase_info(&mut timebase) };
            if timebase[1] == 0 {
                [1, 1]
            } else {
                timebase
            }
        });
        (mach as u128 * numer as u128 / denom as u128) as u64
    }

    pub fn read(pid: u32, parent: u32) -> Option<Reading> {
        let mut info = RusageInfoV6::default();
        let buffer = (&mut info as *mut RusageInfoV6).cast();
        // Intel Macs accept V6 but never fill ri_energy_nj, so it would read as a false 0.
        let mut energy = None;
        if cfg!(not(target_arch = "x86_64")) && !NO_V6.load(Ordering::Relaxed) {
            if unsafe { proc_pid_rusage(pid as i32, RUSAGE_INFO_V6, buffer) } == 0 {
                energy = Some(info.ri_energy_nj);
            } else if matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP)) {
                NO_V6.store(true, Ordering::Relaxed);
            } else {
                return None;
            }
        }
        if energy.is_none() && unsafe { proc_pid_rusage(pid as i32, RUSAGE_INFO_V4, buffer) } != 0 {
            return None;
        }
        let v4 = &info.v4;
        Some(Reading {
            pid,
            parent,
            started: nanos(v4.ri_proc_start_abstime),
            rss: v4.ri_resident_size,
            own: Totals {
                cpu_ns: nanos(v4.ri_user_time + v4.ri_system_time),
                interrupt_wakeups: Some(v4.ri_interrupt_wkups),
                pkg_idle_wakeups: Some(v4.ri_pkg_idle_wkups),
                energy_nj: energy,
            },
            reaped: Totals {
                cpu_ns: nanos(v4.ri_child_user_time + v4.ri_child_system_time),
                interrupt_wakeups: Some(v4.ri_child_interrupt_wkups),
                pkg_idle_wakeups: Some(v4.ri_child_pkg_idle_wkups),
                energy_nj: None,
            },
        })
    }

    pub fn name(pid: u32) -> String {
        let mut buffer = [0u8; 256];
        let read = unsafe { proc_name(pid as i32, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        if read > 0 {
            String::from_utf8_lossy(&buffer[..read as usize]).into_owned()
        } else {
            "?".into()
        }
    }

    // A process that exited but was not reaped yet.
    pub fn zombie(pid: u32) -> bool {
        // proc_pidinfo fails for zombies, so read struct kinfo_proc (648 bytes on 64-bit macOS) whose kp_proc.p_stat is at byte 36.
        let mut info = [0u8; 648];
        let mut size = info.len();
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid as i32];
        let read = unsafe { libc::sysctl(mib.as_mut_ptr(), 4, info.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
        read == 0 && size == info.len() && info[36] as u32 == libc::SZOMB
    }

    pub fn exists(pid: u32) -> bool {
        unsafe { libc::kill(pid as i32, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }

    pub struct Children;

    impl Children {
        pub fn new() -> Children {
            Children
        }

        pub fn of(&self, pid: u32) -> Vec<u32> {
            let mut pids = vec![0i32; MAX_TREE];
            let count = unsafe { proc_listchildpids(pid as i32, pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
            pids.truncate(count.clamp(0, MAX_TREE as i32) as usize);
            pids.into_iter().filter(|p| *p > 0).map(|p| p as u32).collect()
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use super::{name_from, parse_stat, Reading, Totals};
    use std::collections::HashMap;

    fn ticks_per_second() -> u64 {
        (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(1) as u64
    }

    // Nanoseconds since boot, the clock /proc/<pid>/stat start times count in ticks.
    pub fn clock() -> u64 {
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
        now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
    }

    pub fn read(pid: u32, parent: u32) -> Option<Reading> {
        let stat = parse_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
        let page = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).max(0) as u64;
        let nanos = |ticks: u64| ticks * 1_000_000_000 / ticks_per_second();
        Some(Reading {
            pid,
            parent,
            // Rounded up to the end of its tick, so a process started after a sample never looks older than it.
            started: nanos(stat.started + 1),
            rss: stat.rss_pages * page,
            own: Totals { cpu_ns: nanos(stat.cpu_ticks), ..Totals::default() },
            reaped: Totals { cpu_ns: nanos(stat.reaped_cpu_ticks), ..Totals::default() },
        })
    }

    pub fn name(pid: u32) -> String {
        name_from(std::fs::read_link(format!("/proc/{pid}/exe")).ok(), std::fs::read(format!("/proc/{pid}/cmdline")).ok(), std::fs::read(format!("/proc/{pid}/comm")).ok())
    }

    // A process that exited but was not reaped yet.
    pub fn zombie(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
    }

    pub enum Children {
        Files,
        // Kernels without CONFIG_PROC_CHILDREN have no children files.
        Parents(HashMap<u32, Vec<u32>>),
    }

    pub fn exists(pid: u32) -> bool {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }

    impl Children {
        pub fn new() -> Children {
            static FILES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *FILES.get_or_init(|| std::path::Path::new(&format!("/proc/self/task/{}/children", std::process::id())).exists()) {
                return Children::Files;
            }
            let mut parents: HashMap<u32, Vec<u32>> = HashMap::new();
            for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
                let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
                if let Some(stat) = std::fs::read_to_string(entry.path().join("stat")).ok().as_deref().and_then(parse_stat) {
                    parents.entry(stat.ppid).or_default().push(pid);
                }
            }
            Children::Parents(parents)
        }

        pub fn of(&self, pid: u32) -> Vec<u32> {
            match self {
                Children::Files => std::fs::read_dir(format!("/proc/{pid}/task"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
                    .flat_map(|list| list.split_whitespace().filter_map(|p| p.parse().ok()).collect::<Vec<u32>>())
                    .collect(),
                Children::Parents(parents) => parents.get(&pid).cloned().unwrap_or_default(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(pid: u32, started: u64, cpu_ns: u64, wakeups: u64) -> Reading {
        Reading { pid, started, rss: 1, own: Totals { cpu_ns, interrupt_wakeups: Some(wakeups), ..Totals::default() }, ..Reading::default() }
    }

    fn child(pid: u32, parent: u32, started: u64, cpu_ns: u64) -> Reading {
        Reading { parent, ..reading(pid, started, cpu_ns, 0) }
    }

    fn reaping(mut parent: Reading, cpu_ns: u64) -> Reading {
        parent.reaped = Totals { cpu_ns, interrupt_wakeups: Some(cpu_ns / 100), ..Totals::default() };
        parent
    }

    fn exited(tracker: &mut Tracker, clock: u64, readings: &[Reading]) -> Usage {
        tracker.advance(clock, readings, |_| false).unwrap_or(Usage { tree: Totals::default(), own: Vec::new() })
    }

    #[test]
    fn first_sample_has_no_usage() {
        let mut tracker = Tracker::default();
        assert!(tracker.advance(100, &[reading(1, 10, 500, 5)], |_| false).is_none());
    }

    #[test]
    fn known_pid_counts_what_it_used_since_the_last_sample() {
        let mut tracker = Tracker::default();
        exited(&mut tracker, 100, &[reading(1, 10, 500, 5)]);
        let usage = exited(&mut tracker, 200, &[reading(1, 10, 800, 9)]);
        assert_eq!((usage.tree.cpu_ns, usage.tree.interrupt_wakeups), (300, Some(4)));
        assert_eq!(usage.own[0].cpu_ns, 300);
    }

    #[test]
    fn new_pid_started_after_the_last_sample_counts_everything_it_used() {
        let mut tracker = Tracker::default();
        exited(&mut tracker, 100, &[reading(1, 10, 500, 5)]);
        let usage = exited(&mut tracker, 200, &[reading(1, 10, 600, 5), reading(2, 150, 40, 3)]);
        assert_eq!((usage.tree.cpu_ns, usage.tree.interrupt_wakeups), (140, Some(3)));
        assert_eq!(usage.own[1].cpu_ns, 40);
    }

    #[test]
    fn late_joiner_counts_from_when_it_joined_even_once_reaped() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[parent]);
        let usage = exited(&mut tracker, 200, &[parent, child(2, 1, 50, 90_000)]);
        assert_eq!((usage.tree.cpu_ns, usage.own[1].cpu_ns), (0, 0));
        assert_eq!(exited(&mut tracker, 300, &[parent, child(2, 1, 50, 90_100)]).tree.cpu_ns, 100);
        assert_eq!(exited(&mut tracker, 400, &[reaping(parent, 90_150)]).tree.cpu_ns, 50);
    }

    #[test]
    fn reused_pid_is_a_new_process() {
        let mut tracker = Tracker::default();
        exited(&mut tracker, 100, &[reading(1, 10, 500, 5), child(2, 1, 20, 9_000)]);
        let usage = exited(&mut tracker, 200, &[reading(1, 10, 600, 5), child(2, 1, 150, 30)]);
        assert_eq!((usage.tree.cpu_ns, usage.own[1].cpu_ns), (130, 30));
        let usage = exited(&mut tracker, 300, &[reading(1, 10, 600, 5), child(2, 1, 60, 4_000)]);
        assert_eq!(usage.tree.cpu_ns, 0);
    }

    #[test]
    fn counters_that_go_backwards_never_go_negative() {
        let mut tracker = Tracker::default();
        exited(&mut tracker, 100, &[reaping(reading(1, 10, 500, 5), 700)]);
        let usage = exited(&mut tracker, 200, &[reaping(reading(1, 10, 400, 1), 600)]);
        assert_eq!((usage.tree.cpu_ns, usage.tree.interrupt_wakeups), (0, Some(0)));
    }

    #[test]
    fn short_children_reaped_between_samples_count() {
        let mut tracker = Tracker::default();
        exited(&mut tracker, 100, &[reaping(reading(1, 10, 500, 5), 1_000)]);
        let usage = exited(&mut tracker, 200, &[reaping(reading(1, 10, 510, 5), 1_700)]);
        assert_eq!(usage.tree.cpu_ns, 710);
        assert_eq!(usage.own[0].cpu_ns, 10);
    }

    #[test]
    fn a_child_reaped_in_the_same_window_counts_only_its_tail() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[parent, child(2, 1, 20, 4_000)]);
        assert_eq!(exited(&mut tracker, 200, &[parent, child(2, 1, 20, 7_000)]).tree.cpu_ns, 3_000);
        assert_eq!(exited(&mut tracker, 300, &[reaping(parent, 7_500)]).tree.cpu_ns, 500);
        assert_eq!(exited(&mut tracker, 400, &[reaping(parent, 7_600)]).tree.cpu_ns, 100);
    }

    #[test]
    fn a_child_reaped_late_stays_in_the_tree_as_a_zombie_and_counts_once() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[parent, child(2, 1, 20, 4_000)]);
        assert_eq!(exited(&mut tracker, 200, &[parent, child(2, 1, 20, 4_200)]).tree.cpu_ns, 200);
        for clock in (300..5_000).step_by(100) {
            assert_eq!(exited(&mut tracker, clock, &[parent, child(2, 1, 20, 4_200)]).tree.cpu_ns, 0);
        }
        assert_eq!(exited(&mut tracker, 5_000, &[reaping(parent, 4_200)]).tree.cpu_ns, 0);
        assert_eq!(exited(&mut tracker, 5_100, &[reaping(parent, 4_250)]).tree.cpu_ns, 50);
    }

    #[test]
    fn two_children_reaped_across_two_samples() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[parent, child(2, 1, 20, 1_000), child(3, 1, 30, 2_000)]);
        assert_eq!(exited(&mut tracker, 200, &[reaping(parent, 1_100), child(3, 1, 30, 2_300)]).tree.cpu_ns, 400);
        assert_eq!(exited(&mut tracker, 300, &[reaping(parent, 3_500)]).tree.cpu_ns, 100);
    }

    #[test]
    fn a_grandchild_reaped_through_a_parent_that_exited_in_the_same_window() {
        let mut tracker = Tracker::default();
        let program = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[program, child(2, 1, 20, 100), child(3, 2, 30, 4_000)]);
        // node used 300 more and sh reaped it (4_300), then sh used 50 more and exited; the program reaped sh: 150 + 4_300.
        assert_eq!(exited(&mut tracker, 200, &[reaping(program, 4_450)]).tree.cpu_ns, 350);
    }

    #[test]
    fn a_child_the_kernel_reaped_is_not_held_against_later_work() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        exited(&mut tracker, 100, &[parent, child(2, 1, 20, 4_000)]);
        // SIGCHLD ignored: the child vanished and never reached the parent's counters, while a short child of 300 did.
        assert_eq!(exited(&mut tracker, 200, &[reaping(parent, 300)]).tree.cpu_ns, 300);
        assert_eq!(exited(&mut tracker, 300, &[reaping(parent, 700)]).tree.cpu_ns, 400);
    }

    #[test]
    fn an_orphan_reparented_out_of_the_tree_takes_nothing_with_it() {
        let mut tracker = Tracker::default();
        let parent = reading(1, 10, 500, 0);
        tracker.advance(100, &[parent, child(2, 1, 20, 4_000)], |_| false);
        let usage = tracker.advance(200, &[reaping(parent, 250)], |r| r.pid == 2).unwrap();
        assert_eq!(usage.tree.cpu_ns, 250);
    }

    #[test]
    fn a_root_that_does_not_exist_has_no_tree() {
        assert_eq!(tree(i32::MAX as u32), Vec::new());
    }

    #[test]
    fn sums_count_missing_counters_as_zero() {
        let a = Totals { cpu_ns: 1, energy_nj: Some(5), ..Totals::default() };
        let b = Totals { cpu_ns: 2, interrupt_wakeups: Some(3), ..Totals::default() };
        assert_eq!(a.add(b), Totals { cpu_ns: 3, interrupt_wakeups: Some(3), pkg_idle_wakeups: None, energy_nj: Some(5) });
    }

    #[test]
    fn linux_names_come_from_the_executable_then_argv0_then_comm() {
        let bytes = |s: &str| Some(s.as_bytes().to_vec());
        let comm = bytes("node-MainThrea\n");
        assert_eq!(name_from(Some("/usr/bin/node".into()), bytes("node\0-e\0"), comm.clone()), "node");
        assert_eq!(name_from(Some("/opt/app/pixel (deleted)".into()), None, None), "pixel");
        assert_eq!(name_from(None, bytes("/usr/local/bin/électron\0--flag\0"), comm.clone()), "électron");
        assert_eq!(name_from(None, bytes(""), comm.clone()), "node-MainThrea");
        assert_eq!(name_from(None, None, Some(b"caf\xc3\n".to_vec())), "caf\u{fffd}");
        assert_eq!(name_from(None, None, Some(b"kworker/0:1\n".to_vec())), "kworker/0:1");
        assert_eq!(name_from(None, None, Some(b"\n".to_vec())), "?");
        assert_eq!(name_from(None, None, None), "?");
    }

    #[test]
    fn a_child_that_exited_unreaped_is_a_zombie() {
        let mut child = std::process::Command::new("/bin/sh").args(["-c", "exit 0"]).spawn().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !zombie(child.id()) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(zombie(child.id()));
        assert!(!zombie(std::process::id()));
        child.wait().unwrap();
        assert!(!zombie(child.id()));
    }

    #[test]
    fn parses_proc_stat_with_spaces_in_the_name() {
        let stat = "4242 (my (odd) prog) S 17 4242 4242 0 -1 4194304 100 0 0 0 30 12 7 3 20 0 3 0 987654 1000000 250 18446744073709551615";
        let stat = parse_stat(stat).unwrap();
        assert_eq!((stat.ppid, stat.cpu_ticks, stat.reaped_cpu_ticks, stat.started, stat.rss_pages), (17, 42, 10, 987654, 250));
    }

    #[test]
    fn tree_includes_children() {
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let pids = tree(std::process::id());
        child.kill().ok();
        child.wait().ok();
        assert_eq!(pids[0], (std::process::id(), 0));
        assert!(pids.contains(&(child.id(), std::process::id())), "{pids:?}");
    }

    #[test]
    fn reads_this_process_and_what_it_reaped() {
        let before = read(std::process::id(), 0).unwrap();
        assert!(before.rss > 0);
        assert!(before.started <= clock());
        assert_ne!(name(std::process::id()), "?");
        let status = std::process::Command::new("sh").args(["-c", "i=0; while [ $i -lt 20000 ]; do i=$((i+1)); done"]).status().unwrap();
        assert!(status.success());
        let after = read(std::process::id(), 0).unwrap();
        assert!(after.reaped.cpu_ns > before.reaped.cpu_ns, "{before:?} {after:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rusage_structs_match_sys_resource_h() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<os::RusageInfoV4>(), 296);
        assert_eq!(size_of::<os::RusageInfoV6>(), 464);
        assert_eq!(offset_of!(os::RusageInfoV4, ri_proc_start_abstime), 80);
        assert_eq!(offset_of!(os::RusageInfoV4, ri_child_user_time), 96);
        assert_eq!(offset_of!(os::RusageInfoV4, ri_child_system_time), 104);
        assert_eq!(offset_of!(os::RusageInfoV4, ri_child_pkg_idle_wkups), 112);
        assert_eq!(offset_of!(os::RusageInfoV4, ri_child_interrupt_wkups), 120);
        assert_eq!(offset_of!(os::RusageInfoV6, ri_energy_nj), 336);
        let reading = read(std::process::id(), 0).unwrap();
        assert!(reading.own.interrupt_wakeups.is_some() && reading.own.pkg_idle_wakeups.is_some());
        if cfg!(target_arch = "x86_64") {
            assert_eq!(reading.own.energy_nj, None);
        }
    }
}
