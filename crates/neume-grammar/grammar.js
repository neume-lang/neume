/**
 * @file neume DSL grammar
 * @author Aaron Steven White <aaronstevenwhite@gmail.com>
 * @license MIT
 *
 * The neume DSL (.neu) is the canonical surface syntax of UPT
 * (Universal Pattern Theory).  This grammar implements the spec at
 * `docs/dsl/semantics/01-syntax.md` exactly; both files are
 * machine-checked to agree.
 *
 * Tradition-specific vocabulary (tāl, gongan, voice-leading, …) lives
 * in importable modules; this grammar is *tradition-agnostic*.  The
 * advanced PL features the design relies on (algebraic effects with
 * branch/commit, profunctor optics, parametric modules, capability
 * projection on devices, zoom focus) all have surface forms here.
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const PREC = {
  pipe:    1,    // |>   (transform application)
  compose: 2,    // >>   (sequential composition)
  stack:   3,    // ||   (parallel composition)
  range:   4,    // ..   (bar / cycle / tick ranges)
  or:      5,    // ||   (logical, distinguished by token char)
  and:     6,    // &&
  eq:      7,    // == !=
  cmp:     8,    // < <= > >=
  add:     9,
  mul:     10,
  unary:   11,
  postfix: 12,   // .field, [index]
  call:    13,
  bind:    14,
};

module.exports = grammar({
  name: 'neume',

  // Newlines are NOT in `extras` because the external scanner needs
  // to see them to drive the layout rule. Horizontal whitespace and
  // comments still skip transparently. `_pipe_continuation` is the
  // scanner's stand-in for a newline that precedes a transform-chain
  // operator on an indented follow-on line; skipping it as an extra
  // lets the operator bind exactly as in the inline spelling, so the
  // chain rules need no special multi-line case and keep their
  // left-associative precedence.
  extras: $ => [/[ \t\r]+/, $.line_comment, $.block_comment, $._pipe_continuation],

  word: $ => $.identifier,

  // `_pipe_continuation` is a zero-width-ish newline the external
  // scanner emits in place of `_newline` when an indented follow-on
  // line begins with a transform-chain operator (`|>`, `>>`, `||`). Because
  // it is a distinct token, the parser distinguishes "terminate the
  // statement" (`_newline`) from "continue the chain" purely by
  // lookahead, with no ambiguity.
  externals: $ => [$._newline, $._indent, $._dedent, $._pipe_continuation],

  conflicts: $ => [
    [$.section_decl],
    [$.value_param, $._atom_expr],
  ],

  rules: {
    // ─────────────────────────────────────────────────────────────────
    // top level
    // ─────────────────────────────────────────────────────────────────
    //
    // Allow leading blank lines / comment-only lines before the
    // first statement. Comments are in `extras` but the trailing
    // newline a comment-only line emits is a `_newline` token from
    // the external scanner (newlines are not in extras because the
    // layout rule needs them). Eating leading newlines here means a
    // header comment block above the first `@bpm` does not fail
    // with `syntax error near @bpm`. Mid-file blank lines work
    // through the per-statement trailing newline already.
    source_file: $ => seq(repeat($._newline), repeat($._statement)),

    // Simple statements consume their own trailing newline. Compound
    // statements (those that open an indented block) end with the
    // block's closing _dedent and so don't need one.
    _statement: $ => choice(
      seq($.directive,        $._newline),
      seq($.meter_directive,  $._newline),
      seq($.click_decl,       $._newline),
      seq($.count_in_decl,    $._newline),
      seq($.theory_decl,      $._newline),
      seq($.markov_decl,      $._newline),
      seq($.bus_decl,         $._newline),
      seq($.instrument_decl,  $._newline),
      seq($.voice_decl,       $._newline),
      seq($.section_decl,     $._newline),
      seq($.loop_decl,        $._newline),
      seq($.let_decl,         $._newline),
      seq($.use_decl,         $._newline),
      seq($.type_signature_decl, $._newline),
      seq($.effect_decl,      $._newline),
      seq($.effect_law_decl,  $._newline),
      seq($.handler_law_check, $._newline),
      seq($.lens_law_check,   $._newline),
      seq($.value_decl,       $._newline),
      seq($.import_decl,      $._newline),
      seq($.export_decl,      $._newline),
      seq($.mod_decl,         $._newline),
      seq($.send_decl,        $._newline),
      seq($.send_route,       $._newline),
      seq($.fx_decl,          $._newline),
      seq($.group_decl,       $._newline),
      seq($.param_mapping_decl, $._newline),
      seq($.scene_decl,       $._newline),
      seq($.device_decl,      $._newline),
      seq($.cue_decl,         $._newline),
      seq($.on_cue_decl,      $._newline),
      seq($.solver_decl,      $._newline),
      seq($.constraint_decl,  $._newline),
      seq($.album_decl,       $._newline),
      seq($.tempo_event,      $._newline),
      seq($.input_decl,       $._newline),
      seq($.route_decl,       $._newline),
      $.performance_route,
      seq($.midi_clock_decl,  $._newline),
      $.improv_decl,
      $.transform_decl,
      $.role_voices_decl,
      $.module_decl,
      $.module_signature,
      seq($.module_application, $._newline),
      $.macro_decl,
      seq($.performance_macro, $._newline),
      $.mapping_decl,
      $.surface_decl,
      $.zoom_block,
      $.hook_decl,
      $.record_decl,
    ),

    solver_decl: $ => seq(
      'solver', field('name', $.identifier), '=',
      'strategy', '(',
      'var', ':', field('var_order', $.identifier), ',',
      'val', ':', field('val_order', $.solver_val_order), ',',
      'explore', ':', field('explore', $.solver_explore),
      optional(seq(',', 'seed', ':', field('seed', $.integer))),
      ')',
    ),

    solver_val_order: $ => choice(
      $.identifier,
      seq('nearest', '(', field('anchor', choice($.identifier, $.integer)), ')'),
    ),

    solver_explore: $ => choice(
      $.identifier,
      seq(
        field('kind', $.identifier),
        '(',
        'backjump', ':', field('backjump', choice('true', 'false')),
        ')',
      ),
    ),

    record_decl: $ => seq(
      'record', field('name', $.identifier),
      'where', $._indent,
      repeat(seq(field('fields', $.record_field), $._newline)),
      $._dedent,
    ),

    record_field: $ => seq(
      field('name', $.identifier),
      ':',
      field('sort', $._sort_expr),
    ),

    _sort_expr: $ => choice(
      $.sort_index,
      $.qualified_ident,
      $.identifier,
    ),

    sort_index: $ => prec(1, seq(
      field('base', choice($.identifier, $.qualified_ident)),
      '[',
      field('params', commaSep1($._sort_expr)),
      ']',
    )),

    // ─────────────────────────────────────────────────────────────────
    // directives  (composition-level metadata)
    // ─────────────────────────────────────────────────────────────────
    directive: $ => seq(
      field('name', $.directive_name),
      field('value', $._expr),
    ),

    directive_name: _ => choice(
      '@bpm', '@key', '@scale', '@swing', '@root',
      '@title', '@composer', '@album', '@ppq', '@bars', '@tuning',
      '@cycle', '@seed',
    ),

    // Additive-meter syntax is deliberately scoped to @meter. It is
    // not an expression atom: `2+2+3/8` elsewhere retains ordinary
    // arithmetic precedence as `2 + 2 + (3/8)`.
    meter_directive: $ => seq(
      field('name', alias('@meter', $.directive_name)),
      field('value', choice($.additive_meter, $._expr)),
    ),

    // ─────────────────────────────────────────────────────────────────
    // click track + count-in directives
    // ─────────────────────────────────────────────────────────────────
    click_decl: $ => seq(
      '@click',
      field('state', choice('on', 'off')),
      repeat(field('kwargs', $.kwarg)),
    ),

    count_in_decl: $ => seq(
      '@count-in',
      field('bars', $.integer),
      'bars',
    ),

    // ─────────────────────────────────────────────────────────────────
    // theory inhabitations
    // ─────────────────────────────────────────────────────────────────
    theory_decl: $ => seq(
      'theory',
      field('axis', $.identifier),
      ':',
      field('value', $._expr),
    ),

    markov_decl: $ => seq(
      'markov',
      field('name', $.identifier),
      'order', field('order', $.integer),
      choice(
        seq(
          'over', field('axis', $.symbol),
          'from', 'voice', field('voice', $.identifier),
        ),
        field('table', $.markov_table),
      ),
    ),

    markov_table: $ => seq(
      '{',
      optional(commaSep1($.markov_state_entry)),
      '}',
    ),

    markov_state_entry: $ => seq(
      field('state', $.markov_symbol),
      ':',
      '{',
      optional(commaSep1($.markov_transition)),
      '}',
    ),

    markov_transition: $ => seq(
      field('next', $.markov_symbol),
      ':',
      field('weight', $.integer),
    ),

    markov_symbol: $ => choice($.dist_integer, $.string, $.mini_string),

    // ─────────────────────────────────────────────────────────────────
    // buses, voices, sections, improv, transform, let
    // ─────────────────────────────────────────────────────────────────
    bus_decl: $ => seq(
      'bus',
      field('name', $.identifier),
      optional(field('attrs', $.attr_block)),
      choice(
        seq(':', field('target', $._bus_target)),
        seq('=', field('projection', $._expr)),
      ),
    ),

    attr_block: $ => seq('@', commaSep1($.attr_entry)),
    attr_entry: $ => seq(
      field('key', $.identifier), '=',
      field('value', choice($.integer, $.float, $.string, $.identifier)),
    ),

    _bus_target: $ => choice(
      $.device_target, $.osc_target, $.cv_target, $.midi_target, $.synth_target,
      $.vst3_target, $.clap_target, $.audio_target,
    ),
    device_target: $ => seq('device', field('profile', $.string)),
    osc_target:    $ => seq('osc',    field('addr', $.string)),
    cv_target:     $ => seq('cv',     field('pin',  $.identifier)),
    midi_target:   $ => seq('midi',   field('port', $.string)),
    synth_target:  $ => seq('synth',  optional(field('preset', $.registry_name))),
    kit_target:    $ => seq('kit',    optional(field('preset', $.registry_name))),
    vst3_target:   $ => seq('vst3',   field('path', $.string),
                            optional(seq('plugin', field('plugin', $.string))),
                            optional(seq('preset', field('preset', $.string)))),
    clap_target:   $ => seq('clap',   field('path', $.string),
                            optional(seq('plugin', field('plugin', $.string))),
                            optional(seq('preset', field('preset', $.string)))),
    audio_target:  $ => seq('audio',  field('port', $.string)),

    instrument_decl: $ => seq(
      field('kind', choice('instrument', 'percussion')),
      field('name', $.identifier),
      '=',
      field('target', $.instrument_target),
    ),

    instrument_target: $ => choice($.synth_target, $.kit_target, $.configured_kit_target),

    configured_kit_target: $ => seq(
      'kit', '{', commaSep1(field('stroke', $.kit_stroke)), '}',
    ),
    kit_stroke: $ => seq(
      field('name', $.identifier), ':', field('preset', $.registry_name),
    ),

    voice_decl: $ => seq(
      'voice',
      field('name', $.identifier),
      choice(
        seq('on', field('bus', $.identifier)),
        seq('with', field('inline_target', choice(
          $.synth_target,
          $.kit_target,
        ))),
      ),
      '=', field('body', $._expr),
    ),

    role_voices_decl: $ => seq(
      'voices',
      'from', field('source', $._expr),
      'using', 'roles', field('scheme', $.symbol),
      $._indent,
      repeat1(seq(field('bindings', $.role_voice_binding), $._newline)),
      $._dedent,
    ),

    role_voice_binding: $ => seq(
      'role', field('role', $.symbol),
      optional(seq('as', field('voice', $.identifier))),
      'on', field('bus', $.identifier),
    ),

    section_decl: $ => seq(
      'section',
      field('name', $.string),
      choice(
        seq('bars',    field('range', $.bar_range)),
        seq('cycles',  field('range', $.bar_range)),
        seq('gongans', field('range', $.bar_range)),
        'free',
      ),
      optional(seq('voices', choice(
        field('voices', $.ident_list),
        field('voices_all', 'all'),
      ))),
      optional(seq('strategy', field('strategy', $.identifier))),
      optional(seq('scene',    field('scene',    $.identifier))),
      optional(seq('intensity', field('intensity', $._expr))),
      optional(seq('theory',   field('theory_overrides', $.identifier),
                    ':',       field('theory_value',     $._expr))),
      optional(seq('click',    field('click', choice('on', 'off')))),
    ),

    bar_range: $ => prec.left(PREC.range, seq(
      field('start', $.integer), '..', field('end', $.integer),
    )),

    // `loop 'name' voices [...]` is the session-view counterpart to
    // `section`: a launchable cell that repeats indefinitely until
    // stopped. `section` clips play once and end with their range;
    // `loop` clips self-requeue every `loop_ticks`.
    loop_decl: $ => seq(
      'loop',
      field('name', $.string),
      optional(seq('voices', choice(
        field('voices', $.ident_list),
        field('voices_all', 'all'),
      ))),
    ),

    improv_decl: $ => seq(
      'improv', 'kernel',
      field('kind', $.identifier),
      'on', field('voices', commaSep1($.identifier)),
      optional(field('options', $.option_block)),
      optional(seq('seed', field('seed', $._expr))),
      choice(
        seq('where', $._indent,
          repeat(seq(field('state', $.improv_state), $._newline)),
          optional(field('handler', $.handler_block)),
          $._dedent),
        $._newline,
      ),
    ),

    improv_state: $ => seq(
      'state', field('name', $.identifier), '=', field('value', $._expr),
    ),

    handler_block: $ => seq(
      'handler', $._indent,
      repeat(seq($.handler_clause, $._newline)),
      $._dedent,
    ),

    handler_clause: $ => seq(
      field('op', $.identifier),
      '(', optional(field('params', commaSep1($.identifier))), ')',
      '->',
      field('body', $._expr),
    ),

    // Two forms: a short `transform N = E` for inline transform composition,
    // and a long `transform N : T1 -> T2 where ... complement ... end`
    // for cross-tradition bridges with explicit complement carriage.
    transform_decl: $ => choice($._transform_decl_short, $._transform_decl_long),

    _transform_decl_short: $ => seq(
      'transform', field('name', $.identifier),
      '=', field('body', $._expr),
      $._newline,
    ),

    _transform_decl_long: $ => seq(
      'transform', field('name', $.identifier),
      ':', field('signature', $._transform_signature),
      'where', $._indent,
      repeat(seq(field('rules', $.transform_rule), $._newline)),
      optional(seq('complement', field('complement', commaSep1($.identifier)), $._newline)),
      $._dedent,
    ),

    _transform_signature: $ => seq(
      field('source', $.identifier), '->', field('target', $.identifier),
    ),

    transform_rule: $ => seq(
      field('lhs', $._expr), '↦', field('rhs', $._expr),
    ),

    let_decl: $ => seq(
      'let', field('name', $.identifier),
      '=', field('value', $._expr),
    ),

    use_decl: $ => seq(
      'use',
      field('package', $.qualified_ident),
      optional(seq('as', field('alias', $.identifier))),
      optional(seq(
        'exposing',
        '[',
        optional(field('exposing', commaSep1($.identifier))),
        ']',
      )),
    ),

    type_signature_decl: $ => seq(
      field('name', choice($.identifier, alias('signature', $.identifier), alias('effect', $.identifier), alias('check', $.identifier))),
      ':',
      field('annotation', $._type_expr),
      optional(field('effects', $.effect_row)),
    ),

    effect_row: $ => seq(
      '!', '{', optional(field('instances', commaSep1($.identifier))),
      optional(seq('|', field('tail', $.identifier),
        optional(seq('lacks', field('lacks', commaSep1($.identifier)))))),
      '}',
    ),

    effect_decl: $ => seq(
      'effect', field('instance', choice($.identifier, alias('law', $.identifier))), '.', field('operation', $.identifier),
      '(', optional(field('parameters', commaSep1($._nested_type_expr))), ')',
      ':', field('result', $._nested_type_expr),
      optional(seq('using', field('elaborator', $.identifier))),
    ),

    effect_law_decl: $ => seq(
      'effect', 'law', field('instance', $.identifier), '.', field('name', $.identifier),
      '=', field('left', $.identifier), '==', field('right', $.identifier),
    ),

    handler_law_check: $ => seq(
      'check', 'law', field('instance', $.identifier), '.', field('name', $.identifier),
      'using', field('handler', $.identifier), 'over', field('domains', $.list_expr),
    ),

    lens_law_check: $ => seq(
      'check', 'lens', field('name', choice($.identifier, $.qualified_ident)),
      'over', '[', field('wholes', $._expr), ',', field('parts', $._expr), ']',
    ),

    value_decl: $ => seq(
      field('name', choice($.identifier, alias('signature', $.identifier), alias('effect', $.identifier), alias('check', $.identifier))),
      optional(seq(
        '(',
        optional(field('params', commaSep1($.value_param))),
        ')',
      )),
      '=',
      field('value', $._expr),
    ),

    value_param: $ => seq(
      field('name', $.identifier),
      optional(seq(':', field('annotation', $._nested_type_expr))),
    ),

    _type_expr: $ => choice($.row_type, $.variant_type, $.type_application, $.qualified_ident, $.identifier),
    _nested_type_expr: $ => choice($._type_expr, $.effectful_type),
    effectful_type: $ => seq(field('type', $.type_application), field('effects', $.effect_row)),

    row_type: $ => seq(
      '{', optional(field('fields', commaSep1($.row_field))),
      optional(seq('|', field('tail', $.identifier))), '}',
    ),

    row_field: $ => seq(field('name', $.identifier), ':', field('type', $._type_expr)),

    variant_type: $ => seq(
      '<', optional(field('fields', commaSep1($.variant_field))),
      optional(seq('|', field('tail', $.identifier))), '>',
    ),

    variant_field: $ => seq(field('name', $.identifier), optional(seq(':', field('type', $._type_expr)))),

    type_application: $ => seq(
      field('constructor', choice($.identifier, $.qualified_ident)),
      '[',
      field('arguments', commaSep1($._nested_type_expr)),
      ']',
    ),

    // ─────────────────────────────────────────────────────────────────
    // modules
    // ─────────────────────────────────────────────────────────────────
    module_decl: $ => seq(
      'module',
      field('name', $.identifier),
      optional(seq('(', field('params', commaSep1($.module_param)), ')')),
      optional(seq(':', field('signature', $.identifier))),
      optional(seq('extends', field('extends', commaSep1($.qualified_or_ident)))),
      optional(seq('exports', field('exports', commaSep1($.identifier)))),
      'where', $._indent,
      field('body', repeat($._statement)),
      $._dedent,
    ),

    module_signature: $ => seq(
      'signature', field('name', $.identifier), 'where', $._indent,
      repeat1(seq(field('members', alias($.module_signature_member, $.type_signature_decl)), $._newline)),
      $._dedent,
    ),

    module_signature_member: $ => seq(
      field('name', choice($.identifier, alias('signature', $.identifier), alias('effect', $.identifier))),
      ':',
      field('annotation', $._type_expr),
    ),

    module_application: $ => seq(
      'module', field('name', $.identifier), '=',
      field('functor', $.identifier), '(', field('arguments', commaSep1($.identifier)), ')',
    ),

    module_param: $ => seq(
      field('name', $.identifier),
      optional(seq(':', field('sort', $.identifier))),
      optional(seq('=', field('default', $._expr))),
    ),

    qualified_or_ident: $ => choice($.qualified_ident, $.identifier),

    import_decl: $ => seq(
      'import',
      field('source', choice($.qualified_or_ident, $.string)),
      optional(seq('as', field('alias', $.identifier))),
    ),

    export_decl: $ => seq(
      'export', field('what', commaSep1($.identifier)),
    ),

    // ─────────────────────────────────────────────────────────────────
    // macros, mod sources, sends, scenes
    // ─────────────────────────────────────────────────────────────────
    macro_decl: $ => seq(
      'macro',
      field('name', $.identifier),
      optional(field('range', $.macro_range)),
      optional(seq('(', field('params', commaSep1($.macro_param)), ')')),
      choice(
        seq('=', field('body', $._expr), $._newline),
        seq('controls', $._indent,
          repeat1(seq(field('controls', $.macro_control), $._newline)),
          $._dedent),
      ),
    ),

    macro_range: $ => seq($._numeric_literal, '..', $._numeric_literal),

    performance_macro: $ => seq(
      'macro', field('name', $.identifier), 'using',
      field('step', choice($.identifier, $.qualified_ident)),
      optional(seq('over', field('states', $.list_expr))),
    ),

    macro_param: $ => seq(
      field('name', $.identifier),
      optional(seq(':', field('sort', $.identifier))),
      optional(seq('=', field('default', $._expr))),
    ),

    macro_control: $ => prec.right(seq(
      field('target', $.qualified_ident),
      field('range_low',  $._expr),
      '..',
      field('range_high', $._expr),
      optional(field('unit', $.identifier)),
    )),

    mod_decl: $ => seq(
      'mod',
      field('name', $.identifier),
      '=',
      field('source', $._mod_source),
    ),

    _mod_source: $ => choice(
      $.lfo_source, $.env_source, $.follow_source, $.cc_source, $._expr,
    ),

    lfo_source: $ => seq(
      'lfo', repeat1($.kwarg),
    ),
    env_source: $ => seq(
      'env', repeat1(choice($.kwarg, seq('trigger', $._expr))),
    ),
    follow_source: $ => seq(
      'env', '.', 'follow', field('source', $._expr), repeat($.kwarg),
    ),
    cc_source: $ => seq('cc', field('number', $.integer)),

    send_decl: $ => seq(
      'send',
      field('name', $.identifier),
      ':',
      field('chain', $._effect_chain),
    ),

    // `send <source> -> <return> [amount=DB] [mode=pre|post]` routes a
    // copy of one track or group's signal to a previously-declared
    // return bus. Syntactically distinguished from `send_decl` by the
    // arrow vs colon between source and right-hand side.
    send_route: $ => seq(
      'send',
      field('source', $.identifier),
      '->',
      field('return', $.identifier),
      repeat($.kwarg),
    ),

    // `fx <track> : <effect-chain>` installs a pre-fader insert effect
    // on a track's own signal path (in contrast to `send_decl`, whose
    // chain lives on a separate return bus). Multiple `fx` statements on
    // one track append in source order. Distinguished from `send_decl`
    // by the leading `fx` keyword.
    fx_decl: $ => seq(
      'fx',
      field('track', $.identifier),
      ':',
      field('chain', $._effect_chain),
    ),

    // `group NAME [submix] { m1 m2 m3 } [volume DB] [pan P] [mute] [solo]`.
    // Members may name tracks or other groups; the runtime resolves
    // them transitively and detects cycles at session-build time.
    // Without `submix`, the group is VCA-only (scales every member's
    // gain). With `submix`, the group additionally exposes a routable
    // bus that can drive `send <group> -> <return>` chains.
    group_decl: $ => seq(
      'group',
      field('name', $.identifier),
      optional(field('submix', 'submix')),
      '{',
      field('members', repeat1($.identifier)),
      '}',
      optional(seq('volume', field('volume', $.signed_number))),
      optional(seq('pan',    field('pan',    $.signed_number))),
      optional(field('mute', 'mute')),
      optional(field('solo', 'solo')),
    ),

    _effect_chain: $ => seq(
      field('kind', $.identifier),
      repeat($.kwarg),
    ),

    param_mapping_decl: $ => seq(
      'param',
      field('target', $.plugin_param_ref),
      '=',
      field('expr', $._expr),
    ),

    plugin_param_ref: $ => seq(
      field('host', $.identifier),
      '.',
      field('param', choice($.identifier, $.string)),
    ),

    scene_decl: $ => seq(
      'scene',
      field('name', $.string),
      '=',
      field('body', commaSep1($._scene_action)),
    ),

    _scene_action: $ => choice(
      $.scene_mute, $.scene_unmute, $.scene_set,
    ),
    scene_mute:   $ => seq('mute',   field('voices', $.ident_list)),
    scene_unmute: $ => seq('unmute', choice('all', field('voices', $.ident_list))),
    scene_set:    $ => seq(field('target', $.qualified_ident), '=', field('value', $._expr)),

    // ─────────────────────────────────────────────────────────────────
    // mappings, devices, surfaces
    // ─────────────────────────────────────────────────────────────────
    device_decl: $ => seq(
      'device',
      field('name', $.identifier),
      '=',
      field('profile', $.qualified_ident),
      '{',
      optional(commaSep1($.attr_entry)),
      '}',
    ),

    surface_decl: $ => seq(
      'surface',
      field('name', $.identifier),
      $._indent,
      field('body', repeat(seq($._surface_clause, $._newline))),
      $._dedent,
    ),

    _surface_clause: $ => choice(
      seq('layout',           field('layout',   $._expr)),
      seq('control_protocol', field('protocol', $.string)),
      seq('caps',             field('caps',     $._expr)),
    ),

    mapping_decl: $ => seq(
      'mapping',
      field('surface', $.identifier),
      field('kind', choice('=', ':=')),
      $._indent,
      field('rules', repeat1(seq($._mapping_rule, $._newline))),
      $._dedent,
    ),

    _mapping_rule: $ => choice(
      $.binding_rule, $.event_rule,
    ),

    binding_rule: $ => seq(
      field('sensor', $._sensor_pat),
      '->',
      field('target', $._expr),
      optional(field('modifiers', $.binding_modifiers)),
    ),

    binding_modifiers: $ => seq(
      '(', commaSep1($.binding_modifier), ')',
    ),

    binding_modifier: $ => seq(
      field('key', $.identifier),
      optional(seq('=', field('value', $._expr))),
    ),

    _sensor_pat: $ => prec.right(seq(
      field('kind', $.identifier),
      optional(field('index', $._sensor_index)),
    )),

    _sensor_index: $ => choice(
      $.integer,
      seq($.integer, ',', $.integer),                   // 2D index (grid)
      $.bar_range,                                      // range
      seq($.bar_range, ',', $.bar_range),               // 2D range
      seq('[', commaSep1($.integer), ']'),              // explicit list
      $.symbol,
    ),

    event_rule: $ => seq(
      'on',
      field('event', choice('press', 'release', 'hold')),
      field('sensor', $._sensor_pat),
      optional(seq(field('duration', $._expr), 'ms')),
      ':',
      field('action', $._expr),
    ),

    // ─────────────────────────────────────────────────────────────────
    // cues + hooks + constraints + zoom + album
    // ─────────────────────────────────────────────────────────────────
    cue_decl: $ => seq(
      'cue', field('name', $.string),
      '=', field('trigger', $._expr),
    ),

    on_cue_decl: $ => seq(
      'on', 'cue', field('name', $.string),
      ':', field('body', $._expr),
    ),

    constraint_decl: $ => seq(
      'constraint',
      field('name', $.identifier),
      '(', optional(field('params', commaSep1($.identifier))), ')',
      '=',
      field('body', $._expr),
    ),

    zoom_block: $ => seq(
      'zoom',
      field('selector', $._zoom_selector),
      'where', $._indent,
      field('body', repeat($._statement)),
      $._dedent,
    ),

    _zoom_selector: $ => prec.right(choice(
      seq('section', field('name', $.string)),
      seq('voice',   field('name', choice($.string, $.identifier)),
                     optional(seq('at', field('inner', $._zoom_selector)))),
      seq('phrase',  field('name', $.string)),
      seq('tick',    field('range', $.bar_range)),
      seq('cycle',   field('range', $.bar_range)),
    )),

    hook_decl: $ => seq(
      field('event', choice('@on_load', '@on_save', '@on_export', '@on_compile')),
      $._indent,
      field('body', repeat($._statement)),
      $._dedent,
    ),

    // Tempo automation. Two surface forms map to the same AST:
    //
    //   tempo at bar N = BPM
    //   tempo at bar N ramp to BPM over M bars [curve 'name']
    //   @tempo from BPM_FROM to BPM_TO over M bars [curve 'name']
    //   @tempo curve 'name' from BPM_FROM to BPM_TO over M bars
    //
    // The `@tempo ...` form lowers to a TempoEvent at bar 0 with a
    // Ramp kind; the `tempo at bar N ...` forms become TempoEvents
    // at the named bar. The non-`@tempo` form is a `tempo_event`
    // node; the `@tempo` form is a `tempo_directive` sibling so the
    // walker can lift both shapes uniformly.
    tempo_event: $ => choice(
      $._tempo_at_form,
      $._tempo_directive_form,
    ),

    _tempo_at_form: $ => seq(
      'tempo', 'at', 'bar',
      field('at_bar', $._numeric_literal),
      choice(
        seq('=', field('set_bpm', $._numeric_literal)),
        seq(
          'ramp', 'to',
          field('ramp_target', $._numeric_literal),
          'over',
          field('ramp_over_bars', $._numeric_literal),
          'bars',
          optional(seq('curve', field('ramp_curve', $.string))),
        ),
      ),
    ),

    _tempo_directive_form: $ => seq(
      '@tempo',
      optional(seq('curve', field('ramp_curve', $.string))),
      'from', field('ramp_from', $._numeric_literal),
      'to',   field('ramp_target', $._numeric_literal),
      'over', field('ramp_over_bars', $._numeric_literal),
      'bars',
      optional(seq('curve', field('ramp_curve', $.string))),
    ),

    album_decl: $ => seq(
      'album',
      field('name', $.identifier),
      '=',
      field('value', $._expr),
    ),

    // ─────────────────────────────────────────────────────────────────
    // MIDI input + routing
    // ─────────────────────────────────────────────────────────────────
    //
    //   input keys : midi 'IAC Driver Bus 1' channel 1
    //   route keys -> bus_or_voice
    //   route keys cc 1 -> host.'Param Name'
    //   route pads cc 113 -> command 'play'
    //   route pads note 36 channel 16 -> scene 0
    //   route pads note 36..48 -> launch track 'kick' scene 0
    input_decl: $ => seq(
      'input',
      field('name', $.identifier),
      ':', 'midi', field('port', $.string),
      optional(seq('channel', field('channel', $.integer))),
    ),

    route_decl: $ => seq(
      'route',
      field('source', $.identifier),
      optional(field('filter', $._route_filter)),
      '->',
      field('target', $._route_target),
      optional(seq('using', field('mapping', $.identifier))),
    ),

    performance_route: $ => seq(
      'route', field('source', $.identifier), '->', 'macro', field('name', $.identifier),
      'where', $._indent, repeat1(seq(choice(
        field('controls', $.performance_control), field('outputs', $.performance_output),
      ), $._newline)), $._dedent,
    ),

    performance_control: $ => seq(
      choice(field('filter', $.route_filter_cc), field('cv', $.performance_cv)),
      '->', field('gesture', $.symbol),
      optional(field('timing', $.performance_downbeat)),
    ),

    performance_cv: $ => seq(
      'cv', field('channel', $.integer),
      'from', field('low', $.signed_number),
      'to', field('high', $.signed_number),
    ),

    performance_downbeat: _ => seq('on', 'downbeat'),

    performance_output: $ => seq(
      field('lane', $.identifier), '->',
      field('target', choice($.route_target_param, $.route_target_scene_bank)),
    ),

    _route_filter: $ => choice(
      $.route_filter_note,
      $.route_filter_cc,
    ),

    route_filter_note: $ => seq(
      'note',
      optional(field('range', choice($.bar_range, $.integer))),
      optional(seq('channel', field('channel', $.integer))),
    ),

    route_filter_cc: $ => seq(
      'cc',
      field('number', $.integer),
      optional(seq('channel', field('channel', $.integer))),
    ),

    _route_target: $ => choice(
      $.route_target_param,
      $.route_target_command,
      $.route_target_scene_bank,
      $.route_target_scene,
      $.route_target_launch,
      $.route_target_bus,
    ),

    route_target_param: $ => prec(2, seq(
      field('host', choice($.identifier, alias('macro', $.identifier))),
      '.',
      field('param', choice($.identifier, $.string)),
    )),

    route_target_command: $ => seq(
      'command', field('name', $.string),
    ),

    route_target_scene: $ => seq(
      'scene', field('index', $.integer),
    ),

    route_target_scene_bank: $ => seq(
      'scene', '[', field('scenes', commaSep1($.string)), ']',
    ),

    route_target_launch: $ => seq(
      'launch', 'track', field('track', $.string),
      'scene', field('scene', $.integer),
    ),

    route_target_bus: $ => field('name', choice($.identifier, alias('macro', $.identifier))),

    // ─────────────────────────────────────────────────────────────────
    // MIDI clock (master / slave / settings)
    //   @midi-clock master on 'Port'
    //   @midi-clock slave  on 'Port'
    //   @midi-clock send-transport (on|off)
    //   @midi-clock pll-bandwidth <number>
    //   @midi-clock offset-ms <number>
    // ─────────────────────────────────────────────────────────────────
    midi_clock_decl: $ => seq(
      '@midi-clock',
      choice(
        $.midi_clock_role_form,
        $.midi_clock_setting_form,
      ),
    ),

    midi_clock_role_form: $ => seq(
      field('role', choice('master', 'slave')),
      'on',
      field('port', $.string),
    ),

    midi_clock_setting_form: $ => seq(
      field('setting', choice(
        'send-transport',
        'pll-bandwidth',
        'offset-ms',
      )),
      field('value', choice(
        $.midi_clock_toggle,
        $._numeric_literal,
      )),
    ),

    midi_clock_toggle: _ => choice('on', 'off'),

    // ─────────────────────────────────────────────────────────────────
    // expressions
    // ─────────────────────────────────────────────────────────────────
    _expr: $ => choice(
      $.pipe_expr, $.compose_expr, $.stack_expr,
      $.binop_expr, $.unary_expr,
      $.labeled_stochastic_call_expr, $.call_expr, $.field_expr, $.index_expr,
      $.if_expr, $.let_expr, $.destructure_expr, $.instance_expr, $.match_expr, $.do_expr,
      $.quote_expr, $.at_expr,
      $.perform_expr, $.branch_expr, $.commit_expr,
      $.arc_expr, $.automate_expr, $.loop_expr, $.cycle_expr,
      $.weighted_choice_expr, $.seed_expr,
      $.dist_expr, $.mix_expr, $.condition_expr, $.temper_expr, $.draw_expr,
      $.unfold_markov_expr, $.stream_markov_expr,
      $.sieve_expr, $.sieve_rhythm_expr, $.sieve_field_expr,
      $.solve_chain_expr, $.solve_expr, $.steer_expr, $.gis_walk_expr,
      $.pattern_call_expr, $.pattern_expr,
      $.record_expr,
      $.hole_expr, $.lambda_expr, $.invoke_expr, $.variant_expr,
      $._atom_expr,
    ),

    pattern_expr: $ => seq(
      'pattern', '[',
      $._indent,
      repeat1(seq(field('bars', $.mini_string), $._newline)),
      $._dedent,
      ']',
    ),

    pattern_call_expr: $ => prec(PREC.call, seq(
      field('func', alias('pattern', $.identifier)),
      '(', optional(field('args', commaSep1($._call_arg))), ')',
    )),

    solve_expr: $ => prec.right(seq(
      'solve', '{',
      'slots', field('slots', $.integer),
      'of', field('hole', $.string), ';',
      'where', field('constraints', $.solve_constraints), ';',
      'plan', field('plan', $.identifier), ';',
      'seed', field('seed', $.integer),
      optional(seq(';', 'minimize', field('objective', $.solve_objective))),
      optional(seq(';', 'optimize', 'with', field('optimizer', $.solve_optimizer))),
      optional(';'),
      '}',
      optional(seq(
        'live', 'horizon', field('live_horizon', $.integer),
        field('live_unit', choice('bar', 'bars')),
      )),
    )),

    steer_expr: $ => prec.right(seq(
      'steer', field('voice', $.identifier),
      'post', '(',
      field('constraint', $.steer_constraint),
      ')',
    )),

    steer_constraint: $ => seq(
      'max_pitch', '(',
      field('maximum', $.integer),
      ')',
    ),

    gis_walk_expr: $ => prec.right(seq(
      'walk', field('walk_name', $.identifier),
      'over', field('walk_space', $.symbol),
      'from', field('walk_start', $.gis_walk_value),
      'step', '{',
      field('walk_steps', $.gis_walk_step),
      repeat(seq(',', field('walk_steps', $.gis_walk_step))),
      optional(','),
      '}',
      optional(seq(
        'bounds',
        field('walk_lower', $.signed_integer), '..',
        field('walk_upper', $.signed_integer),
        field('walk_boundary', choice('reflect', 'clamp')),
      )),
      'every',
      field('walk_every_numerator', $.integer), '/',
      field('walk_every_denominator', $.integer),
    )),

    gis_walk_step: $ => seq(
      field('step', $.gis_walk_value), ':', field('weight', $.integer),
    ),

    gis_walk_value: $ => choice($.signed_integer, $.gis_walk_coordinates),

    gis_walk_coordinates: $ => seq(
      '[', commaSep1($.signed_integer), ']',
    ),

    signed_integer: $ => seq(optional(choice('+', '-')), $.integer),

    solve_objective: $ => seq(
      field('terms', $.solve_objective_term),
      repeat(seq('+', field('terms', $.solve_objective_term))),
    ),

    solve_objective_term: $ => choice(
      seq(
        'dist', '(',
        'interaction', '(',
        field('left_voice', $.identifier), ',',
        field('right_voice', $.identifier),
        ')', ',',
        'recipe', field('recipe', $.string),
        ')',
        'weight', field('weight', $.number_atom),
      ),
      seq(
        'dist', '(',
        'contour', '(', field('contour_voice', $.identifier), ')', ',',
        'target', field('target', $.list_expr),
        ')',
        'weight', field('weight', $.number_atom),
      ),
    ),

    solve_optimizer: $ => choice(
      field('kind', $.identifier),
      seq(
        field('kind', $.identifier),
        '(',
        optional(commaSep1($.solve_optimizer_arg)),
        ')',
      ),
    ),

    solve_optimizer_arg: $ => seq(
      field('key', choice($.identifier, alias('seed', $.identifier))),
      ':',
      field('value', $._numeric_literal),
    ),

    solve_chain_expr: $ => prec.right(seq(
      'solve', 'chain', '{',
      repeat($._newline),
      repeat1(seq(
        field('levels', $.solve_chain_level),
        repeat($._newline),
      )),
      '}',
    )),

    solve_chain_level: $ => seq(
      'level', field('name', $.identifier), ':',
      field('template', choice(
        $.solve_chain_slots,
        $.solve_chain_elaborate,
      )),
      'where', field('constraints', $.solve_chain_constraints), ',',
      'plan', field('plan', $.identifier),
      optional(';'),
    ),

    solve_chain_slots: $ => seq(
      'slots', field('slots', $.integer),
      'of', field('hole', $.string),
    ),

    solve_chain_elaborate: $ => seq(
      'elaborate', 'each',
      field('arity_start', $.integer), '..', field('arity_end', $.integer),
    ),

    solve_chain_constraints: $ => seq(
      '[', optional(commaSep1($.solve_chain_constraint)), ']',
    ),

    solve_chain_constraint: $ => choice(
      $.identifier,
      seq(
        field('name', $.identifier),
        '(',
        optional(field('args', commaSep1(choice($.integer, $.identifier)))),
        ')',
      ),
    ),

    solve_constraints: $ => seq(
      '[', optional(commaSep1($.identifier)), ']',
    ),

    record_expr: $ => prec(PREC.call, seq(
      optional(field('name', choice($.identifier, $.qualified_ident, alias('fn', $.identifier), alias('variant', $.identifier), alias('with', $.identifier)))),
      '{',
      optional(field('fields', commaSep1($.kwarg))),
      '}',
    )),

    hole_expr: $ => choice(
      seq('?', field('name', $.identifier)),
      seq('(', '?', field('name', $.identifier), ':', field('annotation', $._type_expr), ')'),
    ),

    arc_expr: $ => prec.right(seq(
      'arc',
      field('items', $.list_expr),
      'curve',
      field('curve', $.symbol),
    )),

    automate_expr: $ => prec.right(seq(
      'automate',
      field('curve', $.symbol),
      'from', field('from', $._atom_expr),
      'to',   field('to',   $._atom_expr),
      'over', field('span', $._atom_expr),
      field('unit', $.identifier),
    )),

    loop_expr: $ => prec.right(seq(
      'loop', 'forever',
      field('body', $._expr),
    )),

    cycle_expr: $ => prec.right(seq(
      'cycle',
      field('body', $._expr),
    )),

    weighted_choice_expr: $ => prec.right(seq(
      'weighted_choice',
      optional(field('label', $.symbol)),
      field('items', $.list_expr),
    )),

    labeled_stochastic_call_expr: $ => prec(PREC.call, seq(
      field('func', choice('random', 'probability')),
      optional(field('label', $.symbol)),
      '(',
      optional(field('args', commaSep1($._call_arg))),
      ')',
    )),

    seed_expr: $ => prec.right(seq(
      'seed',
      field('label', $.symbol),
      field('body', $.do_expr),
    )),

    // Exact finite distributions. These surface forms lower to the
    // distribution abstraction in neume-stoch; keeping them distinct
    // from ordinary calls gives parse/unparse a stable canonical form.
    dist_expr: $ => prec.right(seq(
      'dist', '{',
      optional(commaSep1($.dist_entry)),
      '}',
    )),

    dist_entry: $ => seq(
      field('value', $.dist_integer),
      ':',
      field('weight', $.integer),
    ),

    dist_integer: $ => seq(optional('-'), $.integer),

    mix_expr: $ => prec.right(seq(
      'mix',
      field('parts', $.list_expr),
    )),

    condition_expr: $ => prec.right(seq(
      'condition',
      field('dist', $._dist_operand),
      'by',
      field('predicate', choice($.symbol, $.sieve_expr, $.identifier)),
    )),

    temper_expr: $ => prec.right(seq(
      'temper',
      field('dist', $._dist_operand),
      'by',
      field('beta', $.number_atom),
    )),

    draw_expr: $ => prec.right(seq(
      'draw',
      field('dist', $._dist_operand),
    )),

    unfold_markov_expr: $ => prec.right(seq(
      'unfold',
      field('chain', $.identifier),
      'from', field('init', $.list_expr),
      'for', field('steps', $.integer), 'steps',
    )),

    stream_markov_expr: $ => prec.right(seq(
      'stream',
      field('chain', $.identifier),
      optional(seq('from', field('init', $.list_expr))),
    )),

    // Residue-class Boolean algebra is a delimited precedence island.
    // Its `|`, `&`, and `~` tokens cannot escape into pattern `|>` or `||`.
    sieve_expr: $ => prec.right(seq(
      'sieve',
      field('body', $._sieve_union),
    )),

    _sieve_union: $ => choice(
      $.sieve_union,
      $._sieve_intersection,
    ),

    sieve_union: $ => prec.left(1, seq(
      field('left', $._sieve_union),
      '|',
      field('right', $._sieve_intersection),
    )),

    _sieve_intersection: $ => choice(
      $.sieve_intersection,
      $._sieve_prefix,
    ),

    sieve_intersection: $ => prec.left(2, seq(
      field('left', $._sieve_intersection),
      '&',
      field('right', $._sieve_prefix),
    )),

    _sieve_prefix: $ => choice(
      $.sieve_complement,
      $.sieve_class,
      $.sieve_empty,
      $.sieve_full,
      $.sieve_paren,
    ),

    sieve_complement: $ => prec(3, seq(
      '~',
      field('body', $._sieve_prefix),
    )),

    sieve_class: $ => seq(
      field('modulus', $.integer),
      '@',
      field('shift', $.integer),
    ),

    sieve_empty: _ => 'empty',
    sieve_full: _ => 'full',
    sieve_paren: $ => seq('(', field('body', $._sieve_union), ')'),

    sieve_rhythm_expr: $ => prec.right(seq(
      'rhythm',
      field('sieve', choice($.sieve_expr, $.identifier)),
      'on',
      field('unit', $.fraction),
    )),

    sieve_field_expr: $ => prec.right(seq(
      'field',
      field('sieve', choice($.sieve_expr, $.identifier)),
      'on',
      field('carrier', $.symbol),
    )),

    _dist_operand: $ => choice(
      $.identifier,
      $.paren_expr,
      $.dist_expr,
      $.mix_expr,
      $.condition_expr,
      $.temper_expr,
    ),

    // A transform chain may be written inline (`a |> b |> c`) or broken
    // across lines with the operator leading each follow-on line:
    //
    //   voice kick on drums = "bd ~ bd ~"
    //       |> humanize
    //       |> ghost
    //
    // The external scanner emits `_pipe_continuation` (an extra) in
    // place of a statement-terminating newline when an indented
    // follow-on line begins with the chain operator; skipping it lets
    // these rules stay identical for the inline and multi-line
    // spellings, so both render to the same tree with the same
    // left-associative grouping.
    pipe_expr:    $ => prec.left(PREC.pipe,    seq(field('left', $._expr), '|>', field('right', $._expr))),
    compose_expr: $ => prec.left(PREC.compose, seq(field('left', $._expr), '>>', field('right', $._expr))),
    stack_expr:   $ => prec.left(PREC.stack,   seq(field('left', $._expr), '||', field('right', $._expr))),

    binop_expr: $ => choice(
      prec.left(PREC.and, seq(field('left', $._expr),
                              field('op', '&&'),
                              field('right', $._expr))),
      prec.left(PREC.eq,  seq(field('left', $._expr),
                              field('op', choice('==', '!=')),
                              field('right', $._expr))),
      prec.left(PREC.cmp, seq(field('left', $._expr),
                              field('op', choice('<=', '>=', '<', '>')),
                              field('right', $._expr))),
      prec.left(PREC.add, seq(field('left', $._expr),
                              field('op', choice('+', '-')),
                              field('right', $._expr))),
      prec.left(PREC.mul, seq(field('left', $._expr),
                              field('op', choice('*', '/')),
                              field('right', $._expr))),
    ),

    unary_expr: $ => prec(PREC.unary, seq(
      field('op', choice('-', '!')),
      field('operand', $._expr),
    )),

    call_expr: $ => prec(PREC.call, seq(
      field('func', choice($.identifier, $.qualified_ident, alias('fn', $.identifier), alias('variant', $.identifier), alias('handler', $.identifier), alias('with', $.identifier))),
      '(', optional(field('args', commaSep1($._call_arg))), ')',
    )),

    invoke_expr: $ => prec.left(PREC.call, seq(
      field('callee', choice($.paren_expr, $.call_expr, $.invoke_expr)),
      '(', optional(field('args', commaSep1($._expr))), ')',
    )),

    lambda_expr: $ => prec.right(seq(
      'fn', '(', optional(field('params', commaSep1($.value_param))), ')',
      '=>', field('body', $._expr),
    )),

    variant_expr: $ => prec.right(PREC.call, seq(
      'variant', field('label', $.symbol),
      optional(seq('(', field('payload', $._expr), ')')),
    )),

    _call_arg: $ => choice($.kwarg, $._expr),

    kwarg: $ => prec(PREC.bind, seq(
      field('key', choice($.identifier, alias('seed', $.identifier), alias('with', $.identifier))),
      '=',
      field('value', $._expr),
    )),

    field_expr: $ => prec.left(PREC.postfix, seq(
      field('object', $._expr), '.', field('field', $.identifier),
    )),

    index_expr: $ => prec.left(PREC.postfix, seq(
      field('object', $._expr),
      '[', field('index', $._expr), ']',
    )),

    if_expr: $ => prec.right(seq(
      'if', field('cond', $._expr),
      'then', field('then', $._expr),
      'else', field('else', $._expr),
    )),

    let_expr: $ => prec.right(seq(
      'let', field('name', $.identifier),
      '=', field('value', $._expr),
      'in', field('body', $._expr),
    )),

    instance_expr: $ => prec.right(seq(
      'with', 'instance', field('name', $.identifier), ':',
      field('interface', $.identifier), 'in',
      choice(
        field('body', $._expr),
        seq($._indent,
          repeat(seq(field('bindings', $.let_decl), $._newline)),
          field('body', $._expr), $._newline,
          $._dedent,
        ),
      ),
    )),

    destructure_expr: $ => prec.right(seq(
      'let', field('pat', choice($.record_pattern, $.tuple_pattern)),
      '=', field('value', $._expr), 'in', field('body', $._expr),
    )),

    match_expr: $ => prec.right(seq(
      'match', field('scrutinee', $._expr),
      'with', $._indent,
      repeat1(seq($.match_case, $._newline)),
      $._dedent,
    )),

    match_case: $ => seq(
      field('pat', $._pattern),
      optional(field('guard', $.match_guard)),
      '->',
      field('body', $._expr),
    ),

    match_guard: $ => seq('if', field('condition', $._expr)),

    _pattern: $ => choice($.identifier, $.symbol, $.integer, $.string, '_',
      $.record_pattern, $.tuple_pattern, $.variant_pattern),

    record_pattern: $ => seq('{', optional(field('fields', commaSep1($.record_pattern_field))), '}'),

    record_pattern_field: $ => seq(field('name', $.identifier), optional(seq('=', field('pat', $._pattern)))),

    tuple_pattern: $ => seq('(', field('items', $._pattern), ',', field('items', commaSep1($._pattern)), ')'),

    variant_pattern: $ => seq(field('label', $.symbol), '(', field('payload', $._pattern), ')'),

    do_expr: $ => seq(
      'do', $._indent,
      repeat(seq($._do_stmt, $._newline)),
      $._dedent,
    ),

    _do_stmt: $ => choice(
      seq('let', field('name', $.identifier), '=', field('value', $._expr)),
      seq('yield', field('value', $._expr)),
      $._expr,
    ),

    quote_expr: $ => prec.right(seq(
      'quote',
      field('ref', $.qualified_ident),
      'into',
      field('transform', $._expr),
    )),

    at_expr: $ => prec.left(seq(
      field('expr', $._expr),
      'at',
      field('range', $._zoom_selector),
    )),

    perform_expr: $ => seq(
      'perform',
      field('op', choice($.identifier, $.qualified_ident)),
      '(', optional(field('args', commaSep1($._expr))), ')',
    ),

    branch_expr: $ => prec.right(seq(
      'branch', field('tag', $.symbol),
      field('body', $._expr),
    )),

    commit_expr: $ => prec.right(seq(
      'commit', field('tag', $.symbol),
    )),

    // ─────────────────────────────────────────────────────────────────
    // atomic expressions
    // ─────────────────────────────────────────────────────────────────
    _atom_expr: $ => choice(
      $.tuple_expr, $.paren_expr, $.list_expr,
      $.mini_string, $.string,
      $.number_atom, $.pitch_atom, $.fraction,
      $.symbol, $.qualified_ident, $.identifier,
      alias('seed', $.identifier),
      alias('random', $.identifier),
      alias('probability', $.identifier),
      alias('fn', $.identifier),
      alias('variant', $.identifier),
      alias('with', $.identifier),
    ),

    paren_expr: $ => seq('(', $._expr, ')'),
    tuple_expr: $ => seq('(', $._expr, ',', commaSep1($._expr), ')'),
    list_expr:  $ => seq('[', optional(commaSep1($._expr)), ']'),
    ident_list: $ => seq('[', optional(commaSep1($.identifier)), ']'),

    option_block: $ => seq('[', commaSep1($.kwarg), ']'),

    qualified_ident: $ => prec.left(PREC.postfix, seq(
      choice($.identifier, alias('fn', $.identifier), alias('variant', $.identifier), alias('with', $.identifier)), repeat1(seq('.', $.identifier)),
    )),

    mini_string: $ => seq(
      '"', field('content', /[^"\n]*/), '"',
    ),

    string: $ => seq(
      "'", field('content', /[^'\n]*/), "'",
    ),

    registry_name: $ => choice($.symbol, $.string),

    number_atom: $ => prec.left(seq(
      field('value', choice($.float, $.integer)),
      optional(field('unit', $.unit_suffix)),
    )),

    unit_suffix: _ => token.immediate(/[a-zA-Z]+/),

    additive_meter: $ => prec(2, seq(
      field('group', $.integer),
      repeat1(seq('+', field('group', $.integer))),
      '/',
      field('denominator', $.integer),
    )),

    fraction: $ => prec(1, seq($.integer, '/', $.integer)),

    pitch_atom: _ => /[A-G][#b]?-?[0-9]+/,

    symbol: _ => /:[A-Za-z_][A-Za-z0-9_]*/,

    identifier: _ => /[A-Za-z_][A-Za-z0-9_]*/,

    integer: _ => /[0-9]+/,

    float:   _ => /[0-9]+\.[0-9]+([eE][+-]?[0-9]+)?/,

    _numeric_literal: $ => choice($.integer, $.float),

    // Signed numeric literal used by `group ... volume -3 pan 0.5`.
    // We keep it separate from `_numeric_literal` so existing call
    // sites (which never accept a sign) are unaffected.
    signed_number: $ => seq(
      field('sign', optional('-')),
      field('magnitude', choice($.integer, $.float)),
    ),

    line_comment:  _ => token(seq('#', /[^\n]*/)),
    block_comment: _ => token(seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/')),
  },
});

/**
 * Comma-separated list with at least one element.
 * @param {RuleOrLiteral} rule
 * @returns {SeqRule}
 */
function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}
