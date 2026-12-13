//! The page manager pairs pages across section boundaries. Page 0 is a
//! single right-hand cover, pages 1 and 2 form the first open spread.
use super::{Category, RecipeBook, mobs, search};
use bta_assets::PreparedAssets;
use std::collections::HashMap;

pub(super) const SECTIONS: [&str; 8] = [
    "cover",
    "index",
    "search",
    "crafting",
    "furnace",
    "blast_furnace",
    "trommel",
    "mob",
];

#[derive(Clone, Debug)]
pub(super) enum Page {
    Cover,
    Index(usize),
    Search,
    Recipes(usize, Vec<Vec<usize>>),
    Mob(usize),
}
impl Page {
    pub(super) fn section(&self) -> usize {
        match self {
            Page::Cover => 0,
            Page::Index(_) => 1,
            Page::Search => 2,
            Page::Recipes(section, _) => *section,
            Page::Mob(_) => 7,
        }
    }
}

#[derive(Debug)]
pub(super) struct Catalog {
    pub(super) pages: Vec<Page>,
    pub(super) starts: [Option<usize>; 8],
    pub(super) results: usize,
}

impl Catalog {
    pub(super) fn build(
        book: &RecipeBook,
        assets: &PreparedAssets,
        raw: &str,
        base: Option<&Self>,
    ) -> Self {
        let mut pages = vec![Page::Cover, Page::Index(0), Page::Index(14), Page::Search];
        let mut results = 0;
        let query = search::Query::parse(raw);
        if let Some(base) = base {
            let mut keep = vec![false; book.entries.len()];
            for i in search::matching(book, assets, raw) {
                keep[i] = true;
            }
            for (section, per) in [(3, 3), (4, 6), (5, 6), (6, 3)] {
                let rows: Vec<_> = base
                    .pages
                    .iter()
                    .filter_map(|p| match p {
                        Page::Recipes(s, rows) if *s == section => Some(rows),
                        _ => None,
                    })
                    .flatten()
                    .map(|group| {
                        group
                            .iter()
                            .copied()
                            .filter(|&i| keep[i])
                            .collect::<Vec<_>>()
                    })
                    .filter(|row| !row.is_empty())
                    .collect();
                results += rows.len();
                pages.extend(
                    rows.chunks(per)
                        .map(|slice| Page::Recipes(section, slice.to_vec())),
                );
            }
        } else {
            // The exporter retains the original recipe JSON under recipes/.
            // "group" is a display grouping, independent of ingredient groups.
            let groups = std::fs::read(assets.cache_dir.join("recipes/workbench.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok())
                .unwrap_or_default();
            let names: HashMap<_, _> = groups
                .iter()
                .filter_map(|r| Some((r.get("name")?.as_str()?, r.get("group")?.as_str()?)))
                .collect();
            let defs: Vec<_> = assets
                .registry
                .recipes
                .iter()
                .filter(|r| Category::of(&r.recipe_type).is_some())
                .collect();
            for (section, category, per) in [
                (3, Category::Crafting, 3),
                (4, Category::Furnace, 6),
                (5, Category::Blast, 6),
                (6, Category::Trommel, 3),
            ] {
                let mut entries = book.category(category).to_vec();
                entries.sort_by_key(|&i| &defs[i].name);
                let mut indices = HashMap::new();
                let mut rows: Vec<Vec<usize>> = Vec::new();
                for i in entries {
                    if let Some(&group) = names.get(defs[i].name.as_str()) {
                        let j = *indices.entry(group).or_insert_with(|| {
                            rows.push(vec![]);
                            rows.len() - 1
                        });
                        rows[j].push(i);
                    } else {
                        rows.push(vec![i]);
                    }
                }
                results += rows.len();
                pages.extend(
                    rows.chunks(per)
                        .map(|slice| Page::Recipes(section, slice.to_vec())),
                );
            }
        }
        for (i, &species) in mobs::MOBS.iter().enumerate() {
            if base.is_none() || query.matches_mob(assets.lang.translate(mobs::name_key(species))) {
                pages.push(Page::Mob(i));
            }
        }
        let starts = std::array::from_fn(|i| pages.iter().position(|page| page.section() == i));
        Self {
            pages,
            starts,
            results,
        }
    }

    pub(super) fn spread(&self, page: usize) -> usize {
        page.min(self.pages.len() - 1).div_ceil(2)
    }
}

#[test]
fn java_page_boundaries_and_consolidation() {
    let Some(assets) =
        crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root()).unwrap()
    else {
        return;
    };
    let book = RecipeBook::shared(&assets.registry);
    let catalog = Catalog::build(&book, &assets, "", None);
    assert_eq!(catalog.pages.len(), 108);
    assert_eq!(catalog.results, 299);
    assert_eq!(catalog.starts, [0, 1, 3, 4, 72, 77, 87, 90].map(Some));
    assert_eq!(catalog.spread(3), catalog.spread(4));
    assert_eq!(catalog.spread(107), 54);
    assert_eq!(catalog.spread(usize::MAX), 54);
    assert_eq!(
        catalog
            .pages
            .iter()
            .filter_map(|p| if let Page::Recipes(_, r) = p {
                Some(r)
            } else {
                None
            })
            .flatten()
            .filter(|g| g.len() > 1)
            .count(),
        56
    );
}
