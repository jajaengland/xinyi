#[path = "../src/x64/frames.rs"]
mod frames;
use frames::{Frames, LIMIT, PAGE};

fn descriptor(kind: u32, start: u64, pages: u64) -> [u8; 48] {
    let mut d = [0; 48];
    d[..4].copy_from_slice(&kind.to_le_bytes());
    d[8..16].copy_from_slice(&start.to_le_bytes());
    d[24..32].copy_from_slice(&pages.to_le_bytes());
    d
}

#[test]
fn unsorted_high_memory_and_reserved_gaps() {
    let high = 1u64 << 32;
    let map = [
        descriptor(7, 2 << 20, 1),
        descriptor(7, high, 2),
        descriptor(2, high + 2 * PAGE, 8),
        descriptor(7, 1 << 20, 1),
    ]
    .concat();
    let mut f = Frames::new(&map, 48).unwrap();
    assert_eq!((f.top, f.total), (high + 2 * PAGE, 4));
    for address in [high + PAGE, high, 2 << 20, 1 << 20] {
        assert_eq!(f.take(), Some(address));
    }
    assert_eq!(f.take(), None);
    assert_eq!(f.take(), None);
    assert_eq!(f.used, 4);
}

#[test]
fn clips_both_limits() {
    let map = [
        descriptor(7, (1 << 20) - PAGE, 2),
        descriptor(7, LIMIT - PAGE, 3),
    ]
    .concat();
    let mut f = Frames::new(&map, 48).unwrap();
    assert_eq!(f.total, 2);
    assert_eq!(f.take(), Some(LIMIT - PAGE));
    assert_eq!(f.take(), Some(1 << 20));
    assert_eq!(f.take(), None);
}

#[test]
fn overlapping_conventional_ranges_count_once() {
    let base = 1 << 20;
    let map = [descriptor(7, base + PAGE, 3), descriptor(7, base, 3)].concat();
    let mut f = Frames::new(&map, 48).unwrap();
    assert_eq!(f.total, 4);
    for n in (0..4).rev() {
        assert_eq!(f.take(), Some(base + n * PAGE));
    }
    assert_eq!(f.take(), None);
}

#[test]
fn malformed_or_empty_maps() {
    let d = descriptor(7, 1 << 20, 2);
    for stride in [0, 24, 40, 49] {
        assert!(Frames::new(&d, stride).is_none());
    }
    for bad in [
        descriptor(7, 1 << 20, u64::MAX),
        descriptor(7, u64::MAX - PAGE + 1, 1),
        descriptor(7, 0x100001, 1),
        descriptor(7, 0, 1),
        descriptor(0, 1 << 20, 3),
    ] {
        assert!(Frames::new(&bad, 48).is_none());
    }
}

#[test]
fn pool_protects_boot_frames_and_holes() {
    let low = 1 << 20;
    let high = 1u64 << 32;
    let map = [
        descriptor(7, low, 2),
        descriptor(0, low + 2 * PAGE, 1),
        descriptor(7, high, 3),
    ]
    .concat();
    let mut f = Frames::new(&map, 48).unwrap();
    let permanent = f.take().unwrap();
    let mut bits = vec![u64::MAX; f.top.div_ceil(PAGE * 64) as usize];
    let mut pool = f.into_pool(&mut bits);
    assert_eq!(pool.available(), 4);
    assert!(!pool.release(permanent));
    assert!(!pool.release(high));
    for addr in [high + PAGE, high, low + PAGE, low] {
        assert_eq!(pool.take(), Some(addr));
    }
    assert_eq!(pool.available(), 0);
    assert!(!pool.release(low + 2 * PAGE));
    assert!(!pool.release(low + 1));
    assert!(!pool.release(LIMIT));
    assert!(pool.release(low));
    assert!(pool.release(high));
    assert!(!pool.release(high));
    assert_eq!(pool.available(), 2);
    assert_eq!(pool.take(), Some(high));
    assert_eq!(pool.take(), Some(low));
    assert_eq!(pool.take(), None);
}

#[test]
fn pool_reuses_before_extending() {
    let map = descriptor(7, 1 << 20, 128);
    let mut bits = [0u64; 8];
    let mut pool = Frames::new(&map, 48).unwrap().into_pool(&mut bits);
    let page = pool.take().unwrap();
    for _ in 0..100 {
        assert!(pool.release(page));
        assert_eq!(pool.take(), Some(page));
        assert_eq!(pool.available(), 127);
    }
    assert_eq!(pool.take(), Some(page - PAGE));
}
