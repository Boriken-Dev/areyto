//! The one module that holds `unsafe`: a unit's layout, the table that gives it back, and the view of a batch of
//! units as the bytes a slot carries.
//!
//! Every type that crosses is `repr(C)`, holds only integers and raw pointers, and so is valid for any bit pattern:
//! viewing a slice of units as bytes, and bytes a peer wrote as units, never makes an invalid value. What can go
//! wrong is following a pointer: an owner's table, or a part's memory. Those are followed only for a unit made here
//! (by a constructor that took the memory or the table from safe code that owns it) or one that crossed a slot of
//! the `cibucan_run` kind, whose producer promises what the kind's documentation says.

use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// The most parts a unit has: four planes, the most any planar layout in common use carries (three of colour and one
/// of transparency). A layout with more planes splits across units, or keeps several in one part.
pub const MAX_PARTS: usize = 4;

/// One run of bytes of a unit: a plane, a block of samples, a range of a file, a device's surface.
///
/// For memory, `ptr` is the first byte, `len` the bytes in use, `capacity` the bytes that may be written and
/// `stride` the bytes from one row to the next (0 when it has no rows). For a range of a file, `ptr` is the
/// system's handle for the open file and `offset` where the range begins. For a surface, `ptr` is the device's own
/// object and `offset` its index among the device's surfaces where it has one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// The memory, the file's handle, or the surface's object.
    pub ptr: *mut u8,
    /// Where a file range begins; a surface's index. 0 for memory.
    pub offset: u64,
    /// The bytes in use.
    pub len: u64,
    /// The bytes that may be written.
    pub capacity: u64,
    /// The bytes from one row to the next; 0 when there are no rows.
    pub stride: u64,
}

impl Part {
    /// No part.
    pub const EMPTY: Part = Part {
        ptr: ptr::null_mut(),
        offset: 0,
        len: 0,
        capacity: 0,
        stride: 0,
    };
}

/// What holds a unit's buffers, and how it gives them back. `release` is called exactly once for every unit, from
/// whichever thread holds it last; `ready` answers whether a surface may be read now, and never sleeps; `share`
/// makes another unit on the same buffers; `present` shows it and gives it back in one call.
#[repr(C)]
#[derive(Debug)]
pub struct OwnerTable {
    /// `size_of::<OwnerTable>()` as the owner was built: a later field is read only when it is inside.
    pub size: u32,
    /// Zero.
    pub reserved: u32,
    /// Gives the unit's buffers back. Required.
    pub release: unsafe extern "C" fn(ctx: *mut c_void, unit: *mut RawUnit),
    /// 1: ready; 0: not yet; negative: it never will be (the device failed). Null: always ready.
    pub ready: Option<unsafe extern "C" fn(ctx: *mut c_void, unit: *const RawUnit) -> i32>,
    /// Writes into `out` another unit on the same buffers as `unit`, read-only, given back by itself: the buffers
    /// are freed with the last of them. 0 when it did; negative when it cannot (`out` is then left empty). Null:
    /// this owner's units are never shared. Whoever calls it clears [`WRITABLE`](crate::unit::flags::WRITABLE)
    /// on `unit` as well.
    pub share: Option<
        unsafe extern "C" fn(ctx: *mut c_void, unit: *const RawUnit, out: *mut RawUnit) -> i32,
    >,
    /// Shows the unit where its surface kind shows units (the target its run was opened with) and gives it back:
    /// 0 when it did, and `release` is then never called for it; negative when it cannot, and the unit is still
    /// held. Null: this owner's units are not shown, only read. From any thread, like `release`.
    pub present: Option<unsafe extern "C" fn(ctx: *mut c_void, unit: *mut RawUnit) -> i32>,
}

/// One unit as it crosses: fixed size, no name, no map, no text. Valid for any bit pattern; a slot whose `owner` is
/// null is empty.
///
/// 256 bytes, four lines of a 64-byte cache: the parts in the first two and a half, then where it sits, then who
/// gives it back.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawUnit {
    /// Up to [`MAX_PARTS`]; `part_count` of them are used.
    pub parts: [Part; MAX_PARTS],
    /// Where it begins on the flow's axis, in the axis's unit: where it is shown, cut and placed.
    pub start: i64,
    /// How long it is on the axis; 0 when the flow has no axis.
    pub length: u64,
    /// The position on the axis it is to be handled by, for units that travel in another order than they are
    /// placed (a unit that later ones are made from comes before them: placed at `start`, handled at `order`).
    /// Equal to `start` otherwise: a producer whose units travel in the order they are placed writes `start` here
    /// too. Where a unit sits, is cut and is placed, `start` wins; the order units are handed on in, `order` wins.
    pub order: i64,
    /// [`flags`](crate::unit::flags).
    pub flags: u32,
    /// How many of `parts` are used.
    pub part_count: u8,
    /// What its parts are: [`buffer`](crate::unit::buffer).
    pub buffer: u8,
    /// Zero.
    pub reserved: u16,
    /// Which surface kind, by its place in the flow's description (1 the first); 0 for memory and files.
    pub surface: u32,
    /// Which fence kind `fence` is, by its place in the flow's description (1 the first); 0: none.
    pub fence_kind: u32,
    /// A fence the device signals when the surface is written, of `fence_kind`.
    pub fence: u64,
    /// What changes with every unit and is no buffer (the changed rectangles of a screen, the levels measured over
    /// one unit): `detail_len` bytes laid out as the flow's description names it (a fixed `repr(C)` layout its
    /// form's owner declares), held by the same owner as the parts. Null when there is none. The core never reads
    /// it.
    pub detail: *const u8,
    /// The bytes at `detail`.
    pub detail_len: u64,
    /// Who gives it back: null for an empty slot.
    pub owner: *const OwnerTable,
    /// The owner's own pointer, handed to its table.
    pub ctx: *mut c_void,
    /// The owner's own number: which of its buffers this is.
    pub token: u64,
    /// Zero: room for one more field without changing the size.
    pub reserved2: u64,
}

const _: () = assert!(size_of::<Part>() == 40);
const _: () = assert!(size_of::<RawUnit>() == 256);
const _: () = assert!(core::mem::offset_of!(RawUnit, start) == 160);
const _: () = assert!(core::mem::offset_of!(RawUnit, order) == 176);
const _: () = assert!(core::mem::offset_of!(RawUnit, flags) == 184);
const _: () = assert!(core::mem::offset_of!(RawUnit, surface) == 192);
const _: () = assert!(core::mem::offset_of!(RawUnit, detail) == 208);
const _: () = assert!(core::mem::offset_of!(RawUnit, detail_len) == 216);
const _: () = assert!(core::mem::offset_of!(RawUnit, owner) == 224);
const _: () = assert!(core::mem::offset_of!(RawUnit, token) == 240);
const _: () = assert!(align_of::<RawUnit>() == 8);
const _: () = assert!(size_of::<OwnerTable>() == 40);
const _: () = assert!(core::mem::offset_of!(OwnerTable, share) == 24);
const _: () = assert!(core::mem::offset_of!(OwnerTable, present) == 32);

impl RawUnit {
    /// An empty slot.
    pub const EMPTY: RawUnit = RawUnit {
        parts: [Part::EMPTY; MAX_PARTS],
        start: 0,
        length: 0,
        order: 0,
        flags: 0,
        part_count: 0,
        buffer: 0,
        reserved: 0,
        surface: 0,
        fence_kind: 0,
        fence: 0,
        detail: ptr::null(),
        detail_len: 0,
        owner: ptr::null(),
        ctx: ptr::null_mut(),
        token: 0,
        reserved2: 0,
    };

    /// Whether the slot holds a unit.
    pub fn is_filled(&self) -> bool {
        !self.owner.is_null()
    }
}

// SAFETY: a unit's pointers are handed with it: an owner's table is `Sync` by its contract (it may be called from
// any thread), and the memory a unit names belongs to whoever holds the unit.
unsafe impl Send for RawUnit {}
// SAFETY: as above; through `&RawUnit` nothing is written.
unsafe impl Sync for RawUnit {}

/// What a Rust owner does: gives back a unit's buffers, and says whether a surface is ready.
pub trait Owner: Send + Sync + 'static {
    /// Gives back the buffers of `unit`, which is the owner's own (its `token` and parts are what it made).
    fn release(&self, unit: &RawUnit);

    /// Whether `unit`'s surface may be read now: 1 ready, 0 not yet, negative never. Never sleeps.
    fn ready(&self, unit: &RawUnit) -> i32 {
        let _ = unit;
        1
    }

    /// Another unit on the same buffers as `unit`, given back by itself through [`release`](Owner::release):
    /// its parts, detail and token as this owner will know them again (`owner` and `ctx` are set by the caller).
    /// `None`: this owner cannot share, which is the default.
    fn share(&self, unit: &RawUnit) -> Option<RawUnit> {
        let _ = unit;
        None
    }

    /// Shows `unit` and gives its buffers back, as [`release`](Owner::release) would, which is then not called:
    /// `true` when it did. `false`, the default, leaves the unit held.
    fn present(&self, unit: &RawUnit) -> bool {
        let _ = unit;
        false
    }
}

struct Tables<O>(PhantomData<O>);

impl<O: Owner> Tables<O> {
    const TABLE: OwnerTable = OwnerTable {
        size: size_of::<OwnerTable>() as u32,
        reserved: 0,
        release: release_shim::<O>,
        ready: Some(ready_shim::<O>),
        share: Some(share_shim::<O>),
        present: Some(present_shim::<O>),
    };
}

/// # Safety
///
/// As [`release_shim`]: on 0 the count taken for this unit is given back here, and `release` is never called for it.
unsafe extern "C" fn present_shim<O: Owner>(ctx: *mut c_void, unit: *mut RawUnit) -> i32 {
    // SAFETY: the unit holds a count on the owner until it is released or shown, so the pointer is live.
    let owner = unsafe { &*ctx.cast_const().cast::<O>() };
    // SAFETY: `unit` is valid for reading by this function's contract.
    let raw = unsafe { &*unit };
    let shown = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| owner.present(raw)))
        .unwrap_or(false);
    if !shown {
        return -1;
    }
    // SAFETY: shown, the unit is given back: the count taken for it in `owned_by` or `share_shim` goes, once.
    drop(unsafe { Arc::from_raw(ctx.cast_const().cast::<O>()) });
    0
}

/// # Safety
///
/// As [`ready_shim`]; `out` is valid for writing one record.
unsafe extern "C" fn share_shim<O: Owner>(
    ctx: *mut c_void,
    unit: *const RawUnit,
    out: *mut RawUnit,
) -> i32 {
    // SAFETY: the unit holds a count on the owner until it is released, so the pointer is live.
    let owner = unsafe { &*ctx.cast_const().cast::<O>() };
    // SAFETY: `unit` is valid for reading by this function's contract.
    let raw = unsafe { &*unit };
    let shared = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| owner.share(raw)))
        .ok()
        .flatten();
    let made = match shared {
        Some(mut made) => {
            made.owner = &Tables::<O>::TABLE;
            // SAFETY: `ctx` came from `Arc::into_raw` for the unit shared, which is still held: the count is live.
            unsafe { Arc::increment_strong_count(ctx.cast_const().cast::<O>()) };
            made.ctx = ctx;
            made.flags &= !crate::unit::flags::WRITABLE;
            made.part_count = made.part_count.min(MAX_PARTS as u8);
            made
        }
        None => RawUnit::EMPTY,
    };
    let answer = if made.is_filled() { 0 } else { -1 };
    // SAFETY: `out` is valid for writing one record by this function's contract.
    unsafe { out.write(made) };
    answer
}

/// # Safety
///
/// `ctx` is an `Arc<O>` turned into a pointer by [`Unit::owned_by`], counted once for this unit; `unit` is valid.
unsafe extern "C" fn release_shim<O: Owner>(ctx: *mut c_void, unit: *mut RawUnit) {
    // SAFETY: by this function's contract the count taken for this unit is given back here, once.
    let owner = unsafe { Arc::from_raw(ctx.cast_const().cast::<O>()) };
    // SAFETY: `unit` is valid for reading by this function's contract.
    let raw = unsafe { &*unit };
    // A panic must not unwind into a caller of another language.
    let _ = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| owner.release(raw)));
}

/// # Safety
///
/// As [`release_shim`], without giving the count back.
unsafe extern "C" fn ready_shim<O: Owner>(ctx: *mut c_void, unit: *const RawUnit) -> i32 {
    // SAFETY: the unit holds a count on the owner until it is released, so the pointer is live.
    let owner = unsafe { &*ctx.cast_const().cast::<O>() };
    // SAFETY: `unit` is valid for reading by this function's contract.
    let raw = unsafe { &*unit };
    std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| owner.ready(raw))).unwrap_or(-1)
}

/// One unit, held: move-only, given back exactly once when dropped, from whichever thread drops it.
pub struct Unit {
    raw: RawUnit,
}

impl core::fmt::Debug for Unit {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Unit")
            .field("start", &self.raw.start)
            .field("length", &self.raw.length)
            .field("flags", &self.raw.flags)
            .field("parts", &self.raw.part_count)
            .field("buffer", &self.raw.buffer)
            .finish_non_exhaustive()
    }
}

impl Unit {
    /// A unit of `raw`'s parts and place, given back to `owner` when dropped. `raw.owner` and `raw.ctx` are set
    /// here; whatever they held is ignored.
    ///
    /// # Safety
    ///
    /// Each used part of `raw` is what [`buffer`](crate::unit::buffer) says it is, and for memory, `ptr` is valid
    /// for reading `len` and writing `capacity` bytes (writing only when [`flags::WRITABLE`](crate::unit::flags)
    /// is set) until `owner` is asked to release it, with nothing else writing it meanwhile. The same holds of
    /// `detail` for `detail_len` bytes when it is not null.
    pub unsafe fn owned_by<O: Owner>(owner: &Arc<O>, mut raw: RawUnit) -> Unit {
        raw.owner = &Tables::<O>::TABLE;
        raw.ctx = Arc::into_raw(Arc::clone(owner)).cast_mut().cast::<c_void>();
        raw.part_count = raw.part_count.min(MAX_PARTS as u8);
        Unit { raw }
    }

    /// The unit a filled slot holds.
    ///
    /// # Safety
    ///
    /// `raw.owner` is a live [`OwnerTable`] whose `release` gives `raw` back, and `raw`'s parts are as
    /// [`owned_by`](Unit::owned_by) requires; nothing else will release it.
    pub unsafe fn from_raw(raw: RawUnit) -> Option<Unit> {
        // Not `then_some`: its argument is made first, and an empty record made a `Unit` would be released on drop.
        if raw.is_filled() {
            Some(Unit { raw })
        } else {
            None
        }
    }

    /// The unit as it crosses, no longer given back by this value: whoever holds the record releases it.
    pub fn into_raw(self) -> RawUnit {
        let raw = self.raw;
        core::mem::forget(self);
        raw
    }

    /// The record.
    pub fn raw(&self) -> &RawUnit {
        &self.raw
    }

    /// Where it begins on the axis.
    pub fn start(&self) -> i64 {
        self.raw.start
    }

    /// How long it is on the axis.
    pub fn length(&self) -> u64 {
        self.raw.length
    }

    /// Its flags.
    pub fn flags(&self) -> u32 {
        self.raw.flags
    }

    /// The position it is to be handled by: [`RawUnit::order`]. Equal to [`start`](Unit::start) unless set apart.
    pub fn order(&self) -> i64 {
        self.raw.order
    }

    /// Sets its place on the axis, and the order it is handled by to the same: call
    /// [`set_order`](Unit::set_order) after it for a unit handled in another order.
    pub fn set_place(&mut self, start: i64, length: u64) {
        self.raw.start = start;
        self.raw.length = length;
        self.raw.order = start;
    }

    /// Sets the position it is to be handled by, apart from where it is placed.
    pub fn set_order(&mut self, order: i64) {
        self.raw.order = order;
    }

    /// Its detail: the bytes laid out as the flow's description names; empty when it has none.
    pub fn detail(&self) -> &[u8] {
        if self.raw.detail.is_null() || self.raw.detail_len == 0 {
            return &[];
        }
        let Ok(len) = usize::try_from(self.raw.detail_len) else {
            return &[];
        };
        // SAFETY: a unit's detail is valid for reading `detail_len` bytes while it is held (`owned_by`'s contract).
        unsafe { core::slice::from_raw_parts(self.raw.detail, len) }
    }

    /// Its detail to be written; `None` unless the unit is writable and has one.
    pub fn detail_mut(&mut self) -> Option<&mut [u8]> {
        if self.raw.flags & crate::unit::flags::WRITABLE == 0 || self.raw.detail.is_null() {
            return None;
        }
        let len = usize::try_from(self.raw.detail_len).ok()?;
        // SAFETY: a writable unit's detail is valid for writing `detail_len` bytes while it is held, and nothing
        // else writes it (`owned_by`'s contract); `&mut self` makes this the only view.
        Some(unsafe { core::slice::from_raw_parts_mut(self.raw.detail.cast_mut(), len) })
    }

    /// Another unit on the same buffers, read-only, given back by itself: the buffers are freed with the last of
    /// the two. This one is no longer writable either. `None` when its owner cannot share.
    pub fn share(&mut self) -> Option<Unit> {
        // SAFETY: a held unit's owner table is live until it is released.
        let table = unsafe { &*self.raw.owner };
        if (table.size as usize) < core::mem::offset_of!(OwnerTable, share) + size_of::<usize>() {
            return None;
        }
        let share = table.share?;
        let mut out = RawUnit::EMPTY;
        // SAFETY: the table's contract: `share` may be called on a held unit from any thread, and `out` is ours.
        let answer = unsafe { share(self.raw.ctx, &self.raw, &mut out) };
        if answer < 0 || !out.is_filled() {
            return None;
        }
        self.raw.flags &= !crate::unit::flags::WRITABLE;
        out.flags &= !crate::unit::flags::WRITABLE;
        // SAFETY: the owner made `out` a unit of its own, to be released once, by its table's contract.
        unsafe { Unit::from_raw(out) }
    }

    /// Shows it where its surface kind shows units, and gives it back: what a receiver does with a unit that is
    /// shown rather than read (one still inside a device, shown on the target its run was opened with). Handed back
    /// in `Err` when its owner shows nothing, or could not now.
    pub fn present(self) -> Result<(), Unit> {
        // SAFETY: a held unit's owner table is live until it is released.
        let table = unsafe { &*self.raw.owner };
        if (table.size as usize) < core::mem::offset_of!(OwnerTable, present) + size_of::<usize>() {
            return Err(self);
        }
        let Some(present) = table.present else {
            return Err(self);
        };
        let mut raw = self.raw;
        // SAFETY: the table's contract: `present` may be called on a held unit from any thread; on 0 it was given
        // back, so the record is forgotten without a release.
        let answer = unsafe { present(raw.ctx, &mut raw) };
        if answer < 0 {
            return Err(self);
        }
        core::mem::forget(self);
        Ok(())
    }

    /// A copy of a unit in memory, its parts and detail in memory of its own, writable: what a tee does for an
    /// owner that cannot share. Allocates. `None` for a surface or a range of a file.
    pub fn copy(&self) -> Option<Unit> {
        if self.raw.buffer != crate::unit::buffer::MEMORY {
            return None;
        }
        let used = usize::from(self.raw.part_count);
        let mut total = self.detail().len();
        for at in 0..used {
            total += self.bytes(at)?.len();
        }
        let mut bytes = Vec::with_capacity(total);
        for at in 0..used {
            bytes.extend_from_slice(self.bytes(at)?);
        }
        bytes.extend_from_slice(self.detail());
        let mut copy = unit_of_vec(bytes);
        let base = copy.raw.parts[0].ptr;
        let mut raw = copy.raw;
        let mut offset = 0usize;
        for at in 0..used {
            let len = self.raw.parts[at].len;
            raw.parts[at] = Part {
                // In bounds: the parts were copied one after another into this block.
                ptr: base.wrapping_add(offset),
                offset: 0,
                len,
                capacity: len,
                stride: self.raw.parts[at].stride,
            };
            offset += len as usize;
        }
        raw.part_count = self.raw.part_count;
        if self.raw.detail_len > 0 {
            raw.detail = base.wrapping_add(offset).cast_const();
            raw.detail_len = self.raw.detail_len;
        }
        raw.start = self.raw.start;
        raw.length = self.raw.length;
        raw.order = self.raw.order;
        raw.flags = (self.raw.flags & !crate::unit::flags::LENT) | crate::unit::flags::WRITABLE;
        copy.raw = raw;
        Some(copy)
    }

    /// Sets the flags, keeping [`WRITABLE`](crate::unit::flags::WRITABLE) and
    /// [`LENT`](crate::unit::flags::LENT) as they were.
    pub fn set_flags(&mut self, flags: u32) {
        let kept = self.raw.flags & (crate::unit::flags::WRITABLE | crate::unit::flags::LENT);
        let given = flags & !(crate::unit::flags::WRITABLE | crate::unit::flags::LENT);
        self.raw.flags = kept | given;
    }

    /// Marks a lent unit filled: it is the lender's again, with what was written.
    pub fn mark_filled(&mut self) {
        self.raw.flags &= !crate::unit::flags::LENT;
    }

    /// The used parts.
    pub fn parts(&self) -> &[Part] {
        &self.raw.parts[..usize::from(self.raw.part_count)]
    }

    /// What its parts are.
    pub fn buffer(&self) -> u8 {
        self.raw.buffer
    }

    /// The bytes in use of memory part `at`; `None` for another kind of buffer or a part it does not have.
    pub fn bytes(&self, at: usize) -> Option<&[u8]> {
        let part = self.memory(at)?;
        if part.len == 0 {
            return Some(&[]);
        }
        let len = usize::try_from(part.len).ok()?;
        // SAFETY: a memory part is valid for reading `len` bytes while the unit is held (`owned_by`'s contract).
        Some(unsafe { core::slice::from_raw_parts(part.ptr.cast_const(), len) })
    }

    /// Memory part `at` to be written, its whole capacity; `None` unless the unit is writable memory.
    pub fn bytes_mut(&mut self, at: usize) -> Option<&mut [u8]> {
        if self.raw.flags & crate::unit::flags::WRITABLE == 0 {
            return None;
        }
        let part = *self.memory(at)?;
        if part.capacity == 0 {
            return Some(&mut []);
        }
        let capacity = usize::try_from(part.capacity).ok()?;
        // SAFETY: a writable memory part is valid for writing `capacity` bytes while the unit is held, and nothing
        // else writes it (`owned_by`'s contract); `&mut self` makes this the only view.
        Some(unsafe { core::slice::from_raw_parts_mut(part.ptr, capacity) })
    }

    /// Sets how many bytes of part `at` are in use, at most its capacity. Answers whether it could.
    pub fn set_len(&mut self, at: usize, len: u64) -> bool {
        match self.raw.parts.get_mut(at) {
            Some(part) if at < usize::from(self.raw.part_count) && len <= part.capacity => {
                part.len = len;
                true
            }
            _ => false,
        }
    }

    /// Sets the row stride of part `at`.
    pub fn set_stride(&mut self, at: usize, stride: u64) {
        if at < usize::from(self.raw.part_count) {
            self.raw.parts[at].stride = stride;
        }
    }

    fn memory(&self, at: usize) -> Option<&Part> {
        if self.raw.buffer != crate::unit::buffer::MEMORY || at >= usize::from(self.raw.part_count)
        {
            return None;
        }
        let part = &self.raw.parts[at];
        (!part.ptr.is_null() || part.capacity == 0).then_some(part)
    }

    /// Whether its surface may be read now: 1 ready, 0 not yet, negative never. Memory and files are always ready.
    /// Never sleeps.
    pub fn ready(&self) -> i32 {
        // SAFETY: a held unit's owner table is live until it is released.
        let table = unsafe { &*self.raw.owner };
        if (table.size as usize) < core::mem::offset_of!(OwnerTable, ready) + size_of::<usize>() {
            return 1;
        }
        match table.ready {
            // SAFETY: the table's contract: `ready` may be called on a held unit from any thread.
            Some(ready) => unsafe { ready(self.raw.ctx, &self.raw) },
            None => 1,
        }
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        let owner = self.raw.owner;
        // SAFETY: a held unit's owner is live, and dropping is the one time it is given back.
        unsafe { ((*owner).release)(self.raw.ctx, &mut self.raw) };
    }
}

/// A pool of memory: `count` buffers of `size` bytes each, made once. Taking one makes no allocation; dropping its
/// unit puts it back, from any thread.
pub struct Pool {
    shared: Arc<PoolShared>,
}

struct PoolShared {
    /// The buffers, one block each, from `Box::into_raw`: held as raw pointers so that no `Box` is ever moved or
    /// borrowed while a unit writes through its pointer. Freed when the pool's last handle goes. A buffer's detail,
    /// when the pool has one, is the block's last `detail` bytes.
    blocks: Vec<*mut [u8]>,
    size: usize,
    detail: usize,
    /// How many units hold each buffer: more than one once shared.
    holders: Vec<core::sync::atomic::AtomicU32>,
    free: std::sync::Mutex<Vec<u32>>,
    out: AtomicUsize,
    returned: Option<Arc<dyn Fn() + Send + Sync>>,
}

// SAFETY: the raw pointers are into `blocks`, which the pool owns and never moves; a buffer is written only by the
// one unit that holds it.
unsafe impl Send for PoolShared {}
// SAFETY: as above; the free list is behind a lock.
unsafe impl Sync for PoolShared {}

impl Drop for PoolShared {
    fn drop(&mut self) {
        for block in self.blocks.drain(..) {
            // SAFETY: each block came from `Box::into_raw` and is freed once, here; no unit is out, since each holds
            // a handle on this owner.
            drop(unsafe { Box::from_raw(block) });
        }
    }
}

impl core::fmt::Debug for Pool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Pool")
            .field("count", &self.shared.blocks.len())
            .field("out", &self.out())
            .finish()
    }
}

impl Owner for PoolShared {
    fn release(&self, unit: &RawUnit) {
        let Some(holders) = self.holders.get(unit.token as usize) else {
            return;
        };
        // The last holder puts the buffer back.
        if holders.fetch_sub(1, Ordering::AcqRel) != 1 {
            return;
        }
        let mut free = self
            .free
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Within its capacity: a pool's free list never grows past its count.
        if free.len() < free.capacity() {
            free.push(unit.token as u32);
        }
        drop(free);
        self.out.fetch_sub(1, Ordering::AcqRel);
        if let Some(returned) = &self.returned {
            returned();
        }
    }

    fn share(&self, unit: &RawUnit) -> Option<RawUnit> {
        self.holders
            .get(unit.token as usize)?
            .fetch_add(1, Ordering::AcqRel);
        Some(*unit)
    }
}

impl Pool {
    /// `count` buffers of `size` bytes each.
    pub fn new(count: usize, size: usize) -> Pool {
        Pool::build(count, size, 0, None)
    }

    /// The same, calling `returned` each time a buffer comes back: how a source that waits for room is woken.
    pub fn with_return(count: usize, size: usize, returned: Arc<dyn Fn() + Send + Sync>) -> Pool {
        Pool::build(count, size, 0, Some(returned))
    }

    /// `count` buffers of `size` bytes, each with a detail of `detail` bytes ([`Unit::detail_mut`]), zeroed when
    /// the pool is made and kept as the last unit left it.
    pub fn with_detail(count: usize, size: usize, detail: usize) -> Pool {
        Pool::build(count, size, detail, None)
    }

    fn build(
        count: usize,
        size: usize,
        detail: usize,
        returned: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Pool {
        let count = count.min(u32::MAX as usize);
        let blocks: Vec<*mut [u8]> = (0..count)
            .map(|_| Box::into_raw(alloc::vec![0u8; size + detail].into_boxed_slice()))
            .collect();
        let holders = (0..count)
            .map(|_| core::sync::atomic::AtomicU32::new(0))
            .collect();
        let free = (0..count as u32).rev().collect();
        Pool {
            shared: Arc::new(PoolShared {
                blocks,
                size,
                detail,
                holders,
                free: std::sync::Mutex::new(free),
                out: AtomicUsize::new(0),
                returned,
            }),
        }
    }

    /// A buffer as a writable unit of one part, nothing in use; `None` when every buffer is out.
    pub fn take(&self) -> Option<Unit> {
        let at = self
            .shared
            .free
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop()?;
        self.shared.out.fetch_add(1, Ordering::AcqRel);
        self.shared.holders[at as usize].store(1, Ordering::Release);
        let block = self.shared.blocks[at as usize].cast::<u8>();
        let mut raw = RawUnit::EMPTY;
        raw.parts[0] = Part {
            ptr: block,
            offset: 0,
            len: 0,
            capacity: self.shared.size as u64,
            stride: 0,
        };
        if self.shared.detail > 0 {
            // In bounds: the block is `size + detail` bytes.
            raw.detail = block.wrapping_add(self.shared.size).cast_const();
            raw.detail_len = self.shared.detail as u64;
        }
        raw.part_count = 1;
        raw.buffer = crate::unit::buffer::MEMORY;
        raw.flags = crate::unit::flags::WRITABLE;
        raw.token = u64::from(at);
        // SAFETY: the block is the pool's, never moved, and out of the free list until this unit gives it back.
        Some(unsafe { Unit::owned_by(&self.shared, raw) })
    }

    /// Another handle on the same buffers (not a unit's [`share`](Unit::share)).
    pub fn share(&self) -> Pool {
        Pool {
            shared: Arc::clone(&self.shared),
        }
    }

    /// How many buffers are out: a buffer shared by several units counts once.
    pub fn out(&self) -> usize {
        self.shared.out.load(Ordering::Acquire)
    }

    /// How many buffers it has.
    pub fn count(&self) -> usize {
        self.shared.blocks.len()
    }

    /// The size of each buffer.
    pub fn size(&self) -> usize {
        self.shared.size
    }
}

/// A unit over memory of its own, made once: for setup, a test, or memory a caller lends. Writable.
pub fn unit_of_vec(bytes: Vec<u8>) -> Unit {
    /// The block, from `Box::into_raw`, until its last unit is given back; how many units hold it.
    struct Held(std::sync::Mutex<(Option<Block>, usize)>);
    struct Block(*mut [u8]);
    // SAFETY: the block is reached only through its units' pointers and, once the last is given back, by `release`
    // alone.
    unsafe impl Send for Block {}
    impl Owner for Held {
        fn release(&self, _: &RawUnit) {
            let mut held = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            held.1 = held.1.saturating_sub(1);
            let block = if held.1 == 0 { held.0.take() } else { None };
            drop(held);
            if let Some(Block(block)) = block {
                // SAFETY: from `Box::into_raw` below, taken out once; every unit that read through it is gone.
                drop(unsafe { Box::from_raw(block) });
            }
        }

        fn share(&self, unit: &RawUnit) -> Option<RawUnit> {
            let mut held = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            held.0.as_ref()?;
            held.1 += 1;
            Some(*unit)
        }
    }
    let len = bytes.len() as u64;
    let block = Box::into_raw(bytes.into_boxed_slice());
    let mut raw = RawUnit::EMPTY;
    raw.parts[0] = Part {
        ptr: block.cast::<u8>(),
        offset: 0,
        len,
        capacity: len,
        stride: 0,
    };
    raw.part_count = 1;
    raw.buffer = crate::unit::buffer::MEMORY;
    raw.flags = crate::unit::flags::WRITABLE;
    let owner = Arc::new(Held(std::sync::Mutex::new((Some(Block(block)), 1))));
    // SAFETY: the block is the owner's, which no one else reaches, and is freed only by `release`.
    unsafe { Unit::owned_by(&owner, raw) }
}

/// A unit that names something this crate never reads: a device's surface or a range of a file, by `parts`. Its
/// owner says when a surface is ready and gives it back.
pub fn unit_of_handle<O: Owner>(
    owner: &Arc<O>,
    buffer: u8,
    parts: &[Part],
    surface: u32,
    token: u64,
) -> Unit {
    let mut raw = RawUnit::EMPTY;
    let buffer = if buffer == crate::unit::buffer::MEMORY {
        crate::unit::buffer::SURFACE
    } else {
        buffer
    };
    for (slot, part) in raw.parts.iter_mut().zip(parts) {
        *slot = *part;
    }
    raw.part_count = parts.len().min(MAX_PARTS) as u8;
    raw.buffer = buffer;
    raw.surface = surface;
    raw.token = token;
    // SAFETY: nothing here reads a part that is not memory, and this unit is never memory.
    unsafe { Unit::owned_by(owner, raw) }
}

/// The owner of a unit [`counted`]: the unit it stands for, given back with it.
struct Counted {
    inner: RawUnit,
    out: Arc<core::sync::atomic::AtomicI64>,
}

// SAFETY: `inner` is a unit held, which may be given back from any thread (its owner's contract).
unsafe impl Send for Counted {}
// SAFETY: as above; through `&Counted` only the owner's `ready` and `present`, callable from any thread, are reached.
unsafe impl Sync for Counted {}

impl Counted {
    /// The unit it stands for, to be given back or shown once.
    fn take(&self) -> core::mem::ManuallyDrop<Unit> {
        core::mem::ManuallyDrop::new(Unit { raw: self.inner })
    }
}

impl Owner for Counted {
    fn release(&self, _unit: &RawUnit) {
        self.out.fetch_sub(1, Ordering::AcqRel);
        drop(core::mem::ManuallyDrop::into_inner(self.take()));
    }

    fn ready(&self, _unit: &RawUnit) -> i32 {
        self.take().ready()
    }

    fn present(&self, _unit: &RawUnit) -> bool {
        let inner = core::mem::ManuallyDrop::into_inner(self.take());
        match inner.present() {
            Ok(()) => {
                self.out.fetch_sub(1, Ordering::AcqRel);
                true
            }
            Err(inner) => {
                core::mem::forget(inner);
                false
            }
        }
    }
}

/// `unit` on the same buffers, counted: `out` goes up by one now and down by one when it is given back or shown,
/// whoever does it and from whatever thread. For a suite that checks a step gives back every unit it was offered.
/// Allocates; it is never shared.
pub fn counted(unit: Unit, out: &Arc<core::sync::atomic::AtomicI64>) -> Unit {
    out.fetch_add(1, Ordering::AcqRel);
    let inner = unit.into_raw();
    let owner = Arc::new(Counted {
        inner,
        out: Arc::clone(out),
    });
    let mut raw = inner;
    raw.flags &= !crate::unit::flags::WRITABLE;
    // SAFETY: the parts and detail are the inner unit's, valid while it is held, which is until this unit is given
    // back; not writable, so nothing writes them through this one.
    unsafe { Unit::owned_by(&owner, raw) }
}

/// Units a caller owns, in slots made once: what it offers a run, or the room a run fills. Dropping it gives back
/// every unit still in it.
pub struct Slots {
    slots: Vec<RawUnit>,
}

impl core::fmt::Debug for Slots {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Slots")
            .field("capacity", &self.slots.len())
            .field("filled", &self.filled())
            .finish()
    }
}

impl Slots {
    /// `capacity` empty slots.
    pub fn new(capacity: usize) -> Slots {
        Slots {
            slots: alloc::vec![RawUnit::EMPTY; capacity.max(1)],
        }
    }

    /// How many slots there are.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// How many hold a unit.
    pub fn filled(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_filled()).count()
    }

    /// Whether none holds a unit.
    pub fn is_empty(&self) -> bool {
        !self.slots.iter().any(RawUnit::is_filled)
    }

    /// Whether every slot holds one.
    pub fn is_full(&self) -> bool {
        self.slots.iter().all(RawUnit::is_filled)
    }

    /// Puts `unit` in the first empty slot, or hands it back when there is none.
    ///
    /// # Errors
    ///
    /// The unit, when every slot holds one.
    pub fn put(&mut self, unit: Unit) -> Result<(), Unit> {
        match self.slots.iter_mut().find(|slot| !slot.is_filled()) {
            Some(slot) => {
                *slot = unit.into_raw();
                Ok(())
            }
            None => Err(unit),
        }
    }

    /// Takes the first unit, in slot order.
    pub fn take(&mut self) -> Option<Unit> {
        let slot = self.slots.iter_mut().find(|slot| slot.is_filled())?;
        let raw = core::mem::replace(slot, RawUnit::EMPTY);
        // SAFETY: a filled slot of `Slots` holds a unit put there by `put` or by a run's slot, given to it whole.
        unsafe { Unit::from_raw(raw) }
    }

    /// Moves the units to the front, keeping their order.
    pub fn compact(&mut self) {
        let mut to = 0;
        for from in 0..self.slots.len() {
            if self.slots[from].is_filled() {
                self.slots.swap(to, from);
                to += 1;
            }
        }
    }

    /// The slots as the bytes a slot of the `cibucan_run` kind carries.
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        let len = self.slots.len() * size_of::<RawUnit>();
        // SAFETY: `RawUnit` is `repr(C)` of integers and raw pointers with no padding a read could observe as
        // uninitialised (every slot was written whole), and is valid for any bit pattern; the view borrows the
        // slots mutably for its life.
        unsafe { core::slice::from_raw_parts_mut(self.slots.as_mut_ptr().cast::<u8>(), len) }
    }
}

impl Drop for Slots {
    fn drop(&mut self) {
        while let Some(unit) = self.take() {
            drop(unit);
        }
    }
}

/// The units a slot of the `cibucan_run` kind carries, viewed in place: what a run takes from, or fills.
pub struct Batch<'a> {
    slots: &'a mut [RawUnit],
}

impl core::fmt::Debug for Batch<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Batch")
            .field("capacity", &self.slots.len())
            .finish()
    }
}

/// Why bytes are not a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotABatch;

impl core::fmt::Display for NotABatch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("not a whole number of aligned units")
    }
}

impl core::error::Error for NotABatch {}

impl<'a> Batch<'a> {
    /// The units in `bytes`.
    ///
    /// # Safety
    ///
    /// Every filled slot holds a unit as [`Unit::from_raw`] requires, which the caller hands over to whoever takes
    /// it from the batch: bytes that crossed a slot of the `cibucan_run` kind, whose producer promised it.
    ///
    /// # Errors
    ///
    /// [`NotABatch`] when `bytes` is not a whole number of units, or not aligned for one.
    pub unsafe fn from_bytes(bytes: &'a mut [u8]) -> Result<Batch<'a>, NotABatch> {
        if !bytes.len().is_multiple_of(size_of::<RawUnit>())
            || bytes.as_ptr().align_offset(align_of::<RawUnit>()) != 0
        {
            return Err(NotABatch);
        }
        let count = bytes.len() / size_of::<RawUnit>();
        // SAFETY: aligned, whole units, valid for any bit pattern; the view borrows `bytes` mutably for its life.
        let slots =
            unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<RawUnit>(), count) };
        Ok(Batch { slots })
    }

    /// A batch over the caller's own slots.
    pub fn of(slots: &'a mut Slots) -> Batch<'a> {
        Batch {
            slots: &mut slots.slots,
        }
    }

    /// How many slots.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Whether slot `at` holds a unit, and so has no room for one. A slot lent to be written has room.
    pub fn is_filled(&self, at: usize) -> bool {
        self.slots.get(at).is_some_and(|slot| !has_room(slot))
    }

    /// Takes the unit in slot `at`, leaving it empty.
    pub fn take(&mut self, at: usize) -> Option<Unit> {
        let slot = self.slots.get_mut(at)?;
        let raw = core::mem::replace(slot, RawUnit::EMPTY);
        // SAFETY: a filled slot holds a unit as `from_bytes` (or `of`) promised, handed to the taker whole.
        unsafe { Unit::from_raw(raw) }
    }

    /// Puts `unit` in slot `at` when it is empty, or lent: a lent unit still there is given back, unwritten.
    ///
    /// # Errors
    ///
    /// The unit, when the slot is filled or not there.
    pub fn put_at(&mut self, at: usize, unit: Unit) -> Result<(), Unit> {
        match self.slots.get_mut(at) {
            Some(slot) if has_room(slot) => {
                let lent = core::mem::replace(slot, unit.into_raw());
                // SAFETY: a filled slot holds a unit as `from_bytes` (or `of`) promised; it is out of the batch now,
                // and given back here, once.
                drop(unsafe { Unit::from_raw(lent) });
                Ok(())
            }
            _ => Err(unit),
        }
    }

    /// Puts `unit` in the first slot that is empty or lent, as [`put_at`](Batch::put_at) does.
    ///
    /// # Errors
    ///
    /// The unit, when every slot holds one.
    pub fn put(&mut self, unit: Unit) -> Result<(), Unit> {
        match self.slots.iter().position(has_room) {
            Some(at) => self.put_at(at, unit),
            None => Err(unit),
        }
    }

    /// The lent unit in slot `at` (flag `LENT`): memory its lender wants filled, taken out to be written and put back
    /// with [`put_at`](Batch::put_at).
    pub fn take_lent(&mut self, at: usize) -> Option<Unit> {
        let lent = self
            .slots
            .get(at)
            .is_some_and(|slot| slot.is_filled() && has_room(slot));
        if lent { self.take(at) } else { None }
    }
}

/// Whether a run may put a unit in `slot`: it is empty, or lent and not written yet.
fn has_room(slot: &RawUnit) -> bool {
    !slot.is_filled() || slot.flags & crate::unit::flags::LENT != 0
}

/// The units of a slot of the `cibucan_run` kind, as a run implemented through [`Flow`](crate::flow::Flow) receives
/// them.
pub(crate) fn batch_of_slot(units: &mut [u8]) -> Result<Batch<'_>, NotABatch> {
    // SAFETY: these bytes crossed a slot of the `cibucan_run` kind, whose caller promises every filled slot is a
    // unit it hands over (the kind's contract); `from_bytes` checks their size and alignment.
    unsafe { Batch::from_bytes(units) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::flags;

    #[test]
    fn a_pooled_unit_goes_back_once_when_dropped() {
        let pool = Pool::new(2, 16);
        let mut a = pool.take().expect("a buffer");
        a.bytes_mut(0).expect("writable")[..3].copy_from_slice(b"abc");
        assert!(a.set_len(0, 3));
        assert_eq!(a.bytes(0), Some(&b"abc"[..]));
        let b = pool.take().expect("a second");
        assert!(pool.take().is_none());
        assert_eq!(pool.out(), 2);
        drop(a);
        assert_eq!(pool.out(), 1);
        let c = pool.take().expect("back in the pool");
        drop((b, c));
        assert_eq!(pool.out(), 0);
    }

    #[test]
    fn a_unit_crosses_as_bytes_and_comes_back_whole() {
        let pool = Pool::new(4, 8);
        let mut slots = Slots::new(4);
        for at in 0..3 {
            let mut unit = pool.take().expect("a buffer");
            unit.set_place(at, 1);
            slots.put(unit).expect("room");
        }
        let bytes = slots.as_bytes_mut();
        // SAFETY: the bytes are the slots just filled with pool units.
        let mut batch = unsafe { Batch::from_bytes(bytes) }.expect("a batch");
        let taken = batch.take(1).expect("the second");
        assert_eq!(taken.start(), 1);
        assert!(!batch.is_filled(1));
        drop(taken);
        assert_eq!(pool.out(), 2);
        drop(slots);
        assert_eq!(pool.out(), 0);
    }

    #[test]
    fn bytes_that_are_not_whole_units_are_refused() {
        let mut bytes = alloc::vec![0u8; size_of::<RawUnit>() + 1];
        // SAFETY: every slot is empty (zeroes), so nothing is followed.
        assert!(unsafe { Batch::from_bytes(&mut bytes) }.is_err());
    }

    #[test]
    fn a_lent_unit_is_filled_in_place_and_stays_its_lenders() {
        let pool = Pool::new(1, 8);
        let mut lent = pool.take().expect("a buffer");
        lent.set_flags(flags::LENT);
        // set_flags keeps LENT as it was: it is set through the raw record by a lender.
        assert_eq!(lent.flags() & flags::LENT, 0);
        let mut raw = lent.into_raw();
        raw.flags |= flags::LENT;
        let mut slots = Slots::new(1);
        // SAFETY: the record is the pool's unit just let go.
        slots
            .put(unsafe { Unit::from_raw(raw) }.expect("filled"))
            .expect("room");
        let mut batch = Batch::of(&mut slots);
        let mut unit = batch.take_lent(0).expect("lent");
        unit.bytes_mut(0).expect("writable")[0] = 7;
        unit.set_len(0, 1);
        unit.mark_filled();
        batch.put_at(0, unit).expect("its slot");
        let back = slots.take().expect("filled");
        assert_eq!(back.bytes(0), Some(&[7u8][..]));
        assert_eq!(back.flags() & flags::LENT, 0);
    }

    #[test]
    fn a_run_that_writes_nothing_into_a_lent_slot_puts_its_own_there() {
        let (lenders, own) = (Pool::new(2, 8), Pool::new(3, 8));
        let mut slots = Slots::new(2);
        for _ in 0..2 {
            let mut raw = lenders.take().expect("a buffer").into_raw();
            raw.flags |= flags::LENT;
            // SAFETY: the record is the pool's unit just let go.
            let lent = unsafe { Unit::from_raw(raw) }.expect("filled");
            slots.put(lent).expect("room");
        }
        let mut batch = Batch::of(&mut slots);
        assert!(!batch.is_filled(0) && !batch.is_filled(1));
        batch.put(own.take().expect("a buffer")).expect("room");
        assert!(batch.is_filled(0) && !batch.is_filled(1));
        assert_eq!(lenders.out(), 1);
        batch
            .put_at(1, own.take().expect("a buffer"))
            .expect("room");
        assert_eq!((lenders.out(), own.out()), (0, 2));
        assert!(batch.put(own.take().expect("a buffer")).is_err());
        drop(slots);
        assert_eq!(own.out(), 0);
    }

    #[test]
    fn a_surface_answers_its_owners_readiness() {
        struct Late(AtomicUsize);
        impl Owner for Late {
            fn release(&self, _: &RawUnit) {}
            fn ready(&self, _: &RawUnit) -> i32 {
                i32::from(self.0.fetch_add(1, Ordering::AcqRel) >= 2)
            }
        }
        let owner = Arc::new(Late(AtomicUsize::new(0)));
        let unit = unit_of_handle(&owner, crate::unit::buffer::SURFACE, &[Part::EMPTY], 1, 0);
        assert_eq!(unit.ready(), 0);
        assert_eq!(unit.ready(), 0);
        assert_eq!(unit.ready(), 1);
        assert!(unit.bytes(0).is_none());
        drop(unit);
        assert_eq!(Arc::strong_count(&owner), 1);
    }

    #[test]
    fn a_shared_pool_buffer_goes_back_with_its_last_unit() {
        let pool = Pool::new(1, 8);
        let mut first = pool.take().expect("a buffer");
        first.bytes_mut(0).expect("writable")[..2].copy_from_slice(b"hi");
        first.set_len(0, 2);
        first.set_place(10, 1);
        first.set_order(7);
        let second = first.share().expect("a pool shares");
        assert!(first.bytes_mut(0).is_none(), "shared: no longer writable");
        assert_eq!(second.bytes(0), Some(&b"hi"[..]));
        assert_eq!((second.start(), second.order()), (10, 7));
        assert_eq!(pool.out(), 1);
        drop(first);
        assert_eq!(pool.out(), 1, "the second still holds it");
        assert!(pool.take().is_none());
        drop(second);
        assert_eq!(pool.out(), 0);
        assert!(pool.take().is_some());
    }

    #[test]
    fn a_shared_vec_unit_frees_its_memory_with_the_last() {
        let mut unit = unit_of_vec(b"shared".to_vec());
        let shares: Vec<Unit> = (0..3).map(|_| unit.share().expect("shares")).collect();
        drop(unit);
        for share in &shares {
            assert_eq!(share.bytes(0), Some(&b"shared"[..]));
        }
        drop(shares);
    }

    #[test]
    fn a_handle_whose_owner_cannot_share_is_not_shared_and_a_copy_is_memory_only() {
        struct Plain;
        impl Owner for Plain {
            fn release(&self, _: &RawUnit) {}
        }
        let owner = Arc::new(Plain);
        let mut unit = unit_of_handle(&owner, crate::unit::buffer::SURFACE, &[Part::EMPTY], 1, 0);
        assert!(unit.share().is_none());
        assert!(unit.copy().is_none());
        drop(unit);
        assert_eq!(Arc::strong_count(&owner), 1);
    }

    #[test]
    fn a_copy_holds_every_part_and_the_detail() {
        let pool = Pool::with_detail(1, 16, 4);
        let mut unit = pool.take().expect("a buffer");
        unit.bytes_mut(0).expect("writable")[..5].copy_from_slice(b"plane");
        unit.set_len(0, 5);
        unit.detail_mut()
            .expect("a detail")
            .copy_from_slice(&[1, 2, 3, 4]);
        unit.set_place(3, 1);
        unit.set_order(2);
        let copy = unit.copy().expect("memory copies");
        drop(unit);
        assert_eq!(pool.out(), 0, "the copy holds nothing of the pool");
        assert_eq!(copy.bytes(0), Some(&b"plane"[..]));
        assert_eq!(copy.detail(), &[1, 2, 3, 4]);
        assert_eq!((copy.start(), copy.order()), (3, 2));
    }

    #[test]
    fn an_old_owner_table_without_share_is_read_only_as_far_as_it_declared() {
        unsafe extern "C" fn release(_: *mut c_void, _: *mut RawUnit) {}
        static OLD: OwnerTable = OwnerTable {
            size: core::mem::offset_of!(OwnerTable, share) as u32,
            reserved: 0,
            release,
            ready: None,
            share: None,
            present: None,
        };
        let mut raw = RawUnit::EMPTY;
        raw.owner = &OLD;
        // SAFETY: the table releases nothing and the unit names no memory.
        let mut unit = unsafe { Unit::from_raw(raw) }.expect("filled");
        assert!(unit.share().is_none());
        assert_eq!(unit.ready(), 1);
        assert!(unit.detail().is_empty());
        let unit = unit
            .present()
            .expect_err("a table of 24 bytes shows nothing");
        drop(unit);
    }

    #[test]
    fn a_unit_shown_is_given_back_once_by_its_owner_and_never_released() {
        #[derive(Default)]
        struct Shows {
            shown: AtomicUsize,
            released: AtomicUsize,
            refuse: core::sync::atomic::AtomicBool,
        }
        impl Owner for Shows {
            fn release(&self, _: &RawUnit) {
                self.released.fetch_add(1, Ordering::AcqRel);
            }
            fn present(&self, _: &RawUnit) -> bool {
                if self.refuse.load(Ordering::Acquire) {
                    return false;
                }
                self.shown.fetch_add(1, Ordering::AcqRel);
                true
            }
        }
        let owner = Arc::new(Shows::default());
        let unit = unit_of_handle(&owner, crate::unit::buffer::SURFACE, &[Part::EMPTY], 1, 0);
        unit.present().expect("shown");
        assert_eq!(owner.shown.load(Ordering::Acquire), 1);
        assert_eq!(owner.released.load(Ordering::Acquire), 0);
        assert_eq!(
            Arc::strong_count(&owner),
            1,
            "the unit's count went with it"
        );
        owner.refuse.store(true, Ordering::Release);
        let unit = unit_of_handle(&owner, crate::unit::buffer::SURFACE, &[Part::EMPTY], 1, 1);
        let back = unit.present().expect_err("not shown");
        // Given back unshown from another thread, after whatever made it is gone.
        std::thread::spawn(move || drop(back))
            .join()
            .expect("joined");
        assert_eq!(owner.released.load(Ordering::Acquire), 1);
        assert_eq!(Arc::strong_count(&owner), 1);
        // Unshown units of a pool cannot be shown.
        let pool = Pool::new(1, 4);
        let unit = pool.take().expect("a unit");
        assert!(unit.present().is_err());
    }

    #[test]
    fn a_vec_unit_frees_its_memory_when_dropped() {
        let unit = unit_of_vec(b"hello".to_vec());
        assert_eq!(unit.bytes(0), Some(&b"hello"[..]));
        let raw = unit.into_raw();
        // SAFETY: the record was just let go by its unit.
        drop(unsafe { Unit::from_raw(raw) });
    }
}
