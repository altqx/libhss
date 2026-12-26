use crate::ass::load_ass;
use crate::compile::{
    CompileError, CompileOptions, GeneratorFailure, NoopGeneratorProvider, compile_to_ass,
};
use crate::diagnostics::{HssDiagnostic, HssDiagnosticKind, HssSeverity, ReadOnlyReason};
use crate::fs_includes::FsIncludeResolver;
use crate::id::HssId;
use crate::includes::{IncludeError, IncludeResolver};
use crate::model::HashedFile;
use crate::parser::{ParseLimits, parse_hss, parse_hss_with_limits};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

/// Something wrong at a place in a source file, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub kind: ProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemKind {
    Source(HssDiagnosticKind),
    /// An include, font or graphic that can't be read.
    File(IncludeError),
    /// A font or graphic whose SHA-256 isn't the one written beside it.
    FileChanged(String),
    /// A block's Lines can't be made. The place is the block's.
    Generator(GeneratorFailure),
    /// No font has this family, so text in it is measured with another one. The place is the style's.
    FontNotFound(String),
    /// The video that the header names can't be read, so the fonts attached to it are missed.
    VideoNotRead(String),
    IncludesNotLoaded,
    CannotCompile(Vec<ReadOnlyReason>),
}

impl Problem {
    pub fn in_file(root: &Path, source: &[u8], diagnostic: HssDiagnostic) -> Self {
        let file = match &diagnostic.kind {
            HssDiagnosticKind::IncludePlayResMismatch { file }
            | HssDiagnosticKind::IncludeChaptersDropped { file } => root.with_file_name(file),
            _ => root.to_path_buf(),
        };
        let line = match &diagnostic.kind {
            HssDiagnosticKind::ScriptPathDoesNotFitAss { path } => {
                field_line(source, "automation", path)
            }
            HssDiagnosticKind::ChangeWithoutLine { change, .. } => {
                block_line(source, change).unwrap_or(1)
            }
            _ => diagnostic.pos.line.max(1),
        };
        Self {
            file,
            line,
            column: diagnostic.pos.column.max(1),
            kind: ProblemKind::Source(diagnostic.kind),
        }
    }

    pub fn of_compile_error(
        root: &Path,
        source: &[u8],
        error: CompileError,
        loaded_paths: &[String],
        resolver: Option<&dyn IncludeResolver>,
    ) -> Self {
        let in_root = |line, kind| Self {
            file: root.to_path_buf(),
            line,
            column: 1,
            kind,
        };
        match error {
            CompileError::Include(IncludeError::UnreadableInclude { path, pos }) => Self {
                file: root.with_file_name(&path),
                line: pos.line.max(1),
                column: pos.column.max(1),
                kind: ProblemKind::File(IncludeError::UnreadableInclude { path, pos }),
            },
            CompileError::Include(error) => {
                let path = match &error {
                    IncludeError::AbsolutePathNotAllowed(path)
                    | IncludeError::OutsideProject(path)
                    | IncludeError::InvalidPath(path)
                    | IncludeError::NotFound(path) => path.as_str(),
                    _ => "",
                };
                in_root(
                    field_line(source, "include", path),
                    ProblemKind::File(error),
                )
            }
            CompileError::Generator { block, failure, .. } => match resolver {
                Some(resolver) => {
                    Self::of_block(root, source, &block, failure, loaded_paths, resolver)
                }
                None => in_root(
                    block_line(source, &block).unwrap_or(1),
                    ProblemKind::Generator(failure),
                ),
            },
            CompileError::CannotCompile(reasons) => in_root(1, ProblemKind::CannotCompile(reasons)),
            CompileError::IncludeResolverRequired => in_root(1, ProblemKind::IncludesNotLoaded),
        }
    }

    /// At the first style of `source` with the font.
    pub fn of_font(root: &Path, source: &[u8], family: String) -> Self {
        let text = String::from_utf8_lossy(source);
        let is_font_field = |line: &str| {
            let value = line.strip_prefix("font: ");
            let value = value.and_then(|value| value.trim().split_once(' '));
            value.is_some_and(|(_, name)| name.trim().trim_start_matches('@') == family)
        };
        Self {
            file: root.to_path_buf(),
            line: text.lines().position(is_font_field).map_or(1, |at| at + 1),
            column: 1,
            kind: ProblemKind::FontNotFound(family),
        }
    }

    pub fn of_video(root: &Path, source: &[u8], name: String) -> Self {
        Self {
            file: root.to_path_buf(),
            line: field_line(source, "video", &name),
            column: 1,
            kind: ProblemKind::VideoNotRead(name),
        }
    }

    /// At the block, in `root` or in one of `loaded_paths`.
    pub fn of_block(
        root: &Path,
        source: &[u8],
        block: &HssId,
        failure: GeneratorFailure,
        loaded_paths: &[String],
        resolver: &dyn IncludeResolver,
    ) -> Self {
        let in_root = block_line(source, block).map(|line| (root.to_path_buf(), line));
        let in_included = || {
            loaded_paths.iter().find_map(|path| {
                let line = block_line(&resolver.load(path).ok()?, block)?;
                Some((root.with_file_name(path), line))
            })
        };
        let (file, line) = in_root
            .or_else(in_included)
            .unwrap_or_else(|| (root.to_path_buf(), 1));
        Self {
            file,
            line,
            column: 1,
            kind: ProblemKind::Generator(failure),
        }
    }
}

/// The text line of the block with `id`.
pub fn block_line(source: &[u8], id: &HssId) -> Option<usize> {
    let source = String::from_utf8_lossy(source);
    let names_id = |line: &str| {
        let head = line.strip_prefix('[').and_then(|line| line.split_once(']'));
        head.is_some_and(|(head, _)| head.split_whitespace().any(|word| word == id.as_str()))
    };
    source.lines().position(names_id).map(|at| at + 1)
}

/// The text line of the `key` field that names `path`, or of the first one with that key.
pub fn field_line(source: &[u8], key: &str, path: &str) -> usize {
    let source = String::from_utf8_lossy(source);
    let fields = || {
        source
            .lines()
            .enumerate()
            .filter_map(|(i, line)| Some((i + 1, line.strip_prefix(key)?.strip_prefix(": ")?)))
    };
    fields()
        .find(|(_, value)| value.starts_with(path))
        .or_else(|| fields().next())
        .map_or(1, |(line, _)| line)
}

pub type NamedAsset = (String, Vec<u8>);

/// Reads `font-file:` assets declared in `source`, reporting missing or modified files.
pub fn own_fonts(
    file: &Path,
    project: Option<&Path>,
    source: &[u8],
) -> (Vec<NamedAsset>, Vec<Problem>) {
    let wanted = parse_hss(source).document.header.font_files;
    let files = FsIncludeResolver::new(file, project);
    read_hashed_files(file, source, "font-file", &wanted, &files)
}

/// Reads the files that `key` fields name, checking each against its SHA-256.
pub fn load_hashed_files(
    file: &Path,
    source: &[u8],
    key: &str,
    wanted: &[HashedFile],
    files: &dyn IncludeResolver,
) -> Result<Vec<NamedAsset>, Vec<Problem>> {
    let (loaded, problems) = read_hashed_files(file, source, key, wanted, files);
    if problems.is_empty() {
        Ok(loaded)
    } else {
        Err(problems)
    }
}

/// Reads hashed asset files and returns both the loaded bytes and any SHA-256 or I/O problems.
pub fn read_hashed_files(
    file: &Path,
    source: &[u8],
    key: &str,
    wanted: &[HashedFile],
    files: &dyn IncludeResolver,
) -> (Vec<NamedAsset>, Vec<Problem>) {
    let mut problems = Vec::new();
    let mut loaded = Vec::new();
    for entry in wanted {
        let kind = match files.load(&entry.path) {
            Ok(bytes) => {
                let is_same = hex(&Sha256::digest(&bytes)) == entry.sha256.to_ascii_lowercase();
                let name = entry.path.rsplit(['/', '\\']).next().unwrap_or(&entry.path);
                loaded.push((name.to_owned(), bytes));
                if is_same {
                    continue;
                }
                ProblemKind::FileChanged(entry.path.clone())
            }
            Err(error) => ProblemKind::File(error),
        };
        problems.push(Problem {
            file: file.to_path_buf(),
            line: field_line(source, key, &entry.path),
            column: 1,
            kind,
        });
    }
    (loaded, problems)
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The path from `output`'s folder to `file`'s folder, or absolute when they share no root.
pub fn source_folder(file: &Path, output: &Path) -> String {
    let folder = |path: &Path| {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        path.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    let (source, target) = (folder(file), folder(output));
    let shared = source
        .components()
        .zip(target.components())
        .take_while(|(a, b)| a == b)
        .count();
    let shares_root = source
        .components()
        .take(shared)
        .any(|part| matches!(part, Component::RootDir));
    if !shares_root {
        return source.to_string_lossy().replace('\\', "/");
    }
    let up = target.components().skip(shared).map(|_| "..".to_owned());
    let down = source
        .components()
        .skip(shared)
        .map(|part| part.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckSeverity {
    Error,
    Warning,
    Info,
}

impl CheckSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckDiagnostic {
    pub line: usize,
    pub column: usize,
    pub severity: CheckSeverity,
    pub code: String,
    pub message: String,
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub valid: bool,
    pub diagnostics: Vec<CheckDiagnostic>,
    pub block_count: usize,
    pub compiled_lines: Option<usize>,
}

fn severity_of(severity: HssSeverity) -> CheckSeverity {
    match severity {
        HssSeverity::Error => CheckSeverity::Error,
        HssSeverity::Warning => CheckSeverity::Warning,
        HssSeverity::Info => CheckSeverity::Info,
    }
}

fn describe_source_kind(kind: &HssDiagnosticKind) -> (&'static str, String) {
    match kind {
        HssDiagnosticKind::InvalidUtf8 => ("invalid_utf8", "Source is not valid UTF-8.".to_owned()),
        HssDiagnosticKind::InputTooLarge { limit, actual } => (
            "input_too_large",
            format!("Input is {actual} bytes, exceeding the {limit}-byte limit."),
        ),
        HssDiagnosticKind::BlockLimitExceeded { limit } => (
            "block_limit_exceeded",
            format!("Exceeded maximum of {limit} blocks."),
        ),
        HssDiagnosticKind::FieldLimitExceeded { limit } => (
            "field_limit_exceeded",
            format!("Exceeded maximum of {limit} fields in a block."),
        ),
        HssDiagnosticKind::BodyLineLimitExceeded { limit } => (
            "body_line_limit_exceeded",
            format!("Exceeded maximum of {limit} body lines."),
        ),
        HssDiagnosticKind::MissingHeader => (
            "missing_header",
            "Missing `HikariSub Source 1` header on line 1.".to_owned(),
        ),
        HssDiagnosticKind::InvalidHeader => (
            "invalid_header",
            "Invalid `HikariSub Source` header.".to_owned(),
        ),
        HssDiagnosticKind::UnsupportedVersion { found } => (
            "unsupported_version",
            format!("Unsupported .hss version {found}."),
        ),
        HssDiagnosticKind::UnsupportedEngine {
            found,
            max_supported,
        } => (
            "unsupported_engine",
            format!("Unsupported engine {found} (max supported {max_supported})."),
        ),
        HssDiagnosticKind::UnknownRequiredFeature { feature } => (
            "unknown_required_feature",
            format!("Unknown required feature `{feature}`."),
        ),
        HssDiagnosticKind::UnsupportedTextFormat { format } => (
            "unsupported_text_format",
            format!("Unsupported text format `{format}`."),
        ),
        HssDiagnosticKind::GitConflictMarker => (
            "git_conflict_marker",
            "Git merge conflict marker found in .hss source.".to_owned(),
        ),
        HssDiagnosticKind::SyntaxError => {
            ("syntax_error", "Syntax error in .hss source.".to_owned())
        }
        HssDiagnosticKind::HeaderFlagNotAllowed { key } => (
            "header_flag_not_allowed",
            format!("Header flag `{key}` is not allowed."),
        ),
        HssDiagnosticKind::HeaderBodyNotAllowed { key } => (
            "header_body_not_allowed",
            format!("Header key `{key}` does not allow a body."),
        ),
        HssDiagnosticKind::InvalidId { raw } => {
            ("invalid_id", format!("Invalid block id `{raw}`."))
        }
        HssDiagnosticKind::DuplicateId {
            original,
            reassigned,
        } => (
            "duplicate_id",
            format!(
                "Duplicate block id `{}`; reassigned to `{}`.",
                original.as_str(),
                reassigned.as_str()
            ),
        ),
        HssDiagnosticKind::DanglingReference { field, target } => (
            "dangling_reference",
            format!(
                "Field `{field}` references unknown id `{}`.",
                target.as_str()
            ),
        ),
        HssDiagnosticKind::RepeatedKey { key } => {
            ("repeated_key", format!("Repeated field key `{key}`."))
        }
        HssDiagnosticKind::InvalidTime { raw } => {
            ("invalid_time", format!("Invalid time value `{raw}`."))
        }
        HssDiagnosticKind::NegativeTimeNotAllowed { raw } => (
            "negative_time_not_allowed",
            format!("Negative time `{raw}` is not allowed here."),
        ),
        HssDiagnosticKind::InvalidNumber { key, raw } => (
            "invalid_number",
            format!("Invalid numeric value `{raw}` for `{key}`."),
        ),
        HssDiagnosticKind::InvalidColour { key, raw } => (
            "invalid_colour",
            format!("Invalid colour value `{raw}` for `{key}`."),
        ),
        HssDiagnosticKind::InvalidFieldValue { key, raw } => (
            "invalid_field_value",
            format!("Invalid value `{raw}` for field `{key}`."),
        ),
        HssDiagnosticKind::MissingRequiredField { key } => (
            "missing_required_field",
            format!("Missing required field `{key}`."),
        ),
        HssDiagnosticKind::DuplicateStyle { name } => {
            ("duplicate_style", format!("Duplicate style name `{name}`."))
        }
        HssDiagnosticKind::DuplicatePlugin { plugin_id } => (
            "duplicate_plugin",
            format!("Duplicate plugin block `{plugin_id}`."),
        ),
        HssDiagnosticKind::DuplicateDefaultEdition => (
            "duplicate_default_edition",
            "Multiple default editions declared.".to_owned(),
        ),
        HssDiagnosticKind::DuplicateGeneratorForLine { line_id } => (
            "duplicate_generator_for_line",
            format!("Multiple generators target line `{}`.", line_id.as_str()),
        ),
        HssDiagnosticKind::ChapterParentCycle { chapter_id } => (
            "chapter_parent_cycle",
            format!("Chapter `{}` forms a parent cycle.", chapter_id.as_str()),
        ),
        HssDiagnosticKind::InvalidChapterParent { chapter_id, target } => (
            "invalid_chapter_parent",
            format!(
                "Chapter `{}` references invalid parent `{}`.",
                chapter_id.as_str(),
                target.as_str()
            ),
        ),
        HssDiagnosticKind::ChapterWithoutEndInOrderedEdition { chapter_id } => (
            "chapter_without_end",
            format!(
                "Chapter `{}` in ordered edition is missing an end time.",
                chapter_id.as_str()
            ),
        ),
        HssDiagnosticKind::SyllableOrderDecreasing => (
            "syllable_order_decreasing",
            "Karaoke syllable times must not decrease.".to_owned(),
        ),
        HssDiagnosticKind::SyllablePastBlockEnd => (
            "syllable_past_block_end",
            "Karaoke syllable extends past the block end time.".to_owned(),
        ),
        HssDiagnosticKind::BodyEndsWithEmptyLine { key } => (
            "body_ends_with_empty_line",
            format!("Body of `{key}` ends with an empty line."),
        ),
        HssDiagnosticKind::LineMissingText => (
            "line_missing_text",
            "Line block is missing its `>` text body.".to_owned(),
        ),
        HssDiagnosticKind::LineMultipleText => (
            "line_multiple_text",
            "Line block has multiple `>` text bodies.".to_owned(),
        ),
        HssDiagnosticKind::LineTextNotLast => (
            "line_text_not_last",
            "Line `>` text body must appear after all fields.".to_owned(),
        ),
        HssDiagnosticKind::UnknownField { key } => {
            ("unknown_field", format!("Unknown field `{key}`."))
        }
        HssDiagnosticKind::UnknownFlag { flag } => {
            ("unknown_flag", format!("Unknown flag `{flag}`."))
        }
        HssDiagnosticKind::UnknownBlockKind { kind } => (
            "unknown_block_kind",
            format!("Unknown block kind `{kind}`."),
        ),
        HssDiagnosticKind::IncludeCycle { chain } => (
            "include_cycle",
            format!("Include cycle detected: {}.", chain.join(" -> ")),
        ),
        HssDiagnosticKind::IncludeCrossFileDuplicateId {
            id,
            first_file,
            second_file,
        } => (
            "include_duplicate_id",
            format!(
                "Duplicate id `{}` across `{first_file}` and `{second_file}`.",
                id.as_str()
            ),
        ),
        HssDiagnosticKind::IncludePlayResMismatch { file } => (
            "include_playres_mismatch",
            format!("Included file `{file}` has a different PlayRes."),
        ),
        HssDiagnosticKind::IncludeChaptersDropped { file } => (
            "include_chapters_dropped",
            format!("Chapters from included file `{file}` are ignored."),
        ),
        HssDiagnosticKind::ChangeWithoutLine { change, source } => (
            "change_without_line",
            format!(
                "Change `{}` targets missing generated line from `{}`.",
                change.as_str(),
                source.as_str()
            ),
        ),
        HssDiagnosticKind::ScriptPathDoesNotFitAss { path } => (
            "script_path_not_ass",
            format!("Automation script path `{path}` cannot be represented in ASS."),
        ),
        HssDiagnosticKind::ScriptFoundByImport { path } => (
            "script_found_by_import",
            format!("Automation script `{path}` was resolved relative to the file."),
        ),
    }
}

fn describe_include_error(error: &IncludeError) -> (&'static str, String) {
    match error {
        IncludeError::NotFound(path) => (
            "include_not_found",
            format!("Included file `{path}` not found."),
        ),
        IncludeError::AbsolutePathNotAllowed(path) => (
            "include_absolute_path",
            format!("Absolute include path `{path}` is not allowed."),
        ),
        IncludeError::OutsideProject(path) => (
            "include_outside_project",
            format!("Include path `{path}` escapes the project folder."),
        ),
        IncludeError::InvalidPath(path) => (
            "include_invalid_path",
            format!("Invalid include path `{path}`."),
        ),
        IncludeError::UnreadableInclude { path, .. } => (
            "include_unreadable",
            format!("Included file `{path}` has parse errors."),
        ),
        other => ("include_error", format!("{other}")),
    }
}

pub fn describe_problem(problem: &Problem) -> (&'static str, String) {
    match &problem.kind {
        ProblemKind::Source(kind) => describe_source_kind(kind),
        ProblemKind::File(err) => describe_include_error(err),
        ProblemKind::FileChanged(path) => (
            "file_changed",
            format!("Asset `{path}` changed since its SHA-256 digest was recorded."),
        ),
        ProblemKind::Generator(failure) => (
            "generator_failure",
            format!("Generator failed: {failure:?}"),
        ),
        ProblemKind::FontNotFound(family) => (
            "font_not_found",
            format!("Font family `{family}` was not found."),
        ),
        ProblemKind::VideoNotRead(name) => (
            "video_not_read",
            format!("Video `{name}` could not be read."),
        ),
        ProblemKind::IncludesNotLoaded => (
            "includes_not_loaded",
            "Document has includes that could not be resolved.".to_owned(),
        ),
        ProblemKind::CannotCompile(reasons) => {
            let text = reasons
                .iter()
                .map(|r| match r {
                    ReadOnlyReason::HigherVersion(v) => format!("higher version {v}"),
                    ReadOnlyReason::HigherEngine(e) => format!("higher engine {e}"),
                    ReadOnlyReason::UnknownRequiredFeature(f) => format!("unknown feature `{f}`"),
                    ReadOnlyReason::UnsupportedTextFormat(f) => format!("unsupported format `{f}`"),
                    ReadOnlyReason::ParseErrors => "parse errors".to_owned(),
                    ReadOnlyReason::GitConflictMarkers => "git conflict markers".to_owned(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            (
                "cannot_compile",
                format!("Document cannot compile: {text}."),
            )
        }
    }
}

/// Validates and compile-checks `.hss` source bytes without writing to disk.
pub fn check_source(source: &[u8], file: &Path, project: Option<&Path>) -> CheckReport {
    let files = FsIncludeResolver::new(file, project);
    check_source_with_resolver(source, file, Some(&files))
}

/// Validates and compile-checks `.hss` source bytes using an explicit include resolver.
pub fn check_source_with_resolver(
    source: &[u8],
    file: &Path,
    resolver: Option<&dyn IncludeResolver>,
) -> CheckReport {
    let parsed = parse_hss_with_limits(source, ParseLimits::default());
    let block_count = parsed.document.blocks.len();
    let mut diagnostics = Vec::with_capacity(parsed.diagnostics.len());

    for diag in &parsed.diagnostics {
        let severity = severity_of(diag.severity);
        let excerpt = (!diag.excerpt.is_empty()).then(|| diag.excerpt.clone());
        let problem = Problem::in_file(file, source, diag.clone());
        let (code, message) = describe_problem(&problem);
        diagnostics.push(CheckDiagnostic {
            line: problem.line,
            column: problem.column,
            severity,
            code: code.to_owned(),
            message,
            excerpt,
        });
    }

    let has_parse_error = diagnostics
        .iter()
        .any(|d| d.severity == CheckSeverity::Error);
    if has_parse_error || parsed.document.is_read_only() {
        if !has_parse_error && !parsed.document.read_only.is_empty() {
            let problem = Problem {
                file: file.to_path_buf(),
                line: 1,
                column: 1,
                kind: ProblemKind::CannotCompile(parsed.document.read_only.clone()),
            };
            let (code, message) = describe_problem(&problem);
            diagnostics.push(CheckDiagnostic {
                line: 1,
                column: 1,
                severity: CheckSeverity::Error,
                code: code.to_owned(),
                message,
                excerpt: None,
            });
        }
        return CheckReport {
            valid: false,
            diagnostics,
            block_count,
            compiled_lines: None,
        };
    }

    let root_path = file
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let options = CompileOptions {
        root_path,
        ..CompileOptions::default()
    };

    let compiled_lines =
        match compile_to_ass(&parsed.document, resolver, &NoopGeneratorProvider, &options) {
            Ok(ass) => {
                for diag in ass.diagnostics {
                    let severity = severity_of(diag.severity);
                    let excerpt = (!diag.excerpt.is_empty()).then(|| diag.excerpt.clone());
                    let problem = Problem::in_file(file, source, diag);
                    let (code, message) = describe_problem(&problem);
                    let entry = CheckDiagnostic {
                        line: problem.line,
                        column: problem.column,
                        severity,
                        code: code.to_owned(),
                        message,
                        excerpt,
                    };
                    if !diagnostics.contains(&entry) {
                        diagnostics.push(entry);
                    }
                }
                Some(load_ass(&ass.ass_bytes).lines().count())
            }
            Err(error) => {
                let problem = Problem::of_compile_error(file, source, error, &[], None);
                let (code, message) = describe_problem(&problem);
                diagnostics.push(CheckDiagnostic {
                    line: problem.line,
                    column: problem.column,
                    severity: CheckSeverity::Error,
                    code: code.to_owned(),
                    message,
                    excerpt: None,
                });
                None
            }
        };

    let valid = !diagnostics
        .iter()
        .any(|d| d.severity == CheckSeverity::Error);
    CheckReport {
        valid,
        diagnostics,
        block_count,
        compiled_lines,
    }
}
