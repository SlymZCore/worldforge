//! Large blocks of memory, kept from one use to the next while a world is being made: stages ask for the same sizes
//! again & again, and the system clears each page that it hands out, one fault at a time.
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

#[link(name = "kernel32")]
extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
}

/// Smaller ones are left to the system.
const LEAST: usize = 1 << 20;
/// Kept at once: more than that hardly serves.
const MOST: usize = 512 << 20;
/// Worlds being made
static MAKING: AtomicUsize = AtomicUsize::new(0);

/// Address & size of the free blocks that are kept, the oldest first
struct Kept {
    blocks: [(usize, usize); 512],
    len: usize,
    bytes: usize,
}
static KEPT: Mutex<Kept> = Mutex::new(Kept { blocks: [(0, 0); 512], len: 0, bytes: 0 });

impl Kept {
    fn lock() -> MutexGuard<'static, Self> {
        KEPT.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn take(&mut self, k: usize) -> usize {
        let (at, size) = self.blocks[k];
        self.blocks.copy_within(k + 1..self.len, k);
        self.len -= 1;
        self.bytes -= size;
        at
    }
}

/// The system hands out addresses by 64 KB. Blocks only serve again for the same size: stages ask for a few sizes, those
/// of arrays with a number per cell.
fn whole(size: usize) -> usize {
    size.next_multiple_of(1 << 16)
}

fn large(l: Layout) -> bool {
    l.size() >= LEAST && l.align() <= 1 << 16
}

/// One that is kept, or null.
fn again(size: usize) -> *mut u8 {
    let mut kept = Kept::lock();
    let found = kept.blocks[..kept.len].iter().rposition(|b| b.1 == size);
    found.map_or(std::ptr::null_mut(), |k| kept.take(k) as *mut u8)
}

/// A new one, full of zeros, or null.
fn fresh(size: usize) -> *mut u8 {
    // SAFETY: a new range of addresses.
    let ask = || unsafe { VirtualAlloc(std::ptr::null_mut(), size, 0x3000, 4) };
    let mut at = ask();
    if at.is_null() {
        give_back();
        at = ask();
    }
    at.cast()
}

/// # Safety
/// `at` comes from `fresh`, and nothing uses it any more.
unsafe fn leave(at: usize) {
    VirtualFree(at as *mut c_void, 0, 0x8000);
}

/// Gives back to the system all that is kept.
fn give_back() {
    loop {
        let mut kept = Kept::lock();
        let Some(last) = kept.len.checked_sub(1) else { return };
        let at = kept.take(last);
        drop(kept);
        // SAFETY: nobody uses a block that was kept.
        unsafe { leave(at) };
    }
}

/// Blocks are kept as long as there is one of these.
pub struct Making(());

impl Making {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        MAKING.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for Making {
    fn drop(&mut self) {
        if MAKING.fetch_sub(1, Ordering::SeqCst) == 1 {
            // Takes a while, and nobody waits for it.
            std::thread::spawn(give_back);
        }
    }
}

pub struct Blocks;

// SAFETY: whether a block comes from `System` or `fresh` only depends on its layout.
unsafe impl GlobalAlloc for Blocks {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !large(l) {
            return System.alloc(l);
        }
        let old = again(whole(l.size()));
        if old.is_null() { fresh(whole(l.size())) } else { old }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !large(l) {
            return System.alloc_zeroed(l);
        }
        let old = again(whole(l.size()));
        if old.is_null() {
            return fresh(whole(l.size()));
        }
        old.write_bytes(0, l.size());
        old
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !large(l) {
            return System.dealloc(p, l);
        }
        let (at, size) = (p as usize, whole(l.size()));
        loop {
            let mut kept = Kept::lock();
            let n = kept.len;
            if MAKING.load(Ordering::SeqCst) == 0 || size > MOST {
                drop(kept);
                return leave(at);
            }
            if kept.bytes + size <= MOST && n < kept.blocks.len() {
                kept.blocks[n] = (at, size);
                kept.len += 1;
                kept.bytes += size;
                return;
            }
            let oldest = kept.take(0);
            drop(kept);
            leave(oldest);
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, l.align());
        match (large(l), large(new)) {
            (false, false) => return System.realloc(p, l, size),
            (true, true) if whole(l.size()) == whole(size) => return p,
            _ => {}
        }
        let to = self.alloc(new);
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(p, to, size.min(l.size()));
            self.dealloc(p, l);
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_serve_again_and_zeros_are_zeros() {
        let of = |size| Layout::from_size_align(size, 8).unwrap();
        let n = LEAST + 5;
        // SAFETY: each block is used within its size, and freed once with its layout.
        unsafe {
            let making = Making::new();
            let a = Blocks.alloc(of(n));
            a.write_bytes(7, n);
            Blocks.dealloc(a, of(n));
            let b = Blocks.alloc_zeroed(of(n + 9));
            assert_eq!(a, b, "the same block");
            assert!(std::slice::from_raw_parts(b, n + 9).iter().all(|&x| x == 0));
            b.write_bytes(3, n + 9);
            // Larger, then small enough for the system
            let c = Blocks.realloc(b, of(n + 9), 3 * n);
            assert!(std::slice::from_raw_parts(c, n + 9).iter().all(|&x| x == 3));
            let d = Blocks.realloc(c, of(3 * n), 100);
            assert!(std::slice::from_raw_parts(d, 100).iter().all(|&x| x == 3));
            Blocks.dealloc(d, of(100));
            for _ in 0..3 {
                let some: Vec<_> = (0..40).map(|k| (Blocks.alloc(of(n << (k % 6))), n << (k % 6))).collect();
                some.iter().for_each(|&(p, size)| Blocks.dealloc(p, of(size)));
                let kept = Kept::lock();
                assert!(kept.bytes <= MOST && kept.bytes == kept.blocks[..kept.len].iter().map(|b| b.1).sum::<usize>());
            }
            drop(making);
        }
        give_back();
        assert_eq!(Kept::lock().len, 0);
    }
}
