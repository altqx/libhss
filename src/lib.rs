//! Pure-Rust parser, document model, writer, three-way merger, ASS importer, validator,
//! and ASS compiler for HikariSub Source Files (`.hss`).
//!
//! ```
//! use libhss::{CompileOptions, NoopGeneratorProvider, compile_to_ass, encode_hss, parse_hss};
//!
//! let source = b"\
//! HikariSub Source 1
//! seed: q4m7d2xa
//!
//! [style Default]
//! font: 72 Gandhi Sans
//!
//! @k3m5x2qa 0:01.0 0:03.5
//! style: Default
//! > Hello, world.
//! ";
//!
//! let parsed = parse_hss(source);
//! assert!(parsed.diagnostics.is_empty());
//! assert_eq!(encode_hss(&parsed.document), source);
//!
//! let compiled = compile_to_ass(
//!     &parsed.document,
//!     None,
//!     &NoopGeneratorProvider,
//!     &CompileOptions::default(),
//! )
//! .unwrap();
//! assert!(String::from_utf8(compiled.ass_bytes).unwrap().contains("Hello, world."));
//! ```

#![forbid(unsafe_code)]

pub mod ass;
pub mod check;
pub mod compile;
pub mod diagnostics;
pub mod fields;
pub mod fs_includes;
pub mod generated_change;
pub mod graph_scope;
pub mod id;
pub mod import;
pub mod includes;
pub mod karaoke;
pub mod merge;
pub mod model;
pub mod mux_helpers;
pub mod override_tags;
pub mod parser;
pub mod script_paths;
pub mod syllable_text;
pub mod text_merge;
pub mod time;
pub mod tool_info;
pub mod types;
pub mod writer;

pub use check::{
    CheckDiagnostic, CheckReport, CheckSeverity, NamedAsset, Problem, ProblemKind, block_line,
    check_source, check_source_with_resolver, describe_problem, field_line, load_hashed_files,
    own_fonts, read_hashed_files, source_folder,
};
pub use compile::{
    CompileError, CompileOptions, CompileRun, CompiledAss, CompiledAssReadBack, EFFECT_FROM_KEY,
    GeneratedAssLine, GeneratedOrigin, GeneratedOutput, GeneratorContext, GeneratorFailure,
    GeneratorFile, GeneratorProvider, LineMaker, LineSource, LiveBlocks, LiveSource, MadeFrom,
    NoopGeneratorProvider, SOURCE_STAMP_KEY, SourceLines, ass_uu_decode, ass_uu_encode,
    compile_to_ass, decode_generated, encode_generated, has_changed_generated_lines,
    include_offset_of, verify_compiled_ass, without_source_stamp,
};
pub use diagnostics::{HssDiagnostic, HssDiagnosticKind, HssPosition, HssSeverity, ReadOnlyReason};
pub use fields::BlockField;
pub use fs_includes::FsIncludeResolver;
pub use generated_change::{
    ChangeBlock, ChangePlace, Changed, Laid, LaidLine, LineChange, MadePlace, PlaceNumber,
    PlacePart, SourceTimes, change_place, lay_changes,
};
pub use graph_scope::{GraphScope, rewrite_graph_image_paths};
pub use id::{HssId, IdError, derive_line_seed, is_base32_char, lua_seed_53};
pub use import::{
    ImportError, ImportOptions, ImportedAttachment, ImportedHss, KaraokeSources, attachment_file,
    has_karaoke_tags, import_ass, is_view_state_key, section_body,
};
pub use includes::{
    IncludeError, IncludeLimits, IncludeResolver, MAX_INCLUDE_DEPTH, MAX_INCLUDED_FILES,
    MAX_TOTAL_INCLUDED_BYTES, ResolvedDocument, is_absolute_path, resolve_includes,
};
pub use karaoke::{draws_karaoke_marks, has_karaoke_marks};
pub use merge::{
    BlockKey, HssChangeKind, HssConflict, HssDiff, HssDiffRow, HssFieldChange, HssMerge,
    HssMergeRefusal, HssResolutionError, Resolution, diff_hss, merge_hss, stage_row,
};
pub use model::{
    AssBlock, AssExtraDataEntry, BlockMeta, CURRENT_ENGINE, CURRENT_VERSION, ChapterBlock,
    Collisions, EditionBlock, EffectBlock, EffectKind, ExtraItem, GraphBlock, GroupBlock,
    HashedFile, HssBlock, HssDocument, HssHeader, IncludeSpec, KanjiGroup, KaraokeBlock,
    KaraokeHighlight, KaraokeSyllable, KaraokeTag, LineBlock, LineOrigin, MotionBlock, MotionFrame,
    MuxAttachmentBlock, MuxBlock, MuxChaptersSource, MuxTrackBlock, NoteBlock, NoteKind, ParsedHss,
    PluginBlock, StandaloneComment, StyleBlock, TemplateBlock, TemplateClass, TemplateKind,
    TemplateLoop, TemplaterKind, TextDirection, UnknownBlock, VideoCheck,
};
pub use mux_helpers::{ChapterParent, PlacedBlock, arrange_blocks, resolve_chapter_parents};
pub use parser::{ParseLimits, parse_hss, parse_hss_with_limits};
pub use script_paths::{
    script_path_fits_ass, script_paths_of, script_paths_value, unmarked_script_paths,
};
pub use syllable_text::{SyllableCut, SyllableText, TimedKaraoke};
pub use time::{
    TimeParseError, canonical_ass_colour, extract_episode_from_filename, format_hss_number,
    format_hss_time, is_valid_ass_colour, parse_hss_number, parse_hss_time,
};
pub use tool_info::{
    QcNote, number_qc_notes, number_srv3_options, qc_note_of, qc_note_value, read_qc_note, srv3_of,
    srv3_value,
};
pub use types::{
    ArithmeticError, AttachmentKind, Checked, DocumentTime, Extradata, ExtradataEntry,
    FormatRecord, GroupMarker, LineStatus, LineVisibility, MICROS_PER_SECOND, OpaqueRecord,
    PropertyRecord, SectionKind, SourceSpan, StyleRecord, TextEncoding, TimeDelta,
    names_windows_device,
};
pub use writer::{encode_block, encode_hss, encode_with_blocks};
