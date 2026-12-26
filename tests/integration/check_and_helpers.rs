use libhss::{
    BlockMeta, ChapterBlock, ChapterParent, CheckSeverity, DocumentTime, FsIncludeResolver,
    HssBlock, HssId, IncludeError, IncludeResolver, PlacedBlock, arrange_blocks, check_source,
    check_source_with_resolver, load_hashed_files, parse_hss, resolve_chapter_parents,
    source_folder,
};
use sha2::{Digest, Sha256};
use std::path::Path;

#[test]
fn check_source_validates_valid_and_invalid_documents() {
    let valid =
        b"HikariSub Source 1\nseed: q4m7d2xa\n\n@k3m5x2qa 0:01.0 0:02.0\nstyle: Default\n> Hi\n";
    let report = check_source_with_resolver(valid, Path::new("ep.hss"), None);
    assert!(report.valid);
    assert_eq!(report.block_count, 1);
    assert_eq!(report.compiled_lines, Some(1));
    assert!(report.diagnostics.is_empty());

    let broken = b"not a header\n";
    let bad = check_source_with_resolver(broken, Path::new("ep.hss"), None);
    assert!(!bad.valid);
    assert_eq!(bad.compiled_lines, None);
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.severity == CheckSeverity::Error)
    );
}

#[test]
fn fs_include_resolver_confines_to_project_and_verifies_hashed_assets() {
    let dir = std::env::temp_dir().join(format!("libhss_test_{}", std::process::id()));
    let project = dir.join("proj");
    let sub = project.join("ep");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&sub).unwrap();

    let outside = dir.join("secret.hss");
    std::fs::write(&outside, b"HikariSub Source 1\nseed: a2b3c4d5\n").unwrap();

    let shared = project.join("shared.hss");
    std::fs::write(
        &shared,
        b"HikariSub Source 1\nseed: b2b3c4d5\n\n[style Shared]\nfont: 48 Arial\n",
    )
    .unwrap();

    let font_bytes = b"fake-font-data";
    let font_path = sub.join("test.ttf");
    std::fs::write(&font_path, font_bytes).unwrap();
    let digest: String = Sha256::digest(font_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    let ep = sub.join("ep01.hss");
    let ep_src = format!(
        "HikariSub Source 1\nseed: c2b3c4d5\ninclude: ../shared.hss\nfont-file: test.ttf {digest}\n\n@d2b3c4d5 0:01.0 0:02.0\nstyle: Shared\n> Hello\n"
    );
    std::fs::write(&ep, &ep_src).unwrap();

    let report = check_source(ep_src.as_bytes(), &ep, Some(&project));
    assert!(report.valid, "{:?}", report.diagnostics);
    assert_eq!(report.compiled_lines, Some(1));

    let resolver = FsIncludeResolver::new(&ep, Some(&project));
    assert!(matches!(
        resolver.load("../../secret.hss"),
        Err(IncludeError::OutsideProject(_))
    ));

    let parsed = parse_hss(ep_src.as_bytes());
    let loaded = load_hashed_files(
        &ep,
        ep_src.as_bytes(),
        "font-file",
        &parsed.document.header.font_files,
        &resolver,
    )
    .unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].0, "test.ttf");
    assert_eq!(loaded[0].1, font_bytes);

    let rel = source_folder(&ep, &project.join("out.ass"));
    assert_eq!(rel, "ep");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn chapter_parent_resolution_breaks_cycles_and_arrange_preserves_order() {
    let ed = HssId::parse("e2b3c4d5").unwrap();
    let c1 = HssId::parse("c2b3c4d5").unwrap();
    let c2 = HssId::parse("c3b3c4d5").unwrap();
    let c3 = HssId::parse("c4b3c4d5").unwrap();

    let make = |id: HssId, parent: Option<HssId>| ChapterBlock {
        id,
        start: DocumentTime::from_microseconds(0),
        name: None,
        localized_names: Vec::new(),
        end: None,
        parent,
        hidden: false,
        disabled: false,
        meta: BlockMeta::default(),
    };

    let ch1 = make(c1.clone(), Some(c2.clone()));
    let ch2 = make(c2.clone(), Some(c1.clone()));
    let ch3 = make(c3.clone(), Some(ed.clone()));

    let parents = resolve_chapter_parents(&[&ch1, &ch2, &ch3], &[&ed], 0);
    assert_eq!(
        parents,
        vec![
            ChapterParent::Edition(0),
            ChapterParent::Edition(0),
            ChapterParent::Edition(0),
        ]
    );

    let arranged = arrange_blocks(
        vec![
            HssBlock::Chapter(ch1.clone()),
            HssBlock::Chapter(ch3.clone()),
        ],
        vec![
            PlacedBlock::Kept(HssBlock::Chapter(ch1)),
            PlacedBlock::New(HssBlock::Chapter(ch2)),
        ],
        |b| matches!(b, HssBlock::Chapter(_)),
        12,
    );
    assert_eq!(arranged.len(), 2);
    assert_eq!(arranged[0].id(), Some(&c1));
    assert_eq!(arranged[1].id(), Some(&c2));
}
