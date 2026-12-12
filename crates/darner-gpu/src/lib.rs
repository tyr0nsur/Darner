//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

mod submitzones;
mod barcap;
/// Darner's small-card guard and its Series S profile for 8 GB cards (CARRY.md row 2).
pub mod smallcard;
/// Darner's RAM trim (`DARNER_RAM_TRIM`): untouched memory handed back to Windows.
mod ramtrim;
/// Darner's skip of big copy-backs (`DARNER_WC_NO_BACK`).
mod wcnoback;
/// Darner's texture no-wait (`DARNER_TEXTURE_NO_WAIT`): reads of title memory do not wait for a remap.
mod nowait;
/// The title's write-combined heap as card memory the CPU maps (`DARNER_REBAR_POOLS=1`; ReBAR
/// stage 3, off by default).
pub mod rebar_pool;
pub mod framewaits;
#[cfg(feature = "aftermath")]
mod aftermath;
mod allocators;
mod askwhy;
mod texheap;
mod barriers;
mod byteviews;
mod pix;
mod made;
mod heaps;
mod sparse;
pub mod cardmem;
mod hostmem;
mod poolheap;
mod ownedslab;
pub mod heapfeed;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
pub mod dlss;
pub mod dlssfg;
/// The folders `darner get-dlss` and `darner get-fsr` fill, and their checks.
pub mod fetched;
/// The programs of the title's depth of field, listed; nothing acts on them yet.
pub mod dof;
pub mod mfg;
pub mod slfg;
pub mod ffx;
pub mod fsr;
mod fsrfg;
mod mvfg;
pub mod capture;
pub mod console;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
/// The diagnostics build's counting allocator, for the binary to wrap its
/// own in.
#[cfg(feature = "diagnostics")]
pub use copystat::Counting;
pub mod descriptor;
pub mod device;
mod draw;
mod perf_flags;
pub use perf_flags::opt_fence_wait;
pub mod dxgi;
pub mod fence;
pub mod frame;
mod finals;
pub mod cardzones;
mod fillclose;
mod formatviews;
mod halves;
pub mod hdr;
pub(crate) mod hudless;
mod host;
pub mod nvapi;
mod indirect;
pub mod list;
#[cfg(feature = "diagnostics")]
mod loopreport;
pub mod object;
pub mod overlay;
mod output_mode;
pub mod pipeline;
mod primitive;
pub mod query;
pub mod queue;
mod queues;
mod record_stats;
pub mod reflex;
pub mod regions;
mod residency;
// The driver compile memory guard (Darner's): `memguard` the floors, `compilemem` the gate.
mod memguard;
mod compilemem;
pub mod resource;
pub mod root;
pub mod rootsize;
mod rt;
// F1 > Lighting and Picture > Ray tracing (Darner's): the stand-ins for traced light and the
// mode without ray tracing.
mod ambient;
mod mirror;
mod lighting_passes;
mod program_text;
mod rt_mode;
/// F1 > Picture > GPU (`DARNER_ADAPTER`, Darner's).
pub mod adapter;
/// F1 > Picture > Texture LOD bias (`DARNER_MIP_BIAS`, Darner's).
pub mod mip_bias;
mod sampler;
pub mod shader_cache;
pub mod shader_replace;
pub mod sharpen;
mod memory;
mod shadow;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
mod tdr;
mod texture;
mod titleviews;
mod upscale_fallback;
pub mod planes;
mod stall;
pub mod streamed;
pub mod tablefill;
mod vmcalls;
mod watch;
pub mod wcheap;
pub mod wcdemand;
#[cfg(feature = "diagnostics")]
mod writers;
// Darner's display and frame generation rows (F1 > Frame generation, Display and info).
pub mod moviegate;
pub mod pauseidle;
mod refreshpace;
pub mod start_notice;
mod world;
pub use world::world_since;
// The bench kit's harness. The remote block (`DARNER_REMOTE`; opened only in a build with the
// `bench-remote` feature): pads, tags, pins, screenshot requests and code patches an outside
// tool sets. The in-game route (`DARNER_BENCH_ROUTE`): stepped by the remote block; off unless
// its switch is set. The per-frame record (`DARNER_BENCH_CSV`): in every build, nothing runs
// without its switch.
pub mod remote;
mod route;
mod bench;
pub use bench::flush_frame_csv_on_exit;
mod screenshot;
/// Asks for the next presented frame to be saved as a PNG (the title's screenshot call).
pub use screenshot::request as request_screenshot;

/// The build's name (the F1 menu's foot and the F3 panel name it).
pub use host::build_name;
pub use host::{
    WindowMessageHandler, alt_enter, dispatch_presenter_message, on_alt_enter, on_every_report,
    on_failure, on_frame_thread, on_presenter_message, on_report, set_borderless,
};
pub use output_mode::{set_default_present_cap, set_present_size};
pub use hostmem::title_wc_heap;
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`darner-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        darner_tracy::zone!("title memory: unmap a view")
    } else {
        darner_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => darner_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};

pub mod hud_layout;
