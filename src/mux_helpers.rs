use crate::id::HssId;
use crate::model::{ChapterBlock, HssBlock};
use std::collections::{HashMap, HashSet};

const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterParent {
    Edition(usize),
    Chapter(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    New,
    OnPath,
    Done,
}

/// Resolves each chapter's parent edition or chapter. Missing parents, cycles, and nesting deeper
/// than 64 levels fall back to `default_edition`.
pub fn resolve_chapter_parents(
    chapters: &[&ChapterBlock],
    editions: &[&HssId],
    default_edition: usize,
) -> Vec<ChapterParent> {
    let edition_at: HashMap<&HssId, usize> = editions
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect();
    let chapter_at: HashMap<&HssId, usize> = chapters
        .iter()
        .enumerate()
        .map(|(i, c)| (&c.id, i))
        .collect();
    let default = ChapterParent::Edition(default_edition);
    let mut parents: Vec<ChapterParent> = chapters
        .iter()
        .map(|chapter| {
            let Some(id) = &chapter.parent else {
                return default;
            };
            edition_at
                .get(id)
                .map(|&i| ChapterParent::Edition(i))
                .or_else(|| chapter_at.get(id).map(|&i| ChapterParent::Chapter(i)))
                .unwrap_or(default)
        })
        .collect();

    let mut visits = vec![Visit::New; chapters.len()];
    let mut depths = vec![0; chapters.len()];
    for start in 0..chapters.len() {
        let mut path = Vec::new();
        let mut at = start;
        while visits[at] == Visit::New {
            visits[at] = Visit::OnPath;
            path.push(at);
            if let ChapterParent::Chapter(parent) = parents[at] {
                at = parent;
            }
        }
        if visits[at] == Visit::OnPath
            && matches!(parents[at], ChapterParent::Chapter(_))
            && let Some(first) = path.iter().position(|&i| i == at)
        {
            for &member in &path[first..] {
                parents[member] = default;
            }
        }
        for &chapter in path.iter().rev() {
            visits[chapter] = Visit::Done;
            if let ChapterParent::Chapter(parent) = parents[chapter] {
                depths[chapter] = depths[parent] + 1;
                if depths[chapter] >= MAX_DEPTH {
                    parents[chapter] = default;
                    depths[chapter] = 0;
                }
            }
        }
    }
    parents
}

pub enum PlacedBlock {
    /// An existing block from the document, edited or unchanged.
    Kept(HssBlock),
    /// A newly inserted block.
    New(HssBlock),
}

impl PlacedBlock {
    pub fn block(&self) -> &HssBlock {
        match self {
            Self::Kept(block) | Self::New(block) => block,
        }
    }

    fn is_new(&self) -> bool {
        matches!(self, Self::New(_))
    }

    fn into_block(self) -> HssBlock {
        match self {
            Self::Kept(block) | Self::New(block) => block,
        }
    }
}

/// Replaces blocks matching `is_kind` with `placed`, preserving the positions of kept blocks and
/// unrelated blocks/comments.
pub fn arrange_blocks(
    mut blocks: Vec<HssBlock>,
    placed: Vec<PlacedBlock>,
    is_kind: fn(&HssBlock) -> bool,
    rank: u8,
) -> Vec<HssBlock> {
    let kept: HashSet<HssId> = placed
        .iter()
        .filter(|p| !p.is_new())
        .filter_map(|p| p.block().id().cloned())
        .collect();
    let mut placed = placed.into_iter().peekable();
    if kept.is_empty() {
        blocks.retain(|b| !is_kind(b));
        let at = blocks
            .iter()
            .rposition(|b| b.canonical_order() <= rank)
            .map_or(0, |i| i + 1);
        blocks.splice(at..at, placed.map(PlacedBlock::into_block));
        return blocks;
    }
    let mut out = Vec::with_capacity(blocks.len() + placed.len());
    for block in blocks {
        if !block.id().is_some_and(|id| kept.contains(id)) {
            if !is_kind(&block) {
                out.push(block);
            }
            continue;
        }
        while let Some(new) = placed.next_if(PlacedBlock::is_new) {
            out.push(new.into_block());
        }
        out.extend(placed.next().map(PlacedBlock::into_block));
        while let Some(new) = placed.next_if(PlacedBlock::is_new) {
            out.push(new.into_block());
        }
    }
    out
}
