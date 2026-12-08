; neume DSL syntax highlighting.
;
; Canonical highlight query: drives every consumer that pulls
; `neume-grammar` (the TUI source pane, the VSCode extension,
; helix/zed integrations). Adding a new keyword or construct to
; `grammar.js` requires one line here; the TUI follows automatically
; because it loads this file directly via
; `neume_grammar::HIGHLIGHTS_QUERY`.

; ---------------------------------------------------------------------------
; Reserved-word keywords. Every literal here is an actual anonymous
; token in the compiled grammar (verified against parser.c's
; `anon_sym_` set), so the tree-sitter Query compiler never rejects
; the file. Adding a new keyword to grammar.js: append it here.
; ---------------------------------------------------------------------------

[
  "album" "all" "arc" "as" "at" "automate" "bar" "bars" "branch"
  "bus" "caps" "cc" "channel" "clap" "click" "command" "commit"
  "complement" "constraint" "controls" "control_protocol" "cue"
  "curve" "cv" "cycle" "cycles" "device" "do" "downbeat" "else" "env" "export"
  "exports" "extends" "follow" "forever" "free" "from" "gongans"
  "group" "handler" "hold" "if" "import" "improv" "in" "input"
  "intensity" "into" "kernel" "launch" "layout" "transform" "let" "lfo"
  "loop" "macro" "mapping" "master" "match" "midi" "mod" "module"
  "ms" "mute" "note" "off" "on" "osc" "over" "pan" "param"
  "perform" "phrase" "plugin" "preset" "press" "probability" "quote"
  "ramp" "random" "record" "release" "route" "scene" "section" "seed" "send"
  "slave" "solo" "state" "strategy" "submix" "surface" "synth"
  "tempo" "then" "theory" "tick" "to" "track" "trigger" "unmute"
  "voice" "voices" "volume" "weighted_choice" "where" "with"
  "yield" "zoom" "use" "exposing" "signature"
  "fn" "variant" "effect" "using" "lacks" "instance"
  "check" "law"
] @keyword

; Directive heads (`@bpm`, `@key`, `@click`, ...).
(directive_name) @attribute

; ---------------------------------------------------------------------------
; Operators and punctuation
; ---------------------------------------------------------------------------

[
  "|>" ">>"
  "+" "-" "*" "/" "==" "!=" "<=" ">=" "<" ">"
  "=" "!"
  ".." "->" ":" "." "," ":="
] @operator

[
  "(" ")" "[" "]" "{" "}"
] @punctuation.bracket

; ---------------------------------------------------------------------------
; Declaration-target names (the thing being declared).
;
; Only entries whose `name:` field actually exists in grammar.js
; appear here; broader colouring of decl heads relies on the
; keyword + identifier defaults above. Tree-sitter validates these
; field names at Query::new time, so a renamed field surfaces
; loudly during `cargo test -p neume-tui`.
; ---------------------------------------------------------------------------

(bus_decl     name: (identifier) @type)
(voice_decl   name: (identifier) @function)
(section_decl name: (string)     @function)
(loop_decl    name: (string)     @function)
(transform_decl    name: (identifier) @function)
(theory_decl  axis: (identifier) @type.builtin)
(let_decl     name: (identifier) @function)
(value_decl   name: (identifier) @function)
(type_signature_decl name: (identifier) @function)
(effect_decl instance: (identifier) @type operation: (identifier) @function)
(effect_decl elaborator: (identifier) @function)
(effect_law_decl instance: (identifier) @type name: (identifier) @function)
(effect_law_decl left: (identifier) @function.call right: (identifier) @function.call)
(handler_law_check instance: (identifier) @type name: (identifier) @function.call)
(handler_law_check handler: (identifier) @function.call)
(lens_law_check name: [(identifier) (qualified_ident)] @function.call)
(lens_law_check "lens" @keyword)
(instance_expr name: (identifier) @variable interface: (identifier) @type)
(route_decl mapping: (identifier) @function.call)
(module_signature name: (identifier) @type)
(module_application name: (identifier) @type)
(hole_expr name: (identifier) @variable)
(lambda_expr (value_param name: (identifier) @variable.parameter))
(variant_field name: (identifier) @constant)
(record_pattern_field name: (identifier) @property)
(macro_decl   name: (identifier) @function)
(performance_macro name: (identifier) @function)
(performance_macro step: [(identifier) (qualified_ident)] @function.call)
(performance_route name: (identifier) @function.call)
(performance_output lane: (identifier) @property)
(cue_decl     name: (string)     @function)

; ---------------------------------------------------------------------------
; Expression-level captures
; ---------------------------------------------------------------------------

(call_expr  func: (identifier) @function.call)
(field_expr field: (identifier) @property)
(kwarg      key:   (identifier) @variable.parameter)
(qualified_ident) @property

; ---------------------------------------------------------------------------
; Literals
; ---------------------------------------------------------------------------

(pitch_atom)   @constant.builtin
(symbol)       @constant
(string)       @string
(mini_string)  @string.special
(integer)      @number
(float)        @number
(fraction)     @number

; ---------------------------------------------------------------------------
; Comments
; ---------------------------------------------------------------------------

(line_comment)  @comment
(block_comment) @comment
