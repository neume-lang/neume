//! Genre and tradition recipe data.
//!
//! Each module here is a *pure-data* surface for one axis of the
//! recipe space. Adding a new tradition
//! recipe in any module is a single new constant entry plus a
//! one-line lookup-table addition; there is no class hierarchy and
//! no logic above the data.
//!
//! The crate provides:
//!
//! - groove templates (used by [`neume_pattern_transform::apply_groove_template`]),
//!   bass velocity-tier cells, and named per-bar step-position
//!   patterns: pure overlay data the transform layer consumes directly.
//! - Five axis-Features recipe registries (groove, timbre, space,
//!   control, interaction) populating the named axis inhabitations
//!   the recipe layer exposes.

#![doc(html_root_url = "https://docs.rs/neume-genres/0.2.0")]

pub mod activation_views;
pub mod bass_cells;
pub mod compose;
pub mod conflict_policies;
pub mod control_recipes;
pub mod counterpoint;
pub mod counterpoint_package;
pub mod figuration;
pub mod form_recipes;
pub mod genre;
pub mod groove_recipes;
pub mod groove_templates;
pub mod interaction_recipes;
pub mod modes;
pub mod motif_recipes;
pub mod pitch_recipes;
pub mod positions;
pub mod punctuation;
pub mod registry;
pub mod rhythm_recipes;
pub mod role_schemes;
pub mod rule_sets;
pub mod solver_plans;
pub mod space_recipes;
pub mod structural_transitions;
pub mod timbre_recipes;

pub use crate::activation_views::{
    punctuation_names, punctuation_view, role_scheme_names, role_scheme_view,
};
pub use crate::bass_cells::{
    BassCell, DEEPTECH_CELLS, DEEPTECH_SPARSE_CELLS, VelTier, deeptech_cell, deeptech_sparse_cell,
};
pub use crate::compose::{
    ComposeError, compose_genres, compose_genres_with_fallible_resolver,
    compose_genres_with_resolver, merge, merge_genres, merge_value,
};
pub use crate::conflict_policies::{
    ConflictPolicy, PolicyError, apply_policy, list_policies, policy, register_policy,
};
pub use crate::control_recipes::{CONTROL_RECIPES, control_recipe};
pub use crate::counterpoint::{
    CounterpointCandidate, CounterpointError, CounterpointHarmony, CounterpointMaterializer,
    CounterpointPlan, CounterpointSpec, CounterpointTradition, ManualVoiceAnchor, SatbRanges,
    SatbVoice, VoiceRange, counterpoint_candidate_harmony, counterpoint_candidate_history,
    counterpoint_candidate_notes,
};
pub use crate::counterpoint_package::{
    COUNTERPOINT_PACKAGE_ID, COUNTERPOINT_PACKAGE_VERSION, COUNTERPOINT_PLAN_SORT,
    CounterpointPackageError, counterpoint_package_contract, counterpoint_package_definition,
    decode_counterpoint_plan, encode_counterpoint_plan,
};
pub use crate::figuration::{FIGURATION_CELLS, figuration_cell};
pub use crate::form_recipes::{FORM_RECIPES, form_recipe};
pub use crate::genre::{DEFAULT_GENRE, GENRES, Genre, genre, list_genres};
pub use crate::groove_recipes::{GROOVE_RECIPES, groove_recipe, groove_transform_chain};
pub use crate::groove_templates::{GROOVE_TEMPLATES, groove_template};
pub use crate::interaction_recipes::{INTERACTION_RECIPES, interaction_recipe};
pub use crate::modes::{
    DegreeRole, MODAL_FRAMES, ModalFrame, ModalFrameError, ModalRecipeAdapter, modal_frame,
    modal_frame_for_recipe, tuning_degree_count,
};
pub use crate::motif_recipes::{MOTIF_RECIPES, motif_recipe};
pub use crate::pitch_recipes::{PITCH_RECIPES, pitch_recipe};
pub use crate::positions::{
    BASS_VOICING_PATTERNS, BassVoicingPattern, BassVoicingTriple, CyclePositionPattern,
    CycleVoicingPattern, POSITION_PATTERNS, PositionPattern, bass_voicing, bass_voicing_cycle,
    position_cycle, position_pattern,
};
pub use crate::punctuation::{
    PUNCTUATIONS, Punctuation, PunctuationScope, StrokeAssign, punctuation, punctuation_cycle,
    punctuation_transform_args,
};
pub use crate::registry::{GenreLayerInfo, GenreRegistry, PackError, PackReport, RecipeBundle};
pub use crate::rhythm_recipes::{RHYTHM_RECIPES, rhythm_recipe};
pub use crate::role_schemes::{
    ROLE_SCHEMES, role_scheme, role_scheme_operation, role_transform_args,
};
pub use crate::rule_sets::{RULE_SETS, list_rule_sets, rule_set, satb_rule_set};
pub use crate::solver_plans::{SOLVER_PLANS, solver_plan};
pub use crate::space_recipes::{SPACE_RECIPES, space_recipe};
pub use crate::structural_transitions::{
    JAVANESE_RETURNING_LIGHT_CORPUS, JAVANESE_RETURNING_LIGHT_PACKAGE,
    JAVANESE_RETURNING_LIGHT_PROFILE, JAVANESE_RETURNING_LIGHT_TRANSITION,
    structural_transition_profile,
};
pub use crate::timbre_recipes::{TIMBRE_RECIPES, timbre_recipe};
