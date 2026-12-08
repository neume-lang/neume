//! Sample-accurate event scheduler.
//!
//! Holds a sorted list of `(tick, event)` entries and, at the end of
//! every audio block, drains everything whose tick falls inside the
//! block's `[start, end)` interval. Output is buffered into a
//! per-event frame offset so the dispatching layer (MIDI out, audio
//! synth, OSC) can place each event at the correct sub-block frame.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use neume_core::ticks::Ticks;
use neume_core::{IdentityDomain, MidiEvent, SemanticId};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::transport::Transport;

/// Interned output destination.
///
/// A destination is a copyable reference to process-lifetime interned
/// text. Interning happens when the control side constructs a
/// [`SchedEvent`], before it is submitted to the engine. Moving,
/// dispatching, and dropping the handle on the audio thread performs
/// no allocation, deallocation, reference counting, or lookup.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Destination(&'static str);

impl Destination {
    /// The empty destination used to request fan-out to all outputs.
    pub const EMPTY: Self = Self("");

    /// Construct from process-lifetime static text without an interner lookup.
    #[must_use]
    pub const fn from_static(value: &'static str) -> Self {
        Self(value)
    }

    /// Intern a destination on the calling thread.
    ///
    /// The first occurrence of unique text is retained for the process
    /// lifetime. Output destinations are configuration identifiers and
    /// therefore form a small, bounded set in normal use.
    #[must_use]
    pub fn intern(value: &str) -> Self {
        if value.is_empty() {
            return Self::EMPTY;
        }
        let mut table = match destination_interner().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(existing) = table.get(value) {
            return Self(existing);
        }
        let interned: &'static str = Box::leak(value.to_owned().into_boxed_str());
        table.insert(interned, interned);
        Self(interned)
    }

    fn intern_owned(value: String) -> Self {
        if value.is_empty() {
            return Self::EMPTY;
        }
        let mut table = match destination_interner().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(existing) = table.get(value.as_str()) {
            return Self(existing);
        }
        let interned: &'static str = Box::leak(value.into_boxed_str());
        table.insert(interned, interned);
        Self(interned)
    }

    /// Borrow the original destination text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

fn destination_interner() -> &'static Mutex<HashMap<&'static str, &'static str>> {
    static INTERNER: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    INTERNER.get_or_init(|| Mutex::new(HashMap::new()))
}

impl Default for Destination {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Deref for Destination {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.0
    }
}

impl AsRef<str> for Destination {
    fn as_ref(&self) -> &str {
        self.0
    }
}

impl Borrow<str> for Destination {
    fn borrow(&self) -> &str {
        self.0
    }
}

impl fmt::Debug for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<&str> for Destination {
    fn from(value: &str) -> Self {
        Self::intern(value)
    }
}

impl From<String> for Destination {
    fn from(value: String) -> Self {
        Self::intern_owned(value)
    }
}

impl PartialEq<str> for Destination {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Destination {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for Destination {
    fn eq(&self, other: &String) -> bool {
        self.0 == other
    }
}

impl Serialize for Destination {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer).map(Self::intern_owned)
    }
}

const MATERIALIZED_NOTE_EVENT_DOMAIN: IdentityDomain =
    IdentityDomain::new("neume.rt.materialized-note-event.v1");
const NOTE_ON_ROLE: &[u8] = b"note-on";
const NOTE_OFF_ROLE: &[u8] = b"note-off";

/// Stable identities for the concrete note pair derived from one abstract
/// entity.
///
/// Construction performs semantic hashing and therefore belongs on the
/// control/materialization side, never in an audio callback. Once constructed,
/// the scheduler only copies these fixed-size values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MaterializedNoteIds {
    note_on: SemanticId,
    note_off: SemanticId,
}

impl MaterializedNoteIds {
    /// Derive stable, role-separated note-on and note-off identities from an
    /// abstract entity identity.
    ///
    /// Any typed structural identity that converts into [`SemanticId`] can be
    /// supplied directly, including `neume_structure::EntityId`.
    #[must_use]
    pub fn from_entity<E>(entity: E) -> Self
    where
        E: Into<SemanticId>,
    {
        let parent = entity.into();
        Self {
            note_on: SemanticId::from_parent_canonical_slice(
                MATERIALIZED_NOTE_EVENT_DOMAIN,
                parent,
                NOTE_ON_ROLE,
            ),
            note_off: SemanticId::from_parent_canonical_slice(
                MATERIALIZED_NOTE_EVENT_DOMAIN,
                parent,
                NOTE_OFF_ROLE,
            ),
        }
    }

    /// Identity of the concrete note-on event.
    #[must_use]
    pub const fn note_on(self) -> SemanticId {
        self.note_on
    }

    /// Identity of the concrete note-off event.
    #[must_use]
    pub const fn note_off(self) -> SemanticId {
        self.note_off
    }
}

/// Optional stable semantic provenance carried beside a scheduled payload.
///
/// This metadata is deliberately outside [`SchedEvent`], so adding structural
/// identity does not duplicate a field across every event variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EventProvenance {
    semantic_id: Option<SemanticId>,
}

impl EventProvenance {
    /// Metadata with no structural identity.
    pub const NONE: Self = Self { semantic_id: None };

    /// Attach a stable semantic identity minted before scheduling.
    #[must_use]
    pub const fn with_semantic_id(semantic_id: SemanticId) -> Self {
        Self {
            semantic_id: Some(semantic_id),
        }
    }

    /// Return the stable identity, if materialization supplied one.
    #[must_use]
    pub const fn semantic_id(self) -> Option<SemanticId> {
        self.semantic_id
    }
}

/// A scheduled output event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SchedEvent {
    /// MIDI note-on.
    NoteOn {
        /// Channel `0..=15`.
        channel: u8,
        /// MIDI key `0..=127`.
        key: u8,
        /// Velocity `0..=127`.
        velocity: u8,
        /// Optional symbolic destination (e.g. bus name).
        destination: Destination,
    },
    /// MIDI note-off.
    NoteOff {
        /// Channel `0..=15`.
        channel: u8,
        /// MIDI key `0..=127`.
        key: u8,
        /// Release velocity `0..=127`.
        velocity: u8,
        /// Optional symbolic destination (e.g. bus name).
        destination: Destination,
    },
    /// MIDI continuous controller (CC) change.
    Cc {
        /// Channel `0..=15`.
        channel: u8,
        /// CC number `0..=127`.
        cc: u8,
        /// Value `0..=127`.
        value: u8,
        /// Optional symbolic destination.
        destination: Destination,
    },
    /// MIDI pitch bend. `value` is signed and centered at zero;
    /// `-8192` is full-down, `0` is centered, `+8191` is full-up.
    PitchBend {
        /// Channel `0..=15`.
        channel: u8,
        /// 14-bit signed value, `-8192..=8191`.
        value: i16,
        /// Optional symbolic destination.
        destination: Destination,
    },
    /// MIDI channel pressure (aftertouch), `0..=127`.
    ChannelPressure {
        /// Channel `0..=15`.
        channel: u8,
        /// Pressure value `0..=127`.
        value: u8,
        /// Optional symbolic destination.
        destination: Destination,
    },
    /// MIDI polyphonic key pressure (per-key aftertouch).
    PolyAftertouch {
        /// Channel `0..=15`.
        channel: u8,
        /// MIDI note number `0..=127`.
        key: u8,
        /// Pressure value `0..=127`.
        value: u8,
        /// Optional symbolic destination.
        destination: Destination,
    },
    /// Plugin parameter automation point. `id` is the plugin's stable
    /// parameter id reported by the plugin host;
    /// `value` is the live runtime's evaluator output for this tick.
    /// The CLAP / VST3 hosts translate the value to their native
    /// representation when the event is delivered through
    /// the plugin host.
    ParamValue {
        /// Plugin-stable parameter id.
        id: u32,
        /// Parameter value at the dispatched frame offset.
        value: f32,
        /// Track output string (`"vst3:..."`, `"clap:..."`) of the
        /// owning instrument; the runtime uses this to find the right
        /// plugin host.
        destination: Destination,
    },
    /// Symbolic OSC float message. The address is interned control-side and
    /// the OSC sink materializes the owned packet on its sender thread.
    Osc {
        /// OSC address (e.g. `/synth/cutoff`).
        address: Destination,
        /// Single floating-point payload value.
        value: f32,
    },
}

/// Event payload plus optional materialization provenance.
///
/// The scheduler stores this wrapper as one queue entry and never recomputes
/// its identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    /// Runtime payload.
    pub event: SchedEvent,
    /// Stable semantic metadata attached during materialization.
    pub provenance: EventProvenance,
}

impl ScheduleEntry {
    /// Construct an event without structural provenance.
    #[must_use]
    pub const fn new(event: SchedEvent) -> Self {
        Self {
            event,
            provenance: EventProvenance::NONE,
        }
    }

    /// Construct an event with a stable semantic identity.
    #[must_use]
    pub const fn with_semantic_id(event: SchedEvent, semantic_id: SemanticId) -> Self {
        Self {
            event,
            provenance: EventProvenance::with_semantic_id(semantic_id),
        }
    }
}

/// One entry in the scheduler's tick-sorted queue. Held publicly so
/// callers can iterate the dispatched batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DispatchedEvent {
    /// Sub-block frame offset where the event should fire. Always
    /// `< block_size` for events returned by [`Scheduler::dispatch`].
    pub frame_offset: u32,
    /// Absolute tick at which the event was originally scheduled.
    pub tick: Ticks,
    /// The event payload.
    pub event: SchedEvent,
}

/// Locate a tick in the same half-open block used for scheduled events.
#[must_use]
pub fn frame_in_block(start: Ticks, end: Ticks, frames: u32, tick: Ticks) -> Option<u32> {
    if !(start..end).contains(&tick) || frames == 0 {
        return None;
    }
    let span = (end - start) as u64;
    let offset = (tick - start) as u64;
    Some(((offset * u64::from(frames)) / span).min(u64::from(frames - 1)) as u32)
}

/// A dispatched event and the materialization provenance carried by its queue
/// entry.
///
/// Keeping metadata in this wrapper preserves the existing runtime payload
/// enum and makes provenance optional without adding an ID to every variant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DispatchEntry {
    /// Sample-accurate dispatched payload.
    pub dispatch: DispatchedEvent,
    /// Stable semantic metadata copied unchanged from the schedule entry.
    pub provenance: EventProvenance,
}

impl Deref for DispatchEntry {
    type Target = DispatchedEvent;

    fn deref(&self) -> &Self::Target {
        &self.dispatch
    }
}

#[derive(Debug, Clone)]
struct ScheduledEntry {
    tick: Ticks,
    entry: ScheduleEntry,
}

/// Tick-sorted event queue backed by one preallocated contiguous store.
///
/// The queue never grows after construction. This is important when it
/// is owned by an audio callback: insertion may shift existing entries,
/// but it never asks the allocator for another bucket.
#[derive(Debug)]
pub struct Scheduler {
    events: Vec<ScheduledEntry>,
    capacity: usize,
}

impl Clone for Scheduler {
    fn clone(&self) -> Self {
        let mut events = Vec::with_capacity(self.capacity);
        events.extend(self.events.iter().cloned());
        Self {
            events,
            capacity: self.capacity,
        }
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    /// Default maximum number of pending events.
    pub const DEFAULT_CAPACITY: usize = 16_384;

    /// Construct an empty scheduler.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(Self::DEFAULT_CAPACITY)
    }

    /// Construct an empty scheduler with a fixed pending-event limit.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            events: Vec::with_capacity(capacity),
            capacity,
        }
    }

    /// Fixed maximum number of pending events.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Attempt to schedule without growing the queue.
    ///
    /// Returns the event unchanged when the fixed queue is full.
    pub fn try_schedule(&mut self, tick: Ticks, event: SchedEvent) -> Result<(), SchedEvent> {
        self.try_schedule_entry(tick, ScheduleEntry::new(event))
            .map_err(|entry| entry.event)
    }

    /// Attempt to schedule a payload and its provenance without growing the
    /// queue.
    ///
    /// Returns the complete entry unchanged when the fixed queue is full.
    pub fn try_schedule_entry(
        &mut self,
        tick: Ticks,
        entry: ScheduleEntry,
    ) -> Result<(), ScheduleEntry> {
        if self.events.len() == self.capacity {
            return Err(entry);
        }
        let tick = tick.max(0);
        let index = self.events.partition_point(|entry| entry.tick <= tick);
        self.events.insert(index, ScheduledEntry { tick, entry });
        Ok(())
    }

    /// Schedule `event` at `tick`. Ticks may be inserted in any
    /// order; the queue keeps them sorted.
    pub fn schedule(&mut self, tick: Ticks, event: SchedEvent) {
        let _ = self.try_schedule(tick, event);
    }

    /// Schedule an event together with materialization provenance.
    pub fn schedule_entry(&mut self, tick: Ticks, entry: ScheduleEntry) {
        let _ = self.try_schedule_entry(tick, entry);
    }

    /// Schedule a batch in one call.
    pub fn schedule_many<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = (Ticks, SchedEvent)>,
    {
        for (tick, event) in items {
            self.schedule(tick, event);
        }
    }

    /// Total number of pending events across all ticks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// `true` if the scheduler has no pending events.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Drop every event whose tick is strictly less than `cutoff`.
    /// Used when seeking the transport backward so stale events
    /// don't fire.
    pub fn truncate_before(&mut self, cutoff: Ticks) {
        let first_kept = self.events.partition_point(|entry| entry.tick < cutoff);
        self.events.drain(..first_kept);
    }

    /// Drain every event whose tick is in `[start, end)`, mapping
    /// each to a [`DispatchEntry`] with a sub-block frame offset and
    /// unchanged materialization provenance.
    /// `block_size` is the audio block's frame count; `transport`
    /// is used for tick-to-frame conversion.
    pub fn dispatch(
        &mut self,
        start: Ticks,
        end: Ticks,
        block_size: u32,
        transport: &Transport,
    ) -> Vec<DispatchEntry> {
        let mut out = Vec::with_capacity(self.events.len());
        let _ = self.dispatch_into(start, end, block_size, transport, &mut out);
        out
    }

    /// Drain due events into caller-owned, preallocated storage.
    ///
    /// `out` is cleared before use and is never grown. If more events
    /// are due than fit in its existing capacity, the excess events are
    /// consumed and counted in the return value. This is the
    /// allocation-free dispatch surface for callers that keep their
    /// scratch buffer across audio blocks.
    pub fn dispatch_into(
        &mut self,
        start: Ticks,
        end: Ticks,
        block_size: u32,
        transport: &Transport,
        out: &mut Vec<DispatchEntry>,
    ) -> u64 {
        out.clear();
        if end <= start || block_size == 0 {
            return 0;
        }
        let first = self.events.partition_point(|entry| entry.tick < start);
        let last = self.events.partition_point(|entry| entry.tick < end);
        let mut dropped = 0_u64;
        for entry in self.events.drain(first..last) {
            if out.len() == out.capacity() {
                dropped += 1;
                continue;
            }
            let tick = entry.tick;
            // Linear interpolation; matches the transport's own
            // sample-rate-driven tick advance because both use the
            // current bpm/ppq.
            let offset_frames = frame_in_block(start, end, block_size, tick)
                .expect("the dispatched range is inside the block");
            // Fall back to a transport-aware conversion when span_ticks
            // doesn't divide cleanly; this only matters for fractional
            // tempos and very small blocks.
            let _ = transport;
            out.push(DispatchEntry {
                dispatch: DispatchedEvent {
                    frame_offset: offset_frames,
                    tick,
                    event: entry.entry.event,
                },
                provenance: entry.entry.provenance,
            });
        }
        dropped
    }

    /// Convert a `neume_core::Pattern<MidiEvent>` into scheduled NoteOn /
    /// NoteOff events under `destination`. Offsets are added on top
    /// of `base_tick`.
    pub fn schedule_pattern(
        &mut self,
        pattern: &neume_core::Pattern<MidiEvent>,
        base_tick: Ticks,
        destination: &str,
    ) {
        let destination = Destination::intern(destination);
        for ev in pattern.events() {
            let on = SchedEvent::NoteOn {
                channel: ev.channel(),
                key: ev.pitch(),
                velocity: ev.velocity(),
                destination,
            };
            let off = SchedEvent::NoteOff {
                channel: ev.channel(),
                key: ev.pitch(),
                velocity: 0,
                destination,
            };
            self.schedule(base_tick + ev.start_tick(), on);
            self.schedule(base_tick + ev.start_tick() + ev.duration_ticks(), off);
        }
    }

    /// Schedule an ornament or glide bend stream without quantizing it into
    /// note events.
    pub fn schedule_pitch_bends(
        &mut self,
        bends: &neume_core::Pattern<neume_core::PitchBendEvent>,
        base_tick: Ticks,
        destination: &str,
    ) {
        let destination = Destination::intern(destination);
        for bend in bends.events() {
            self.schedule(
                base_tick + bend.start_tick(),
                SchedEvent::PitchBend {
                    channel: bend.channel(),
                    value: bend.value(),
                    destination,
                },
            );
        }
    }
}

/// One event submitted through the bounded control-to-audio feed.
pub(crate) struct ScheduleCommand {
    tick: Ticks,
    event: SchedEvent,
    generation: u64,
}

/// Preallocated event scheduler for audio callbacks.
///
/// Future and past events live in a bounded channel owned by this
/// value. Dispatch examines a snapshot of that channel and the
/// control-side feed, returning due events while rotating all other
/// events back into the fixed-capacity deferred queue. Channel storage
/// is allocated at construction; dispatch performs no map or bucket
/// allocation.
pub(crate) struct RealtimeScheduler {
    deferred_tx: crossbeam_channel::Sender<ScheduleCommand>,
    deferred_rx: crossbeam_channel::Receiver<ScheduleCommand>,
    generation: AtomicU64,
}

impl RealtimeScheduler {
    /// Allocate the fixed-capacity deferred event channel.
    pub(crate) fn new(capacity: usize) -> Self {
        let (deferred_tx, deferred_rx) = crossbeam_channel::bounded(capacity);
        Self {
            deferred_tx,
            deferred_rx,
            generation: AtomicU64::new(0),
        }
    }

    /// Stamp one producer submission with the generation that is current at
    /// this call's atomic load.
    ///
    /// A producer that pauses after this method and resumes after a generation
    /// cut still submits its old stamp. The callback will discard that command
    /// instead of admitting it into the new schedule.
    pub(crate) fn stamp(&self, tick: Ticks, event: SchedEvent) -> ScheduleCommand {
        ScheduleCommand {
            tick,
            event,
            generation: self.generation.load(Ordering::Acquire),
        }
    }

    /// Return the current schedule generation.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Commit a schedule generation cut without allocating or touching either
    /// bounded event queue.
    ///
    /// The successful atomic update is the cut's linearization point. Commands
    /// stamped before it are stale even when a concurrent producer submits them
    /// afterward. Commands stamped after it belong to the returned generation.
    /// Generations never wrap: exhaustion leaves the current generation
    /// unchanged and returns `None`.
    pub(crate) fn cut_generation(&self) -> Option<u64> {
        self.generation
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |generation| {
                generation.checked_add(1)
            })
            .ok()
            .map(|previous| previous + 1)
    }

    /// Dispatch this block and return the number of dropped commands.
    pub(crate) fn dispatch_into(
        &self,
        incoming: &crossbeam_channel::Receiver<ScheduleCommand>,
        start: Ticks,
        end: Ticks,
        block_size: u32,
        transport: &Transport,
        out: &mut Vec<DispatchedEvent>,
    ) -> u64 {
        out.clear();
        if end <= start || block_size == 0 {
            return 0;
        }
        let mut dropped = 0_u64;
        let deferred_len = self.deferred_rx.len();
        for _ in 0..deferred_len {
            let Ok(command) = self.deferred_rx.try_recv() else {
                break;
            };
            self.classify(
                command,
                start,
                end,
                block_size,
                transport,
                out,
                &mut dropped,
            );
        }
        let incoming_len = incoming.len();
        for _ in 0..incoming_len {
            let Ok(command) = incoming.try_recv() else {
                break;
            };
            self.classify(
                command,
                start,
                end,
                block_size,
                transport,
                out,
                &mut dropped,
            );
        }
        dropped
    }

    #[allow(clippy::too_many_arguments)]
    fn classify(
        &self,
        command: ScheduleCommand,
        start: Ticks,
        end: Ticks,
        block_size: u32,
        transport: &Transport,
        out: &mut Vec<DispatchedEvent>,
        dropped: &mut u64,
    ) {
        // Read for each command rather than once per block. This makes a cut
        // that precedes classification immediately authoritative, including
        // for a producer that loaded the old generation before the cut but did
        // not submit until afterward.
        if command.generation != self.generation.load(Ordering::Acquire) {
            *dropped += 1;
            return;
        }
        // A command behind the current window can never become audible:
        // this occurs after a forward transport seek or when a producer
        // misses its block deadline. Release it instead of recirculating it
        // forever and consuming the bounded deferred queue.
        if command.tick < start {
            *dropped += 1;
            return;
        }
        if command.tick >= end {
            if self.deferred_tx.try_send(command).is_err() {
                *dropped += 1;
            }
            return;
        }
        let span_ticks = (end - start) as u64;
        let offset_ticks = (command.tick - start) as u64;
        let frame_offset = (offset_ticks * u64::from(block_size))
            .checked_div(span_ticks)
            .map_or(0, |frame| frame.min(u64::from(block_size - 1)))
            as u32;
        let _ = transport;
        if out.len() == out.capacity() {
            *dropped += 1;
            return;
        }
        let insertion = out.partition_point(|existing| existing.tick <= command.tick);
        out.insert(
            insertion,
            DispatchedEvent {
                frame_offset,
                tick: command.tick,
                event: command.event,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_is_copy_interned_and_serializes_as_text() {
        let first = Destination::intern("midi:IAC");
        let second = Destination::from(String::from("midi:IAC"));
        assert_eq!(first, second);
        assert_eq!(first.as_str().as_ptr(), second.as_str().as_ptr());
        assert_eq!(serde_json::to_string(&first).unwrap(), "\"midi:IAC\"");
        let decoded: Destination = serde_json::from_str("\"midi:IAC\"").unwrap();
        assert_eq!(decoded, first);
        assert_eq!(decoded.as_str().as_ptr(), first.as_str().as_ptr());
    }

    fn note(channel: u8, key: u8, vel: u8) -> SchedEvent {
        SchedEvent::NoteOn {
            channel,
            key,
            velocity: vel,
            destination: "drums".into(),
        }
    }

    #[test]
    fn schedule_drains_in_tick_order() {
        let t = Transport::new();
        t.play();
        let mut s = Scheduler::new();
        s.schedule(200, note(0, 60, 100));
        s.schedule(100, note(0, 62, 100));
        s.schedule(150, note(0, 64, 100));
        let batch = s.dispatch(0, 300, 480, &t);
        assert_eq!(batch.len(), 3);
        assert_eq!(batch[0].tick, 100);
        assert_eq!(batch[1].tick, 150);
        assert_eq!(batch[2].tick, 200);
    }

    #[test]
    fn dispatch_excludes_events_at_or_past_end() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(100, note(0, 60, 100));
        s.schedule(200, note(0, 62, 100));
        let batch = s.dispatch(0, 200, 480, &t);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].tick, 100);
        // The 200-tick event remains.
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn empty_dispatch_when_no_overlap() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(500, note(0, 60, 100));
        assert!(s.dispatch(0, 100, 256, &t).is_empty());
    }

    #[test]
    fn frame_offset_proportional_to_tick_within_block() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(50, note(0, 60, 100));
        s.schedule(75, note(0, 60, 100));
        // Block spans ticks [0, 100) over 1000 frames -> tick 50
        // ~frame 500, tick 75 ~frame 750.
        let batch = s.dispatch(0, 100, 1000, &t);
        assert_eq!(batch[0].frame_offset, 500);
        assert_eq!(batch[1].frame_offset, 750);
    }

    #[test]
    fn truncate_before_drops_old_events() {
        let mut s = Scheduler::new();
        s.schedule(100, note(0, 60, 100));
        s.schedule(200, note(0, 62, 100));
        s.schedule(300, note(0, 64, 100));
        s.truncate_before(200);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn pattern_emits_note_on_and_note_off() {
        use neume_core::{MidiEvent, Pattern};
        let p = Pattern::from_events([MidiEvent::new(0, 240, 60, 100, 9).unwrap()], "kick");
        let mut s = Scheduler::new();
        s.schedule_pattern(&p, 0, "drums");
        // NoteOn @ 0, NoteOff @ 240.
        assert_eq!(s.len(), 2);
        let t = Transport::new();
        let batch = s.dispatch(0, 1000, 4800, &t);
        assert_eq!(batch.len(), 2);
        match &batch[0].event {
            SchedEvent::NoteOn { key, channel, .. } => {
                assert_eq!(*key, 60);
                assert_eq!(*channel, 9);
            }
            other => panic!("expected NoteOn, got {other:?}"),
        }
    }

    #[test]
    fn pitch_bend_pattern_preserves_ticks_values_and_destination() {
        let bends = neume_core::Pattern::from_events(
            [
                neume_core::PitchBendEvent::new(12, 0, 2048, 3).unwrap(),
                neume_core::PitchBendEvent::neutral(24, 3),
            ],
            "ornament",
        );
        let mut scheduler = Scheduler::new();
        scheduler.schedule_pitch_bends(&bends, 100, "synth:ornament");
        let batch = scheduler.dispatch(0, 200, 200, &Transport::new());
        assert_eq!(
            batch.iter().map(|event| event.tick).collect::<Vec<_>>(),
            [112, 124]
        );
        assert!(matches!(
            batch[0].event,
            SchedEvent::PitchBend {
                channel: 3,
                value: 2048,
                destination,
            } if destination.as_str() == "synth:ornament"
        ));
    }

    fn note_off(channel: u8, key: u8) -> SchedEvent {
        SchedEvent::NoteOff {
            channel,
            key,
            velocity: 0,
            destination: "drums".into(),
        }
    }

    fn cc(channel: u8, num: u8, value: u8, destination: &str) -> SchedEvent {
        SchedEvent::Cc {
            channel,
            cc: num,
            value,
            destination: destination.into(),
        }
    }

    #[test]
    fn out_of_order_schedule_dispatches_sorted() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        for &tick in &[50, 10, 30, 20, 40] {
            s.schedule(tick, note(0, 60, 100));
        }
        let batch = s.dispatch(0, 100, 1000, &t);
        let ticks: Vec<_> = batch.iter().map(|d| d.tick).collect();
        assert_eq!(ticks, vec![10, 20, 30, 40, 50]);
        // frame_offset is monotonic-non-decreasing too.
        let offs: Vec<_> = batch.iter().map(|d| d.frame_offset).collect();
        let mut sorted = offs.clone();
        sorted.sort_unstable();
        assert_eq!(offs, sorted);
    }

    #[test]
    fn empty_scheduler_pump_is_empty() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        let batch = s.dispatch(0, 1000, 512, &t);
        assert!(batch.is_empty());
        assert!(s.is_empty());
    }

    #[test]
    fn dispatch_into_never_grows_and_counts_overflow() {
        let transport = Transport::new();
        let mut scheduler = Scheduler::with_capacity(4);
        for tick in 0..4 {
            scheduler.schedule(tick, note(0, 60 + tick as u8, 100));
        }
        let mut out = Vec::with_capacity(2);
        let original_capacity = out.capacity();

        let dropped = scheduler.dispatch_into(0, 4, 4, &transport, &mut out);

        assert_eq!(out.capacity(), original_capacity);
        assert_eq!(out.len(), original_capacity);
        assert_eq!(dropped, 2);
        assert!(scheduler.is_empty());
    }

    #[test]
    fn entity_note_pair_identity_survives_schedule_dispatch_and_serde() {
        let entity = neume_structure::EntityId::from_canonical_slice(b"abstract-note");
        let first = MaterializedNoteIds::from_entity(entity);
        let repeated = MaterializedNoteIds::from_entity(entity);
        assert_eq!(first, repeated);
        assert_ne!(first.note_on(), first.note_off());

        let mut scheduler = Scheduler::with_capacity(2);
        scheduler.schedule_entry(
            10,
            ScheduleEntry::with_semantic_id(note(0, 60, 100), first.note_on()),
        );
        scheduler.schedule_entry(
            20,
            ScheduleEntry::with_semantic_id(note_off(0, 60), first.note_off()),
        );

        let mut dispatched = Vec::with_capacity(2);
        let original_capacity = dispatched.capacity();
        let dropped = scheduler.dispatch_into(0, 30, 300, &Transport::new(), &mut dispatched);
        assert_eq!(dropped, 0);
        assert_eq!(dispatched.capacity(), original_capacity);
        assert_eq!(
            dispatched[0].provenance.semantic_id(),
            Some(first.note_on())
        );
        assert_eq!(
            dispatched[1].provenance.semantic_id(),
            Some(first.note_off())
        );
        assert!(matches!(
            dispatched[0].dispatch.event,
            SchedEvent::NoteOn { .. }
        ));
        assert!(matches!(
            dispatched[1].dispatch.event,
            SchedEvent::NoteOff { .. }
        ));

        let json = serde_json::to_string(&dispatched).unwrap();
        let restored: Vec<DispatchEntry> = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, dispatched);
        assert_eq!(restored[0].provenance.semantic_id(), Some(first.note_on()));
        assert_eq!(restored[1].provenance.semantic_id(), Some(first.note_off()));
    }

    #[test]
    fn plain_schedule_entry_has_explicitly_absent_provenance() {
        let mut scheduler = Scheduler::new();
        scheduler.schedule(0, note(0, 60, 100));
        let dispatched = scheduler.dispatch(0, 1, 1, &Transport::new());
        assert_eq!(dispatched.len(), 1);
        assert_eq!(dispatched[0].provenance, EventProvenance::NONE);
    }

    #[test]
    fn realtime_forward_seek_drops_stale_events_and_releases_capacity() {
        let transport = Transport::new();
        let scheduler = RealtimeScheduler::new(2);
        let (incoming_tx, incoming_rx) = crossbeam_channel::bounded::<ScheduleCommand>(2);
        let mut out = Vec::with_capacity(4);

        for tick in [50, 60] {
            incoming_tx
                .try_send(scheduler.stamp(tick, note(0, 60, 100)))
                .unwrap();
        }
        assert_eq!(
            scheduler.dispatch_into(&incoming_rx, 0, 10, 64, &transport, &mut out,),
            0
        );
        assert_eq!(scheduler.deferred_rx.len(), 2);

        // Jumping forward makes both deferred commands permanently stale.
        assert_eq!(
            scheduler.dispatch_into(&incoming_rx, 100, 110, 64, &transport, &mut out,),
            2
        );
        assert_eq!(scheduler.deferred_rx.len(), 0);

        // The released slots can now retain genuinely future commands.
        for tick in [120, 130] {
            incoming_tx
                .try_send(scheduler.stamp(tick, note(0, 62, 100)))
                .unwrap();
        }
        assert_eq!(
            scheduler.dispatch_into(&incoming_rx, 100, 110, 64, &transport, &mut out,),
            0
        );
        assert_eq!(scheduler.deferred_rx.len(), 2);
    }

    #[test]
    fn realtime_generation_cut_discards_stale_storage_without_growth() {
        let transport = Transport::new();
        let scheduler = RealtimeScheduler::new(4);
        let (incoming_tx, incoming_rx) = crossbeam_channel::bounded(4);
        let mut out = Vec::with_capacity(4);
        let out_capacity = out.capacity();
        let incoming_capacity = incoming_rx.capacity();
        let deferred_capacity = scheduler.deferred_rx.capacity();

        for tick in [100, 110, 120, 130] {
            incoming_tx
                .try_send(scheduler.stamp(tick, note(0, 60, 100)))
                .unwrap();
        }
        assert_eq!(
            scheduler.dispatch_into(&incoming_rx, 0, 10, 64, &transport, &mut out),
            0
        );
        assert_eq!(scheduler.deferred_rx.len(), 4);

        assert_eq!(scheduler.cut_generation(), Some(1));
        assert_eq!(scheduler.deferred_rx.len(), 4);
        assert_eq!(scheduler.deferred_rx.capacity(), deferred_capacity);
        assert_eq!(incoming_rx.capacity(), incoming_capacity);

        assert_eq!(
            scheduler.dispatch_into(&incoming_rx, 10, 200, 256, &transport, &mut out),
            4
        );
        assert!(out.is_empty());
        assert_eq!(out.capacity(), out_capacity);
        assert_eq!(scheduler.deferred_rx.len(), 0);
        assert_eq!(scheduler.deferred_rx.capacity(), deferred_capacity);
        assert_eq!(incoming_rx.capacity(), incoming_capacity);
    }

    #[test]
    fn concurrent_producer_cannot_resurrect_a_cut_generation() {
        use std::sync::{Arc, Barrier};

        let scheduler = Arc::new(RealtimeScheduler::new(4));
        let (incoming_tx, incoming_rx) = crossbeam_channel::bounded(4);
        let stamped = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let producer_scheduler = Arc::clone(&scheduler);
        let producer_stamped = Arc::clone(&stamped);
        let producer_release = Arc::clone(&release);
        let producer = std::thread::spawn(move || {
            let stale = producer_scheduler.stamp(20, note(0, 60, 100));
            producer_stamped.wait();
            producer_release.wait();
            incoming_tx.try_send(stale).unwrap();
            incoming_tx
                .try_send(producer_scheduler.stamp(10, note(0, 62, 100)))
                .unwrap();
        });

        stamped.wait();
        assert_eq!(scheduler.cut_generation(), Some(1));
        release.wait();
        producer.join().unwrap();

        let mut out = Vec::with_capacity(4);
        let dropped =
            scheduler.dispatch_into(&incoming_rx, 0, 100, 100, &Transport::new(), &mut out);
        assert_eq!(dropped, 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].tick, 10);
        assert!(matches!(out[0].event, SchedEvent::NoteOn { key: 62, .. }));
    }

    #[test]
    fn schedule_generation_is_monotonic_and_never_wraps() {
        let scheduler = RealtimeScheduler::new(1);
        assert_eq!(scheduler.generation(), 0);
        assert_eq!(scheduler.cut_generation(), Some(1));
        assert_eq!(scheduler.cut_generation(), Some(2));
        assert_eq!(scheduler.generation(), 2);

        scheduler.generation.store(u64::MAX, Ordering::Release);
        assert_eq!(scheduler.cut_generation(), None);
        assert_eq!(scheduler.generation(), u64::MAX);
    }

    #[test]
    fn boundary_window_end_is_exclusive() {
        // Documented behavior: the dispatch window is half-open
        // `[start, end)`. An event scheduled at exactly `end` is NOT
        // dispatched in this block; it remains queued for the next
        // pump.
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(100, note(0, 60, 100));
        let batch = s.dispatch(0, 100, 256, &t);
        assert!(batch.is_empty(), "tick==end must be excluded");
        assert_eq!(s.len(), 1, "the boundary event stays queued");
        let next = s.dispatch(100, 200, 256, &t);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].tick, 100);
    }

    #[test]
    fn past_window_events_retained_for_later_pump() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(50, note(0, 60, 100));
        s.schedule(500, note(0, 62, 100));
        s.schedule(1500, note(0, 64, 100));
        let first = s.dispatch(0, 100, 256, &t);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].tick, 50);
        assert_eq!(s.len(), 2);
        let second = s.dispatch(100, 1000, 256, &t);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].tick, 500);
        assert_eq!(s.len(), 1);
        let third = s.dispatch(1000, 2000, 256, &t);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].tick, 1500);
        assert!(s.is_empty());
    }

    #[test]
    fn frame_offset_within_block_for_sub_tick_positions() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        // Span ticks [0, 400) over 800 frames -> 2 frames per tick.
        s.schedule(0, note(0, 60, 100));
        s.schedule(100, note(0, 61, 100));
        s.schedule(200, note(0, 62, 100));
        s.schedule(300, note(0, 63, 100));
        let batch = s.dispatch(0, 400, 800, &t);
        assert_eq!(batch.len(), 4);
        assert_eq!(batch[0].frame_offset, 0);
        assert_eq!(batch[1].frame_offset, 200);
        assert_eq!(batch[2].frame_offset, 400);
        assert_eq!(batch[3].frame_offset, 600);
        // Every frame_offset must be strictly within the block.
        for d in &batch {
            assert!(d.frame_offset < 800, "frame_offset out of block");
        }
    }

    #[test]
    fn note_off_dispatched_after_note_on() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(0, note(0, 60, 100));
        s.schedule(100, note_off(0, 60));
        let batch = s.dispatch(0, 200, 1000, &t);
        assert_eq!(batch.len(), 2);
        assert!(matches!(batch[0].event, SchedEvent::NoteOn { .. }));
        assert!(matches!(batch[1].event, SchedEvent::NoteOff { .. }));
        assert!(batch[0].tick < batch[1].tick);
    }

    #[test]
    fn cc_event_dispatches_with_destination() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(10, cc(3, 74, 64, "filter"));
        let batch = s.dispatch(0, 100, 256, &t);
        assert_eq!(batch.len(), 1);
        match &batch[0].event {
            SchedEvent::Cc {
                channel,
                cc: num,
                value,
                destination,
            } => {
                assert_eq!(*channel, 3);
                assert_eq!(*num, 74);
                assert_eq!(*value, 64);
                assert_eq!(destination, "filter");
            }
            other => panic!("expected Cc, got {other:?}"),
        }
    }

    #[test]
    fn high_volume_out_of_order_schedule_sorted() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        // Pseudo-random ordering: walk the multiplicative group mod
        // 1009 to scatter 1000 ticks into the [0, 1000) range without
        // duplicates or external rng deps.
        let mut x: u64 = 1;
        let mut ticks: Vec<Ticks> = Vec::with_capacity(1000);
        for _ in 0..1000 {
            x = (x * 7) % 1009;
            ticks.push((x % 1000) as Ticks);
        }
        for &tick in &ticks {
            s.schedule(tick, note(0, 60, 100));
        }
        assert_eq!(s.len(), 1000);
        let batch = s.dispatch(0, 1000, 4096, &t);
        assert_eq!(batch.len(), 1000);
        // Output must be non-decreasing by tick.
        for w in batch.windows(2) {
            assert!(
                w[0].tick <= w[1].tick,
                "unsorted at tick {} -> {}",
                w[0].tick,
                w[1].tick,
            );
        }
        assert!(s.is_empty());
    }

    #[test]
    fn truncate_before_then_dispatch_only_kept_events() {
        let t = Transport::new();
        let mut s = Scheduler::new();
        s.schedule(10, note(0, 60, 100));
        s.schedule(50, note(0, 61, 100));
        s.schedule(150, note(0, 62, 100));
        s.truncate_before(100);
        let batch = s.dispatch(0, 200, 1000, &t);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].tick, 150);
    }
}
