# libhss

[![crates.io](https://img.shields.io/crates/v/libhss.svg)](https://crates.io/crates/libhss)
[![docs.rs](https://docs.rs/libhss/badge.svg)](https://docs.rs/libhss)
[![CI](https://github.com/altqx/libhss/actions/workflows/ci.yml/badge.svg)](https://github.com/altqx/libhss/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Pure-Rust parser, document model, writer, three-way merger, ASS importer, validator, and ASS compiler for HikariSub Source Files (`.hss`).

`.hss` is a plain-text subtitle source format designed for hand editing and Git workflows. One file holds script metadata, styles, dialogue lines, karaoke syllables, notes, groups, templates, node graphs, effects, motion tracks, chapters, and mux recipes. Generated subtitle lines are build output rather than source state, while manual edits to generated lines are stored as `[change]` blocks.

[Learn more](https://hikarisub.org/en/docs/basics/hss)

## What is included

- **Parser and writer** (`parse_hss`, `parse_hss_with_limits`, `encode_hss`, `encode_block`): full `.hss` v1 grammar, bounded parse limits for untrusted input, structured diagnostics with line/column positions, and span-preserving serialization that keeps unchanged blocks and comments verbatim.
- **Includes** (`resolve_includes`, `IncludeResolver`, `FsIncludeResolver`): cycle detection, cross-file ID collision checks, depth/file/byte limits, and a confined filesystem resolver that prevents path escapes outside the project folder.
- **Three-way merge and diff** (`diff_hss`, `merge_hss`, `stage_row`): block-level and field-level diffs, override-tag-aware text merging, conflict resolution, and Git conflict-marker rendering.
- **ASS import and compile** (`import_ass`, `compile_to_ass`, `verify_compiled_ass`, `LiveBlocks`): converts `.ass` files (including styles, karaoke, templates, extradata, and uuencoded `[Fonts]`/`[Graphics]` attachments) into `.hss`, and compiles `.hss` back to `.ass` with source stamps and pluggable `GeneratorProvider` hooks for external template, graph, effect, or motion engines.
- **Validation and asset checks** (`check_source`, `check_source_with_resolver`, `own_fonts`, `load_hashed_files`): syntax and compile checks returning structured `CheckReport` diagnostics, plus SHA-256 verification for referenced font and graphic assets.
- **ASS and override-tag helpers** (`libhss::ass`, `libhss::override_tags`, `libhss::mux_helpers`): standalone byte-preserving ASS reader/writer, `[Aegisub Extradata]` codec, span-based override-tag tokenizer/rewriter, and cycle-safe chapter parent resolution.

The crate uses `#![forbid(unsafe_code)]` and depends only on pure-Rust crates (`getrandom`, `memchr`, `serde`, `serde_json`, `sha2`).

## Usage

Add `libhss` to `Cargo.toml`:

```toml
[dependencies]
libhss = "0.1"
```

### Parse, inspect, and compile `.hss` to ASS

```rust
use libhss::{
    CompileOptions, HssBlock, NoopGeneratorProvider, compile_to_ass, encode_hss, parse_hss,
};

let source = b"\
HikariSub Source 1
seed: q4m7d2xa
title: Episode 1
playres: 1920 1080

[style Default]
font: 72 Gandhi Sans
colours: &H00FFFFFF &H000000FF &H00201010 &H80000000
margins: 120 120 60

@k3m5x2qa 0:01.0 0:03.5
style: Default
> Hello, world.
";

let parsed = parse_hss(source);
assert!(parsed.diagnostics.is_empty());

let line_count = parsed
    .document
    .blocks
    .iter()
    .filter(|b| matches!(b, HssBlock::Line(_)))
    .count();
assert_eq!(line_count, 1);

let compiled = compile_to_ass(
    &parsed.document,
    None,
    &NoopGeneratorProvider,
    &CompileOptions::default(),
)?;
let ass_text = String::from_utf8(compiled.ass_bytes)?;
assert!(ass_text.contains("Dialogue: 0,0:00:01.00,0:00:03.50,Default"));

let rewritten = encode_hss(&parsed.document);
assert_eq!(rewritten, source);
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Import an `.ass` file to `.hss`

```rust
use libhss::{ImportOptions, encode_hss, import_ass};

let ass = b"\
[Script Info]
ScriptType: v4.00+
Title: Demo

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,48,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Hello
";

let imported = import_ass(ass, &ImportOptions::default())?;
let hss_bytes = encode_hss(&imported.document);
let hss_text = String::from_utf8(hss_bytes)?;
assert!(hss_text.starts_with("HikariSub Source 1\n"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Three-way merge

```rust
use libhss::merge_hss;

let base = b"HikariSub Source 1\nseed: q4m7d2xa\n\n@aaaaaaaa 0:01.0 0:02.0\nstyle: Default\n> One\n";
let ours = b"HikariSub Source 1\nseed: q4m7d2xa\ntitle: Ep 1\n\n@aaaaaaaa 0:01.0 0:02.0\nstyle: Default\n> One\n";
let theirs = b"HikariSub Source 1\nseed: q4m7d2xa\n\n@aaaaaaaa 0:01.0 0:02.0\nstyle: Default\n> One (edited)\n";

let merged = merge_hss(base, ours, theirs)?;
assert!(merged.is_clean());
let result = merged.render_resolved(&[])?;
assert!(result.contains("title: Ep 1"));
assert!(result.contains("> One (edited)"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Validate a file with confined filesystem includes

```rust
use libhss::check_source;
use std::path::Path;

let source = b"HikariSub Source 1\nseed: q4m7d2xa\n\n@k3m5x2qa 0:01.0 0:02.0\nstyle: Default\n> Hi\n";
let report = check_source(source, Path::new("episode.hss"), None);
assert!(report.valid);
assert_eq!(report.compiled_lines, Some(1));
```

## License

MIT. See [LICENSE](LICENSE).
