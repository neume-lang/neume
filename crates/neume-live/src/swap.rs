//! Per-voice schedule deltas and quantized live-swap policy.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use neume_core::ticks::{BAR, Ticks};
use neume_core::{MidiEvent, Pattern};
use neume_dsl::Schedule;

use crate::{Clip, LaunchQuantize, Session};

const UNRECORDED_NANOS: u64 = u64::MAX;
const CLASS_UNCLASSIFIED: u8 = 0;
const CLASS_REJECTED: u8 = 1;
const CLASS_SPARSE: u8 = 2;
const CLASS_FULL_RELOAD: u8 = 3;

/// The final outcome of one accepted editor change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveRevisionClassification {
    /// Parsing, scheduling, preparation, or admission failed, so the audible
    /// last-known-good revision remained active.
    RejectedLastKnownGood,
    /// The edit used an existing per-voice [`ScheduleDelta`].
    Sparse,
    /// The edit required the existing full session and plugin replacement.
    FullReload,
}

impl LiveRevisionClassification {
    fn encoded(self) -> u8 {
        match self {
            Self::RejectedLastKnownGood => CLASS_REJECTED,
            Self::Sparse => CLASS_SPARSE,
            Self::FullReload => CLASS_FULL_RELOAD,
        }
    }

    fn decoded(value: u8) -> Option<Self> {
        match value {
            CLASS_REJECTED => Some(Self::RejectedLastKnownGood),
            CLASS_SPARSE => Some(Self::Sparse),
            CLASS_FULL_RELOAD => Some(Self::FullReload),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct LiveRevisionTimingState {
    started: Instant,
    classification: AtomicU8,
    parse_complete: AtomicU64,
    schedule_complete: AtomicU64,
    delta_prepared: AtomicU64,
    admitted: AtomicU64,
    boundary_committed: AtomicU64,
    rejected: AtomicU64,
}

/// Fixed-size, non-authoritative latency evidence for one live revision.
///
/// The control thread records compiler and admission phases. A clone travels
/// through the existing sparse-swap or full-session command and lets the
/// audio callback record the actual boundary commit with one atomic write.
/// The value owns no program, schedule, delta, session, project, or runtime
/// state.
#[derive(Clone, Debug)]
pub struct LiveRevisionTiming {
    state: Arc<LiveRevisionTimingState>,
}

impl Default for LiveRevisionTiming {
    fn default() -> Self {
        Self::begin()
    }
}

impl LiveRevisionTiming {
    /// Begin evidence collection at edit acceptance.
    #[must_use]
    pub fn begin() -> Self {
        Self {
            state: Arc::new(LiveRevisionTimingState {
                started: Instant::now(),
                classification: AtomicU8::new(CLASS_UNCLASSIFIED),
                parse_complete: AtomicU64::new(UNRECORDED_NANOS),
                schedule_complete: AtomicU64::new(UNRECORDED_NANOS),
                delta_prepared: AtomicU64::new(UNRECORDED_NANOS),
                admitted: AtomicU64::new(UNRECORDED_NANOS),
                boundary_committed: AtomicU64::new(UNRECORDED_NANOS),
                rejected: AtomicU64::new(UNRECORDED_NANOS),
            }),
        }
    }

    /// Record parse completion at an explicit offset from edit acceptance.
    ///
    /// Returns `false` when the phase was already recorded or would violate
    /// monotonic phase order.
    pub fn record_parse_complete_at(&self, at: Duration) -> bool {
        record_first_phase(&self.state.parse_complete, at)
    }

    /// Record parse completion using this evidence value's monotonic clock.
    pub fn record_parse_complete_now(&self) -> bool {
        self.record_parse_complete_at(self.state.started.elapsed())
    }

    /// Record schedule completion at an explicit offset from edit acceptance.
    pub fn record_schedule_complete_at(&self, at: Duration) -> bool {
        record_ordered_phase(
            &self.state.schedule_complete,
            &self.state.parse_complete,
            at,
        )
    }

    /// Record schedule completion using this evidence value's monotonic clock.
    pub fn record_schedule_complete_now(&self) -> bool {
        self.record_schedule_complete_at(self.state.started.elapsed())
    }

    /// Record delta or full-reload preparation at an explicit offset.
    pub fn record_delta_prepared_at(&self, at: Duration) -> bool {
        record_ordered_phase(
            &self.state.delta_prepared,
            &self.state.schedule_complete,
            at,
        )
    }

    /// Record delta or full-reload preparation using the monotonic clock.
    pub fn record_delta_prepared_now(&self) -> bool {
        self.record_delta_prepared_at(self.state.started.elapsed())
    }

    /// Classify an identity edit as sparse without claiming runtime admission.
    pub fn record_sparse_noop_now(&self) -> bool {
        if self.state.delta_prepared.load(Ordering::Acquire) == UNRECORDED_NANOS {
            return false;
        }
        self.state
            .classification
            .compare_exchange(
                CLASS_UNCLASSIFIED,
                CLASS_SPARSE,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// Finalize a rejected-last-known-good outcome.
    ///
    /// Rejected evidence cannot subsequently record admission or a boundary
    /// commit.
    pub fn record_rejected_now(&self) -> bool {
        self.record_rejected_at(self.state.started.elapsed())
    }

    /// Finalize a rejected-last-known-good outcome at an explicit offset.
    pub fn record_rejected_at(&self, at: Duration) -> bool {
        let at_nanos = duration_nanos(at);
        let latest_phase = [
            &self.state.parse_complete,
            &self.state.schedule_complete,
            &self.state.delta_prepared,
            &self.state.admitted,
        ]
        .into_iter()
        .filter_map(|phase| {
            let value = phase.load(Ordering::Acquire);
            (value != UNRECORDED_NANOS).then_some(value)
        })
        .max()
        .unwrap_or(0);
        if at_nanos < latest_phase
            || self.state.boundary_committed.load(Ordering::Acquire) != UNRECORDED_NANOS
        {
            return false;
        }
        if !record_first_phase(&self.state.rejected, at) {
            return false;
        }
        if self
            .state
            .classification
            .compare_exchange(
                CLASS_UNCLASSIFIED,
                CLASS_REJECTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            self.state
                .rejected
                .store(UNRECORDED_NANOS, Ordering::Release);
            return false;
        }
        true
    }

    /// Record successful runtime admission at an explicit offset.
    ///
    /// Only sparse and full-reload work can be admitted.
    pub fn record_admitted_at(
        &self,
        classification: LiveRevisionClassification,
        at: Duration,
    ) -> bool {
        if classification == LiveRevisionClassification::RejectedLastKnownGood
            || self.state.delta_prepared.load(Ordering::Acquire) == UNRECORDED_NANOS
        {
            return false;
        }
        if self
            .state
            .classification
            .compare_exchange(
                CLASS_UNCLASSIFIED,
                classification.encoded(),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }
        if !record_ordered_phase(&self.state.admitted, &self.state.delta_prepared, at) {
            self.state
                .classification
                .store(CLASS_UNCLASSIFIED, Ordering::Release);
            return false;
        }
        true
    }

    /// Record successful runtime admission using the monotonic clock.
    pub fn record_admitted_now(&self, classification: LiveRevisionClassification) -> bool {
        self.record_admitted_at(classification, self.state.started.elapsed())
    }

    /// Convert a failed must-deliver admission into rejected evidence.
    pub(crate) fn reject_failed_admission(&self) {
        if self.state.boundary_committed.load(Ordering::Acquire) != UNRECORDED_NANOS {
            return;
        }
        self.state
            .admitted
            .store(UNRECORDED_NANOS, Ordering::Release);
        self.state.rejected.store(
            duration_nanos(self.state.started.elapsed()),
            Ordering::Release,
        );
        self.state
            .classification
            .store(CLASS_REJECTED, Ordering::Release);
    }

    /// Record the actual audio-boundary commit at an explicit offset.
    ///
    /// The operation is idempotent so a two-step crossfade records only its
    /// first audible boundary.
    pub fn record_boundary_committed_at(&self, at: Duration) -> bool {
        let classification = self.state.classification.load(Ordering::Acquire);
        if !matches!(classification, CLASS_SPARSE | CLASS_FULL_RELOAD) {
            return false;
        }
        record_ordered_phase(&self.state.boundary_committed, &self.state.admitted, at)
    }

    /// Record the actual audio-boundary commit using the monotonic clock.
    pub fn record_boundary_committed_now(&self) -> bool {
        self.record_boundary_committed_at(self.state.started.elapsed())
    }

    /// Materialize immutable evidence once a final classification exists.
    #[must_use]
    pub fn snapshot(&self) -> Option<LiveRevisionTimingSnapshot> {
        let classification =
            LiveRevisionClassification::decoded(self.state.classification.load(Ordering::Acquire))?;
        Some(LiveRevisionTimingSnapshot {
            classification,
            edit_accepted: Duration::ZERO,
            parse_complete: recorded_duration(&self.state.parse_complete),
            schedule_complete: recorded_duration(&self.state.schedule_complete),
            delta_prepared: recorded_duration(&self.state.delta_prepared),
            admitted: recorded_duration(&self.state.admitted),
            boundary_committed: recorded_duration(&self.state.boundary_committed),
            rejected: recorded_duration(&self.state.rejected),
        })
    }
}

fn duration_nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos())
        .unwrap_or(UNRECORDED_NANOS - 1)
        .min(UNRECORDED_NANOS - 1)
}

fn recorded_duration(value: &AtomicU64) -> Option<Duration> {
    let nanos = value.load(Ordering::Acquire);
    (nanos != UNRECORDED_NANOS).then(|| Duration::from_nanos(nanos))
}

fn record_first_phase(slot: &AtomicU64, at: Duration) -> bool {
    slot.compare_exchange(
        UNRECORDED_NANOS,
        duration_nanos(at),
        Ordering::AcqRel,
        Ordering::Acquire,
    )
    .is_ok()
}

fn record_ordered_phase(slot: &AtomicU64, previous: &AtomicU64, at: Duration) -> bool {
    let previous = previous.load(Ordering::Acquire);
    let at = duration_nanos(at);
    if previous == UNRECORDED_NANOS || at < previous {
        return false;
    }
    slot.compare_exchange(UNRECORDED_NANOS, at, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// Immutable timestamps for one classified live revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveRevisionTimingSnapshot {
    /// Final revision outcome.
    pub classification: LiveRevisionClassification,
    /// Edit acceptance, always zero because every other timestamp is an
    /// offset from this phase.
    pub edit_accepted: Duration,
    /// Parse completion when parsing ran.
    pub parse_complete: Option<Duration>,
    /// Schedule completion when scheduling ran.
    pub schedule_complete: Option<Duration>,
    /// Delta or full-reload preparation completion when preparation ran.
    pub delta_prepared: Option<Duration>,
    /// Runtime queue admission when work was accepted.
    pub admitted: Option<Duration>,
    /// Actual audio-boundary commit when admitted work became active.
    pub boundary_committed: Option<Duration>,
    /// Rejection finalization when last-known-good work remained active.
    pub rejected: Option<Duration>,
}

impl LiveRevisionTimingSnapshot {
    /// Derive adjacent phase durations without consulting a wall clock.
    #[must_use]
    pub fn phase_durations(&self) -> LiveRevisionPhaseDurations {
        LiveRevisionPhaseDurations {
            parse: self
                .parse_complete
                .and_then(|end| end.checked_sub(self.edit_accepted)),
            schedule: ordered_difference(self.parse_complete, self.schedule_complete),
            delta_preparation: ordered_difference(self.schedule_complete, self.delta_prepared),
            admission: ordered_difference(self.delta_prepared, self.admitted),
            boundary_commit: ordered_difference(self.admitted, self.boundary_committed),
            total: self
                .rejected
                .or(self.boundary_committed)
                .or(self.admitted)
                .or(self.delta_prepared)
                .or(self.schedule_complete)
                .or(self.parse_complete)
                .and_then(|end| end.checked_sub(self.edit_accepted)),
        }
    }
}

fn ordered_difference(start: Option<Duration>, end: Option<Duration>) -> Option<Duration> {
    start
        .zip(end)
        .and_then(|(start, end)| end.checked_sub(start))
}

/// Adjacent and total phase durations derived from one timing snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveRevisionPhaseDurations {
    /// Edit acceptance through parse completion.
    pub parse: Option<Duration>,
    /// Parse completion through schedule completion.
    pub schedule: Option<Duration>,
    /// Schedule completion through delta or reload preparation.
    pub delta_preparation: Option<Duration>,
    /// Preparation completion through runtime admission.
    pub admission: Option<Duration>,
    /// Runtime admission through the actual audio-boundary commit.
    pub boundary_commit: Option<Duration>,
    /// Edit acceptance through the last recorded phase.
    pub total: Option<Duration>,
}

/// Deterministic nearest-rank p50 and p95 values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveRevisionPercentiles {
    /// Nearest-rank 50th percentile.
    pub p50: Duration,
    /// Nearest-rank 95th percentile.
    pub p95: Duration,
}

/// Per-phase percentile summaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveRevisionPhaseSummary {
    /// Parse latency summary.
    pub parse: Option<LiveRevisionPercentiles>,
    /// Schedule latency summary.
    pub schedule: Option<LiveRevisionPercentiles>,
    /// Delta or full-reload preparation latency summary.
    pub delta_preparation: Option<LiveRevisionPercentiles>,
    /// Runtime admission latency summary.
    pub admission: Option<LiveRevisionPercentiles>,
    /// Admission-to-boundary latency summary.
    pub boundary_commit: Option<LiveRevisionPercentiles>,
}

/// Deterministic aggregate evidence across classified live revisions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveRevisionTimingSummary {
    /// Number of snapshots supplied.
    pub samples: usize,
    /// Number of rejected-last-known-good revisions.
    pub rejected_last_known_good: usize,
    /// Number of sparse revisions.
    pub sparse: usize,
    /// Number of full reloads.
    pub full_reload: usize,
    /// Edit-to-last-phase latency summary.
    pub total: Option<LiveRevisionPercentiles>,
    /// Adjacent phase latency summaries.
    pub phases: LiveRevisionPhaseSummary,
}

impl LiveRevisionTimingSummary {
    /// Summarize snapshots with deterministic nearest-rank percentiles.
    #[must_use]
    pub fn from_snapshots(snapshots: &[LiveRevisionTimingSnapshot]) -> Self {
        let mut summary = Self {
            samples: snapshots.len(),
            ..Self::default()
        };
        let durations = snapshots
            .iter()
            .map(LiveRevisionTimingSnapshot::phase_durations)
            .collect::<Vec<_>>();
        for snapshot in snapshots {
            match snapshot.classification {
                LiveRevisionClassification::RejectedLastKnownGood => {
                    summary.rejected_last_known_good += 1;
                }
                LiveRevisionClassification::Sparse => summary.sparse += 1,
                LiveRevisionClassification::FullReload => summary.full_reload += 1,
            }
        }
        summary.total = duration_percentiles(durations.iter().filter_map(|phase| phase.total));
        summary.phases = LiveRevisionPhaseSummary {
            parse: duration_percentiles(durations.iter().filter_map(|phase| phase.parse)),
            schedule: duration_percentiles(durations.iter().filter_map(|phase| phase.schedule)),
            delta_preparation: duration_percentiles(
                durations.iter().filter_map(|phase| phase.delta_preparation),
            ),
            admission: duration_percentiles(durations.iter().filter_map(|phase| phase.admission)),
            boundary_commit: duration_percentiles(
                durations.iter().filter_map(|phase| phase.boundary_commit),
            ),
        };
        summary
    }
}

fn duration_percentiles(
    samples: impl Iterator<Item = Duration>,
) -> Option<LiveRevisionPercentiles> {
    let mut samples = samples.collect::<Vec<_>>();
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    let p50 = samples[(samples.len() * 50).div_ceil(100) - 1];
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    Some(LiveRevisionPercentiles { p50, p95 })
}

/// The exact event change for one named voice.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceDelta {
    /// Events present before the edit but absent afterwards.
    pub removed: Pattern<MidiEvent>,
    /// Events absent before the edit but present afterwards.
    pub added: Pattern<MidiEvent>,
    before: Option<Pattern<MidiEvent>>,
    after: Option<Pattern<MidiEvent>>,
}

impl VoiceDelta {
    fn between(
        before: Option<&Pattern<MidiEvent>>,
        after: Option<&Pattern<MidiEvent>>,
    ) -> Option<Self> {
        if before == after {
            return None;
        }
        let removed = pattern_difference(before, after, "removed");
        let added = pattern_difference(after, before, "added");
        Some(Self {
            removed,
            added,
            before: before.cloned(),
            after: after.cloned(),
        })
    }

    /// Apply this delta to one voice pattern.
    #[must_use]
    pub fn apply(&self, pattern: Option<&Pattern<MidiEvent>>) -> Option<Pattern<MidiEvent>> {
        // Deltas produced by `diff` retain their exact endpoint. This
        // preserves empty voices and duplicate events, which cannot be
        // reconstructed unambiguously from a symmetric remainder alone.
        if self.before.as_ref() == pattern {
            return self.after.clone();
        }
        let Some(pattern) = pattern else {
            return self.after.clone();
        };
        Some(apply_event_remainder(pattern, &self.removed, &self.added))
    }

    fn invert(&self) -> Self {
        Self {
            removed: Pattern::from_events(self.added.events().iter().copied(), "removed"),
            added: Pattern::from_events(self.removed.events().iter().copied(), "added"),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }
}

/// A sparse schedule edit containing only voices whose patterns changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScheduleDelta {
    /// Per-voice changes, keyed by stable voice name.
    pub per_voice: BTreeMap<String, VoiceDelta>,
}

/// Compute the sparse event delta from `old` to `new`.
#[must_use]
pub fn diff(old: &Schedule, new: &Schedule) -> ScheduleDelta {
    let names: BTreeSet<&str> = old
        .voices
        .keys()
        .chain(new.voices.keys())
        .map(String::as_str)
        .collect();
    let per_voice = names
        .into_iter()
        .filter_map(|name| {
            VoiceDelta::between(old.voices.get(name), new.voices.get(name))
                .map(|delta| (name.to_owned(), delta))
        })
        .collect();
    ScheduleDelta { per_voice }
}

impl ScheduleDelta {
    /// Reverse this edit.
    #[must_use]
    pub fn invert(&self) -> Self {
        Self {
            per_voice: self
                .per_voice
                .iter()
                .map(|(name, delta)| (name.clone(), delta.invert()))
                .collect(),
        }
    }

    /// Compose `self` followed by `later`.
    ///
    /// The groupoid operation is defined for deltas whose intermediate
    /// schedule agrees. Callers obtain those naturally as
    /// `diff(a, b).compose(&diff(b, c))`.
    #[must_use]
    pub fn compose(&self, later: &Self) -> Self {
        let names: BTreeSet<&str> = self
            .per_voice
            .keys()
            .chain(later.per_voice.keys())
            .map(String::as_str)
            .collect();
        let mut per_voice = BTreeMap::new();
        for name in names {
            let early = self.per_voice.get(name);
            let late = later.per_voice.get(name);
            if let (Some(early), Some(late)) = (early, late) {
                debug_assert_eq!(
                    early.after, late.before,
                    "schedule deltas must share an intermediate voice"
                );
            }
            let before = early
                .and_then(|delta| delta.before.as_ref())
                .or_else(|| late.and_then(|delta| delta.before.as_ref()));
            let after = late
                .and_then(|delta| delta.after.as_ref())
                .or_else(|| early.and_then(|delta| delta.after.as_ref()));
            if let Some(delta) = VoiceDelta::between(before, after) {
                per_voice.insert(name.to_owned(), delta);
            }
        }
        Self { per_voice }
    }

    /// `true` when no voice changes.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.per_voice.is_empty()
    }

    /// Stable names of changed voices.
    pub fn changed_voices(&self) -> impl Iterator<Item = &str> {
        self.per_voice.keys().map(String::as_str)
    }

    /// Apply the delta to a schedule while preserving all non-voice fields.
    #[must_use]
    pub fn apply(&self, schedule: &Schedule) -> Schedule {
        let mut result = schedule.clone();
        for (name, delta) in &self.per_voice {
            match delta.apply(result.voices.get(name)) {
                Some(pattern) => {
                    result.voices.insert(name.clone(), pattern);
                }
                None => {
                    result.voices.remove(name);
                }
            }
        }
        result
    }

    /// Apply changed voice patterns to their matching live-session tracks.
    ///
    /// Mixer, routing, effect, plugin, and launcher state remain untouched.
    /// Returns the track indices whose MIDI clips changed.
    pub fn apply_to_session(&self, session: &mut Session) -> Vec<usize> {
        let mut changed = Vec::new();
        for (name, delta) in &self.per_voice {
            let Some((track_index, track)) = session
                .tracks
                .iter_mut()
                .enumerate()
                .find(|(_, track)| track.name == *name)
            else {
                continue;
            };
            let mut track_changed = false;
            for slot in &mut track.clip_slots {
                let Some(Clip::Midi {
                    pattern,
                    loop_ticks,
                    ..
                }) = slot
                else {
                    continue;
                };
                let Some(next) = delta.apply(Some(pattern)) else {
                    continue;
                };
                if *pattern == next {
                    continue;
                }
                *pattern = next;
                if loop_ticks.is_some() {
                    *loop_ticks = Some(ceil_bar(pattern.duration_ticks().max(BAR)));
                }
                track_changed = true;
            }
            if track_changed {
                changed.push(track_index);
            }
        }
        changed
    }

    /// Split this edit into an immediate velocity-ramped transition and
    /// the exact endpoint reached after `over` ticks.
    ///
    /// Events leaving the schedule fade down over their original start
    /// offsets while entering events fade up. The second delta restores
    /// the exact target pattern, so composition is lossless.
    #[must_use]
    pub fn crossfade_steps(&self, over: Ticks) -> (Self, Self) {
        if over <= 0 {
            return (self.clone(), Self::default());
        }

        let mut transition = BTreeMap::new();
        let mut finish = BTreeMap::new();
        for (name, delta) in &self.per_voice {
            let common = pattern_difference(delta.before.as_ref(), Some(&delta.removed), name);
            let fading_out = delta.removed.map(|event| {
                let progress = (event.start_tick() as f64 / over as f64).clamp(0.0, 1.0);
                event.with_velocity(
                    (f64::from(event.velocity()) * (1.0 - progress))
                        .round()
                        .clamp(1.0, 127.0) as u8,
                )
            });
            let fading_in = delta.added.map(|event| {
                let progress = (event.start_tick() as f64 / over as f64).clamp(0.0, 1.0);
                event.with_velocity(
                    (f64::from(event.velocity()) * progress)
                        .round()
                        .clamp(1.0, 127.0) as u8,
                )
            });
            let middle = common.merge(&fading_out).merge(&fading_in);

            if let Some(step) = VoiceDelta::between(delta.before.as_ref(), Some(&middle)) {
                transition.insert(name.clone(), step);
            }
            if let Some(step) = VoiceDelta::between(Some(&middle), delta.after.as_ref()) {
                finish.insert(name.clone(), step);
            }
        }

        (
            Self {
                per_voice: transition,
            },
            Self { per_voice: finish },
        )
    }
}

/// When a live edit becomes audible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapPolicy {
    /// Apply at the next audio block boundary.
    Cut,
    /// Apply on the next selected launch grid boundary.
    Boundary(LaunchQuantize),
    /// Begin immediately and reach the exact edited pattern after `over`
    /// ticks, with removed events fading down and added events fading up.
    Crossfade {
        /// Crossfade duration.
        over: Ticks,
    },
}

impl Default for SwapPolicy {
    fn default() -> Self {
        Self::Boundary(LaunchQuantize::Bar)
    }
}

/// Whether `new` differs from `old` only by applying `delta`.
///
/// This is the TUI's conservative gate: any structural, routing, automation,
/// effect, or plugin-facing difference keeps using the full-session load.
#[must_use]
pub fn session_matches_delta(old: &Session, new: &Session, delta: &ScheduleDelta) -> bool {
    let mut projected = old.clone();
    delta.apply_to_session(&mut projected);
    projected == *new
}

fn pattern_difference(
    left: Option<&Pattern<MidiEvent>>,
    right: Option<&Pattern<MidiEvent>>,
    name: &str,
) -> Pattern<MidiEvent> {
    let Some(left) = left else {
        return Pattern::empty(name);
    };
    let mut remaining: HashMap<MidiEvent, usize> = HashMap::new();
    if let Some(right) = right {
        for event in right.events() {
            *remaining.entry(*event).or_default() += 1;
        }
    }
    Pattern::from_events(
        left.events().iter().copied().filter(|event| {
            let Some(count) = remaining.get_mut(event) else {
                return true;
            };
            if *count == 0 {
                true
            } else {
                *count -= 1;
                false
            }
        }),
        name,
    )
}

fn apply_event_remainder(
    pattern: &Pattern<MidiEvent>,
    removed: &Pattern<MidiEvent>,
    added: &Pattern<MidiEvent>,
) -> Pattern<MidiEvent> {
    let kept = pattern_difference(Some(pattern), Some(removed), &pattern.name);
    kept.merge(added)
}

fn ceil_bar(ticks: Ticks) -> Ticks {
    ((ticks + BAR - 1) / BAR) * BAR
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_cat::theories::schedule_delta as theory;
    use neume_core::MidiEvent;
    use panproto_gat::{GatError, Model, ModelValue, check_model};
    use proptest::prelude::*;
    use std::sync::Arc;

    fn event(pitch: u8) -> MidiEvent {
        MidiEvent::new(i64::from(pitch % 4) * 120, 60, pitch, 100, 0).unwrap()
    }

    fn schedule(voices: &[(&str, &[u8])]) -> Schedule {
        let program = neume_dsl::parse("").expect("empty program parses");
        let mut schedule = neume_dsl::schedule(&program).expect("empty program schedules");
        for (name, pitches) in voices {
            schedule.voices.insert(
                (*name).to_owned(),
                Pattern::from_events(pitches.iter().copied().map(event), *name),
            );
        }
        schedule
    }

    #[test]
    fn diff_is_sparse_by_voice() {
        let old = schedule(&[("a", &[60]), ("b", &[61])]);
        let new = schedule(&[("a", &[60]), ("b", &[62])]);
        let delta = diff(&old, &new);
        assert_eq!(delta.changed_voices().collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(delta.per_voice["b"].removed.events(), &[event(61)]);
        assert_eq!(delta.per_voice["b"].added.events(), &[event(62)]);
    }

    #[test]
    fn live_revision_timing_enforces_phase_and_rejection_laws() {
        let timing = LiveRevisionTiming::begin();
        assert!(!timing.record_schedule_complete_at(Duration::from_millis(1)));
        assert!(timing.record_parse_complete_at(Duration::from_millis(2)));
        assert!(!timing.record_delta_prepared_at(Duration::from_millis(1)));
        assert!(timing.record_schedule_complete_at(Duration::from_millis(5)));
        assert!(timing.record_delta_prepared_at(Duration::from_millis(7)));
        assert!(
            timing
                .record_admitted_at(LiveRevisionClassification::Sparse, Duration::from_millis(8),)
        );
        assert!(timing.record_boundary_committed_at(Duration::from_millis(10)));
        assert!(!timing.record_boundary_committed_at(Duration::from_millis(11)));

        let snapshot = timing.snapshot().expect("accepted evidence is classified");
        assert_eq!(
            snapshot.phase_durations(),
            LiveRevisionPhaseDurations {
                parse: Some(Duration::from_millis(2)),
                schedule: Some(Duration::from_millis(3)),
                delta_preparation: Some(Duration::from_millis(2)),
                admission: Some(Duration::from_millis(1)),
                boundary_commit: Some(Duration::from_millis(2)),
                total: Some(Duration::from_millis(10)),
            }
        );

        let rejected = LiveRevisionTiming::begin();
        assert!(rejected.record_parse_complete_at(Duration::from_millis(3)));
        assert!(rejected.record_rejected_at(Duration::from_millis(4)));
        assert!(!rejected.record_boundary_committed_at(Duration::from_millis(5)));
        let snapshot = rejected
            .snapshot()
            .expect("rejected evidence is classified");
        assert_eq!(
            snapshot.classification,
            LiveRevisionClassification::RejectedLastKnownGood
        );
        assert_eq!(
            snapshot.phase_durations().total,
            Some(Duration::from_millis(4))
        );
    }

    #[test]
    fn live_revision_summary_has_deterministic_nearest_rank_percentiles() {
        let mut snapshots = Vec::new();
        for index in 1..=20 {
            let timing = LiveRevisionTiming::begin();
            let parse = Duration::from_millis(index);
            let schedule = parse + Duration::from_millis(2);
            let prepared = schedule + Duration::from_millis(3);
            assert!(timing.record_parse_complete_at(parse));
            assert!(timing.record_schedule_complete_at(schedule));
            assert!(timing.record_delta_prepared_at(prepared));
            if index == 20 {
                assert!(timing.record_rejected_at(prepared + Duration::from_millis(9)));
            } else {
                let classification = if index == 19 {
                    LiveRevisionClassification::FullReload
                } else {
                    LiveRevisionClassification::Sparse
                };
                assert!(
                    timing.record_admitted_at(classification, prepared + Duration::from_millis(4),)
                );
                assert!(timing.record_boundary_committed_at(prepared + Duration::from_millis(9),));
            }
            snapshots.push(timing.snapshot().expect("fixture is classified"));
        }

        let summary = LiveRevisionTimingSummary::from_snapshots(&snapshots);
        assert_eq!(summary.samples, 20);
        assert_eq!(summary.sparse, 18);
        assert_eq!(summary.full_reload, 1);
        assert_eq!(summary.rejected_last_known_good, 1);
        assert_eq!(
            summary.total,
            Some(LiveRevisionPercentiles {
                p50: Duration::from_millis(24),
                p95: Duration::from_millis(33),
            })
        );
        assert_eq!(
            summary.phases.parse,
            Some(LiveRevisionPercentiles {
                p50: Duration::from_millis(10),
                p95: Duration::from_millis(19),
            })
        );
        assert_eq!(
            summary.phases.schedule.unwrap().p95,
            Duration::from_millis(2)
        );
        assert_eq!(
            summary.phases.delta_preparation.unwrap().p95,
            Duration::from_millis(3)
        );
        assert_eq!(
            summary.phases.admission.unwrap().p95,
            Duration::from_millis(4)
        );
        assert_eq!(
            summary.phases.boundary_commit.unwrap().p95,
            Duration::from_millis(5)
        );
    }

    #[test]
    fn structural_voice_presence_round_trips() {
        let old = schedule(&[("a", &[60])]);
        let new = schedule(&[("b", &[61])]);
        let delta = diff(&old, &new);
        assert_eq!(delta.apply(&old), new);
        assert_eq!(delta.invert().apply(&new), old);
    }

    #[test]
    fn applying_one_voice_preserves_sibling_live_clips() {
        let old_program =
            neume_dsl::parse("voice a on default = \"60\"\nvoice b on default = \"62\"\n")
                .expect("old parses");
        let new_program =
            neume_dsl::parse("voice a on default = \"60\"\nvoice b on default = \"64\"\n")
                .expect("new parses");
        let old_schedule = neume_dsl::schedule(&old_program).expect("old schedules");
        let new_schedule = neume_dsl::schedule(&new_program).expect("new schedules");
        let delta = diff(&old_schedule, &new_schedule);
        let mut live = crate::from_program(&old_program, "old").expect("old session");
        let expected = crate::from_program(&new_program, "new").expect("new session");
        // Session names are host labels, not musical structure.
        live.name = expected.name.clone();
        let sibling_before = live.tracks[0].clip_slots.clone();

        let changed = delta.apply_to_session(&mut live);

        assert_eq!(changed, vec![1]);
        assert_eq!(live.tracks[0].clip_slots, sibling_before);
        assert_eq!(live, expected);
        assert!(session_matches_delta(
            &crate::from_program(&old_program, "same").unwrap(),
            &crate::from_program(&new_program, "same").unwrap(),
            &delta,
        ));
    }

    #[test]
    fn structural_session_edit_rejects_delta_path() {
        let old_program = neume_dsl::parse("voice a on default = \"60\"\n").unwrap();
        let new_program =
            neume_dsl::parse("voice a on default = \"60\"\nvoice b on default = \"62\"\n").unwrap();
        let old_schedule = neume_dsl::schedule(&old_program).unwrap();
        let new_schedule = neume_dsl::schedule(&new_program).unwrap();
        let delta = diff(&old_schedule, &new_schedule);
        let old_session = crate::from_program(&old_program, "same").unwrap();
        let new_session = crate::from_program(&new_program, "same").unwrap();
        assert!(!session_matches_delta(&old_session, &new_session, &delta));
    }

    #[test]
    fn editing_only_a_stateful_cc_mapping_uses_a_full_reload() {
        const SCORE: &str = r#"voice a on default = "60"
input knobs : midi 'Controller'
route knobs cc 74 -> default.feedback using curve
"#;
        let old = neume_dsl::parse(&format!(
            "{SCORE}curve(previous: Integer, input: Integer) = (previous, input)\n"
        ))
        .unwrap();
        let new = neume_dsl::parse(&format!(
            "{SCORE}curve(previous: Integer, input: Integer) = (input, previous)\n"
        ))
        .unwrap();
        let old_schedule = neume_dsl::schedule(&old).unwrap();
        let new_schedule = neume_dsl::schedule(&new).unwrap();
        let delta = diff(&old_schedule, &new_schedule);
        assert!(delta.is_identity());
        let old_session = crate::from_program(&old, "same").unwrap();
        let new_session = crate::from_program(&new, "same").unwrap();
        assert!(!session_matches_delta(&old_session, &new_session, &delta));
        assert_eq!(new_session.routes[0].cc_state, 0);
    }

    #[test]
    fn crossfade_steps_ramp_velocities_then_reach_endpoint() {
        let old = schedule(&[("voice", &[60, 61])]);
        let new = schedule(&[("voice", &[62, 63])]);
        let delta = diff(&old, &new);

        let (transition, finish) = delta.crossfade_steps(480);
        let middle = transition.apply(&old);

        assert_ne!(middle, old);
        assert_ne!(middle, new);
        assert!(
            middle.voices["voice"]
                .events()
                .iter()
                .any(|event| event.velocity() < 100)
        );
        assert_eq!(finish.apply(&middle), new);
    }

    fn model_index(args: &[ModelValue], at: usize, operation: &str) -> Result<usize, GatError> {
        match args.get(at) {
            Some(ModelValue::Int(index)) if *index >= 0 => Ok(*index as usize),
            other => Err(GatError::ModelError(format!(
                "{operation}: expected non-negative index at {at}, got {other:?}"
            ))),
        }
    }

    #[test]
    fn finite_schedule_delta_model_passes_check_model() {
        let schedules = Arc::new(vec![
            schedule(&[("voice", &[])]),
            schedule(&[("voice", &[60])]),
            schedule(&[("voice", &[61])]),
            schedule(&[("voice", &[60, 61])]),
        ]);
        let mut unique_deltas = Vec::new();
        for old in schedules.iter() {
            for new in schedules.iter() {
                let delta = diff(old, new);
                if !unique_deltas.contains(&delta) {
                    unique_deltas.push(delta);
                }
            }
        }
        let deltas = Arc::new(unique_deltas);
        let mut model = Model::new("finite schedule deltas");
        model.add_sort(
            theory::SCHEDULE,
            (0..schedules.len())
                .map(|index| ModelValue::Int(index as i64))
                .collect(),
        );
        model.add_sort(
            theory::DELTA,
            (0..deltas.len())
                .map(|index| ModelValue::Int(index as i64))
                .collect(),
        );

        let diff_schedules = schedules.clone();
        let diff_deltas = deltas.clone();
        model.add_op(theory::DIFF, move |args| {
            let old = model_index(args, 0, theory::DIFF)?;
            let new = model_index(args, 1, theory::DIFF)?;
            let delta = diff(
                diff_schedules.get(old).ok_or_else(|| {
                    GatError::ModelError(format!("diff: schedule {old} out of range"))
                })?,
                diff_schedules.get(new).ok_or_else(|| {
                    GatError::ModelError(format!("diff: schedule {new} out of range"))
                })?,
            );
            let index = diff_deltas
                .iter()
                .position(|candidate| candidate == &delta)
                .ok_or_else(|| GatError::ModelError("diff result outside carrier".to_owned()))?;
            Ok(ModelValue::Int(index as i64))
        });

        let apply_schedules = schedules.clone();
        let apply_deltas = deltas.clone();
        model.add_op(theory::APPLY, move |args| {
            let delta = model_index(args, 0, theory::APPLY)?;
            let schedule = model_index(args, 1, theory::APPLY)?;
            let result = apply_deltas
                .get(delta)
                .ok_or_else(|| GatError::ModelError(format!("apply: delta {delta} out of range")))?
                .apply(apply_schedules.get(schedule).ok_or_else(|| {
                    GatError::ModelError(format!("apply: schedule {schedule} out of range"))
                })?);
            let index = apply_schedules
                .iter()
                .position(|candidate| candidate == &result)
                .ok_or_else(|| GatError::ModelError("apply result outside carrier".to_owned()))?;
            Ok(ModelValue::Int(index as i64))
        });

        let invert_deltas = deltas.clone();
        model.add_op(theory::INVERT, move |args| {
            let delta = model_index(args, 0, theory::INVERT)?;
            let result = invert_deltas
                .get(delta)
                .ok_or_else(|| GatError::ModelError(format!("invert: delta {delta} out of range")))?
                .invert();
            let index = invert_deltas
                .iter()
                .position(|candidate| candidate == &result)
                .ok_or_else(|| GatError::ModelError("inverse outside carrier".to_owned()))?;
            Ok(ModelValue::Int(index as i64))
        });

        let compose_deltas = deltas;
        model.add_op(theory::COMPOSE, move |args| {
            let early = model_index(args, 0, theory::COMPOSE)?;
            let late = model_index(args, 1, theory::COMPOSE)?;
            let result = compose_deltas
                .get(early)
                .ok_or_else(|| {
                    GatError::ModelError(format!("compose: delta {early} out of range"))
                })?
                .compose(compose_deltas.get(late).ok_or_else(|| {
                    GatError::ModelError(format!("compose: delta {late} out of range"))
                })?);
            let index = compose_deltas
                .iter()
                .position(|candidate| candidate == &result)
                .ok_or_else(|| GatError::ModelError("composition outside carrier".to_owned()))?;
            Ok(ModelValue::Int(index as i64))
        });

        let violations =
            check_model(&model, &theory::theory()).expect("schedule delta model evaluates");
        assert!(
            violations.is_empty(),
            "schedule delta law violations: {violations:?}"
        );
    }

    proptest! {
        #[test]
        fn groupoid_laws_hold(
            a in prop::collection::btree_set(48u8..72, 0..6),
            b in prop::collection::btree_set(48u8..72, 0..6),
            c in prop::collection::btree_set(48u8..72, 0..6),
        ) {
            let av: Vec<u8> = a.into_iter().collect();
            let bv: Vec<u8> = b.into_iter().collect();
            let cv: Vec<u8> = c.into_iter().collect();
            let sa = schedule(&[("voice", &av)]);
            let sb = schedule(&[("voice", &bv)]);
            let sc = schedule(&[("voice", &cv)]);
            let ab = diff(&sa, &sb);
            let bc = diff(&sb, &sc);

            prop_assert_eq!(ab.apply(&sa), sb.clone());
            prop_assert_eq!(ab.invert(), diff(&sb, &sa));
            prop_assert_eq!(ab.invert().apply(&sb), sa.clone());
            prop_assert_eq!(ab.compose(&bc), diff(&sa, &sc));
            prop_assert_eq!(ab.compose(&bc).apply(&sa), sc);
            prop_assert!(diff(&sa, &sa).is_identity());
        }
    }
}
