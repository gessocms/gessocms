//! How much memory there is, to choose what fits a small server.

use crate::media::pixel_cost;
use std::fs::read_to_string;

/// MiB for decoding pictures when nobody chose: half of the memory, so that
/// visitors are served meanwhile, but always enough for the largest picture.
pub(crate) fn for_pictures() -> u32 {
    share(total_mib())
}

const MOST: u32 = 512;
const LARGEST_PICTURE: u64 = 24_000_000;

fn share(total: Option<u64>) -> u32 {
    let half = total.map_or(MOST, |mib| u32::try_from(mib / 2).unwrap_or(MOST));
    half.clamp(pixel_cost(LARGEST_PICTURE), MOST)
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
    fn pictures_get_half_of_a_small_server_and_the_largest_always_fits() {
        assert_eq!(share(None), 512);
        assert_eq!(share(Some(64_000)), 512);
        assert_eq!(share(Some(800)), 400);
        assert_eq!(share(Some(256)), pixel_cost(24_000_000));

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
