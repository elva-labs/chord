//! Best effort for threads dedicated to relay traffic. The window and the
//! processes running commands keep their own scheduling policy.

/// Request low latency for the calling thread for the rest of its lifetime.
pub fn interactive() {
    #[cfg(target_os = "macos")]
    // SAFETY: this changes only the calling pthread, with no relative offset.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        // SAFETY: the pseudo-handle is used only on its own thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
    #[cfg(target_os = "linux")]
    short_slice();
}

#[cfg(target_os = "linux")]
fn short_slice() {
    // Fair schedulers since Linux 6.12 accept a shorter requested slice
    // for earlier deadlines without a larger CPU share or a nice change.
    if let Some(mut attr) = current_schedule() {
        if shorten(&mut attr) {
            // SAFETY: pid zero selects this thread. The structure carries its size.
            unsafe { libc::syscall(libc::SYS_sched_setattr, 0, &attr, 0) };
        }
    }
}

#[cfg(target_os = "linux")]
fn current_schedule() -> Option<libc::sched_attr> {
    // SAFETY: pid zero selects this thread. The kernel gets the size of
    // the writable structure and all its fields are integers.
    unsafe {
        let mut attr: libc::sched_attr = std::mem::zeroed();
        let size = std::mem::size_of_val(&attr) as u32;
        if libc::syscall(libc::SYS_sched_getattr, 0, &mut attr, size, 0) != 0 {
            return None;
        }
        attr.size = size;
        Some(attr)
    }
}

#[cfg(target_os = "linux")]
fn shorten(attr: &mut libc::sched_attr) -> bool {
    const SLICE_NS: u64 = 500_000;
    if attr.sched_policy != libc::SCHED_OTHER as u32 || attr.sched_runtime <= SLICE_NS {
        return false;
    }
    // sched_fork restores the base slice for both threads and processes.
    // Request workers opt in separately so commands keep the usual slice.
    attr.sched_flags |= libc::SCHED_FLAG_RESET_ON_FORK as u64;
    attr.sched_runtime = SLICE_NS;
    true
}

#[cfg(all(test, any(target_os = "macos", windows, target_os = "linux")))]
mod tests {
    #[cfg(target_os = "macos")]
    fn priority() -> i32 {
        let mut class = libc::qos_class_t::QOS_CLASS_UNSPECIFIED;
        let mut offset = 0;
        // SAFETY: both outputs live through the call on this thread.
        unsafe {
            assert_eq!(
                libc::pthread_get_qos_class_np(libc::pthread_self(), &mut class, &mut offset),
                0
            );
        }
        class as i32
    }

    #[cfg(windows)]
    fn priority() -> i32 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        // SAFETY: this pseudo-handle always names the calling thread.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    #[cfg(target_os = "linux")]
    fn priority() -> i32 {
        // SAFETY: pid zero asks for this thread's nice value.
        unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_long_fair_slices_are_shortened() {
        // SAFETY: all fields are integers.
        let mut attr: libc::sched_attr = unsafe { std::mem::zeroed() };
        assert!(!super::shorten(&mut attr));
        attr.sched_runtime = 2_000_000;
        attr.sched_policy = libc::SCHED_BATCH as u32;
        assert!(!super::shorten(&mut attr));
        attr.sched_policy = libc::SCHED_OTHER as u32;
        attr.sched_nice = 15;
        assert!(super::shorten(&mut attr));
        assert_eq!(attr.sched_runtime, 500_000);
        assert_eq!(attr.sched_nice, 15);
        assert_eq!(attr.sched_flags, libc::SCHED_FLAG_RESET_ON_FORK as u64);
        assert!(!super::shorten(&mut attr));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn request_threads_start_with_the_usual_slice_under_a_boosted_reader() {
        std::thread::spawn(|| {
            let Some(before) = super::current_schedule() else {
                return;
            };
            super::interactive();
            let reader = super::current_schedule().unwrap();
            if reader.sched_runtime == before.sched_runtime {
                // Older kernels and restricted runners may ignore the request.
                return;
            }
            assert_eq!(reader.sched_runtime, 500_000);
            let request = std::thread::spawn(super::current_schedule)
                .join()
                .unwrap()
                .unwrap();
            assert_eq!(request.sched_runtime, before.sched_runtime);
            assert_eq!(request.sched_policy, before.sched_policy);
            // Reset-on-fork also drops a privileged negative nice value.
            assert_eq!(request.sched_nice, before.sched_nice.max(0));
            assert_eq!(
                super::current_schedule().unwrap().sched_runtime,
                reader.sched_runtime
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn only_the_relay_thread_requests_low_latency() {
        let caller = priority();
        std::thread::spawn(|| {
            #[cfg(target_os = "linux")]
            let nice = priority();
            #[cfg(any(target_os = "macos", windows))]
            let usual = std::thread::spawn(priority).join().unwrap();
            super::interactive();
            #[cfg(any(target_os = "macos", windows))]
            assert_eq!(std::thread::spawn(priority).join().unwrap(), usual);
            #[cfg(target_os = "macos")]
            assert_eq!(
                priority(),
                libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE as i32
            );
            #[cfg(windows)]
            assert_eq!(
                priority(),
                windows_sys::Win32::System::Threading::THREAD_PRIORITY_ABOVE_NORMAL
            );
            #[cfg(target_os = "linux")]
            assert_eq!(priority(), nice);
        })
        .join()
        .unwrap();
        assert_eq!(priority(), caller);
    }
}
