//! Resolve score routes before playback. The worklet only looks up prepared
//! transitions and applies their lanes, in the compiler's column order.

#[cfg(any(target_family = "wasm", test))]
use super::SEND_MUTE_FLOOR_DB;
use super::{Deserialize, LoopMixer, Program, Serialize, Stmt, Target};
use neume_dsl::ast::{AttrValue, RouteFilter, RouteTarget};
#[cfg(any(target_family = "wasm", test))]
use neume_dsl::schedule::MIDI_CC_VALUES;
use neume_dsl::{PerformanceMacroTable, Schedule};
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct MidiPlan {
    tables: BTreeMap<String, PerformanceMacroTable>,
    maps: BTreeMap<String, Vec<u8>>,
    routes: Vec<Route>,
}

#[derive(Serialize, Deserialize)]
struct Route {
    source: String,
    port: String,
    name: Option<String>,
    mapping: Option<String>,
    gestures: Vec<Gesture>,
    outputs: Vec<usize>,
    #[cfg(any(target_family = "wasm", test))]
    #[serde(skip)]
    state: u8,
}

#[derive(Serialize, Deserialize)]
struct Gesture {
    label: String,
    cc: u8,
    channel: Option<u8>,
    downbeat: bool,
}

fn input(program: &Program, source: &str) -> Result<(String, Option<u8>), String> {
    for stmt in &program.statements {
        match stmt {
            Stmt::InputDecl {
                name,
                port,
                channel,
                ..
            } if name == source => return Ok((port.clone(), *channel)),
            Stmt::DeviceDecl { name, attrs, .. } if name == source => {
                let mut port = String::new();
                let mut channel = None;
                for attr in attrs {
                    match (attr.key.as_str(), &attr.value) {
                        ("midi", AttrValue::String(s) | AttrValue::Bare(s)) => port.clone_from(s),
                        ("channel", AttrValue::Integer(n)) => {
                            channel = Some(
                                u8::try_from(*n)
                                    .map_err(|_| format!("Invalid MIDI channel for '{name}'."))?,
                            );
                        }
                        _ => {}
                    }
                }
                return Ok((port, channel));
            }
            _ => {}
        }
    }
    Err(format!("Unknown MIDI input '{source}'."))
}

fn gesture(
    filter: &RouteFilter,
    input: Option<u8>,
    label: String,
    downbeat: bool,
) -> Result<Gesture, String> {
    let RouteFilter::Cc {
        number: cc @ 0..=127,
        channel,
    } = *filter
    else {
        return Err(
            "Live mix accepts MIDI CC routes. Use the native session for other input events."
                .into(),
        );
    };
    if input.zip(channel).is_some_and(|(a, b)| a != b)
        || channel.or(input).is_some_and(|ch| !(1..=16).contains(&ch))
    {
        return Err(format!("Check the input and route channels for CC {cc}."));
    }
    Ok(Gesture {
        label,
        cc,
        channel: channel.or(input),
        downbeat,
    })
}

impl LoopMixer {
    fn destination(&self, target: &RouteTarget) -> Result<usize, String> {
        let RouteTarget::Param { host, name } = target else {
            return Err("Live mix routes need a delay feedback or send level. Use the native session for scenes and other destinations.".into());
        };
        let mut matches = self
            .plan
            .controls
            .iter()
            .enumerate()
            .filter(|(_, control)| {
                &control.host == host
                    && (control.parameter == *name
                        || (name == "feedback" && matches!(control.target, Target::Insert { .. })))
            });
        if let Some((index, _)) = matches.next() {
            if matches.next().is_none() {
                return Ok(index);
            }
            return Err(format!(
                "Ambiguous Live mix target {host}.'{name}'. Specify the insert slot or send occurrence."
            ));
        }
        // A numbered send selects among repeated taps to the same return.
        if let Some((send, number)) = name.rsplit_once('.')
            && send.starts_with("send.")
            && let Ok(n) = number.parse::<usize>()
            && n > 0
            && let Some((index, _)) = self
                .plan
                .controls
                .iter()
                .enumerate()
                .filter(|(_, control)| &control.host == host && control.parameter == send)
                .nth(n - 1)
        {
            return Ok(index);
        }
        Err(format!(
            "No Live mix control {host}.'{name}'. Use a delay's 'feedback' or a source's 'send.RETURN'."
        ))
    }

    pub(crate) fn bind_midi(&mut self, program: &Program, score: &Schedule) -> Result<(), String> {
        let mut plan = MidiPlan::default();
        for stmt in &program.statements {
            let route = match stmt {
                Stmt::PerformanceRouteDecl {
                    source,
                    name,
                    controls,
                    outputs,
                    ..
                } => {
                    if controls.iter().any(|g| g.cv.is_some()) {
                        return Err(
                            "Use a MIDI CC for Live mix. CV inputs need the native session.".into(),
                        );
                    }
                    let (port, channel) = input(program, source)?;
                    let table = score
                        .performance_macros
                        .get(name)
                        .ok_or_else(|| format!("Missing macro '{name}'."))?;
                    let gestures = controls
                        .iter()
                        .map(|g| gesture(&g.filter, channel, g.gesture.clone(), g.on_downbeat()))
                        .collect::<Result<_, _>>()?;
                    let mut indices = Vec::new();
                    for lane in &table.lanes {
                        let out = outputs
                            .iter()
                            .find(|o| &o.lane == lane)
                            .ok_or_else(|| format!("Unbound lane '{lane}'."))?;
                        let index = self.destination(&out.target)?;
                        if indices.contains(&index) {
                            return Err(format!(
                                "Two lanes in '{name}' address the same Live mix control."
                            ));
                        }
                        indices.push(index);
                    }
                    plan.tables
                        .entry(name.clone())
                        .or_insert_with(|| (**table).clone());
                    Route {
                        source: source.clone(),
                        port,
                        name: Some(name.clone()),
                        mapping: None,
                        gestures,
                        outputs: indices,
                        #[cfg(any(target_family = "wasm", test))]
                        state: 0,
                    }
                }
                Stmt::RouteDecl {
                    source,
                    filter,
                    target,
                    mapping,
                    ..
                } => {
                    let (port, channel) = input(program, source)?;
                    let index = self.destination(target)?;
                    let g = gesture(filter, channel, String::new(), false)?;
                    if let Some(key) = mapping
                        && !plan.maps.contains_key(key)
                    {
                        let map = score
                            .midi_cc_maps
                            .get(key)
                            .map(|v| v.to_vec())
                            .or_else(|| score.midi_cc_transitions.get(key).map(|v| v.to_vec()))
                            .ok_or_else(|| format!("Missing MIDI mapping '{key}'."))?;
                        plan.maps.insert(key.clone(), map);
                    }
                    Route {
                        source: source.clone(),
                        port,
                        name: None,
                        mapping: mapping.clone(),
                        gestures: vec![g],
                        outputs: vec![index],
                        #[cfg(any(target_family = "wasm", test))]
                        state: 0,
                    }
                }
                _ => continue,
            };
            plan.routes.push(route);
        }
        self.plan.midi = plan;
        Ok(())
    }

    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn reset_routes(&mut self) {
        for route in &mut self.plan.midi.routes {
            route.state = 0;
        }
    }

    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn knob(&mut self, index: usize, cc: u8) -> Option<f32> {
        if !cc.is_ascii() {
            return None;
        }
        let fraction = f32::from(cc) / 127.0;
        let level = match self.plan.controls.get(index)?.target {
            Target::TrackSend { .. } | Target::GroupSend { .. } if cc == 0 => SEND_MUTE_FLOOR_DB,
            Target::TrackSend { .. } | Target::GroupSend { .. } => 20.0 * fraction.log10(),
            _ => fraction * 0.97,
        };
        self.adjust(index, level).then_some(level)
    }

    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn receive(
        &mut self,
        binding: usize,
        gesture: usize,
        cc: u8,
        levels: &mut [f32; neume_dsl::MAX_PERFORMANCE_LANES],
    ) -> Option<usize> {
        if !cc.is_ascii() {
            return None;
        }
        let plan = &mut self.plan.midi;
        let route = plan.routes.get_mut(binding)?;
        let g = route.gestures.get(gesture)?;
        let mut values = [0; neume_dsl::MAX_PERFORMANCE_LANES];
        let len = route.outputs.len();
        if len == 0 || len > values.len() {
            return None;
        }
        if let Some(name) = &route.name {
            let (next, lanes) = plan.tables.get(name)?.step(&g.label, route.state, cc)?;
            if lanes.len() != len {
                return None;
            }
            values.get_mut(..len)?.copy_from_slice(lanes);
            route.state = next;
        } else if let Some(name) = &route.mapping {
            let map = plan.maps.get(name)?;
            let offset = usize::from(cc);
            if map.len() == MIDI_CC_VALUES {
                values[0] = map[offset];
            } else {
                let i = (usize::from(route.state) * MIDI_CC_VALUES + offset) * 2;
                values[0] = *map.get(i)?;
                route.state = *map.get(i + 1)?;
            }
        } else {
            values[0] = cc;
        }
        for lane in 0..len {
            levels[lane] = self.knob(self.plan.midi.routes[binding].outputs[lane], values[lane])?;
        }
        Some(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::render;

    const EXAMPLE: &str = include_str!("../../../../examples/workbench/echoes-and-room.neu");

    fn prepare(source: &str) -> Result<LoopMixer, String> {
        let program = neume_dsl::parse(source).unwrap();
        let score = neume_standard::standard()
            .unwrap()
            .schedule(&program)
            .unwrap();
        let plan = render(&program, &score, 16000, true)?.mix.unwrap();
        let wire = serde_json::to_vec(&plan).unwrap();
        LoopMixer::build(16000.0, serde_json::from_slice(&wire).unwrap())
    }

    #[test]
    fn one_knob_controls_two_lanes_in_compiler_order() {
        let mut mixer = prepare(EXAMPLE).unwrap();
        let mut levels = [0.; neume_dsl::MAX_PERFORMANCE_LANES];
        assert_eq!(mixer.plan.midi.routes[0].outputs, [1, 0]);
        assert_eq!(mixer.receive(0, 0, 0, &mut levels), Some(2));
        assert!(levels[0].abs() < 1e-6 && levels[1].abs() < 1e-6);
        mixer.receive(0, 0, 127, &mut levels).unwrap();
        assert!((levels[0] + 90.).abs() < 1e-6 && (levels[1] - 0.97 * 96. / 127.).abs() < 1e-6);
        assert_eq!(mixer.receive(0, 0, 128, &mut levels), None);
        assert_eq!(mixer.receive(0, 1, 1, &mut levels), None);
    }

    #[test]
    fn state_is_shared_between_gestures_but_local_to_each_binding() {
        let mut source = EXAMPLE.split("spread(").next().unwrap().to_string();
        source.push_str("step(s: Bool, g: <hold, play>, cc: Integer) = match g with\n    :hold -> ({tail=0}, cc > 64)\n    :play -> ({tail=if s then 127 else 0}, s)\nmacro latch using step over [false, true]\ninput knobs : midi 'pad' channel 3\n");
        source.push_str(&"route knobs -> macro latch where\n    cc 20 -> :hold\n    cc 21 -> :play on downbeat\n    tail -> answer.'feedback'\n".repeat(2));
        let mut mixer = prepare(&source).unwrap();
        let route = &mixer.plan.midi.routes[0];
        assert_eq!(route.gestures[0].channel, Some(3));
        assert!(route.gestures[1].downbeat);
        let mut levels = [0.; neume_dsl::MAX_PERFORMANCE_LANES];
        mixer.receive(0, 0, 90, &mut levels).unwrap();
        mixer.receive(0, 1, 0, &mut levels).unwrap();
        assert!((levels[0] - 0.97).abs() < 1e-6);
        mixer.receive(1, 1, 0, &mut levels).unwrap();
        assert!(levels[0].abs() < 1e-6);
        mixer.reset_routes();
        mixer.receive(0, 1, 0, &mut levels).unwrap();
        assert!(levels[0].abs() < 1e-6);
    }

    #[test]
    fn direct_cc_routes_resolve_return_feedback_and_repeated_taps() {
        let base = EXAMPLE
            .split("spread(")
            .next()
            .unwrap()
            .replace("reverb decay_s=1.8", "delay feedback=0.2");
        let mut source = format!(
            "{base}send answer -> room amount=-22\ninput keys : midi 'keys'\nreverse_cc(cc: Integer) = 127 - cc\nroute keys cc 23 -> room.'feedback' using reverse_cc\nroute keys cc 24 -> answer.'send.room.2'\n"
        );
        let mut mixer = prepare(&source).unwrap();
        assert_eq!(mixer.plan.midi.routes[1].outputs, [2]);
        let mut levels = [0.; neume_dsl::MAX_PERFORMANCE_LANES];
        mixer.receive(0, 0, 0, &mut levels).unwrap();
        assert!((levels[0] - 0.97).abs() < 1e-6);
        source.push_str("route keys cc 25 -> answer.'send.room'\n");
        assert!(prepare(&source).err().unwrap().contains("Ambiguous"));
        assert!(
            prepare(&source.replace("'send.room'", "'send.hall'"))
                .err()
                .unwrap()
                .contains("No Live mix")
        );
    }
}
