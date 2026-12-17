//! Android `pthread_key_t` multiplexer for `libwoxi_jni.so`.
//!
//! Android Bionic caps `PTHREAD_KEYS_MAX` at 128 per process (shared with Bionic, ART, and
//! Chromium WebView), and Rust's `*-linux-android` targets allocate one `pthread_key_t` per
//! `thread_local!` (neither native ELF TLS nor emutls is enabled). `woxi` 0.5.0 declares 252
//! `thread_local!` statics across 182 blocks (387+ distinct `StaticKey`s in `libwoxi_jni.so`
//! including dependencies and `std`), so evaluating enough distinct expressions in one process
//! aborts with `fatal runtime error: out of TLS keys, aborting`.
//!
//! `engine/build.rs` passes `-Wl,--wrap=pthread_{key_create,key_delete,getspecific,setspecific}`
//! when linking the Android `cdylib`. Every TLS key created inside `libwoxi_jni.so` is stored in a
//! per-thread heap table anchored at a single real Bionic `pthread_key_t`. The rest of the process
//! keeps calling Bionic directly.
//!
//! All runtime paths avoid Rust `std` primitives that can themselves touch TLS (such as
//! `std::sync::Mutex` poison checks or panic/alloc hooks), using only atomics, `core`, and direct
//! `libc` calls. Remove this module and `engine/build.rs` once upstream `woxi` consolidates its
//! `thread_local!` state (tracked in `docs/output_typesetting.md`).

use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};
use core::hint::spin_loop;
use core::mem::{align_of, size_of};
use core::ptr::{self, copy_nonoverlapping};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

type Key = c_int;
type Destructor = unsafe extern "C" fn(*mut c_void);

// Android / Linux `asm-generic/errno-base.h` and POSIX `_POSIX_THREAD_DESTRUCTOR_ITERATIONS`.
const EAGAIN: c_int = 11;
const ENOMEM: c_int = 12;
const EINVAL: c_int = 22;
const DESTRUCTOR_ITERATIONS: usize = 4;

// Key layout (always strictly positive so Rust `std`'s `KEY_SENTINEL = 0` check never retries):
//   bits  0..12: slot index in `1..MAX_KEYS` (4,095 concurrent live keys, slot 0 is unused)
//   bits 12..31: generation in `1..=MAX_GENERATION` (0 in `generations` means free/deleted)
//   bit      31: always 0 (non-negative `c_int`)
const INDEX_BITS: u32 = 12;
const MAX_KEYS: usize = 1 << INDEX_BITS;
const INDEX_MASK: usize = MAX_KEYS - 1;
const MAX_GENERATION: u32 = (1 << (31 - INDEX_BITS)) - 1;
const INITIAL_THREAD_CAP: usize = 64;

#[derive(Clone, Copy)]
struct Slot {
    value: *mut c_void,
    generation: u32,
}

#[repr(C)]
struct ThreadTable {
    len: usize,
    cap: usize,
    slots: *mut Slot,
}

struct Registry {
    next_fresh: u16,
    free_head: u16,
    next_free: [u16; MAX_KEYS],
    next_gen: [u32; MAX_KEYS],
    dtors: [Option<Destructor>; MAX_KEYS],
}

impl Registry {
    const fn new() -> Self {
        Self {
            next_fresh: 1,
            free_head: 0,
            next_free: [0; MAX_KEYS],
            next_gen: [0; MAX_KEYS],
            dtors: [None; MAX_KEYS],
        }
    }
}

struct SpinLock {
    locked: AtomicBool,
}

impl SpinLock {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
        }
    }

    fn lock<H: Host>(&self, host: &H) {
        let mut spins = 0u32;
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.locked.load(Ordering::Relaxed) {
                spins = spins.wrapping_add(1);
                if spins & 63 == 0 {
                    host.yield_now();
                } else {
                    spin_loop();
                }
            }
        }
    }

    fn unlock(&self) {
        self.locked.store(false, Ordering::Release);
    }
}

trait Host {
    fn ensure_master(&self) -> Result<(), c_int>;
    fn master_ready(&self) -> bool;
    unsafe fn get_master(&self) -> *mut c_void;
    unsafe fn set_master(&self, value: *mut c_void) -> c_int;
    unsafe fn alloc_zeroed(&self, count: usize, size: usize, align: usize) -> *mut c_void;
    unsafe fn dealloc(&self, ptr: *mut c_void, count: usize, size: usize, align: usize);
    fn yield_now(&self);
}

struct TlsMux {
    // 0 means free/deleted, otherwise matches the active key's generation.
    generations: [AtomicU32; MAX_KEYS],
    lock: SpinLock,
    registry: UnsafeCell<Registry>,
}

// SAFETY: `generations` is atomic. `registry` is only accessed while `lock` is held and never
// across user destructor invocations.
unsafe impl Sync for TlsMux {}

impl TlsMux {
    const fn new() -> Self {
        #[allow(clippy::declare_interior_mutable_const)]
        const ZERO: AtomicU32 = AtomicU32::new(0);
        Self {
            generations: [ZERO; MAX_KEYS],
            lock: SpinLock::new(),
            registry: UnsafeCell::new(Registry::new()),
        }
    }

    fn encode_key(idx: usize, generation: u32) -> Key {
        ((generation << INDEX_BITS) | (idx as u32)) as Key
    }

    fn decode_key(key: Key) -> Option<(usize, u32)> {
        if key <= 0 {
            return None;
        }
        let raw = key as u32;
        let idx = (raw as usize) & INDEX_MASK;
        let generation = raw >> INDEX_BITS;
        if idx == 0 || generation == 0 {
            return None;
        }
        Some((idx, generation))
    }

    unsafe fn key_create<H: Host>(
        &self,
        host: &H,
        out: *mut Key,
        dtor: Option<Destructor>,
    ) -> c_int {
        if out.is_null() {
            return EINVAL;
        }
        if let Err(err) = host.ensure_master() {
            return err;
        }

        self.lock.lock(host);
        let reg = &mut *self.registry.get();
        let idx = if reg.free_head != 0 {
            let recycled = reg.free_head as usize;
            reg.free_head = reg.next_free[recycled];
            recycled
        } else if (reg.next_fresh as usize) < MAX_KEYS {
            let fresh = reg.next_fresh as usize;
            reg.next_fresh += 1;
            fresh
        } else {
            self.lock.unlock();
            return EAGAIN;
        };

        let generation = match reg.next_gen[idx] {
            0 => 1,
            g => g,
        };
        reg.dtors[idx] = dtor;
        self.generations[idx].store(generation, Ordering::Release);
        self.lock.unlock();

        ptr::write(out, Self::encode_key(idx, generation));
        0
    }

    fn key_delete<H: Host>(&self, host: &H, key: Key) -> c_int {
        let Some((idx, generation)) = Self::decode_key(key) else {
            return EINVAL;
        };

        self.lock.lock(host);
        if self.generations[idx].load(Ordering::Relaxed) != generation {
            self.lock.unlock();
            return EINVAL;
        }
        self.generations[idx].store(0, Ordering::Release);
        // SAFETY: `self.lock` is held and never escapes this block.
        let reg = unsafe { &mut *self.registry.get() };
        reg.dtors[idx] = None;
        reg.next_gen[idx] = if generation >= MAX_GENERATION {
            1
        } else {
            generation + 1
        };
        reg.next_free[idx] = reg.free_head;
        reg.free_head = idx as u16;
        self.lock.unlock();
        0
    }

    unsafe fn getspecific<H: Host>(&self, host: &H, key: Key) -> *mut c_void {
        let Some((idx, generation)) = Self::decode_key(key) else {
            return ptr::null_mut();
        };
        if !host.master_ready() || self.generations[idx].load(Ordering::Acquire) != generation {
            return ptr::null_mut();
        }
        let table = host.get_master().cast::<ThreadTable>();
        if table.is_null() || idx >= (*table).len {
            return ptr::null_mut();
        }
        let slot = *(*table).slots.add(idx);
        if slot.generation == generation {
            slot.value
        } else {
            ptr::null_mut()
        }
    }

    unsafe fn setspecific<H: Host>(&self, host: &H, key: Key, value: *mut c_void) -> c_int {
        let Some((idx, generation)) = Self::decode_key(key) else {
            return EINVAL;
        };
        if !host.master_ready() || self.generations[idx].load(Ordering::Acquire) != generation {
            return EINVAL;
        }

        let mut table = host.get_master().cast::<ThreadTable>();
        if table.is_null() {
            if value.is_null() {
                return 0;
            }
            table = host
                .alloc_zeroed(1, size_of::<ThreadTable>(), align_of::<ThreadTable>())
                .cast::<ThreadTable>();
            if table.is_null() {
                return ENOMEM;
            }
            let rc = host.set_master(table.cast());
            if rc != 0 {
                host.dealloc(
                    table.cast(),
                    1,
                    size_of::<ThreadTable>(),
                    align_of::<ThreadTable>(),
                );
                return rc;
            }
        }

        if idx >= (*table).cap {
            if value.is_null() {
                return 0;
            }
            let mut new_cap = if (*table).cap == 0 {
                INITIAL_THREAD_CAP
            } else {
                (*table).cap
            };
            while new_cap <= idx {
                new_cap = (new_cap * 2).min(MAX_KEYS);
            }
            let new_slots = host
                .alloc_zeroed(new_cap, size_of::<Slot>(), align_of::<Slot>())
                .cast::<Slot>();
            if new_slots.is_null() {
                return ENOMEM;
            }
            if !(*table).slots.is_null() {
                copy_nonoverlapping((*table).slots, new_slots, (*table).len);
                host.dealloc(
                    (*table).slots.cast(),
                    (*table).cap,
                    size_of::<Slot>(),
                    align_of::<Slot>(),
                );
            }
            (*table).slots = new_slots;
            (*table).cap = new_cap;
        }

        ptr::write((*table).slots.add(idx), Slot { value, generation });
        if idx + 1 > (*table).len {
            (*table).len = idx + 1;
        }
        0
    }

    fn destructor_for<H: Host>(&self, host: &H, idx: usize, generation: u32) -> Option<Destructor> {
        self.lock.lock(host);
        let dtor = if self.generations[idx].load(Ordering::Relaxed) == generation {
            // SAFETY: `self.lock` is held and never escapes this block.
            unsafe { (*self.registry.get()).dtors[idx] }
        } else {
            None
        };
        self.lock.unlock();
        dtor
    }

    unsafe fn run_destructors<H: Host>(&self, host: &H, raw: *mut c_void) {
        if raw.is_null() {
            return;
        }
        // Bionic clears the real master key to NULL before invoking this callback. Re-attach the
        // fixed `ThreadTable` header while running user destructors so any destructor reading or
        // writing TLS sees the same table instead of allocating a second one.
        let _ = host.set_master(raw);
        let table = raw.cast::<ThreadTable>();

        for _ in 0..DESTRUCTOR_ITERATIONS {
            let mut ran_any = false;
            let mut idx = 1usize;
            // Re-read `(*table).len` and `(*table).slots` on each step in case a destructor calls
            // `pthread_setspecific` and grows the slot array.
            while idx < (*table).len {
                let slot = *(*table).slots.add(idx);
                if !slot.value.is_null() {
                    if let Some(dtor) = self.destructor_for(host, idx, slot.generation) {
                        // POSIX requires clearing the slot to NULL before calling its destructor.
                        ptr::write(
                            (*table).slots.add(idx),
                            Slot {
                                value: ptr::null_mut(),
                                generation: 0,
                            },
                        );
                        ran_any = true;
                        dtor(slot.value);
                    }
                }
                idx += 1;
            }
            if !ran_any {
                break;
            }
        }

        let _ = host.set_master(ptr::null_mut());
        if !(*table).slots.is_null() {
            host.dealloc(
                (*table).slots.cast(),
                (*table).cap,
                size_of::<Slot>(),
                align_of::<Slot>(),
            );
        }
        host.dealloc(
            table.cast(),
            1,
            size_of::<ThreadTable>(),
            align_of::<ThreadTable>(),
        );
    }
}

#[cfg(target_os = "android")]
mod android {
    use super::{c_int, c_void, spin_loop, Destructor, Host, Key, TlsMux};
    use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};

    const STATE_UNINIT: u32 = 0;
    const STATE_INITING: u32 = 1;
    const STATE_READY: u32 = 2;

    static MUX: TlsMux = TlsMux::new();
    static MASTER_STATE: AtomicU32 = AtomicU32::new(STATE_UNINIT);
    static MASTER_KEY: AtomicI32 = AtomicI32::new(0);

    extern "C" {
        fn __real_pthread_key_create(key: *mut Key, destructor: Option<Destructor>) -> c_int;
        fn __real_pthread_getspecific(key: Key) -> *mut c_void;
        fn __real_pthread_setspecific(key: Key, value: *const c_void) -> c_int;
        fn calloc(nmemb: usize, size: usize) -> *mut c_void;
        fn free(ptr: *mut c_void);
        fn sched_yield() -> c_int;
    }

    unsafe extern "C" fn on_thread_exit(raw: *mut c_void) {
        MUX.run_destructors(&AndroidHost, raw);
    }

    struct AndroidHost;

    impl Host for AndroidHost {
        fn ensure_master(&self) -> Result<(), c_int> {
            loop {
                match MASTER_STATE.load(Ordering::Acquire) {
                    STATE_READY => return Ok(()),
                    STATE_UNINIT => {
                        if MASTER_STATE
                            .compare_exchange(
                                STATE_UNINIT,
                                STATE_INITING,
                                Ordering::Acquire,
                                Ordering::Relaxed,
                            )
                            .is_ok()
                        {
                            let mut key: Key = 0;
                            // SAFETY: `key` is a valid out-pointer. `on_thread_exit` matches the
                            // POSIX destructor ABI.
                            let rc = unsafe {
                                __real_pthread_key_create(&mut key, Some(on_thread_exit))
                            };
                            if rc == 0 {
                                MASTER_KEY.store(key, Ordering::Release);
                                MASTER_STATE.store(STATE_READY, Ordering::Release);
                                return Ok(());
                            }
                            MASTER_STATE.store(STATE_UNINIT, Ordering::Release);
                            return Err(rc);
                        }
                    }
                    _ => {
                        spin_loop();
                        self.yield_now();
                    }
                }
            }
        }

        fn master_ready(&self) -> bool {
            MASTER_STATE.load(Ordering::Acquire) == STATE_READY
        }

        unsafe fn get_master(&self) -> *mut c_void {
            __real_pthread_getspecific(MASTER_KEY.load(Ordering::Relaxed))
        }

        unsafe fn set_master(&self, value: *mut c_void) -> c_int {
            __real_pthread_setspecific(MASTER_KEY.load(Ordering::Relaxed), value)
        }

        unsafe fn alloc_zeroed(&self, count: usize, size: usize, _align: usize) -> *mut c_void {
            // Bionic `calloc` is at least pointer-aligned (16-byte aligned on LP64), and both
            // `ThreadTable` and `Slot` require at most `align_of::<usize>()`.
            calloc(count, size)
        }

        unsafe fn dealloc(&self, ptr: *mut c_void, _count: usize, _size: usize, _align: usize) {
            free(ptr);
        }

        fn yield_now(&self) {
            // SAFETY: `sched_yield` has no preconditions and cannot touch TLS.
            unsafe {
                sched_yield();
            }
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn __wrap_pthread_key_create(
        key: *mut Key,
        destructor: Option<Destructor>,
    ) -> c_int {
        MUX.key_create(&AndroidHost, key, destructor)
    }

    #[no_mangle]
    pub extern "C" fn __wrap_pthread_key_delete(key: Key) -> c_int {
        MUX.key_delete(&AndroidHost, key)
    }

    #[no_mangle]
    pub unsafe extern "C" fn __wrap_pthread_getspecific(key: Key) -> *mut c_void {
        MUX.getspecific(&AndroidHost, key)
    }

    #[no_mangle]
    pub unsafe extern "C" fn __wrap_pthread_setspecific(key: Key, value: *const c_void) -> c_int {
        MUX.setspecific(&AndroidHost, key, value as *mut c_void)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{alloc_zeroed, dealloc, Layout};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicI32, AtomicUsize};

    thread_local! {
        static TEST_MASTER: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
    }

    struct TestHost {
        ready: AtomicBool,
        master_creates: AtomicUsize,
        live_allocs: AtomicUsize,
        fail_master: AtomicBool,
    }

    impl TestHost {
        const fn new() -> Self {
            Self {
                ready: AtomicBool::new(false),
                master_creates: AtomicUsize::new(0),
                live_allocs: AtomicUsize::new(0),
                fail_master: AtomicBool::new(false),
            }
        }

        fn take_master(&self) -> *mut c_void {
            TEST_MASTER.with(|cell| cell.replace(ptr::null_mut()))
        }
    }

    impl Host for TestHost {
        fn ensure_master(&self) -> Result<(), c_int> {
            if self.ready.load(Ordering::Acquire) {
                return Ok(());
            }
            if self.fail_master.load(Ordering::Acquire) {
                return Err(EAGAIN);
            }
            if self
                .ready
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                self.master_creates.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }

        fn master_ready(&self) -> bool {
            self.ready.load(Ordering::Acquire)
        }

        unsafe fn get_master(&self) -> *mut c_void {
            TEST_MASTER.with(Cell::get)
        }

        unsafe fn set_master(&self, value: *mut c_void) -> c_int {
            TEST_MASTER.with(|cell| cell.set(value));
            0
        }

        unsafe fn alloc_zeroed(&self, count: usize, size: usize, align: usize) -> *mut c_void {
            let layout = Layout::from_size_align(count * size, align).unwrap();
            let ptr = alloc_zeroed(layout);
            if !ptr.is_null() {
                self.live_allocs.fetch_add(1, Ordering::Relaxed);
            }
            ptr.cast()
        }

        unsafe fn dealloc(&self, ptr: *mut c_void, count: usize, size: usize, align: usize) {
            let layout = Layout::from_size_align(count * size, align).unwrap();
            dealloc(ptr.cast(), layout);
            self.live_allocs.fetch_sub(1, Ordering::Relaxed);
        }

        fn yield_now(&self) {
            std::thread::yield_now();
        }
    }

    #[test]
    fn creates_far_more_than_bionic_128_keys_using_one_master_slot() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        let mut keys = Vec::new();
        unsafe {
            for i in 0..2000usize {
                let mut k = 0;
                assert_eq!(mux.key_create(&host, &mut k, None), 0);
                assert!(k > 0, "key must never be 0 or negative: {k}");
                assert!(mux.getspecific(&host, k).is_null());
                assert_eq!(mux.setspecific(&host, k, (i + 1) as *mut c_void), 0);
                keys.push(k);
            }
            assert_eq!(host.master_creates.load(Ordering::Relaxed), 1);
            for (i, &k) in keys.iter().enumerate() {
                assert_eq!(mux.getspecific(&host, k), (i + 1) as *mut c_void);
            }
            mux.run_destructors(&host, host.take_master());
            assert_eq!(host.live_allocs.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn setting_null_does_not_allocate_and_invalid_keys_return_einval() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        unsafe {
            assert_eq!(mux.key_create(&host, ptr::null_mut(), None), EINVAL);
            assert_eq!(mux.setspecific(&host, 0, ptr::null_mut()), EINVAL);
            assert_eq!(mux.setspecific(&host, -5, ptr::null_mut()), EINVAL);
            assert_eq!(mux.key_delete(&host, 0), EINVAL);
            assert!(mux.getspecific(&host, 0).is_null());

            let mut k = 0;
            assert_eq!(mux.key_create(&host, &mut k, None), 0);
            assert_eq!(mux.setspecific(&host, k, ptr::null_mut()), 0);
            assert_eq!(host.live_allocs.load(Ordering::Relaxed), 0);
            assert_eq!(mux.key_delete(&host, k), 0);
            assert_eq!(mux.key_delete(&host, k), EINVAL);
            assert_eq!(mux.setspecific(&host, k, ptr::dangling_mut()), EINVAL);
        }
    }

    #[test]
    fn master_failure_is_propagated_and_retryable() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        host.fail_master.store(true, Ordering::Release);
        unsafe {
            let mut k = 0;
            assert_eq!(mux.key_create(&host, &mut k, None), EAGAIN);
            assert!(!host.master_ready());
            host.fail_master.store(false, Ordering::Release);
            assert_eq!(mux.key_create(&host, &mut k, None), 0);
            assert!(host.master_ready());
        }
    }

    #[test]
    fn delete_and_reuse_bump_generation_and_suppress_stale_reads() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        unsafe {
            let mut k1 = 0;
            assert_eq!(mux.key_create(&host, &mut k1, None), 0);
            assert_eq!(mux.setspecific(&host, k1, 0x11 as *mut c_void), 0);
            assert_eq!(mux.key_delete(&host, k1), 0);
            assert!(mux.getspecific(&host, k1).is_null());

            let mut k2 = 0;
            assert_eq!(mux.key_create(&host, &mut k2, None), 0);
            assert_ne!(k1, k2);
            // Slot index is reused, but stale generation value must not leak into k2.
            assert_eq!((k1 as usize) & INDEX_MASK, (k2 as usize) & INDEX_MASK);
            assert!(mux.getspecific(&host, k2).is_null());
            assert_eq!(mux.setspecific(&host, k2, 0x22 as *mut c_void), 0);
            assert!(mux.getspecific(&host, k1).is_null());
            assert_eq!(mux.getspecific(&host, k2), 0x22 as *mut c_void);

            mux.run_destructors(&host, host.take_master());
            assert_eq!(host.live_allocs.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn exhausting_all_slots_returns_eagain_until_one_is_freed() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        let mut keys = Vec::with_capacity(MAX_KEYS - 1);
        unsafe {
            for _ in 0..(MAX_KEYS - 1) {
                let mut k = 0;
                assert_eq!(mux.key_create(&host, &mut k, None), 0);
                keys.push(k);
            }
            let mut extra = 0;
            assert_eq!(mux.key_create(&host, &mut extra, None), EAGAIN);
            assert_eq!(mux.key_delete(&host, keys[10]), 0);
            assert_eq!(mux.key_create(&host, &mut extra, None), 0);
            assert_ne!(extra, keys[10]);
        }
    }

    #[test]
    fn destructors_clear_slot_first_skip_deleted_and_repeat_up_to_limit() {
        static DTOR_MUX: TlsMux = TlsMux::new();
        static DTOR_HOST: TestHost = TestHost::new();
        static SELF_KEY: AtomicI32 = AtomicI32::new(0);
        static PLAIN_KEY: AtomicI32 = AtomicI32::new(0);
        static HIGH_KEY: AtomicI32 = AtomicI32::new(0);
        static SELF_CALLS: AtomicUsize = AtomicUsize::new(0);
        static DELETED_CALLS: AtomicUsize = AtomicUsize::new(0);
        static HIGH_CALLS: AtomicUsize = AtomicUsize::new(0);
        static SAW_NULL_SELF: AtomicBool = AtomicBool::new(true);
        static SAW_PLAIN_VALUE: AtomicBool = AtomicBool::new(true);

        unsafe extern "C" fn self_rearm_dtor(_val: *mut c_void) {
            let k = SELF_KEY.load(Ordering::Relaxed);
            if !DTOR_MUX.getspecific(&DTOR_HOST, k).is_null() {
                SAW_NULL_SELF.store(false, Ordering::Relaxed);
            }
            let plain = PLAIN_KEY.load(Ordering::Relaxed);
            if DTOR_MUX.getspecific(&DTOR_HOST, plain) != 0x55 as *mut c_void {
                SAW_PLAIN_VALUE.store(false, Ordering::Relaxed);
            }
            let n = SELF_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 {
                // Grow the slot array from inside a destructor by writing to a high-index key.
                let hk = HIGH_KEY.load(Ordering::Relaxed);
                assert_eq!(DTOR_MUX.setspecific(&DTOR_HOST, hk, 0x77 as *mut c_void), 0);
            }
            // Keep re-arming to verify `DESTRUCTOR_ITERATIONS` stops the loop cleanly.
            assert_eq!(DTOR_MUX.setspecific(&DTOR_HOST, k, 0x33 as *mut c_void), 0);
        }

        unsafe extern "C" fn deleted_dtor(_val: *mut c_void) {
            DELETED_CALLS.fetch_add(1, Ordering::Relaxed);
        }

        unsafe extern "C" fn high_dtor(_val: *mut c_void) {
            HIGH_CALLS.fetch_add(1, Ordering::Relaxed);
        }

        unsafe {
            let mut plain = 0;
            let mut self_k = 0;
            let mut del_k = 0;
            assert_eq!(DTOR_MUX.key_create(&DTOR_HOST, &mut plain, None), 0);
            assert_eq!(
                DTOR_MUX.key_create(&DTOR_HOST, &mut self_k, Some(self_rearm_dtor)),
                0
            );
            assert_eq!(
                DTOR_MUX.key_create(&DTOR_HOST, &mut del_k, Some(deleted_dtor)),
                0
            );
            // Push `high_k` past `INITIAL_THREAD_CAP` so setting it grows the table mid-cleanup.
            for _ in 0..INITIAL_THREAD_CAP {
                let mut filler = 0;
                assert_eq!(DTOR_MUX.key_create(&DTOR_HOST, &mut filler, None), 0);
            }
            let mut high_k = 0;
            assert_eq!(
                DTOR_MUX.key_create(&DTOR_HOST, &mut high_k, Some(high_dtor)),
                0
            );

            PLAIN_KEY.store(plain, Ordering::Relaxed);
            SELF_KEY.store(self_k, Ordering::Relaxed);
            HIGH_KEY.store(high_k, Ordering::Relaxed);

            assert_eq!(
                DTOR_MUX.setspecific(&DTOR_HOST, plain, 0x55 as *mut c_void),
                0
            );
            assert_eq!(
                DTOR_MUX.setspecific(&DTOR_HOST, self_k, 0x33 as *mut c_void),
                0
            );
            assert_eq!(
                DTOR_MUX.setspecific(&DTOR_HOST, del_k, 0x44 as *mut c_void),
                0
            );
            assert_eq!(DTOR_MUX.key_delete(&DTOR_HOST, del_k), 0);

            DTOR_MUX.run_destructors(&DTOR_HOST, DTOR_HOST.take_master());

            assert!(SAW_NULL_SELF.load(Ordering::Relaxed));
            assert!(SAW_PLAIN_VALUE.load(Ordering::Relaxed));
            assert_eq!(SELF_CALLS.load(Ordering::Relaxed), DESTRUCTOR_ITERATIONS);
            assert_eq!(DELETED_CALLS.load(Ordering::Relaxed), 0);
            assert_eq!(HIGH_CALLS.load(Ordering::Relaxed), 1);
            assert_eq!(DTOR_HOST.live_allocs.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn isolates_values_across_concurrent_threads() {
        let mux = Box::new(TlsMux::new());
        let host = TestHost::new();
        let mut keys = [0; 200];
        unsafe {
            for k in &mut keys {
                assert_eq!(mux.key_create(&host, k, None), 0);
            }
        }
        std::thread::scope(|s| {
            for tid in 1..=8usize {
                let mux_ref = &*mux;
                let host_ref = &host;
                s.spawn(move || unsafe {
                    for (i, &k) in keys.iter().enumerate() {
                        assert_eq!(
                            mux_ref.setspecific(host_ref, k, (tid * 1000 + i) as *mut c_void),
                            0
                        );
                    }
                    for (i, &k) in keys.iter().enumerate() {
                        assert_eq!(
                            mux_ref.getspecific(host_ref, k),
                            (tid * 1000 + i) as *mut c_void
                        );
                    }
                    mux_ref.run_destructors(host_ref, host_ref.take_master());
                });
            }
        });
        assert_eq!(host.live_allocs.load(Ordering::Relaxed), 0);
    }
}
