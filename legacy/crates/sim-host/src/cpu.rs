//! The host CPU's name, through `sysinfo` (only its `system` feature, and only the CPU list is refreshed).

use sysinfo::{CpuRefreshKind, System};

/// The model name of the host's first CPU, `unknown` where the host does not tell.
#[must_use]
pub fn cpu_name() -> String {
    let mut system = System::new();
    system.refresh_cpu_specifics(CpuRefreshKind::nothing());
    brand_of(system.cpus().iter().map(sysinfo::Cpu::brand))
}

/// The first non-empty brand string of the CPUs, else `unknown`.
fn brand_of<'a>(mut brands: impl Iterator<Item = &'a str>) -> String {
    brands
        .find(|brand| !brand.trim().is_empty())
        .map_or("unknown", str::trim)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_non_empty_brand_wins() {
        assert_eq!(
            brand_of(["", " AMD Ryzen 7 ", "other"].into_iter()),
            "AMD Ryzen 7"
        );
        assert_eq!(brand_of(["", "  "].into_iter()), "unknown");
        assert_eq!(brand_of(std::iter::empty()), "unknown");
    }

    #[test]
    fn the_host_has_a_name() {
        assert_ne!(cpu_name(), "");
    }
}
