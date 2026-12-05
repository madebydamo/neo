//! `GET /resources/snapshot` JSON: raw numbers, the client formats them.

use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct CpuSnapshot {
    pub overall_pct: f32,
    pub per_core_pct: Vec<f32>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MemSnapshot {
    pub total_bytes: u64,
    /// total - free - cache - arc.
    pub used_bytes: u64,
    pub cache_bytes: u64,
    /// `None` without ZFS: the client hides the segment instead of showing 0.
    pub arc_bytes: Option<u64>,
    pub free_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiskSnapshot {
    pub mount: String,
    pub is_zfs: bool,
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NetSnapshot {
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProcSnapshot {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub uptime_secs: u64,
    pub load: [f32; 3],
    pub cpu: CpuSnapshot,
    pub mem: MemSnapshot,
    pub disks: Vec<DiskSnapshot>,
    pub net: NetSnapshot,
    /// Top N by CPU and by memory; the client sorts.
    pub procs: Vec<ProcSnapshot>,
}
