//! `--one-core`: run this process, and every program it starts, on one core.

/// Whether `--one-core` was given; if so, this process is pinned from here on.
pub fn requested() -> bool {
    let on = std::env::args().any(|a| a == "--one-core");
    if on {
        pin();
    }
    on
}

#[cfg(windows)]
fn pin() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut u8;
        fn SetProcessAffinityMask(process: *mut u8, mask: usize) -> i32;
    }
    // SAFETY: plain Win32 calls on the current process. Children inherit the mask.
    let ok = unsafe { SetProcessAffinityMask(GetCurrentProcess(), 1 << 6) };
    assert!(ok != 0, "could not pin to one core");
}

#[cfg(not(windows))]
fn pin() {
    eprintln!("not pinned: start this with `taskset -c 2`");
}
