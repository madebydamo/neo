//! Resources panel from `/proc` and `statvfs`: no system-info crate exposes the ZFS ARC.
mod cpu;
mod disks;
mod mem;
mod net;
mod procs;
mod sampler;
mod snapshot;

pub use sampler::ResourceSampler;
pub use snapshot::Snapshot;
