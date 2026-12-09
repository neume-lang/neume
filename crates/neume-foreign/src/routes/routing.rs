//! Typed routing routes over [`neume_bus::TypedBus`] and
//! [`neume_bus::PortKind`].
//!
//! Native identities and voice attachments remain separate from wiring
//! diagrams. Neume target buses project to typed sinks. Tidal contributes only
//! explicit, constant SuperDirt `orbit` destinations, represented as OSC
//! sinks. Projection expressions, dynamic orbit patterns, and target
//! connections that would have to be invented are rejected.

use std::collections::{BTreeMap, BTreeSet};

use neume_bus::{PortKind, TypedBus};
use neume_core::ticks::BAR;
use neume_dsl::ast::{AttrEntry, BusBody, Expr, Program, Span, Stmt};

use crate::Language;
use crate::bridges::tidal_controls::control_to_param_automation_named;
use crate::bridges::tidal_full::{
    ChannelKind, TidalConnection, connections_to_tidal_source, tidal_to_connections,
};
use crate::views::tidal_view;

use super::score::{Projection, ScoreRouteError, ScoreSource, TranslationPolicy};

/// Existing typed wiring diagrams plus native voice-to-bus attachments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoutingFocus {
    /// Typed bus values keyed by native bus identity.
    pub buses: BTreeMap<String, TypedBus>,
    /// Native voice or connection identity mapped to a bus identity.
    pub voice_routes: BTreeMap<String, String>,
}

/// Source-order carrier for Neume state outside the selected routing focus.
#[derive(Clone, Debug, PartialEq)]
pub enum NeumeRoutingItem {
    /// Statement with no routing construct selected by this route.
    Retained(Box<Stmt>),
    /// Target-bus position with target-specific metadata retained.
    Bus {
        /// Bus identity.
        name: String,
        /// Original target kind used to validate retained metadata.
        original_kind: PortKind,
        /// Ordered native bus attributes.
        attrs: Vec<AttrEntry>,
        /// Plugin selector outside [`TypedBus`].
        plugin: Option<String>,
        /// Plugin preset outside [`TypedBus`].
        preset: Option<String>,
    },
    /// Voice position with its musical body retained independently.
    Voice {
        /// Voice identity.
        name: String,
        /// Native musical body.
        body: Box<Expr>,
    },
}

/// State retained outside typed routing syntax.
#[derive(Clone, Debug, Default)]
pub struct RoutingComplement {
    /// Exact source for every visited routing language.
    pub layouts: BTreeMap<Language, ScoreSource>,
    /// Ordered Neume program skeleton with selected routing values removed.
    pub neume_items: Vec<NeumeRoutingItem>,
    /// Tidal connections with selected `orbit` controls removed.
    pub tidal_connections: Vec<TidalConnection>,
    /// Native Tidal tempo retained independently of output routing.
    pub tidal_bpm: Option<f64>,
}

impl PartialEq for RoutingComplement {
    fn eq(&self, other: &Self) -> bool {
        self.layouts == other.layouts
            && self.neume_items == other.neume_items
            && connections_to_tidal_source(&self.tidal_connections)
                == connections_to_tidal_source(&other.tidal_connections)
            && self.tidal_bpm == other.tidal_bpm
    }
}

/// Native routing source plus its typed complement.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutingDocument {
    /// Concrete source language.
    pub language: Language,
    /// Native text carrier.
    pub source: ScoreSource,
    /// State outside the selected routing graph.
    pub complement: RoutingComplement,
}

impl RoutingDocument {
    /// Construct a textual routing document.
    #[must_use]
    pub fn text(
        language: Language,
        source: impl Into<String>,
        complement: RoutingComplement,
    ) -> Self {
        Self {
            language,
            source: ScoreSource::text(source),
            complement,
        }
    }

    fn text_source(&self) -> Result<&str, ScoreRouteError> {
        self.source.as_text().ok_or(ScoreRouteError::WrongCarrier {
            language: self.language,
            expected: "text",
            actual: "binary",
        })
    }
}

/// Partial semantic lens for typed routing.
pub trait RoutingSemanticLens {
    /// Project native routing syntax into typed buses and attachments.
    fn project(
        &self,
        document: &RoutingDocument,
    ) -> Result<Projection<RoutingFocus, RoutingComplement>, ScoreRouteError>;

    /// Replace the selected typed routing focus.
    fn put(
        &self,
        original: &RoutingDocument,
        replacement: &Projection<RoutingFocus, RoutingComplement>,
        policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError>;
}

/// Constructor for one native routing target.
pub trait RoutingTarget {
    /// Target language.
    fn language(&self) -> Language;

    /// Construct native routing syntax without inventing target carriers.
    fn create(
        &self,
        focus: &RoutingFocus,
        complement: RoutingComplement,
        policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError>;
}

/// Neume target-bus and voice-attachment codec.
#[derive(Clone, Copy, Debug, Default)]
pub struct NeumeRoutingCodec;

/// Tidal constant SuperDirt-orbit codec.
#[derive(Clone, Copy, Debug, Default)]
pub struct TidalRoutingCodec;

macro_rules! impl_put {
    ($codec:ty) => {
        fn put(
            &self,
            original: &RoutingDocument,
            replacement: &Projection<RoutingFocus, RoutingComplement>,
            policy: TranslationPolicy,
        ) -> Result<RoutingDocument, ScoreRouteError> {
            let current = self.project(original)?;
            if current.focus == replacement.focus {
                let mut document = original.clone();
                document.complement = replacement.complement.clone();
                document
                    .complement
                    .layouts
                    .insert(self.language(), original.source.clone());
                return Ok(document);
            }
            self.create(&replacement.focus, replacement.complement.clone(), policy)
        }
    };
}

impl RoutingSemanticLens for NeumeRoutingCodec {
    fn project(
        &self,
        document: &RoutingDocument,
    ) -> Result<Projection<RoutingFocus, RoutingComplement>, ScoreRouteError> {
        ensure_language(document, Language::Neume)?;
        let program = neume_dsl::parse(document.text_source()?)
            .map_err(|error| syntax(Language::Neume, error))?;
        let mut focus = RoutingFocus::default();
        let mut items = Vec::with_capacity(program.statements.len());
        for statement in program.statements {
            match statement {
                Stmt::BusDecl {
                    name,
                    body: BusBody::Target(target),
                    attrs,
                    ..
                } => {
                    let bus = TypedBus::Sink {
                        name: target.value,
                        kind: target.kind.clone(),
                    };
                    if focus.buses.insert(name.clone(), bus).is_some() {
                        return Err(unsupported_source(
                            Language::Neume,
                            "duplicate bus identity",
                        ));
                    }
                    items.push(NeumeRoutingItem::Bus {
                        name,
                        original_kind: target.kind,
                        attrs,
                        plugin: target.plugin,
                        preset: target.preset,
                    });
                }
                Stmt::BusDecl {
                    body: BusBody::Kit { .. },
                    ..
                } => {
                    return Err(unsupported_source(
                        Language::Neume,
                        "configured percussion kits require per-stroke instrument routing",
                    ));
                }
                Stmt::BusDecl {
                    body: BusBody::Projection(_),
                    ..
                } => {
                    return Err(unsupported_source(
                        Language::Neume,
                        "bus projection expressions have no existing Expr-to-TypedBus lens",
                    ));
                }
                Stmt::VoiceDecl {
                    name, bus, body, ..
                } => {
                    if focus.voice_routes.insert(name.clone(), bus).is_some() {
                        return Err(unsupported_source(
                            Language::Neume,
                            "duplicate voice identity",
                        ));
                    }
                    items.push(NeumeRoutingItem::Voice {
                        name,
                        body: Box::new(body),
                    });
                }
                statement if unsupported_neume_routing_statement(&statement) => {
                    return Err(unsupported_source(
                        Language::Neume,
                        "routing construct is outside the target-bus/voice-attachment route",
                    ));
                }
                statement => items.push(NeumeRoutingItem::Retained(Box::new(statement))),
            }
        }
        validate_focus(Language::Neume, &focus)?;
        let mut complement = document.complement.clone();
        complement.neume_items = items;
        complement
            .layouts
            .insert(Language::Neume, document.source.clone());
        Ok(Projection { focus, complement })
    }

    impl_put!(NeumeRoutingCodec);
}

impl RoutingTarget for NeumeRoutingCodec {
    fn language(&self) -> Language {
        Language::Neume
    }

    fn create(
        &self,
        focus: &RoutingFocus,
        mut complement: RoutingComplement,
        _policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError> {
        validate_focus(Language::Neume, focus)?;
        if let Some(retained) = retained_routing(self, focus, &complement) {
            return Ok(retained);
        }
        if complement.neume_items.is_empty() {
            return Err(unsupported_focus(
                Language::Neume,
                "program",
                "voice attachments require an existing typed Neume program carrier",
            ));
        }
        let carrier_voices = complement
            .neume_items
            .iter()
            .filter_map(|item| match item {
                NeumeRoutingItem::Voice { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        if focus.voice_routes.keys().cloned().collect::<BTreeSet<_>>() != carrier_voices {
            return Err(unsupported_focus(
                Language::Neume,
                "voice_routes",
                "routing cannot invent or remove a Neume voice musical-body carrier",
            ));
        }
        let mut emitted_buses = BTreeSet::new();
        let mut statements = Vec::with_capacity(complement.neume_items.len() + focus.buses.len());
        for item in &complement.neume_items {
            match item {
                NeumeRoutingItem::Retained(statement) => statements.push((**statement).clone()),
                NeumeRoutingItem::Bus {
                    name,
                    original_kind,
                    attrs,
                    plugin,
                    preset,
                } => {
                    let Some(bus) = focus.buses.get(name) else {
                        continue;
                    };
                    let (endpoint, kind) = neume_sink(Language::Neume, name, bus)?;
                    if &kind != original_kind
                        && (!attrs.is_empty() || plugin.is_some() || preset.is_some())
                    {
                        return Err(unsupported_focus(
                            Language::Neume,
                            format!("bus.{name}.kind"),
                            "changing target kind would reinterpret retained target-specific metadata",
                        ));
                    }
                    statements.push(Stmt::BusDecl {
                        span: Span::default(),
                        name: name.clone(),
                        body: BusBody::Target(neume_dsl::ast::BusTarget {
                            kind,
                            value: endpoint,
                            plugin: plugin.clone(),
                            preset: preset.clone(),
                        }),
                        attrs: attrs.clone(),
                    });
                    emitted_buses.insert(name.clone());
                }
                NeumeRoutingItem::Voice { name, body } => {
                    let bus = focus.voice_routes.get(name).expect("voice set checked");
                    statements.push(Stmt::VoiceDecl {
                        span: Span::default(),
                        name: name.clone(),
                        bus: bus.clone(),
                        body: (**body).clone(),
                    });
                }
            }
        }
        for (name, bus) in &focus.buses {
            if emitted_buses.insert(name.clone()) {
                let (endpoint, kind) = neume_sink(Language::Neume, name, bus)?;
                statements.push(Stmt::BusDecl {
                    span: Span::default(),
                    name: name.clone(),
                    body: BusBody::Target(neume_dsl::ast::BusTarget {
                        kind,
                        value: endpoint,
                        plugin: None,
                        preset: None,
                    }),
                    attrs: Vec::new(),
                });
            }
        }
        let source = neume_dsl::unparse(&Program { statements });
        complement
            .layouts
            .insert(Language::Neume, ScoreSource::text(source.clone()));
        let document = RoutingDocument::text(Language::Neume, source, complement);
        ensure_constructor_projection(self, &document, focus)?;
        Ok(document)
    }
}

impl RoutingSemanticLens for TidalRoutingCodec {
    fn project(
        &self,
        document: &RoutingDocument,
    ) -> Result<Projection<RoutingFocus, RoutingComplement>, ScoreRouteError> {
        ensure_language(document, Language::Tidal)?;
        let source = document.text_source()?;
        let connections = tidal_to_connections(source.as_bytes())
            .map_err(|error| syntax(Language::Tidal, error))?;
        if connections.is_empty() {
            return Err(unsupported_source(
                Language::Tidal,
                "routing route requires at least one Tidal connection",
            ));
        }
        let mut owners = BTreeSet::new();
        let mut focus = RoutingFocus::default();
        let mut carriers = Vec::with_capacity(connections.len());
        for mut connection in connections {
            let owner = connection_name(&connection.channel_kind);
            if !owners.insert(owner.clone()) {
                return Err(unsupported_source(
                    Language::Tidal,
                    "duplicate connection identity",
                ));
            }
            if let Some(mini) = connection.controls.remove("orbit") {
                let orbit = constant_orbit(&mini)?;
                let bus_id = tidal_bus_id(orbit);
                let sink = TypedBus::Sink {
                    name: tidal_endpoint(orbit),
                    kind: PortKind::Osc,
                };
                match focus.buses.get(&bus_id) {
                    Some(existing) if existing != &sink => {
                        return Err(unsupported_source(
                            Language::Tidal,
                            "orbit bus identity collision",
                        ));
                    }
                    Some(_) => {}
                    None => {
                        focus.buses.insert(bus_id.clone(), sink);
                    }
                }
                focus.voice_routes.insert(owner, bus_id);
            }
            carriers.push(connection);
        }
        validate_focus(Language::Tidal, &focus)?;
        if focus.voice_routes.is_empty() {
            return Err(unsupported_source(
                Language::Tidal,
                "routing route requires at least one explicit constant orbit control",
            ));
        }
        let mut complement = document.complement.clone();
        complement.tidal_connections = carriers;
        complement.tidal_bpm = tidal_view::extract_bpm(source);
        complement
            .layouts
            .insert(Language::Tidal, document.source.clone());
        Ok(Projection { focus, complement })
    }

    impl_put!(TidalRoutingCodec);
}

impl RoutingTarget for TidalRoutingCodec {
    fn language(&self) -> Language {
        Language::Tidal
    }

    fn create(
        &self,
        focus: &RoutingFocus,
        mut complement: RoutingComplement,
        _policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError> {
        validate_focus(Language::Tidal, focus)?;
        if focus.voice_routes.is_empty() {
            return Err(unsupported_focus(
                Language::Tidal,
                "voice_routes",
                "Tidal routing requires an explicit connection-to-orbit attachment",
            ));
        }
        if let Some(retained) = retained_routing(self, focus, &complement) {
            return Ok(retained);
        }
        if complement.tidal_connections.is_empty() {
            return Err(unsupported_focus(
                Language::Tidal,
                "connection",
                "Tidal routing cannot invent a base-pattern connection",
            ));
        }
        let mut owners = BTreeMap::new();
        for (index, connection) in complement.tidal_connections.iter().enumerate() {
            if connection.controls.contains_key("orbit") {
                return Err(unsupported_focus(
                    Language::Tidal,
                    "complement.tidal_connections",
                    "retained Tidal connections must not contain selected orbit controls",
                ));
            }
            let owner = connection_name(&connection.channel_kind);
            if owners.insert(owner, index).is_some() {
                return Err(unsupported_focus(
                    Language::Tidal,
                    "connection.identity",
                    "retained Tidal connection identities must be unique",
                ));
            }
        }
        let mut referenced_buses = BTreeSet::new();
        let mut connections = complement.tidal_connections.clone();
        for (voice, bus_id) in &focus.voice_routes {
            let Some(index) = owners.get(voice).copied() else {
                return Err(unsupported_focus(
                    Language::Tidal,
                    format!("voice_routes.{voice}"),
                    "routing cannot invent a Tidal base-pattern connection",
                ));
            };
            let bus = &focus.buses[bus_id];
            let orbit = tidal_orbit(bus_id, bus)?;
            connections[index]
                .controls
                .insert("orbit".into(), orbit.to_string());
            referenced_buses.insert(bus_id.clone());
        }
        if referenced_buses.len() != focus.buses.len() {
            return Err(unsupported_focus(
                Language::Tidal,
                "buses",
                "Tidal routing cannot encode an unattached orbit bus",
            ));
        }
        let source = tidal_view::emit_connections(complement.tidal_bpm, &connections)
            .map_err(|error| syntax(Language::Tidal, error))?;
        complement.tidal_connections = connections
            .iter()
            .cloned()
            .map(|mut connection| {
                connection.controls.remove("orbit");
                connection
            })
            .collect();
        complement
            .layouts
            .insert(Language::Tidal, ScoreSource::text(source.clone()));
        let document = RoutingDocument::text(Language::Tidal, source, complement);
        ensure_constructor_projection(self, &document, focus)?;
        Ok(document)
    }
}

/// One registered typed-routing codec.
#[derive(Clone, Copy, Debug)]
pub enum RoutingCodec {
    /// Neume target buses and voice attachments.
    Neume(NeumeRoutingCodec),
    /// Tidal constant SuperDirt orbit destinations.
    Tidal(TidalRoutingCodec),
}

/// Select a typed-routing codec.
#[must_use]
pub fn routing_codec(language: Language) -> Option<RoutingCodec> {
    match language {
        Language::Neume => Some(RoutingCodec::Neume(NeumeRoutingCodec)),
        Language::Tidal => Some(RoutingCodec::Tidal(TidalRoutingCodec)),
        Language::Lilypond
        | Language::Abc
        | Language::SuperCollider
        | Language::Csound
        | Language::TidalMini
        | Language::MusicXml
        | Language::Smf
        | Language::Scl => None,
    }
}

impl RoutingSemanticLens for RoutingCodec {
    fn project(
        &self,
        document: &RoutingDocument,
    ) -> Result<Projection<RoutingFocus, RoutingComplement>, ScoreRouteError> {
        match self {
            Self::Neume(codec) => codec.project(document),
            Self::Tidal(codec) => codec.project(document),
        }
    }

    fn put(
        &self,
        original: &RoutingDocument,
        replacement: &Projection<RoutingFocus, RoutingComplement>,
        policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError> {
        match self {
            Self::Neume(codec) => codec.put(original, replacement, policy),
            Self::Tidal(codec) => codec.put(original, replacement, policy),
        }
    }
}

impl RoutingTarget for RoutingCodec {
    fn language(&self) -> Language {
        match self {
            Self::Neume(codec) => codec.language(),
            Self::Tidal(codec) => codec.language(),
        }
    }

    fn create(
        &self,
        focus: &RoutingFocus,
        complement: RoutingComplement,
        policy: TranslationPolicy,
    ) -> Result<RoutingDocument, ScoreRouteError> {
        match self {
            Self::Neume(codec) => codec.create(focus, complement, policy),
            Self::Tidal(codec) => codec.create(focus, complement, policy),
        }
    }
}

/// Translate between languages sharing typed routing semantics.
pub fn translate_routing(
    source: &RoutingDocument,
    target: Language,
    policy: TranslationPolicy,
) -> Result<RoutingDocument, ScoreRouteError> {
    let source_codec = routing_codec(source.language).ok_or(ScoreRouteError::UnsupportedRoute {
        language: source.language,
        capability: "routing",
    })?;
    let target_codec = routing_codec(target).ok_or(ScoreRouteError::UnsupportedRoute {
        language: target,
        capability: "routing",
    })?;
    let projection = source_codec.project(source)?;
    target_codec.create(&projection.focus, projection.complement, policy)
}

fn retained_routing<C: RoutingSemanticLens + RoutingTarget>(
    codec: &C,
    focus: &RoutingFocus,
    complement: &RoutingComplement,
) -> Option<RoutingDocument> {
    let source = complement.layouts.get(&codec.language())?.clone();
    let document = RoutingDocument {
        language: codec.language(),
        source,
        complement: complement.clone(),
    };
    codec
        .project(&document)
        .is_ok_and(|projection| projection.focus == *focus)
        .then_some(document)
}

fn ensure_constructor_projection<C: RoutingSemanticLens>(
    codec: &C,
    document: &RoutingDocument,
    focus: &RoutingFocus,
) -> Result<(), ScoreRouteError> {
    if codec.project(document)?.focus == *focus {
        Ok(())
    } else {
        Err(unsupported_focus(
            document.language,
            "constructor",
            "target grammar cannot represent this routing graph exactly",
        ))
    }
}

fn validate_focus(language: Language, focus: &RoutingFocus) -> Result<(), ScoreRouteError> {
    if focus.buses.is_empty() {
        return Err(unsupported_source(
            language,
            "routing route requires at least one typed bus",
        ));
    }
    for (name, bus) in &focus.buses {
        bus.type_check().map_err(|error| {
            unsupported_focus(
                language,
                format!("buses.{name}"),
                format!("ill-typed wiring diagram: {error}"),
            )
        })?;
    }
    if let Some((voice, bus)) = focus
        .voice_routes
        .iter()
        .find(|(_, bus)| !focus.buses.contains_key(*bus))
    {
        return Err(unsupported_focus(
            language,
            format!("voice_routes.{voice}"),
            format!("destination bus `{bus}` is not declared"),
        ));
    }
    Ok(())
}

fn unsupported_neume_routing_statement(statement: &Stmt) -> bool {
    matches!(
        statement,
        Stmt::InstrumentDecl { .. }
            | Stmt::InlineVoiceDecl { .. }
            | Stmt::RoleVoicesDecl { .. }
            | Stmt::SendDecl { .. }
            | Stmt::GroupDecl { .. }
            | Stmt::SendRoute { .. }
            | Stmt::InputDecl { .. }
            | Stmt::RouteDecl { .. }
            | Stmt::PerformanceRouteDecl { .. }
            | Stmt::DeviceDecl { .. }
            | Stmt::MidiClockDecl { .. }
    )
}

fn neume_sink(
    language: Language,
    id: &str,
    bus: &TypedBus,
) -> Result<(String, PortKind), ScoreRouteError> {
    match bus {
        TypedBus::Sink { name, kind } => Ok((name.clone(), kind.clone())),
        _ => Err(unsupported_focus(
            language,
            format!("buses.{id}"),
            "Neume target declarations currently encode only typed Sink values; projection composition requires an existing Expr-to-TypedBus lens",
        )),
    }
}

fn constant_orbit(mini: &str) -> Result<u32, ScoreRouteError> {
    let automation = control_to_param_automation_named("orbit", mini, BAR)
        .map_err(|error| unsupported_source(Language::Tidal, error.to_string()))?;
    let segments = automation.segments();
    let Some(first) = segments.first() else {
        return Err(unsupported_source(
            Language::Tidal,
            "orbit must contain a constant numeric control over the whole cycle",
        ));
    };
    let value = first.value;
    if first.range.start != 0
        || segments
            .last()
            .is_none_or(|segment| segment.range.end != BAR)
        || segments
            .windows(2)
            .any(|pair| pair[0].range.end != pair[1].range.start)
        || !value.is_finite()
        || segments.iter().any(|segment| {
            !segment.value.is_finite() || (segment.value - value).abs() > f64::EPSILON
        })
        || value.fract() != 0.0
        || !(0.0..=f64::from(u32::MAX)).contains(&value)
    {
        return Err(unsupported_source(
            Language::Tidal,
            "orbit must be one constant nonnegative integer control over the whole cycle",
        ));
    }
    Ok(value as u32)
}

fn tidal_bus_id(orbit: u32) -> String {
    format!("superdirt-orbit-{orbit}")
}

fn tidal_endpoint(orbit: u32) -> String {
    format!("superdirt:orbit:{orbit}")
}

fn tidal_orbit(id: &str, bus: &TypedBus) -> Result<u32, ScoreRouteError> {
    let TypedBus::Sink {
        name,
        kind: PortKind::Osc,
    } = bus
    else {
        return Err(unsupported_focus(
            Language::Tidal,
            format!("buses.{id}"),
            "Tidal orbit destinations must be OSC Sink values",
        ));
    };
    let orbit = name
        .strip_prefix("superdirt:orbit:")
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| {
            unsupported_focus(
                Language::Tidal,
                format!("buses.{id}"),
                "Tidal orbit endpoint must have identity `superdirt:orbit:N`",
            )
        })?;
    if id != tidal_bus_id(orbit) {
        return Err(unsupported_focus(
            Language::Tidal,
            format!("buses.{id}"),
            "Tidal orbit bus identity does not match its typed endpoint",
        ));
    }
    Ok(orbit)
}

fn connection_name(channel: &ChannelKind) -> String {
    match channel {
        ChannelKind::Dn(name) | ChannelKind::PName(name) => name.clone(),
    }
}

fn ensure_language(document: &RoutingDocument, expected: Language) -> Result<(), ScoreRouteError> {
    if document.language == expected {
        Ok(())
    } else {
        Err(ScoreRouteError::WrongLanguage {
            expected,
            actual: document.language,
        })
    }
}

fn syntax(language: Language, error: impl std::fmt::Display) -> ScoreRouteError {
    ScoreRouteError::Syntax {
        language,
        detail: error.to_string(),
    }
}

fn unsupported_source(language: Language, detail: impl Into<String>) -> ScoreRouteError {
    ScoreRouteError::UnsupportedSource {
        language,
        detail: detail.into(),
    }
}

fn unsupported_focus(
    language: Language,
    field: impl Into<String>,
    detail: impl Into<String>,
) -> ScoreRouteError {
    ScoreRouteError::UnsupportedFocus {
        language,
        field: field.into(),
        detail: detail.into(),
    }
}
