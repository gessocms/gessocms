//! How much memory there is, to choose what fits a small server.

use std::fs::read_to_string;

/// MiB for decoding pictures when nobody chose: half of the memory, so that
/// visitors are served meanwhile.
pub(crate) fn for_pictures() -> u32 {
    share(total_mib())
}

/// Bytes that the copies of a demo may take, when one picture at a time takes
/// `pictures` MiB. An eighth stays free for the system.
pub(crate) fn for_copies(pictures: u32) -> Option<u64> {
    total_mib().map(|mib| beside_pictures(mib, pictures) << 20)
}

fn beside_pictures(total: u64, pictures: u32) -> u64 {
    total.saturating_sub(total / 8 + u64::from(pictures))
}

/// Bytes of memory this process holds now. `None` on anything but Linux.
pub(crate) fn held() -> Option<u64> {
    held_in(&read_to_string("/proc/self/status").ok()?)
}

/// How many files this process may have open. Many systems start a program with
/// a low limit that it may raise by itself, so it is raised first.
#[cfg(unix)]
pub(crate) fn files() -> Option<u64> {
    use rustix::process::{getrlimit, setrlimit, Resource, Rlimit};
    let limit = getrlimit(Resource::Nofile);
    let most = limit.maximum.unwrap_or(1 << 16).min(1 << 16);
    if limit.current.is_some_and(|now| now < most) {
        let raised = Rlimit {
            current: Some(most),
            maximum: limit.maximum,
        };
        let _ = setrlimit(Resource::Nofile, raised);
    }
    getrlimit(Resource::Nofile).current
}

#[cfg(not(unix))]
pub(crate) fn files() -> Option<u64> {
    None
}

fn held_in(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    Some(line.trim().strip_suffix(" kB")?.parse::<u64>().ok()? << 10)
}

const MOST: u32 = 512;

fn share(total: Option<u64>) -> u32 {
    let half = total.map_or(MOST, |mib| u32::try_from(mib / 2).unwrap_or(MOST));
    half.clamp(1, MOST)
}

/// Of the container, else of the computer. `None` where neither is known, which
/// is on anything but Linux.
fn total_mib() -> Option<u64> {
    let own = read_to_string("/proc/self/cgroup").unwrap_or_default();
    let own = own.lines().find_map(|line| line.strip_prefix("0::"));
    let limits = [
        format!("/sys/fs/cgroup{}/memory.max", own.unwrap_or_default()),
        "/sys/fs/cgroup/memory.max".into(),
        "/sys/fs/cgroup/memory/memory.limit_in_bytes".into(),
    ];
    let limits = limits.iter().map(|path| read_to_string(path).ok());
    let computer = read_to_string("/proc/meminfo").ok();
    least(limits.flatten(), computer.as_deref())
}

fn least(limits: impl Iterator<Item = String>, meminfo: Option<&str>) -> Option<u64> {
    // Without a limit the file says `max`, which is no number.
    let limits = limits.filter_map(|text| Some(text.trim().parse::<u64>().ok()? >> 20));
    let computer = meminfo.and_then(|text| {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?;
        Some(line.trim().strip_suffix(" kB")?.parse::<u64>().ok()? >> 10)
    });
    limits.chain(computer).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_of_a_demo_leave_room_for_a_picture() {
        assert_eq!(beside_pictures(1024, 196), 700);
        assert_eq!(beside_pictures(256, 128), 96);
        assert_eq!(beside_pictures(64, 196), 0);
        let status = "Name:\tgesso\nVmHWM:\t   90000 kB\nVmRSS:\t   81920 kB\n";
        assert_eq!(held_in(status), Some(80 << 20));
        assert_eq!(held_in("Name:\tgesso\n"), None);
    }

    #[test]
    fn pictures_get_half_of_a_small_server() {
        assert_eq!(share(None), 512);
        assert_eq!(share(Some(64_000)), 512);
        assert_eq!(share(Some(800)), 400);
        assert_eq!(share(Some(0)), 1);

        let meminfo = "MemTotal:        2014520 kB\nMemFree:  100 kB\n";
        let of = |limits: &[&str]| {
            let limits = limits.iter().map(|text| (*text).to_owned());
            least(limits, Some(meminfo))
        };
        assert_eq!(of(&["max\n"]), Some(1967));
        assert_eq!(of(&["max\n", "536870912\n"]), Some(512));
        assert_eq!(of(&["9223372036854771712\n"]), Some(1967));
        assert_eq!(least(std::iter::empty(), None), None);
    }
}
