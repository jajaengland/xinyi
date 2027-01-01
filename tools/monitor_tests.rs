#![allow(dead_code)]
#[path = "../src/monitor.rs"]
mod monitor;
use monitor::{occupied, percent, Usage};

#[test]
fn samples_reset_cpu_but_keep_process_io() {
    let mut job = Usage::default();
    job.elapsed = 150;
    job.io([3, 2]);
    job.sample(1000);
    assert_eq!(job.cpu, 1500);
    job.io([8, 0]);
    job.sample(1000);
    assert_eq!(job.cpu, 0);
    assert_eq!(job.sectors, [11, 2]);
}

#[test]
fn bounded_percentages() {
    assert_eq!(percent(5, 0), 0);
    assert_eq!(percent(5, 6), 83);
    assert_eq!(percent(7, 6), 100);
    assert_eq!(percent(1u64 << 38, 1u64 << 40), 25);
}

#[test]
fn fat16_counts_only_data_clusters() {
    let bytes = [
        0xff, 0xff, 0xff, 0xff, 0, 0, 4, 0, 0xff, 0xff, 0, 0, 0xa5, 0xa5,
    ];
    assert_eq!(occupied(&bytes, 2, 0, 4), 2);
    assert_eq!(occupied(&bytes[8..], 2, 4, 4), 1);
}

#[test]
fn fat32_ignores_upper_nibble_and_final_padding() {
    let words = [0xf0000000u32, 0x0ffffff8, 0x0ffffff7, 0, 1];
    let bytes = words.map(u32::to_le_bytes).concat();
    assert_eq!(occupied(&bytes, 4, 128, 130), 2);
}
#[path = "../src/monitor_protocol.rs"]
mod protocol;

#[test]
fn idle_average_excludes_interactive_samples_and_expired_history() {
    let mut s = protocol::Snapshot::empty();
    assert_eq!(s.idle(), None);
    s.samples = 14;
    for i in 0..60 {
        s.history[i] = protocol::Sample {
            idle: 1,
            cpu_bp: 100,
            ram_kib: 4096,
            ..Default::default()
        };
    }
    s.history[46].cpu_bp = 9000;
    s.history[58].idle = 0;
    s.history[58].ram_kib = 9010;
    s.history[59].cpu_bp = 200;
    assert_eq!(s.idle(), Some((10, 110, 4096)));
    s.samples = 2;
    assert_eq!(s.idle(), Some((1, 200, 4096)));
}
#[test]
fn small_cpu_load_and_zero_interval() {
    assert_eq!(monitor::basis_points(221, 10000), 221);
    assert_eq!(monitor::basis_points(100, 20), 10000);
    assert_eq!(monitor::basis_points(15, 0), 0);
}
