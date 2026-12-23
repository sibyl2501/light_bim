//! プロセスのメモリ使用量。アクティビティモニタの「メモリ」と同じ値で、GPUバッファも含む。

/// (現在, 起動後の最大) をバイトで返す
pub fn footprint() -> (u64, u64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let status = unsafe {
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut info).cast())
    };
    assert_eq!(status, 0, "メモリ使用量を取得できない");
    (info.ri_phys_footprint, info.ri_lifetime_max_phys_footprint)
}

pub fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}
