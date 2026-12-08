//! Parameter-mapping runtime for plugin-instrument tracks.
//!
//! Compiles each `Stmt::ParamMapping { host, param, expr }` declaration
//! from a parsed program into a per-block evaluator. The audio thread
//! samples each evaluator at the start of every audio block and emits
//! a [`PluginEvent::ParamValue`](neume_rt::plugin_host::PluginEvent)
//! into the corresponding plugin host's event queue.
//!
//! Supported expressions:
//!
//! - Numeric scalars (`0.5`, `200ms`, `4dB`) - the value is returned
//!   unchanged on every tick.
//! - `lfo(rate=R, depth=D, center=C, shape=S)` - a periodic oscillator
//!   driven by the transport clock. `rate` is in Hz, `depth` in `[0,
//!   1]` of the parameter's range, `center` in `[0, 1]`. `shape` may
//!   be `sine` (default), `saw`, `triangle`, or `square`.
//! - `ramp(from=F, to=T, over=DUR, repeat=REP)` - linear sweep across
//!   `over` seconds (numbers with a `s`/`ms` unit are honored). When
//!   `repeat` is `true` the ramp wraps back to `from` and starts over;
//!   otherwise it sticks at `to` once it reaches the end.
//! - `automate.lfo(...)` / `automate.ramp(...)` qualified aliases for
//!   the above; these mirror the DSL surface used by `param ... =`.
//!
//! All other expression shapes (mini-notation, transform chains, perform
//! statements, ...) raise a [`ParamRuntimeError`] at compile time so
//! the caller can surface a diagnostic rather than ship a half-working
//! mapping.

use neume_core::{SignalSpec, Ticks};
use neume_dsl::ast::{Expr, KwArg, Stmt};
use neume_rt::plugin_host::PluginHost;
use serde::{Deserialize, Serialize};

/// Errors raised while compiling a parameter-mapping expression.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ParamRuntimeError {
    /// `host` did not resolve to any known track.
    #[error("param mapping host `{0}` does not match any track")]
    UnknownHost(String),
    /// `host` resolved to a track, but the track has no plugin
    /// instrument and so has no parameters.
    #[error("track `{0}` has no plugin instrument; cannot bind param `{1}`")]
    NoInstrument(String, String),
    /// The plugin doesn't expose a parameter with the requested name.
    #[error("plugin on track `{0}` does not expose parameter `{1}`")]
    UnknownParam(String, String),
    /// The expression carried syntax this runtime cannot evaluate.
    #[error("unsupported param-mapping expression for `{host}.{param}`: {detail}")]
    Unsupported {
        /// Owner bus / track name.
        host: String,
        /// Parameter name on the plugin.
        param: String,
        /// Free-form reason.
        detail: String,
    },
}

/// One compiled parameter-mapping declaration.
#[derive(Debug, Clone)]
pub struct ParamMapping {
    /// Absolute track index that owns the plugin instrument.
    pub track_idx: usize,
    /// Plugin parameter id resolved at compile time.
    pub param_id: u32,
    /// Plain `(min, max)` range cached from the plugin at compile
    /// time so the audio thread can rescale without re-querying.
    pub range: (f32, f32),
    /// Compiled evaluator.
    pub evaluator: Evaluator,
    /// Human-readable bus / track name. Surfaced in diagnostics.
    pub host_name: String,
    /// Plugin parameter name. Surfaced in diagnostics.
    pub param_name: String,
}

/// Drum-mod field selector. Identifies which entry of
/// [`crate::track::DrumMods`] a [`DrumModMapping`] writes into.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrumModField {
    /// `tune` / `tune_semis` / `pitch` - semitone offset.
    Tune,
    /// `bright` / `brightness` / `cutoff` - cutoff scale.
    Brightness,
    /// `q` / `resonance` / `reso` - Q scale.
    Resonance,
    /// `decay` / `release` - decay-time scale.
    DecayScale,
    /// `click` / `click_level` / `attack` - click-layer scale.
    ClickLevel,
    /// `noise` / `noise_level` / `snappy` - noise-layer scale.
    NoiseLevel,
    /// `drive` / `saturation` / `sat` - saturator drive scale.
    DriveScale,
    /// `gain` / `level` / `volume` - output gain scale.
    GainScale,
    /// `pan` / `pan_offset` / `position` - additive stereo position.
    PanOffset,
}

impl DrumModField {
    /// Resolve a parameter name (case-insensitive) to its drum-mod
    /// field. Returns `None` when the name is not a known drum field.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "tune" | "tune_semis" | "pitch" => Some(Self::Tune),
            "bright" | "brightness" | "cutoff" => Some(Self::Brightness),
            "q" | "resonance" | "reso" => Some(Self::Resonance),
            "decay" | "release" => Some(Self::DecayScale),
            "click" | "click_level" | "attack" => Some(Self::ClickLevel),
            "noise" | "noise_level" | "snappy" => Some(Self::NoiseLevel),
            "drive" | "saturation" | "sat" => Some(Self::DriveScale),
            "gain" | "level" | "volume" => Some(Self::GainScale),
            "pan" | "pan_offset" | "position" => Some(Self::PanOffset),
            _ => None,
        }
    }

    /// Plausible (min, max) range for this field, used to rescale
    /// LFO / ramp evaluators that are declared in `[0, 1]` units.
    #[must_use]
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Tune => (-24.0, 24.0),
            Self::Brightness | Self::Resonance | Self::DecayScale => (0.1, 4.0),
            Self::ClickLevel | Self::NoiseLevel | Self::GainScale => (0.0, 2.0),
            Self::DriveScale => (0.0, 4.0),
            Self::PanOffset => (-1.0, 1.0),
        }
    }
}

/// One compiled drum-mod mapping declaration.
#[derive(Debug, Clone)]
pub struct DrumModMapping {
    /// Absolute track index of the drum-channel voice that owns this
    /// modifier.
    pub track_idx: usize,
    /// Which field of [`crate::track::DrumMods`] this writes.
    pub field: DrumModField,
    /// Plain (min, max) range used to rescale the evaluator output.
    pub range: (f32, f32),
    /// Compiled evaluator.
    pub evaluator: Evaluator,
    /// Source voice / bus name (for diagnostics).
    pub host_name: String,
    /// Source field name as written in the DSL.
    pub param_name: String,
}

/// A compiled evaluator that produces a parameter value on demand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Evaluator {
    /// Constant value (already in plain parameter units).
    Constant(f32),
    /// Periodic oscillator. `value(t) = center + depth * shape(rate * t)`,
    /// then rescaled from `[-1, 1]` into the parameter's plain range.
    Lfo {
        /// Frequency in Hz.
        rate_hz: f64,
        /// Depth in `[0, 1]` of the parameter range.
        depth: f64,
        /// Center in `[0, 1]` of the parameter range (`0.5` is mid).
        center: f64,
        /// Waveform: `sine`, `saw`, `triangle`, or `square`.
        shape: LfoShape,
    },
    /// Linear ramp over `over_seconds`.
    Ramp {
        /// Starting value (plain parameter units).
        from: f32,
        /// Final value (plain parameter units).
        to: f32,
        /// Ramp duration in seconds; must be positive.
        over_seconds: f64,
        /// `true` to wrap back to `from` after `to`; `false` to clamp
        /// at `to`.
        repeat: bool,
    },
}

/// LFO waveform identifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LfoShape {
    /// Sine wave (default).
    Sine,
    /// Bipolar sawtooth (rising).
    Saw,
    /// Bipolar triangle.
    Triangle,
    /// Bipolar square.
    Square,
}

impl LfoShape {
    const SIGNAL_PERIOD: Ticks = 1_000_000_000;

    fn from_str(s: &str) -> Self {
        match s {
            "saw" => Self::Saw,
            "triangle" | "tri" => Self::Triangle,
            "square" | "sq" => Self::Square,
            _ => Self::Sine,
        }
    }

    fn sample(self, phase: f64) -> f64 {
        let scaled = phase * Self::SIGNAL_PERIOD as f64;
        let tick = if scaled.is_nan() {
            0
        } else if scaled >= Ticks::MAX as f64 {
            Ticks::MAX
        } else if scaled <= Ticks::MIN as f64 {
            Ticks::MIN
        } else {
            scaled.round() as Ticks
        };
        self.signal().sample(tick)
    }

    fn signal(self) -> SignalSpec {
        match self {
            Self::Sine => SignalSpec::Sine {
                period: Self::SIGNAL_PERIOD,
                phase: 0.0,
            },
            Self::Saw => SignalSpec::Saw {
                period: Self::SIGNAL_PERIOD,
            },
            Self::Triangle => SignalSpec::Tri {
                period: Self::SIGNAL_PERIOD,
            },
            Self::Square => SignalSpec::Square {
                period: Self::SIGNAL_PERIOD,
                duty: 0.5,
            },
        }
    }
}

impl Evaluator {
    /// Compile a parsed DSL [`Expr`] into an [`Evaluator`].
    ///
    /// `range` is the plain `(min, max)` range of the plugin parameter
    /// the evaluator will drive; supplied so numeric literals can be
    /// clamped and so the same compiler path can serve both the
    /// load-time `compile` walker and the live `:plugin-map` command.
    ///
    /// Returns a human-readable error string when the expression form
    /// is not supported by the param runtime (e.g. mini-notation,
    /// transform chains, `perform` blocks).
    pub fn from_expr(expr: &Expr, range: (f32, f32)) -> Result<Self, String> {
        compile_expr(expr, range)
    }

    /// Sample the evaluator at transport `t_seconds`. The value is
    /// returned in the plugin parameter's plain `(min, max)` range.
    #[must_use]
    pub fn sample(&self, t_seconds: f64, range: (f32, f32)) -> f32 {
        let (min, max) = range;
        let span = f64::from(max - min);
        match *self {
            Self::Constant(v) => v.clamp(min, max),
            Self::Lfo {
                rate_hz,
                depth,
                center,
                shape,
            } => {
                let phase = t_seconds * rate_hz;
                let raw = shape.sample(phase);
                let normalized = (center + raw * depth).clamp(0.0, 1.0);
                (f64::from(min) + normalized * span) as f32
            }
            Self::Ramp {
                from,
                to,
                over_seconds,
                repeat,
            } => {
                let dur = over_seconds.max(1e-9);
                let raw_pos = t_seconds / dur;
                let pos = if repeat {
                    raw_pos.rem_euclid(1.0)
                } else {
                    raw_pos.clamp(0.0, 1.0)
                };
                from + (to - from) * pos as f32
            }
        }
    }
}

/// Compile every `Stmt::ParamMapping` in `program`. Mapping targets
/// are resolved through `lookup_track` (host bus name -> track index)
/// and `lookup_plugin` (track index -> plugin host).
///
/// Returns one compiled [`ParamMapping`] per successful binding plus a
/// list of [`ParamRuntimeError`]s for any that failed (the runtime
/// surfaces those as diagnostics).
pub fn compile<'a, F, G>(
    program: &neume_dsl::Program,
    lookup_track: F,
    lookup_plugin: G,
) -> (Vec<ParamMapping>, Vec<ParamRuntimeError>)
where
    F: Fn(&str) -> Option<usize>,
    G: Fn(usize) -> Option<&'a dyn PluginHost>,
{
    let (plugin, drum, errors) = compile_split(program, lookup_track, lookup_plugin, |_| false);
    let _ = drum;
    (plugin, errors)
}

/// Like [`compile`] but additionally collects drum-modifier mappings.
/// `is_drum_track(track_idx)` returns `true` when the track is on the
/// drum channel (its `param` declarations may target [`DrumModField`]
/// entries instead of plugin parameters).
pub fn compile_split<'a, F, G, D>(
    program: &neume_dsl::Program,
    lookup_track: F,
    lookup_plugin: G,
    is_drum_track: D,
) -> (
    Vec<ParamMapping>,
    Vec<DrumModMapping>,
    Vec<ParamRuntimeError>,
)
where
    F: Fn(&str) -> Option<usize>,
    G: Fn(usize) -> Option<&'a dyn PluginHost>,
    D: Fn(usize) -> bool,
{
    let mut out = Vec::new();
    let mut drum_out = Vec::new();
    let mut errors = Vec::new();
    for stmt in &program.statements {
        let Stmt::ParamMapping {
            host, param, expr, ..
        } = stmt
        else {
            continue;
        };
        let Some(track_idx) = lookup_track(host) else {
            errors.push(ParamRuntimeError::UnknownHost(host.clone()));
            continue;
        };
        // Drum-channel tracks route the recognised drum-mod field
        // names (tune / bright / decay / ...) to [`DrumModField`]
        // entries instead of plugin parameters. Unrecognised field
        // names on a drum track fall through to the plugin path so
        // diagnostics still surface for typos.
        if is_drum_track(track_idx)
            && let Some(field) = DrumModField::from_name(param)
        {
            let range = field.range();
            let evaluator = match compile_expr(expr, range) {
                Ok(e) => e,
                Err(detail) => {
                    errors.push(ParamRuntimeError::Unsupported {
                        host: host.clone(),
                        param: param.clone(),
                        detail,
                    });
                    continue;
                }
            };
            drum_out.push(DrumModMapping {
                track_idx,
                field,
                range,
                evaluator,
                host_name: host.clone(),
                param_name: param.clone(),
            });
            continue;
        }
        let Some(plugin) = lookup_plugin(track_idx) else {
            errors.push(ParamRuntimeError::NoInstrument(host.clone(), param.clone()));
            continue;
        };
        let Some(param_id) = plugin.lookup_param_id(param) else {
            errors.push(ParamRuntimeError::UnknownParam(host.clone(), param.clone()));
            continue;
        };
        let range = plugin.param_range(param_id).unwrap_or((0.0, 1.0));
        let evaluator = match compile_expr(expr, range) {
            Ok(e) => e,
            Err(detail) => {
                errors.push(ParamRuntimeError::Unsupported {
                    host: host.clone(),
                    param: param.clone(),
                    detail,
                });
                continue;
            }
        };
        out.push(ParamMapping {
            track_idx,
            param_id,
            range,
            evaluator,
            host_name: host.clone(),
            param_name: param.clone(),
        });
    }
    (out, drum_out, errors)
}

fn compile_expr(expr: &Expr, range: (f32, f32)) -> Result<Evaluator, String> {
    match expr {
        Expr::Number { value, .. } => Ok(Evaluator::Constant(*value as f32)),
        Expr::Unary { op, operand } if op == "-" => {
            let inner = compile_expr(operand, range)?;
            match inner {
                Evaluator::Constant(v) => Ok(Evaluator::Constant(-v)),
                _ => Err("unary minus only applies to numeric constants".to_owned()),
            }
        }
        Expr::Call {
            func, args, kwargs, ..
        } => compile_call(func, args, kwargs, range),
        Expr::FieldAccess { obj, field_name } => match obj.as_ref() {
            // `automate.lfo(...)` / `automate.ramp(...)` reach the
            // parser as a FieldAccess wrapping a Call expression.
            Expr::Identifier { name, .. } if name == "automate" => Err(format!(
                "`automate.{field_name}` must be applied as a call, e.g. `automate.{field_name}(...)`"
            )),
            _ => Err(
                "only `automate.lfo` / `automate.ramp` qualified calls are supported".to_owned(),
            ),
        },
        Expr::QualifiedIdent { parts, .. } => {
            // `automate.lfo` as bare ident without call is also rejected.
            Err(format!(
                "`{}` must be a call expression (e.g. `automate.lfo(rate=1.0)`)",
                parts.join(".")
            ))
        }
        other => Err(format!(
            "expression form `{}` is not supported in param mappings",
            expr_kind(other)
        )),
    }
}

fn compile_call(
    func: &str,
    args: &[Expr],
    kwargs: &[KwArg],
    _range: (f32, f32),
) -> Result<Evaluator, String> {
    // `automate.lfo` arrives flattened to func `"automate.lfo"`; bare
    // `lfo` calls work too.
    let head = func.rsplit('.').next().unwrap_or(func);
    match head {
        "lfo" => {
            if !args.is_empty() {
                return Err("`lfo` takes keyword args only (rate, depth, center, shape)".to_owned());
            }
            let mut rate_hz = 1.0_f64;
            let mut depth = 1.0_f64;
            let mut center = 0.5_f64;
            let mut shape = LfoShape::Sine;
            for kw in kwargs {
                match kw.key.as_str() {
                    "rate" | "freq" => rate_hz = extract_number(&kw.value, &kw.key)?,
                    "depth" => depth = extract_number(&kw.value, &kw.key)?.clamp(0.0, 1.0),
                    "center" | "bias" => {
                        center = extract_number(&kw.value, &kw.key)?.clamp(0.0, 1.0);
                    }
                    "shape" => {
                        let s = extract_string(&kw.value, "shape")?;
                        shape = LfoShape::from_str(&s);
                    }
                    other => {
                        return Err(format!("unknown `lfo` kwarg `{other}`"));
                    }
                }
            }
            Ok(Evaluator::Lfo {
                rate_hz,
                depth,
                center,
                shape,
            })
        }
        "ramp" => {
            if !args.is_empty() {
                return Err("`ramp` takes keyword args only (from, to, over, repeat)".to_owned());
            }
            let mut from = 0.0_f32;
            let mut to = 1.0_f32;
            let mut over_seconds = 1.0_f64;
            let mut repeat = false;
            for kw in kwargs {
                match kw.key.as_str() {
                    "from" => from = extract_number(&kw.value, "from")? as f32,
                    "to" => to = extract_number(&kw.value, "to")? as f32,
                    "over" => over_seconds = extract_duration_seconds(&kw.value)?,
                    "repeat" | "loop" => repeat = extract_bool(&kw.value, &kw.key)?,
                    other => {
                        return Err(format!("unknown `ramp` kwarg `{other}`"));
                    }
                }
            }
            Ok(Evaluator::Ramp {
                from,
                to,
                over_seconds,
                repeat,
            })
        }
        other => Err(format!(
            "unsupported function `{other}` in param mapping; expected `lfo` or `ramp`"
        )),
    }
}

fn extract_number(expr: &Expr, name: &str) -> Result<f64, String> {
    match expr {
        Expr::Number { value, .. } => Ok(*value),
        Expr::Unary { op, operand } if op == "-" => extract_number(operand, name).map(|v| -v),
        _ => Err(format!("`{name}` must be a numeric literal")),
    }
}

fn extract_duration_seconds(expr: &Expr) -> Result<f64, String> {
    match expr {
        Expr::Number { value, unit, .. } => match unit.as_str() {
            "" | "s" | "sec" | "seconds" => Ok(*value),
            "ms" => Ok(*value * 1e-3),
            "us" => Ok(*value * 1e-6),
            other => Err(format!("unsupported duration unit `{other}` for `over`")),
        },
        _ => Err("`over` must be a numeric literal with optional time unit".to_owned()),
    }
}

fn extract_string(expr: &Expr, name: &str) -> Result<String, String> {
    match expr {
        Expr::StringLit { value } => Ok(value.clone()),
        Expr::Identifier { name: id, .. } | Expr::Symbol { name: id } => Ok(id.clone()),
        _ => Err(format!("`{name}` must be a string or identifier")),
    }
}

fn extract_bool(expr: &Expr, name: &str) -> Result<bool, String> {
    match expr {
        Expr::Identifier { name: id, .. } | Expr::Symbol { name: id } => match id.as_str() {
            "true" | "yes" | "on" => Ok(true),
            "false" | "no" | "off" => Ok(false),
            other => Err(format!("`{name}` must be true/false; got `{other}`")),
        },
        _ => Err(format!("`{name}` must be a boolean literal")),
    }
}

fn expr_kind(expr: &Expr) -> &'static str {
    match expr {
        Expr::PitchAtom { .. } => "pitch atom",
        Expr::Number { .. } => "number",
        Expr::Fraction { .. } => "fraction",
        Expr::Symbol { .. } => "symbol",
        Expr::MiniString { .. } => "mini-notation string",
        Expr::StringLit { .. } => "string literal",
        Expr::Identifier { .. } => "identifier",
        Expr::Pipe { .. } => "pipe (`|>`)",
        Expr::Compose { .. } => "compose (`>>`)",
        Expr::Stack { .. } => "stack (`||`)",
        Expr::BinOp { .. } => "binary op",
        Expr::Unary { .. } => "unary op",
        Expr::Call { .. } => "function call",
        Expr::FieldAccess { .. } => "field access",
        Expr::Index { .. } => "index",
        Expr::ListExpr { .. } => "list",
        Expr::TupleExpr { .. } => "tuple",
        Expr::QualifiedIdent { .. } => "qualified identifier",
        Expr::If { .. } => "if-expression",
        Expr::Let { .. } => "let-binding",
        Expr::Match { .. } => "match",
        Expr::Hole { .. } => "hole",
        Expr::Do { .. } => "do-block",
        Expr::Quote { .. } => "quote",
        Expr::At { .. } => "at-selector",
        Expr::Perform { .. } => "perform",
        Expr::Branch { .. } => "branch",
        Expr::Commit { .. } => "commit",
        _ => "expression",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_dsl::Span;

    #[test]
    fn constant_evaluator_returns_value_clamped_to_range() {
        let e = Evaluator::Constant(0.7);
        let v = e.sample(0.0, (0.0, 1.0));
        assert!((v - 0.7).abs() < 1e-6);
        let e_over = Evaluator::Constant(1.5);
        assert!((e_over.sample(0.0, (0.0, 1.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn lfo_sine_oscillates_between_zero_and_one() {
        let e = Evaluator::Lfo {
            rate_hz: 1.0,
            depth: 0.5,
            center: 0.5,
            shape: LfoShape::Sine,
        };
        // sample over one period; min/max must hit ~0.0 and ~1.0.
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for i in 0..1000 {
            let t = f64::from(i) / 1000.0;
            let v = e.sample(t, (0.0, 1.0));
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!(lo < 0.05, "lfo sine min too high: {lo}");
        assert!(hi > 0.95, "lfo sine max too low: {hi}");
    }

    #[test]
    fn every_lfo_shape_samples_through_the_signal_algebra() {
        let cases = [
            (LfoShape::Sine, 0.25, 1.0),
            (LfoShape::Saw, 0.0, -1.0),
            (LfoShape::Saw, 0.5, 0.0),
            (LfoShape::Triangle, 0.0, -1.0),
            (LfoShape::Triangle, 0.5, 1.0),
            (LfoShape::Square, 0.0, 1.0),
            (LfoShape::Square, 0.5, -1.0),
        ];
        for (shape, phase, expected) in cases {
            let actual = shape.sample(phase);
            assert!(
                (actual - expected).abs() < 1e-9,
                "{shape:?} at {phase}: expected {expected}, got {actual}"
            );
        }
    }

    #[test]
    fn ramp_linear_interpolates_from_to_over_time() {
        let e = Evaluator::Ramp {
            from: 0.0,
            to: 1.0,
            over_seconds: 1.0,
            repeat: false,
        };
        assert!((e.sample(0.0, (0.0, 1.0)) - 0.0).abs() < 1e-6);
        assert!((e.sample(0.5, (0.0, 1.0)) - 0.5).abs() < 1e-6);
        assert!((e.sample(1.0, (0.0, 1.0)) - 1.0).abs() < 1e-6);
        assert!((e.sample(10.0, (0.0, 1.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ramp_repeat_wraps_back_to_from() {
        let e = Evaluator::Ramp {
            from: 0.0,
            to: 1.0,
            over_seconds: 2.0,
            repeat: true,
        };
        // At t = 0, 2, 4 we're at `from` (mod period).
        for t in &[0.0_f64, 2.0, 4.0] {
            assert!((e.sample(*t, (0.0, 1.0)) - 0.0).abs() < 1e-6);
        }
        // Midway through the period.
        assert!((e.sample(1.0, (0.0, 1.0)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn compile_number_yields_constant() {
        let e = compile_expr(
            &Expr::Number {
                value: 0.25,
                is_float: true,
                unit: String::new(),
            },
            (0.0, 1.0),
        )
        .unwrap();
        match e {
            Evaluator::Constant(v) => assert!((v - 0.25).abs() < 1e-6),
            other => panic!("expected Constant, got {other:?}"),
        }
    }

    #[test]
    fn compile_lfo_with_kwargs_yields_lfo_evaluator() {
        let expr = Expr::Call {
            span: Span::default(),
            func: "lfo".into(),
            args: Vec::new(),
            kwargs: vec![
                KwArg {
                    key: "rate".into(),
                    value: Expr::Number {
                        value: 2.0,
                        is_float: true,
                        unit: String::new(),
                    },
                },
                KwArg {
                    key: "depth".into(),
                    value: Expr::Number {
                        value: 0.3,
                        is_float: true,
                        unit: String::new(),
                    },
                },
                KwArg {
                    key: "shape".into(),
                    value: Expr::StringLit {
                        value: "triangle".into(),
                    },
                },
            ],
        };
        let e = compile_expr(&expr, (0.0, 1.0)).unwrap();
        match e {
            Evaluator::Lfo {
                rate_hz,
                depth,
                shape,
                ..
            } => {
                assert!((rate_hz - 2.0).abs() < 1e-6);
                assert!((depth - 0.3).abs() < 1e-6);
                assert_eq!(shape, LfoShape::Triangle);
            }
            other => panic!("expected Lfo, got {other:?}"),
        }
    }

    #[test]
    fn unsupported_expr_returns_error() {
        let expr = Expr::MiniString {
            source: "bd ~ bd".into(),
        };
        assert!(compile_expr(&expr, (0.0, 1.0)).is_err());
    }

    #[test]
    fn compile_qualified_automate_lfo_call() {
        let expr = Expr::Call {
            span: Span::default(),
            func: "automate.lfo".into(),
            args: Vec::new(),
            kwargs: vec![KwArg {
                key: "rate".into(),
                value: Expr::Number {
                    value: 0.5,
                    is_float: true,
                    unit: String::new(),
                },
            }],
        };
        let e = compile_expr(&expr, (0.0, 1.0)).unwrap();
        assert!(matches!(e, Evaluator::Lfo { .. }));
    }

    #[test]
    fn ramp_with_ms_unit_converts_to_seconds() {
        let expr = Expr::Call {
            span: Span::default(),
            func: "ramp".into(),
            args: Vec::new(),
            kwargs: vec![
                KwArg {
                    key: "from".into(),
                    value: Expr::Number {
                        value: 0.0,
                        is_float: true,
                        unit: String::new(),
                    },
                },
                KwArg {
                    key: "to".into(),
                    value: Expr::Number {
                        value: 1.0,
                        is_float: true,
                        unit: String::new(),
                    },
                },
                KwArg {
                    key: "over".into(),
                    value: Expr::Number {
                        value: 500.0,
                        is_float: true,
                        unit: "ms".into(),
                    },
                },
            ],
        };
        let e = compile_expr(&expr, (0.0, 1.0)).unwrap();
        match e {
            Evaluator::Ramp { over_seconds, .. } => {
                assert!((over_seconds - 0.5).abs() < 1e-6);
            }
            other => panic!("expected Ramp, got {other:?}"),
        }
    }
}
