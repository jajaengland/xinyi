#[path = "../src/x64/heap.rs"]
mod heap;
use heap::{Heap, BASE, SIZE};
use std::alloc::{GlobalAlloc, Layout};

// Inspect only the allocator's bookkeeping. The guest addresses returned by
// this allocator are never dereferenced on the host.
#[test]
fn alignment_and_hole_reuse() {
    let h = Heap::new();
    let small = Layout::from_size_align(17, 1).unwrap();
    let big = Layout::from_size_align(4096, 4096).unwrap();
    unsafe {
        assert!(h.alloc(small).is_null());
        h.enable();
        let a = h.alloc(small);
        let b = h.alloc(big);
        let c = h.alloc(small);
        assert_eq!(a as usize, BASE);
        assert_eq!(b as usize, BASE + 4096);
        assert_eq!(c as usize, BASE + 32);
        assert_eq!(h.used(), 4160);
        h.dealloc(a, small);
        let d = h.alloc(small);
        assert_eq!(d, a);
        h.dealloc(d, small);
        h.dealloc(b, big);
        h.dealloc(c, small);
        assert_eq!(h.used(), 0);
    }
}

#[test]
fn exhaustion_and_adjacent_free_blocks() {
    let h = Heap::new();
    let half = Layout::from_size_align(SIZE / 2, 16).unwrap();
    let all = Layout::from_size_align(SIZE, 4096).unwrap();
    unsafe {
        h.enable();
        assert!(h
            .alloc(Layout::from_size_align(SIZE + 1, 16).unwrap())
            .is_null());
        let a = h.alloc(half);
        let b = h.alloc(half);
        assert_eq!(b as usize, BASE + SIZE / 2);
        assert_eq!(h.used(), SIZE);
        assert!(h.alloc(half).is_null());
        h.dealloc(b, half);
        assert!(h.alloc(all).is_null());
        h.dealloc(a, half);
        let c = h.alloc(all);
        assert_eq!(c as usize, BASE);
        h.dealloc(c, all);
        assert_eq!(h.used(), 0);
    }
}
