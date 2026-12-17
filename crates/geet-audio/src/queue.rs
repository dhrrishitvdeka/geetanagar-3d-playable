use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};

use crate::{ListenerState, SfxKind};

/// Lock-free atomic snapshot of `ListenerState` shared between game thread and audio thread.
pub struct AtomicListenerState {
    x: AtomicU32,
    y: AtomicU32,
    heading: AtomicU32,
    hour: AtomicU32,
    master_volume: AtomicU32,
    paused: AtomicBool,
}

impl AtomicListenerState {
    pub fn new(initial: ListenerState) -> Self {
        Self {
            x: AtomicU32::new(initial.x.to_bits()),
            y: AtomicU32::new(initial.y.to_bits()),
            heading: AtomicU32::new(initial.heading.to_bits()),
            hour: AtomicU32::new(initial.hour.to_bits()),
            master_volume: AtomicU32::new(initial.master_volume.to_bits()),
            paused: AtomicBool::new(initial.paused),
        }
    }

    #[inline]
    pub fn store(&self, s: ListenerState) {
        self.x.store(s.x.to_bits(), Ordering::Relaxed);
        self.y.store(s.y.to_bits(), Ordering::Relaxed);
        self.heading.store(s.heading.to_bits(), Ordering::Relaxed);
        self.hour.store(s.hour.to_bits(), Ordering::Relaxed);
        self.master_volume
            .store(s.master_volume.to_bits(), Ordering::Relaxed);
        self.paused.store(s.paused, Ordering::Release);
    }

    #[inline]
    pub fn load(&self) -> ListenerState {
        let paused = self.paused.load(Ordering::Acquire);
        ListenerState {
            x: f32::from_bits(self.x.load(Ordering::Relaxed)),
            y: f32::from_bits(self.y.load(Ordering::Relaxed)),
            heading: f32::from_bits(self.heading.load(Ordering::Relaxed)),
            hour: f32::from_bits(self.hour.load(Ordering::Relaxed)),
            master_volume: f32::from_bits(self.master_volume.load(Ordering::Relaxed)),
            paused,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SfxCommand {
    pub kind: SfxKind,
    pub world_pos: Option<[f32; 2]>,
    pub gain: f32,
}

const QUEUE_CAP: usize = 64;
const QUEUE_MASK: usize = QUEUE_CAP - 1;

const SLOT_EMPTY: u8 = 0;
const SLOT_WRITING: u8 = 1;
const SLOT_READY: u8 = 2;

struct AtomicSfxSlot {
    state: AtomicU8,
    kind: AtomicU8,
    has_pos: AtomicBool,
    x: AtomicU32,
    y: AtomicU32,
    gain: AtomicU32,
}

impl AtomicSfxSlot {
    const fn new() -> Self {
        Self {
            state: AtomicU8::new(SLOT_EMPTY),
            kind: AtomicU8::new(0),
            has_pos: AtomicBool::new(false),
            x: AtomicU32::new(0),
            y: AtomicU32::new(0),
            gain: AtomicU32::new(0),
        }
    }
}

/// Fixed-capacity, 100% safe Rust lock-free MPSC ring buffer for SFX commands.
/// Never allocates and never blocks the audio thread.
pub struct SfxRingBuffer {
    slots: [AtomicSfxSlot; QUEUE_CAP],
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl SfxRingBuffer {
    pub const fn new() -> Self {
        Self {
            slots: [const { AtomicSfxSlot::new() }; QUEUE_CAP],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Push a command into the ring buffer. Drops gracefully if the queue is full.
    pub fn push(&self, cmd: SfxCommand) -> bool {
        let mut tail = self.tail.load(Ordering::Relaxed);
        loop {
            let head = self.head.load(Ordering::Acquire);
            if tail.wrapping_sub(head) >= QUEUE_CAP {
                return false;
            }
            match self.tail.compare_exchange_weak(
                tail,
                tail.wrapping_add(1),
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => tail = actual,
            }
        }

        let slot = &self.slots[tail & QUEUE_MASK];
        if slot
            .state
            .compare_exchange(SLOT_EMPTY, SLOT_WRITING, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return false;
        }

        slot.kind.store(cmd.kind.to_u8(), Ordering::Relaxed);
        match cmd.world_pos {
            Some([x, y]) => {
                slot.has_pos.store(true, Ordering::Relaxed);
                slot.x.store(x.to_bits(), Ordering::Relaxed);
                slot.y.store(y.to_bits(), Ordering::Relaxed);
            }
            None => {
                slot.has_pos.store(false, Ordering::Relaxed);
            }
        }
        slot.gain.store(cmd.gain.to_bits(), Ordering::Relaxed);
        slot.state.store(SLOT_READY, Ordering::Release);
        true
    }

    /// Pop the next ready command (single consumer on the audio/render thread).
    #[inline]
    pub fn pop(&self) -> Option<SfxCommand> {
        let head = self.head.load(Ordering::Relaxed);
        let slot = &self.slots[head & QUEUE_MASK];
        if slot.state.load(Ordering::Acquire) != SLOT_READY {
            return None;
        }

        let kind_raw = slot.kind.load(Ordering::Relaxed);
        let has_pos = slot.has_pos.load(Ordering::Relaxed);
        let world_pos = if has_pos {
            Some([
                f32::from_bits(slot.x.load(Ordering::Relaxed)),
                f32::from_bits(slot.y.load(Ordering::Relaxed)),
            ])
        } else {
            None
        };
        let gain = f32::from_bits(slot.gain.load(Ordering::Relaxed));

        slot.state.store(SLOT_EMPTY, Ordering::Release);
        self.head.store(head.wrapping_add(1), Ordering::Release);

        SfxKind::from_u8(kind_raw).map(|kind| SfxCommand {
            kind,
            world_pos,
            gain,
        })
    }
}
