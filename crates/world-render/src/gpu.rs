//! Tiles worked out by the graphics card (NVIDIA only), with the functions of `kernel.rs`.
use super::kernel::*;
use super::*;
use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use crate::blocks::Blocks;
use crate::flora::{self, CoverGrid, Item, Node, Spot};
use crate::light::{self, Heights};
use crate::terrain::card::{self, Reading, Slope};
use crate::terrain::{Field, Key};
use crate::woods::Lay;
use std::collections::HashMap;
use std::mem::{size_of, size_of_val, ManuallyDrop};
use std::ffi::{c_char, c_void, CString};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::any::Any;
use world_core::{AtmoOceanState, ClimateState, ElevationState, ErosionTraces, HydroState, SphereMesh, TectonicState};
use world_sim::{faults::FaultMap, geology::GeologyState, lakes::LakeMap, ocean::OceanState, surface::SurfaceState};
use world_sim::rivers::{Rills, RiverNetwork};
use crate::terrain::RillTable;

// ---------------- Memory laid out for the card ----------------
/// Copies meant for the card are built between these addresses: no number of the simulation looks like one of
/// them, so that every pointer can be found again & moved. Two numbers of cells side by side would, or one next to
/// `u32::MAX`: nothing is built in the first 32 MB of each 4 GB, nor in the last ones.
const BASE: usize = 0x6A5B_0200_0000;
const BANK: usize = 1 << 32;
const BANK_ROOM: usize = BANK - (64 << 20);
/// Much more than any part of a world takes: rivers of 10 km, the largest, about 1 GB without their main arrays.
const ROOM: usize = 3 * BANK;
const STEP: usize = 32 << 20;
/// Where something is laid out, `ROOM` after the previous one: bytes used & ready, and the lock held meanwhile.
struct Site {
    used: AtomicUsize,
    ready: AtomicUsize,
    laying: Mutex<()>,
}
/// The second one is for what is sent ahead, which takes long: neither tiles nor strokes wait for it.
static SITES: [Site; 2] = [const { Site { used: AtomicUsize::new(0), ready: AtomicUsize::new(0), laying: Mutex::new(()) } }; 2];
thread_local!(static INSIDE: Cell<bool> = const { Cell::new(false) });
// Number of the site of this thread
thread_local!(static SITE: Cell<usize> = const { Cell::new(0) });

/// The allocator of the program, which lays out what a thread clones for the card in one block.
pub struct Arena;

#[link(name = "kernel32")]
extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    fn GetCurrentThread() -> *mut c_void;
    fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
}

/// Asks the system for the memory of a site up to `end`; false if it has no more.
fn commit(site: usize, end: usize) -> bool {
    let ready = &SITES[site].ready;
    loop {
        let from = ready.load(Ordering::Relaxed);
        if from >= end {
            return true;
        }
        // SAFETY: a new range of addresses, that nothing else uses.
        if from + STEP > ROOM || unsafe { VirtualAlloc((BASE + site * ROOM + from) as *mut c_void, STEP, 0x3000, 4) }.is_null() {
            return false;
        }
        ready.store(from + STEP, Ordering::Relaxed);
    }
}

/// Whether something is in one of the sites.
fn on_site(p: *mut u8) -> bool {
    (BASE..BASE + SITES.len() * ROOM).contains(&(p as usize))
}

unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !INSIDE.with(Cell::get) {
            return Blocks.alloc(l);
        }
        let site = SITE.get();
        let used = &SITES[site].used;
        let mut at = used.load(Ordering::Relaxed).next_multiple_of(l.align().max(8));
        if at % BANK + l.size() > BANK_ROOM {
            at = at.next_multiple_of(BANK);
        }
        if l.size() > BANK_ROOM || !commit(site, at + l.size()) {
            return std::ptr::null_mut();
        }
        used.store(at + l.size(), Ordering::Relaxed);
        (BASE + site * ROOM + at) as *mut u8
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !INSIDE.with(Cell::get) {
            return Blocks.alloc_zeroed(l);
        }
        let at = self.alloc(l);
        if !at.is_null() {
            at.write_bytes(0, l.size());
        }
        at
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !on_site(p) {
            Blocks.dealloc(p, l);
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if !INSIDE.with(Cell::get) && !on_site(p) {
            return Blocks.realloc(p, l, size);
        }
        let new = self.alloc(Layout::from_size_align_unchecked(size, l.align()));
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(p, new, size.min(l.size()));
            self.dealloc(p, l);
        }
        new
    }
}

fn inside<T>(f: impl FnOnce() -> T) -> T {
    struct Out;
    impl Drop for Out {
        fn drop(&mut self) {
            INSIDE.with(|i| i.set(false));
        }
    }
    INSIDE.with(|i| i.set(true));
    let _out = Out;
    f()
}

/// Gives back most of the room, much larger once a whole world went through it than what comes next needs.
fn tidy_up() {
    const KEEP: usize = 2 * STEP;
    for (k, site) in SITES.iter().enumerate() {
        let _one = site.laying.lock().unwrap_or_else(|e| e.into_inner());
        while site.ready.load(Ordering::Relaxed) > KEEP {
            let last = site.ready.load(Ordering::Relaxed) - STEP;
            site.ready.store(last, Ordering::Relaxed);
            // SAFETY: allocated in one piece by `commit`; nothing built there is used any more.
            unsafe { VirtualFree((BASE + k * ROOM + last) as *mut c_void, 0, 0x8000) };
        }
    }
}

/// For threads that the card waits for, a few milliseconds at a time: those of a generation take all processors, and
/// would hold them back much longer than that.
fn hurry() {
    // SAFETY: only concerns the thread that calls.
    unsafe { SetThreadPriority(GetCurrentThread(), 1) };
}

// ---------------- Driver ----------------
type Ptr = u64;
type Handle = *mut c_void;
macro_rules! driver {
    ($($field:ident = $name:literal ($($arg:ty),*);)*) => {
        struct Driver { $($field: unsafe extern "system" fn($($arg),*) -> i32,)* }
        impl Driver {
            fn load() -> Option<Self> {
                unsafe {
                    let lib = LoadLibraryA(c"nvcuda.dll".as_ptr());
                    if lib.is_null() { return None; }
                    $(let p = GetProcAddress(lib, concat!($name, "\0").as_ptr().cast());
                      if p.is_null() { return None; }
                      let $field = std::mem::transmute::<*mut c_void, unsafe extern "system" fn($($arg),*) -> i32>(p);)*
                    Some(Self { $($field),* })
                }
            }
        }
    };
}
driver! {
    init = "cuInit"(u32);
    device = "cuDeviceGet"(*mut i32, i32);
    context = "cuCtxCreate_v2"(*mut Handle, u32, i32);
    current = "cuCtxSetCurrent"(Handle);
    module = "cuModuleLoadDataEx"(*mut Handle, *const c_void, u32, *const i32, *const *mut c_void);
    function = "cuModuleGetFunction"(*mut Handle, Handle, *const c_char);
    global = "cuModuleGetGlobal_v2"(*mut Ptr, *mut usize, Handle, *const c_char);
    free = "cuMemFree_v2"(Ptr);
    alloc = "cuMemAlloc_v2"(*mut Ptr, usize);
    send = "cuMemcpyHtoD_v2"(Ptr, *const c_void, usize);
    hold = "cuMemHostRegister_v2"(*mut c_void, usize, u32);
    release = "cuMemHostUnregister"(*mut c_void);
    fetch = "cuMemcpyDtoH_v2"(*mut c_void, Ptr, usize);
    launch = "cuLaunchKernel"(Handle, u32, u32, u32, u32, u32, u32, u32, Handle, *const *mut c_void, *const *mut c_void);
    stream = "cuStreamCreate"(*mut Handle, u32);
    wait = "cuStreamSynchronize"(Handle);
    event = "cuEventCreate"(*mut Handle, u32);
    record = "cuEventRecord"(Handle, Handle);
    after = "cuStreamWaitEvent"(Handle, Handle, u32);
}

fn ok(code: i32, what: &str) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("CUDA {what}: {code}")) }
}

pub struct Card {
    d: Driver,
    ctx: Handle,
    module: Handle,
    kernels: Vec<Handle>,
    /// Those that are free, and how to know when another one is
    benches: Mutex<Vec<Bench>>,
    freed: std::sync::Condvar,
    parts: Mutex<HashMap<usize, std::sync::Weak<Part>>>,
    /// Those of the world being made that are on their way
    ahead: Mutex<Vec<std::thread::JoinHandle<Vec<Arc<Part>>>>>,
    /// Threads that prepare the work of the card: those of a generation may be busy for seconds.
    pool: rayon::ThreadPool,
}
unsafe impl Send for Card {}
unsafe impl Sync for Card {}

/// Bytes ready for the card, and where they are on it.
struct Block {
    host: Range<usize>,
    at: Ptr,
}

impl Card {
    pub fn open(ptx: &str) -> Result<Self, String> {
        let d = Driver::load().ok_or("no NVIDIA driver")?;
        unsafe {
            ok((d.init)(0), "init")?;
            let (mut dev, mut ctx, mut module) = (0, std::ptr::null_mut(), std::ptr::null_mut());
            ok((d.device)(&mut dev, 0), "device")?;
            ok((d.context)(&mut ctx, 4, dev), "context")?; // blocking waits
            let text = CString::new(ptx).unwrap();
            let mut log = vec![0u8; 1 << 16];
            let (opts, vals) = ([5i32, 6], [log.as_mut_ptr() as *mut c_void, log.len() as *mut c_void]);
            let r = (d.module)(&mut module, text.as_ptr().cast(), 2, opts.as_ptr(), vals.as_ptr());
            if r != 0 {
                return Err(format!("module {r}: {}", String::from_utf8_lossy(&log).trim_end_matches('\0')));
            }
            let mut kernels = Vec::new();
            for name in NAMES {
                let mut f = std::ptr::null_mut();
                ok((d.function)(&mut f, module, CString::new(name).unwrap().as_ptr()), name)?;
                kernels.push(f);
            }
            let mut card = Self { d, ctx, module, kernels, benches: Mutex::default(), freed: std::sync::Condvar::new(), parts: Mutex::default(), ahead: Mutex::default(), pool: rayon::ThreadPoolBuilder::new().thread_name(|i| format!("card-{i}")).start_handler(|_| hurry()).build().map_err(|e| e.to_string())? };
            // Built from the same sources?
            let out = card.room(size_of_val(&SIZES));
            let job = card.room(size_of::<SizesJob>());
            card.put(job, bytes_of(&SizesJob { out: out as *mut _ }));
            let benches: Vec<Bench> = (0..BENCHES).map(|k| card.bench(k)).collect();
            card.run(&benches[0], K::sizes, job, SIZES.len(), 0);
            card.wait(&benches[0]);
            let mut theirs = [0usize; SIZES.len()];
            card.get(out, &mut theirs);
            (card.free(out), card.free(job));
            if theirs != SIZES {
                return Err(format!("code of another version: {theirs:?} instead of {SIZES:?}"));
            }
            card.benches = Mutex::new(benches);
            Ok(card)
        }
    }

    fn room(&self, size: usize) -> Ptr {
        let mut p = 0;
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.alloc)(&mut p, size.max(16)), "alloc").unwrap();
        }
        p
    }

    fn put(&self, at: Ptr, bytes: &[u8]) {
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.send)(at, bytes.as_ptr().cast(), bytes.len()), "send").unwrap();
        }
    }

    /// The same for much: the card then reads the memory by itself, almost twice as fast, and no processor copies anything.
    fn put_all(&self, at: Ptr, bytes: &[u8]) {
        const PAGE: usize = 4096;
        /// Held in place at once
        const MOST: usize = 64 << 20;
        static ONE: Mutex<()> = Mutex::new(());
        let (first, rest) = bytes.split_at(bytes.as_ptr().align_offset(PAGE).min(bytes.len()));
        let (pages, last) = rest.split_at(rest.len() / PAGE * PAGE);
        self.put(at, first);
        let at = at + first.len() as u64;
        for (k, part) in pages.chunks(MOST).enumerate() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let from = part.as_ptr() as *mut c_void;
            // SAFETY: whole pages, that outlive the copy. If the system cannot hold them, they are sent as any others.
            unsafe {
                (self.d.current)(self.ctx);
                let held = (self.d.hold)(from, part.len(), 0) == 0;
                let sent = (self.d.send)(at + (k * MOST) as u64, from, part.len());
                if held {
                    (self.d.release)(from);
                }
                ok(sent, "send").unwrap();
            }
        }
        self.put(at + pages.len() as u64, last);
    }

    fn get<T: Copy>(&self, at: Ptr, out: &mut [T]) {
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.fetch)(out.as_mut_ptr().cast(), at, std::mem::size_of_val(out)), "fetch").unwrap();
        }
    }

    fn global(&self, name: &str) -> Ptr {
        let (mut p, mut n) = (0, 0);
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.global)(&mut p, &mut n, self.module, CString::new(name).unwrap().as_ptr()), name).unwrap();
        }
        p
    }

    /// `width` is that of the square of points, or 0.
    fn run(&self, bench: &Bench, kernel: K, job: Ptr, n: usize, width: usize) {
        const GROUP: u32 = 128;
        let groups = if width > 0 { width.div_ceil(16) * n.div_ceil(width).div_ceil(8) } else { n.div_ceil(GROUP as usize) };
        let (mut job, mut count, mut width, mut number) = (job, n as i32, width as i32, bench.number as i32);
        let args = [&mut job as *mut _ as *mut c_void, &mut count as *mut _ as *mut c_void, &mut width as *mut _ as *mut c_void, &mut number as *mut _ as *mut c_void];
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.launch)(self.kernels[kernel as usize], groups as u32, 1, 1, GROUP, 1, 1, 0, bench.stream as Handle, args.as_ptr(), std::ptr::null()), NAMES[kernel as usize]).unwrap();
        }
    }
    /// Waits for all that a bench has launched.
    fn wait(&self, bench: &Bench) {
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.wait)(bench.stream as Handle), "wait").unwrap();
        }
    }

    /// A free bench, given back when dropped.
    fn take(&self) -> Taken<'_> {
        let mut free = self.benches.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(bench) = free.pop() {
                return Taken { card: self, bench };
            }
            free = self.freed.wait(free).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn free(&self, at: Ptr) {
        unsafe {
            (self.d.current)(self.ctx);
            (self.d.free)(at);
        }
    }

    fn bench(&self, number: usize) -> Bench {
        let (mut stream, mut done) = (std::ptr::null_mut(), std::ptr::null_mut());
        unsafe {
            (self.d.current)(self.ctx);
            ok((self.d.stream)(&mut stream, 0), "stream").unwrap();
            ok((self.d.event)(&mut done, 2), "event").unwrap();
        }
        let room = |n: usize| self.room(n);
        let all = SIDE_MOST * SIDE_MOST;
        Bench {
            number,
            stream: stream as usize,
            done: done as usize,
            nodes: room(NODES_MOST * NODES_MOST * size_of::<CoarseNode>()),
            near: room(NODES_MOST * NODES_MOST * 4),
            sparse: room((SIDE_MOST / 2 + 2).pow(2) * size_of::<Ground>()),
            dense: room(all * size_of::<Ground>()),
            maps: std::array::from_fn(|_| room(all * 4)),
            eroded: room(PAD * PAD * size_of::<Eroded>()),
            samples: room(PAD * PAD * size_of::<SampledPoint>()),
            above: room(PAD * PAD * 4),
            land: room(all * 4),
            outlooks: room(light::WINDOWS * light::WINDOW_MOST * light::WINDOW_MOST * 4),
            lays: room(all * size_of::<Lay>()),
            plants: room(PAD * PAD / 8 * size_of::<Node>()),
            spots: room(PAD * PAD * size_of::<Spot>()),
            rocks: room(TILE_TEX_RES * TILE_TEX_RES * 4),
            items: room(2 * 96 * 96 * size_of::<Option<Item>>()),
            out: room(1 << 21),
            points: room(POINTS * 12),
            heights: room(POINTS * 4),
            jobs: room(JOBS),
        }
    }

    /// Sends what `make` builds; pointers to other blocks must already be those of the card. `peek` notes where the
    /// interesting parts are, `done` finds them once their pointers are those of the card.
    fn lay<T, P, R>(&self, make: impl FnOnce() -> T, peek: impl FnOnce(&T) -> P, done: impl FnOnce(P, &Block) -> R) -> R {
        self.lay_big(0, make, peek, done)
    }

    /// The same for something of up to `size` bytes, if that is much: panics if the computer has not that much memory
    /// left, where a clone would end the program.
    fn lay_big<T, P, R>(&self, size: usize, make: impl FnOnce() -> T, peek: impl FnOnce(&T) -> P, done: impl FnOnce(P, &Block) -> R) -> R {
        let (site, base) = (&SITES[SITE.get()], BASE + SITE.get() * ROOM);
        let _one = site.laying.lock().unwrap_or_else(|e| e.into_inner());
        site.used.store(0, Ordering::Relaxed);
        assert!(commit(SITE.get(), size), "not enough memory for {size} bytes");
        if size > 0 {
            // The system clears each page as it is first written: on all threads, rather than during the copy.
            const PAGE: usize = 4096;
            // SAFETY: memory that is committed, and where nothing is built yet.
            let clear = |k: usize| unsafe { ((base + k * PAGE) as *mut u8).write_volatile(0) };
            self.pool.install(|| (0..size / PAGE).into_par_iter().with_min_len(1 << 10).for_each(clear));
        }
        let root = inside(|| ManuallyDrop::new(Box::new(make())));
        let found = peek(&root);
        let host = base..base + site.used.load(Ordering::Relaxed);
        let at = self.room(host.len());
        let words = unsafe { std::slice::from_raw_parts_mut(host.start as *mut usize, host.len() / 8) };
        self.pool.install(|| words.par_iter_mut().with_min_len(1 << 16).for_each(|w| {
            if (host.start..=host.end).contains(w) && (*w - BASE) % BANK <= BANK_ROOM {
                *w = at as usize + *w - host.start;
            }
        }));
        let bytes = unsafe { std::slice::from_raw_parts(host.start as *const u8, host.len()) };
        if bytes.len() < STEP { self.put(at, bytes) } else { self.put_all(at, bytes) }
        done(found, &Block { host, at })
    }
}

impl Block {
    /// Address on the card of something built on the host.
    fn on_card<T>(&self, p: *const T) -> Ptr {
        self.at + (p as usize - self.host.start) as u64
    }
}

fn bytes_of<T: ?Sized>(t: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(t as *const T as *const u8, size_of_val(t)) }
}

/// A vector whose data are on the card. Never read nor dropped here.
fn there<T>(at: Ptr, len: usize) -> Vec<T> {
    unsafe { Vec::from_raw_parts(at as *mut T, len, len) }
}

const PAD: usize = TILE_TEX_RES + 2;
const SIDE_MOST: usize = card::SIDE_MOST;
const NODES_MOST: usize = SIDE_MOST + 6;

/// Tiles worked out at once: small kernels leave most of the card idle.
const BENCHES: usize = 3;

struct Taken<'a> {
    card: &'a Card,
    bench: Bench,
}
impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.card.benches.lock().unwrap_or_else(|e| e.into_inner()).push(self.bench);
        self.card.freed.notify_one();
    }
}

/// Room for the tile being worked out.
#[derive(Clone, Copy, Default)]
pub(super) struct Bench {
    number: usize,
    /// Its queue of kernels, and the event at the end of what it has launched
    stream: usize,
    done: usize,
    nodes: Ptr,
    near: Ptr,
    sparse: Ptr,
    dense: Ptr,
    maps: [Ptr; 8],
    eroded: Ptr,
    samples: Ptr,
    above: Ptr,
    land: Ptr,
    outlooks: Ptr,
    lays: Ptr,
    plants: Ptr,
    spots: Ptr,
    rocks: Ptr,
    items: Ptr,
    out: Ptr,
    points: Ptr,
    heights: Ptr,
    jobs: Ptr,
}
const JOBS: usize = 4 << 20;
const POINTS: usize = 1 << 18;

/// Tells that a tile is over, whatever happened.
struct Over<'a> {
    world: &'a CardWorld,
    tick: u64,
}
impl Drop for Over<'_> {
    fn drop(&mut self) {
        // Already locked if the planning failed: the world is then given up.
        if let Ok(mut st) = self.world.relief.state.try_lock() {
            st.busy.retain(|&t| t != self.tick);
        } else if !std::thread::panicking() {
            self.world.relief.state.lock().unwrap_or_else(|e| e.into_inner()).busy.retain(|&t| t != self.tick);
        }
    }
}

/// Something of a world, kept on the card as long as a world there uses it.
pub(super) struct Part {
    card: std::sync::Weak<Card>,
    blocks: Vec<Ptr>,
    /// Address of the `ArcInner`, as `Arc` holds it
    at: Ptr,
    /// For the rivers: where the slots of the trees start, the cells whose tree is there & the memory they take
    slots: Ptr,
    trees: Mutex<(std::collections::HashSet<usize>, Vec<Ptr>)>,
    /// Keeps the original alive, so that its address tells it apart.
    _own: Arc<dyn std::any::Any + Send + Sync>,
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Some(card) = self.card.upgrade() {
            self.blocks.iter().for_each(|&p| card.free(p));
            let trees = self.trees.get_mut().unwrap_or_else(|e| e.into_inner());
            trees.1.iter().for_each(|&p| card.free(p));
        }
    }
}

impl Card {
    /// Pointer that an `Arc` to this must hold on the card.
    fn part<T: Clone + Send + Sync + 'static>(self: &Arc<Self>, own: &Arc<T>, keep: &mut Vec<Arc<Part>>) -> Ptr {
        self.part_with(own, &[], 0, |_| T::clone(own), keep)
    }

    /// The same for rivers, whose largest arrays go straight from where they are to the card.
    fn rivers(self: &Arc<Self>, own: &Arc<RiverNetwork>, keep: &mut Vec<Arc<Part>>) -> Ptr {
        let (arrays, copy) = own.apart();
        let much: usize = arrays.iter().map(|a| a.len()).sum();
        self.part_with(own, &arrays, own.bytes() - much, |at| copy([at[0], at[1], at[2]]), keep)
    }

    /// `copy` is told where `arrays` go. See `lay_big` for `size`.
    fn part_with<T: Send + Sync + 'static>(self: &Arc<Self>, own: &Arc<T>, arrays: &[&[u8]], size: usize, copy: impl FnOnce(&[Ptr]) -> T, keep: &mut Vec<Arc<Part>>) -> Ptr {
        let id = Arc::as_ptr(own) as *const u8 as usize;
        let known = self.parts.lock().unwrap().get(&id).and_then(std::sync::Weak::upgrade);
        let part = known.unwrap_or_else(|| {
            let mut part = Part { card: Arc::downgrade(self), blocks: Vec::new(), at: 0, slots: 0, trees: Mutex::default(), _own: Arc::clone(own) as _ };
            arrays.iter().for_each(|a| part.blocks.push(self.room(a.len())));
            let (block, at, slots) = std::thread::scope(|s| {
                let to = &part.blocks;
                if !arrays.is_empty() {
                    s.spawn(|| {
                        hurry();
                        to.iter().zip(arrays).for_each(|(&at, a)| self.put_all(at, a));
                    });
                }
                self.lay_big(
                    size,
                    || Arc::new(copy(to)),
                    |a| {
                        // SAFETY: an `Arc` is one pointer.
                        let inner = unsafe { *(a as *const Arc<T> as *const usize) };
                        (inner, (&**a as &dyn Any).downcast_ref::<RiverNetwork>().map(|r| r.first_slot()))
                    },
                    |(inner, slots), b| (b.at, b.on_card(inner as *const u8), slots.map_or(0, |s| b.on_card(s))),
                )
            });
            part.blocks.push(block);
            (part.at, part.slots) = (at, slots);
            let part = Arc::new(part);
            let mut parts = self.parts.lock().unwrap();
            parts.retain(|_, p| p.strong_count() > 0);
            parts.insert(id, Arc::downgrade(&part));
            part
        });
        let at = part.at;
        keep.push(part);
        at
    }

    /// Sends parts of a world while the others are being made, for the next `CardWorld::new`.
    pub fn send_ahead(self: &Arc<Self>, parts: Vec<Arc<dyn Any + Send + Sync>>) {
        let card = Arc::clone(self);
        let sending = std::thread::spawn(move || {
            hurry();
            SITE.set(1);
            let mut keep = Vec::new();
            for part in parts {
                macro_rules! send {
                    ($($t:ty),*) => { $(if let Ok(own) = Arc::clone(&part).downcast::<$t>() { card.part(&own, &mut keep); })* };
                }
                send!(SphereMesh, TectonicState, GeologyState, FaultMap, ElevationState, ErosionTraces, HydroState, LakeMap, OceanState, AtmoOceanState, ClimateState, SurfaceState);
                if let Ok(rivers) = part.downcast::<RiverNetwork>() {
                    card.rivers(&rivers, &mut keep);
                }
            }
            keep
        });
        self.ahead.lock().unwrap_or_else(|e| e.into_inner()).push(sending);
    }

    /// Lets go of them, if that world will never be.
    pub fn forget(&self) {
        let ahead = std::mem::take(&mut *self.ahead.lock().unwrap_or_else(|e| e.into_inner()));
        std::thread::spawn(move || {
            ahead.into_iter().for_each(|a| drop(a.join()));
            tidy_up();
        });
    }
}

/// Work to launch, all at once.
#[derive(Default)]
struct Plan {
    bench: Bench,
    jobs: Vec<u8>,
    at: Ptr,
    /// Bytes of `jobs` sent already
    sent: usize,
    runs: Vec<(K, Ptr, usize)>,
    /// Number of the tile, and its fields
    tick: u64,
    fresh: Vec<Key>,
    /// Benches whose work must end first
    after: Vec<usize>,
}

impl Plan {
    fn next(&self) -> Ptr {
        self.at + self.jobs.len() as u64
    }
    fn job<T: ?Sized>(&mut self, t: &T) -> Ptr {
        let at = self.next();
        self.jobs.extend_from_slice(bytes_of(t));
        self.jobs.resize(self.jobs.len().next_multiple_of(16), 0);
        at
    }
    fn run(&mut self, k: K, job: Ptr, n: usize) {
        self.runs.push((k, job, n));
    }
}

/// Eroded relief kept on the card.
struct Kept {
    /// Last tile that read it
    used: u64,
    /// Bench & tile that work it out
    maker: (Bench, u64),
    relief: Ptr,
    flow: Ptr,
    base: Ptr,
    /// The `Field` itself, where its room starts
    field: Ptr,
}

/// Relief & rills that the card has worked out. Worlds that only differ by changes made by hand that rivers have yet to
/// follow share them.
struct Relief {
    card: Arc<Card>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    fields: HashMap<Key, Kept>,
    /// Room to use again once the tile that read it last is over
    spare: Vec<(u64, Ptr)>,
    /// Tiles being worked out
    busy: Vec<u64>,
    tick: u64,
    rills: HashMap<(u32, u16), Ptr>,
    rill_blocks: Vec<Ptr>,
    /// Rills & trees that a job lacked
    more: Vec<(u32, u16)>,
    cells: Vec<usize>,
    blocks: Vec<Ptr>,
}

/// A world on the card.
pub struct CardWorld {
    card: Arc<Card>,
    world: Ptr,
    noises: Ptr,
    /// Everything of `Terrain` but the rills of a job
    terrain: Vec<u8>,
    rivers: Arc<Part>,
    _parts: Vec<Arc<Part>>,
    relief: Arc<Relief>,
    blocks: Vec<Ptr>,
    radius_m: f32,
}
unsafe impl Send for CardWorld {}
unsafe impl Sync for CardWorld {}

impl CardWorld {
    pub fn new(card: &Arc<Card>, world: &WorldSnapshot, terrain: &Terrain) -> Self {
        let ahead = std::mem::take(&mut *card.ahead.lock().unwrap_or_else(|e| e.into_inner()));
        // What could not be sent is tried again.
        let _ahead: Vec<_> = ahead.into_iter().filter_map(|a| a.join().ok()).collect();
        Self::laid(card, world, terrain)
    }

    fn laid(card: &Arc<Card>, world: &WorldSnapshot, terrain: &Terrain) -> Self {
        let mut blocks = Vec::new();
        let mut parts = Vec::new();
        // What did not change since the last world is there already.
        macro_rules! sent {
            ($($f:ident),*) => {{
                $(let $f = card.part(&world.$f, &mut parts);)*
                let rivers = card.rivers(&world.rivers, &mut parts);
                card.lay(
                    // SAFETY: these pointers are only followed on the card, and never dropped.
                    || unsafe { WorldSnapshot { $($f: std::mem::transmute::<Ptr, Arc<_>>($f),)* rivers: std::mem::transmute::<Ptr, Arc<_>>(rivers), params: world.params.clone(), stats: world.stats.clone() } },
                    |w| w as *const WorldSnapshot,
                    |w, b| { blocks.push(b.at); b.on_card(w) },
                )
            }};
        }
        let at = sent!(mesh, tectonics, plate_mesh, plates, geology, faults, raw_elevation, elevation, traces, hydro, lakes, ocean, atmo_ocean, climate, annual_climate, surface, hand, ponds);
        let rivers = Arc::clone(parts.last().unwrap());
        let noises = card.lay(|| Noises::new(world), |n| n as *const _, |n, b| { blocks.push(b.at); b.on_card(n) });
        let volcanoes = card.part(&terrain.volcanoes, &mut parts);
        // SAFETY: as above.
        let own = card.lay(|| terrain.bare_with(unsafe { std::mem::transmute::<Ptr, Arc<_>>(volcanoes) }), |t| t as *const Terrain, |t, b| { blocks.push(b.at); unsafe { std::slice::from_raw_parts(t as *const u8, size_of::<Terrain>()) }.to_vec() });
        let tables = card.lay(world_core::rock::card_tables, |t| (&t.0 as *const _ as usize, &t.1 as *const _ as usize), |t, b| { blocks.push(b.at); [b.on_card(t.0 as *const u8), b.on_card(t.1 as *const u8)] });
        card.put(card.global("wf_tables"), bytes_of(&tables));
        std::thread::spawn(tidy_up);
        parts.shrink_to_fit();
        let relief = Arc::new(Relief { card: Arc::clone(card), state: Mutex::default() });
        Self { card: Arc::clone(card), world: at, noises, terrain: own, rivers, _parts: parts, relief, blocks, radius_m: world.params.planet.radius_km * 1000.0 }
    }

    /// This world once changed by `WorldSnapshot::with_edits`, with `Terrain::again`: its relief is known already.
    pub fn again(&self, world: &WorldSnapshot, terrain: &Terrain) -> Self {
        let mut out = Self::laid(&self.card, world, terrain);
        out.relief = Arc::clone(&self.relief);
        out
    }

    /// Makes sure that the card holds the brooks & rills around a square; returns the rills.
    #[allow(clippy::too_many_arguments)]
    fn waters(&self, st: &mut State, plan: &mut Plan, w: (&WorldSnapshot, &Terrain, &Noises), face: u8, level: u8, x0: i32, y0: i32, side: usize, with_rills: bool) -> (Vec<(u32, u16)>, u32) {
        let (world, _, noises) = w;
        let pixel_rad = 2.0 / ((1i64 << level) * (TILE_TEX_RES as i64 - 1)) as f32 * 0.7854;
        let steps = ((side as f32 * pixel_rad / (0.6 * world.mesh.avg_edge_rad)).ceil() as usize).clamp(2, 64);
        let mut hint = world.mesh.nearest_cell(pixel_dir(face, level, x0 + side as i32 / 2, y0 + side as i32 / 2));
        let middle = hint as u32;
        if pixel_rad >= world_sim::rivers::brook_pixel(world.mesh.avg_edge_rad) {
            return (Vec::new(), middle);
        }
        let at = |p: i32, k: usize| p + (k * (side - 1) / steps) as i32;
        let mut cells = Vec::new();
        for j in 0..=steps {
            for i in 0..=steps {
                hint = world.mesh.nearest_cell_from(pixel_dir(face, level, at(x0, i), at(y0, j)), hint);
                cells.push(hint);
            }
        }
        cells.extend(&st.cells);
        for _ in 0..2 {
            cells.sort_unstable();
            cells.dedup();
            let more: Vec<usize> = cells.iter().flat_map(|&c| world.mesh.neighbors_of(c).iter().map(|&n| n as usize)).collect();
            cells.extend(more);
        }
        cells.sort_unstable();
        cells.dedup();
        let mut trees = self.rivers.trees.lock().unwrap_or_else(|e| e.into_inner());
        cells.retain(|c| world.rivers.is_land(*c) && !trees.0.contains(c));
        if !cells.is_empty() {
            self.card.pool.install(|| cells.par_iter().for_each(|&c| world.rivers.grow_tree(&world.mesh, c)));
            let slots = self.card.lay(
                || world.rivers.slots(&cells),
                |v| v.first(),
                |(first, size), b| {
                    trees.1.push(b.at);
                    (0..cells.len()).map(|k| unsafe { std::slice::from_raw_parts((first + k * size) as *const u8, size) }.to_vec()).collect::<Vec<_>>()
                },
            );
            for (c, slot) in cells.iter().zip(slots) {
                self.card.put(self.rivers.slots + (c * slot.len()) as u64, &slot);
                trees.0.insert(*c);
            }
        }
        drop(trees);
        if !with_rills {
            return (Vec::new(), middle);
        }
        let mut rills = self.card.pool.install(|| rills_around(world, noises, face, level, x0, y0, side));
        if pixel_rad < RILL_PIXEL {
            rills.extend(&st.more);
            rills.sort_unstable();
            rills.dedup();
        }
        let new: Vec<(u32, u16)> = rills.iter().copied().filter(|k| !st.rills.contains_key(k)).collect();
        if !new.is_empty() {
            let own = self.trace(st, plan, w, &new);
            let at = self.card.lay(|| own.iter().map(|r| Rills::clone(r)).collect::<Vec<Rills>>(), |v| v.iter().map(|r| r as *const Rills).collect::<Vec<_>>(), |v, b| {
                st.rill_blocks.push(b.at);
                v.into_iter().map(|r| b.on_card(r)).collect::<Vec<_>>()
            });
            st.rills.extend(new.into_iter().zip(at));
        }
        (rills, middle)
    }

    /// Traces rills, on altitudes that the card works out.
    fn trace(&self, st: &mut State, plan: &mut Plan, w: (&WorldSnapshot, &Terrain, &Noises), keys: &[(u32, u16)]) -> Vec<Arc<Rills>> {
        let (world, terrain, _) = w;
        let mut out: Vec<Option<Arc<Rills>>> = keys.iter().map(|&k| terrain.known_rills(k)).collect();
        let id = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
        let mut known: HashMap<[u32; 3], f32> = HashMap::new();
        // The first pass asks for the altitudes of all springs, the next ones for those on the way of the water.
        loop {
            let asked: Vec<Vec3> = self.card.pool.install(|| out.par_iter_mut().zip(keys).filter(|(o, _)| o.is_none()).flat_map_iter(|(out, &(cell, spring))| {
                let asked = std::cell::RefCell::new(Vec::new());
                let rills = world.rivers.grow_rills(&world.mesh, cell as usize, spring as usize, &|p| known.get(&id(p)).copied().unwrap_or_else(|| {
                    asked.borrow_mut().push(p);
                    1000.0
                }));
                let asked = asked.into_inner();
                if asked.is_empty() {
                    *out = Some(Arc::new(rills));
                }
                asked
            }).collect());
            if asked.is_empty() {
                break;
            }
            for points in asked.chunks(POINTS) {
                // Fields under these points, wherever the bends of rivers take them
                let far = 0.18 * world.mesh.avg_edge_rad;
                let mut wanted: Vec<Key> = self.card.pool.install(|| points.par_iter().flat_map_iter(|&p| {
                    let (e, n) = p.tangent_basis();
                    // A field is about as wide as this square.
                    (0..9).flat_map(move |k| {
                        let (a, b) = ((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0);
                        let (face, x, y) = rill_pixel((p + e * (a * far) + n * (b * far)).normalize());
                        card::wanted(face, RILL_GROUND, x, y, 1)
                    })
                }).collect());
                wanted.sort_unstable_by_key(|k| (k.face, k.x, k.y));
                wanted.dedup();
                let fields: Vec<(Key, *const Field)> = wanted.into_iter().map(|k| (k, self.field(st, plan, w, k) as *const Field)).collect();
                self.card.put(plan.bench.points, bytes_of(points));
                let mut own = self.terrain.clone();
                own.resize(own.len().next_multiple_of(16), 0);
                let job = PointsJob { world: self.world as *const _, terrain: plan.job(&own[..]) as *const _, noises: self.noises as *const _, points: plan.bench.points as *const _, out: plan.bench.heights as *mut _, fields: plan.job(&fields[..]) as *const _, count: fields.len() as i32 };
                let at = plan.job(&job);
                plan.run(K::heights, at, points.len());
                self.launch(plan);
                self.card.wait(&plan.bench);
                let mut heights = vec![0.0f32; points.len()];
                self.card.get(plan.bench.heights, &mut heights);
                known.extend(points.iter().map(|&p| id(p)).zip(heights));
            }
        }
        let out: Vec<Arc<Rills>> = out.into_iter().flatten().collect();
        for (&(c, s), r) in keys.iter().zip(&out) {
            terrain.rills(c, s, || Rills::clone(r));
        }
        out
    }

    /// Forgets brooks & rills once there are too many, when no tile needs them.
    fn tidy(&self, st: &mut State, world: &WorldSnapshot) {
        const MOST: usize = 5000;
        if !st.busy.is_empty() {
            return;
        }
        if st.rills.len() > MOST {
            st.rills.clear();
            st.rill_blocks.drain(..).for_each(|p| self.card.free(p));
        }
        let mut trees = self.rivers.trees.lock().unwrap_or_else(|e| e.into_inner());
        // Fine cells hold a few brooks each, and many of them fit in a tile.
        let most = if world.rivers.coast.held > 0.0 { 12 * MOST } else { MOST };
        // Held here twice: no other world uses these rivers.
        if trees.0.len() > most && Arc::strong_count(&self.rivers) <= 2 {
            let empty = world.rivers.empty_slot();
            for c in trees.0.drain() {
                self.card.put(self.rivers.slots + (c * empty.len()) as u64, &empty);
            }
            trees.1.drain(..).for_each(|p| self.card.free(p));
        }
    }

    /// Launches what is planned so far.
    fn launch(&self, plan: &mut Plan) {
        assert!(plan.jobs.len() <= JOBS);
        self.card.put(plan.at + plan.sent as u64, &plan.jobs[plan.sent..]);
        plan.sent = plan.jobs.len();
        for event in std::mem::take(&mut plan.after) {
            unsafe { ok((self.card.d.after)(plan.bench.stream as Handle, event as Handle, 0), "after").unwrap() };
        }
        let watch = PROFILE.load(Ordering::Relaxed);
        for (k, job, n) in plan.runs.drain(..) {
            let t = std::time::Instant::now();
            // All but the last ones work on squares.
            let width = (n as f64).sqrt() as usize;
            self.card.run(&plan.bench, k, job, n, if width * width == n && !matches!(k, K::mesh | K::grow | K::heights | K::sizes) { width } else { 0 });
            if watch {
                self.card.wait(&plan.bench);
                let mut all = SPENT.lock().unwrap();
                let e = &mut all[k as usize];
                *e = (e.0 + t.elapsed().as_secs_f64() * 1e3, e.1 + 1);
            }
        }
        unsafe { ok((self.card.d.record)(plan.bench.done as Handle, plan.bench.stream as Handle), "record").unwrap() };
    }

    /// Plans the ground of a square, left in `sparse` & `dense`. Without `side`, only its coarse grid.
    #[allow(clippy::too_many_arguments)]
    fn ground(&self, st: &mut State, plan: &mut Plan, w: (&WorldSnapshot, &Terrain, &Noises), face: u8, level: u8, x0: i32, y0: i32, side: usize, dense: bool, rough: bool, with_rills: bool) -> GroundJob {
        let mut clock = std::time::Instant::now();
        let (rills, hint) = self.waters(st, plan, w, face, level, x0, y0, side, with_rills);
        step(0, &mut clock);
        let mut list: Vec<(u64, Ptr)> = rills.iter().map(|k| (RillTable::key(k.0, k.1), st.rills[k])).collect();
        list.sort_unstable();
        let mut own = self.terrain.clone();
        let table = RillTable { list: plan.job(&list[..]) as *const _, len: list.len() };
        own[std::mem::offset_of!(Terrain, table)..][..size_of::<RillTable>()].copy_from_slice(bytes_of(&table));
        let terrain = plan.job(&own[..]);
        let frame = CoarseGrid::frame(w.0.mesh.avg_edge_rad, level, x0, y0, side);
        let count = frame.3 * frame.3;
        let grid = ManuallyDrop::new(CoarseGrid { stride: frame.0, x0: frame.1, y0: frame.2, res: frame.3, flags: CoarseFlags { rills: frame.4.rills && with_rills, ..frame.4 }, nodes: there(plan.bench.nodes, count), near: there(plan.bench.near, count) });
        let grid = plan.job(&*grid);
        let half = side / 2 + 2;
        let job = GroundJob {
            world: self.world as *const _, terrain: terrain as *const _, noises: self.noises as *const _, grid: grid as *const _,
            sparse: plan.bench.sparse as *mut _, dense: plan.bench.dense as *mut _, face: face.into(), level: level.into(),
            sx: x0.div_euclid(2), sy: y0.div_euclid(2), half: half as i32, x0, y0, side: side as i32, rough: rough.into(), hint,
        };
        let at = plan.job(&job);
        plan.run(K::nodes, at, count);
        if dense {
            plan.run(K::ground, at, half * half);
            plan.run(K::dense, at, side * side);
        }
        job
    }

    /// Plans the erosion of a field, unless the card has it. Returns the address of the field.
    fn field(&self, st: &mut State, plan: &mut Plan, w: (&WorldSnapshot, &Terrain, &Noises), key: Key) -> Ptr {
        if let Some(kept) = st.fields.get_mut(&key) {
            kept.used = plan.tick;
            if kept.maker.1 != plan.tick && st.busy.contains(&kept.maker.1) && !plan.after.contains(&kept.maker.0.done) {
                plan.after.push(kept.maker.0.done);
            }
            return kept.field;
        }
        let up = key.up();
        let parent = up.map_or(0, |up| self.field(st, plan, w, up));
        let (pad, side, steps) = card::frame(key.level);
        let span = TILE_TEX_RES as i32 - 1;
        let (x0, y0) = (key.x * span - pad as i32, key.y * span - pad as i32);
        self.ground(st, plan, w, key.face, key.level, x0, y0, side, true, true, true);
        let size = card::FIELD * card::FIELD;
        if st.fields.len() >= card::KEPT {
            let mut ages: Vec<(u64, Key)> = st.fields.iter().map(|(k, f)| (f.used, *k)).collect();
            ages.sort_unstable_by_key(|a| a.0);
            for (used, k) in ages.iter().take(card::KEPT / 8) {
                if let Some(old) = st.fields.remove(k) {
                    st.spare.push((*used, old.field));
                }
            }
        }
        // No tile still reads the room taken again.
        let oldest = st.busy.iter().copied().min().unwrap_or(u64::MAX);
        let free = st.spare.iter().position(|s| s.0 < oldest);
        const HEAD: usize = 256;
        let room = HEAD + 3 * size * 4;
        let field = free.map(|k| st.spare.swap_remove(k).1).unwrap_or_else(|| {
            const MANY: usize = 16;
            let block = self.card.room(MANY * room);
            st.blocks.push(block);
            for k in 0..MANY {
                let at = block + (k * room) as u64;
                let [relief, flow, base] = [0, 1, 2].map(|k| at + (HEAD + k * size * 4) as u64);
                self.card.put(at, bytes_of(&*ManuallyDrop::new(Field::from_parts(there(relief, size), there(flow, size), there(base, size)))));
                st.spare.push((0, at));
            }
            st.spare.pop().unwrap().1
        });
        let kept = Kept { used: plan.tick, maker: (plan.bench, plan.tick), relief: field + HEAD as u64, flow: field + (HEAD + size * 4) as u64, base: field + (HEAD + 2 * size * 4) as u64, field };
        let m = plan.bench.maps;
        let slope = Slope {
            base: plan.bench.dense as *const _, parent: parent as *const _, up: up.unwrap_or(key),
            height: m[0] as *mut _, next_height: m[1] as *mut _, flow: m[2] as *mut _, next_flow: m[3] as *mut _,
            spread: m[4] as *mut _, drop: m[5] as *mut _, erodible: m[6] as *mut _, talus: m[7] as *mut _,
            relief_out: kept.relief as *mut _, flow_out: kept.flow as *mut _, base_out: kept.base as *mut _,
            x0, y0, side: side as i32, level: key.level.into(), pixel_m: card::pixel_m(key.level, self.radius_m), trim: (pad - (card::FIELD - TILE_TEX_RES) / 2) as i32,
        };
        // [heights swapped][flows swapped]
        let mut ways = [[0; 2]; 2];
        for (h, ways) in ways.iter_mut().enumerate() {
            for (q, way) in ways.iter_mut().enumerate() {
                let mut s = slope;
                if h == 1 { std::mem::swap(&mut s.height, &mut s.next_height); }
                if q == 1 { std::mem::swap(&mut s.flow, &mut s.next_flow); }
                *way = plan.job(&s);
            }
        }

        let all = side * side;
        plan.run(K::start, ways[0][0], all);
        let mut turn = 0;
        for step in 0..steps {
            if step % card::ROCKS_EVERY == 0 {
                plan.run(K::beds, ways[turn][turn], all);
            }
            plan.run(K::slopes, ways[turn][turn], all);
            plan.run(K::water, ways[turn][turn], all);
            turn ^= 1;
        }
        let last = turn;
        for _ in 0..card::FALLS {
            plan.run(K::falls, ways[turn][last], all);
            turn ^= 1;
        }
        plan.run(K::trim, ways[turn][last], size);
        let at = kept.field;
        st.fields.insert(key, kept);
        plan.fresh.push(key);
        at
    }

    fn reading(&self, st: &mut State, plan: &mut Plan, w: (&WorldSnapshot, &Terrain, &Noises), face: u8, level: u8, x0: i32, y0: i32, side: usize) -> Reading {
        let fields: Vec<(Key, *const Field)> = card::wanted(face, level, x0, y0, side).into_iter().map(|k| (k, self.field(st, plan, w, k) as *const Field)).collect();
        let at = plan.job(&fields[..]);
        Reading { fields: at as *const _, count: fields.len() as i32, face: face.into(), level: level.into(), x0, y0, side: side as i32 }
    }

    /// As `render_lod_tile_binary`. `None` if the card cannot.
    #[allow(clippy::too_many_arguments)]
    pub fn tile(&self, world: &WorldSnapshot, terrain: &Terrain, face: u8, level: u8, tx: u32, ty: u32, layer: RenderLayer) -> Option<Vec<u8>> {
        let (face, level) = (face.min(5), level.min(17));
        let (tx, ty) = (tx.min((1 << level) - 1), ty.min((1 << level) - 1));
        let noises = Noises::new(world);
        let taken = self.card.take();
        let (mut more, mut cells) = (Vec::new(), Vec::new());
        // What the card lacked is given to it.
        for _ in 0..4 {
            let (out, missing, fresh) = self.attempt(&taken.bench, (&mut more, &mut cells), (world, terrain, &noises), face, level, tx, ty, layer);
            if missing.is_empty() {
                return Some(out);
            }
            // Neither these fields nor those that inherit from them are right.
            let mut guard = self.relief.state.lock().unwrap_or_else(|e| e.into_inner());
            let st = &mut *guard;
            let wrong = |k: &Key| std::iter::successors(Some(*k), |k| k.up()).any(|k| fresh.contains(&k));
            let gone: Vec<Key> = st.fields.keys().copied().filter(wrong).collect();
            for k in gone {
                if let Some(old) = st.fields.remove(&k) {
                    st.spare.push((st.tick, old.field));
                }
            }
            for key in missing {
                match key >> 62 {
                    0 => more.push(((key >> 16) as u32, key as u16)),
                    2 | 3 => cells.push((key & 0xFFFF_FFFF) as usize),
                    _ => return None,
                }
            }
            (more.sort_unstable(), more.dedup(), cells.sort_unstable(), cells.dedup());
        }
        None
    }

    /// Bytes of a tile, and what the card lacked to work them out.
    #[allow(clippy::too_many_arguments)]
    fn attempt(&self, bench: &Bench, lacked: (&mut Vec<(u32, u16)>, &mut Vec<usize>), w: (&WorldSnapshot, &Terrain, &Noises), face: u8, level: u8, tx: u32, ty: u32, layer: RenderLayer) -> (Vec<u8>, Vec<u64>, Vec<Key>) {
        let mut clock = std::time::Instant::now();
        let mut guard = self.relief.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        (st.more.clone_from(lacked.0), st.cells.clone_from(lacked.1));
        self.tidy(st, w.0);
        st.tick += 1;
        let tick = st.tick;
        st.busy.push(tick);
        let _over = Over { world: self, tick };
        let mut plan = Plan { bench: *bench, at: bench.jobs, tick, ..Plan::default() };
        let p = &mut plan;
        let span = TILE_TEX_RES as i32 - 1;
        let (px0, py0) = (tx as i32 * span - 1, ty as i32 * span - 1);
        let pixel_m = 2.0 / (1u32 << level) as f32 / (TILE_TEX_RES - 1) as f32 * 0.7854 * self.radius_m;
        let physical = matches!(layer, RenderLayer::Physical);

        let reading = self.reading(st, p, w, face, level, px0, py0, PAD);
        let heights: Vec<(Key, *const Field)> = light::wanted(face, level, tx, ty, self.radius_m).filter(|_| physical).map(|k| (k, self.field(st, p, w, k) as *const Field)).collect();
        let mut windows = light::Window::of_tile(level, tx, ty);
        for (n, v) in windows.iter_mut().enumerate().filter(|(_, v)| physical && v.side > 0) {
            let (up, side) = (v.level as u8, v.side as usize);
            let reading = self.reading(st, p, w, face, up, v.x0 - 1, v.y0 - 1, side + 2);
            let ground = self.ground(st, p, w, face, up, v.x0, v.y0, side, false, false, false);
            let own = bench.outlooks + (n * light::WINDOW_MOST * light::WINDOW_MOST * 4) as u64;
            v.heights = own as *const _;
            let at = p.job(&OutlookJob { ground, reading, heights: own as *mut _ });
            p.run(K::outlook, at, side * side);
        }
        let heights = Heights { windows, fields: p.job(&heights[..]) as *const _, count: heights.len() as i32 };
        let mut window = Window::of_tile(level, FIRST_LEVEL, px0, py0, pixel_m).filter(|_| physical && pixel_m < RELIEF_SEEN_M);
        let land_reading = window.as_ref().map(|n| self.reading(st, p, w, face, n.level, n.x0, n.y0, n.side));
        // The ground of that window was worked out for the erosion of its field.
        let land_base = window.as_ref().map_or(0, |n| st.fields[&card::wanted(face, n.level, n.x0, n.y0, n.side)[0]].base);
        let has_land = window.is_some();
        let window = window.take().unwrap_or(Window { level: 0, x0: 0, y0: 0, side: 0 });

        // The bytes of a tile, in the order of `render_lod_tile_binary`
        let (mesh, cells) = (TILE_MESH_RES * TILE_MESH_RES * 4, TILE_TEX_RES * TILE_TEX_RES);
        let mut parts = Parts { ground: mesh, corners: mesh + 3 * cells, ..Parts::default() };
        parts.end = parts.corners + 16;
        let mut part = |size: usize, there: bool| if there { parts.end += size; parts.end - size } else { 0 };
        let rocks = part(ROCK_TEX_RES * ROCK_TEX_RES * 4, physical);
        let kinds = part(cells, physical);
        let light = part(light::BYTES * cells, physical);
        let space = part(3 * cells, physical && level <= satellite::LAST_LEVEL);
        let shore = part(SHORE_BYTES * cells, physical);
        let tops = part(mesh, true);
        let parts = Parts { rocks, kinds, light, space, shore, tops, ..parts };

        let b = &bench;
        let lays = b.lays;
        let (nodes, spots, plants_side) = (b.plants, b.spots, PAD.div_ceil(flora::STRIDE) + 1);
        let room = (b.eroded, b.samples, b.above, b.land, b.rocks, b.items, b.out);
        let ground = self.ground(st, p, w, face, level, px0, py0, PAD, false, false, true);
        let land = has_land.then(|| Land::empty(&window, level, there(lays, window.side * window.side)));
        let mut cover = CoverGrid::bare(there(nodes, plants_side * plants_side), PAD, (px0, py0), land, pixel_m);
        cover.set_spots(there(spots, PAD * PAD));
        let own = p.next() + std::mem::offset_of!(TileJob, cover) as u64;
        let patches = flora::patches(level, pixel_m);
        let land_pixel_m = if has_land { pixel_m * (1u32 << (level - window.level)) as f32 } else { 1.0 };
        let window_cells = window.side * window.side;
        // SAFETY: these references are only followed on the card, where they lead to what they say.
        let canvas = unsafe {
            Canvas {
                world: &*(self.world as *const WorldSnapshot), noises: &*(self.noises as *const Noises),
                samples: std::slice::from_raw_parts(room.1 as *const SampledPoint, PAD * PAD),
                cover: physical.then(|| &*(own as *const CoverGrid)), layer, face, level, tx, ty,
            }
        };
        let job = ManuallyDrop::new(TileJob {
            ground, reading, heights, eroded: room.0 as *mut _, samples: room.1 as *mut _, above: room.2 as *mut _, pixel_m, radius_m: self.radius_m,
            window, land_reading: land_reading.unwrap_or(reading), land_base: land_base as *const _, land_heights: room.3 as *mut _, lays: lays as *mut _, land_pixel_m,
            nodes: nodes as *mut _, spots: spots as *mut _, cover, canvas, rocks: room.4 as *mut _, items: room.5 as *mut _, patches, out: room.6 as *mut _, parts,
        });
        let at = p.job(&*job);
        if has_land {
            p.run(K::land, at, window_cells);
            p.run(K::lays, at, window_cells);
        }
        p.run(K::relief, at, PAD * PAD);
        p.run(K::samples, at, PAD * PAD);
        p.run(K::cliffs, at, PAD * PAD);
        if physical {
            p.run(K::plants, at, plants_side * plants_side);
            p.run(K::spots, at, PAD * PAD);
        }
        p.run(K::paint, at, cells);
        if physical {
            p.run(K::light, at, cells);
        }
        p.run(K::mesh, at, mesh / 4 + 4 + if physical { ROCK_TEX_RES * ROCK_TEX_RES } else { 0 });
        let count = patches.iter().map(|(_, n)| (n * n) as usize).sum::<usize>();
        let grown = physical && flora::SCATTER_LEVELS.contains(&level);
        if grown {
            p.run(K::grow, at, count);
        }
        step(1, &mut clock);
        self.launch(&mut plan);
        step(3, &mut clock);
        // Others may plan theirs meanwhile.
        drop(guard);
        self.card.wait(bench);
        step(4, &mut clock);
        let mut out = vec![0u8; parts.end];
        self.card.get(room.6, &mut out);
        if grown {
            let mut items: Vec<Option<Item>> = vec![None; count];
            self.card.get(room.5, &mut items);
            out.extend(flora::pack(items.into_iter().flatten().collect()));
        }
        let (count_at, keys_at) = (self.card.global("wf_miss") + 4 * bench.number as u64, self.card.global("wf_keys") + 2048 * bench.number as u64);
        let mut miss = [0u32];
        self.card.get(count_at, &mut miss);
        let mut missing = vec![0u64; miss[0].min(256) as usize];
        if miss[0] != 0 {
            self.card.get(keys_at, &mut missing);
            self.card.put(count_at, &[0; 4]);
            (missing.sort_unstable(), missing.dedup());
        }
        step(5, &mut clock);
        (out, missing, plan.fresh)
    }
}

/// Fields of the card, for the few things that the processor still works out.
pub fn lend(terrain: &Terrain, world: &Arc<CardWorld>) {
    let world = Arc::downgrade(world);
    let _ = terrain.lender.set(Box::new(move |key| {
        let world = world.upgrade()?;
        // Never waits for long: whoever holds the lock may itself wait for the thread that asks.
        let st = (0..40).find_map(|_| world.relief.state.try_lock().ok().or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(1));
            None
        }))?;
        let kept = st.fields.get(&key)?;
        let size = card::FIELD * card::FIELD;
        let [mut relief, mut flow, mut base] = [(); 3].map(|_| vec![0.0f32; size]);
        world.card.get(kept.relief, &mut relief);
        world.card.get(kept.flow, &mut flow);
        world.card.get(kept.base, &mut base);
        Some(Field::from_parts(relief, flow, base))
    }));
}

static STEPS: Mutex<[f64; 6]> = Mutex::new([0.0; 6]);
fn step(k: usize, t: &mut std::time::Instant) {
    STEPS.lock().unwrap()[k] += t.elapsed().as_secs_f64() * 1e3;
    *t = std::time::Instant::now();
}
/// Time spent on each step since the last call (ms): waters, plan, sending, launches, waiting, fetching.
pub fn take_steps() -> [f64; 6] {
    std::mem::take(&mut *STEPS.lock().unwrap())
}

/// Time spent by each kernel, if asked for.
pub static PROFILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static SPENT: Mutex<[(f64, u32); NAMES.len()]> = Mutex::new([(0.0, 0); NAMES.len()]);

impl Drop for CardWorld {
    fn drop(&mut self) {
        self.blocks.iter().for_each(|&p| self.card.free(p));
    }
}

impl Drop for Relief {
    fn drop(&mut self) {
        let st = self.state.get_mut().unwrap_or_else(|e| e.into_inner());
        st.blocks.iter().chain(&st.rill_blocks).for_each(|&p| self.card.free(p));
    }
}
