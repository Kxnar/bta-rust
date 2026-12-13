//! GuidebookPageSearch and SearchQuery.resolve (8.0.1).

use super::super::{
    CONTAINER_TEXT, GuiContext, Ui,
    chat::ChatState,
    recipes::{Category, RecipeBook},
    stack_name,
    widgets::centered_left,
    world_text::WorldText,
};
use bta_assets::PreparedAssets;
use bta_core::registry::ItemStackSpec;
use bta_world::{ItemStack, inventory::resolve};

#[derive(Default, Clone, Debug)]
pub(crate) struct Search {
    field: WorldText,
    pub(crate) focused: bool,
}

impl Search {
    pub(super) fn set(&mut self, text: String) {
        self.field.set(text);
        self.focused = false;
    }
    pub(crate) fn query(&self) -> &str {
        &self.field.value
    }

    /// True when the manager should rebuild its pages using the field's query.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        [x, y]: [f32; 2],
        results: usize,
        tick: u64,
        chat: &mut ChatState,
    ) -> bool {
        let field = [x + 9., y + 30., 120., 20.];
        let clear = [x + 134., y + 30., 20., 20.];
        let mut refresh = false;
        // ScreenGuidebook only dispatches onMouseDown to the clicked page.
        let [mx, my] = ui.mouse;
        if (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
            && mx > x
            && mx < x + 158.
            && my > y
            && my < y + 220.
        {
            let focused = ui.hovered(field);
            if focused && !self.focused {
                self.field.focus(tick);
            }
            self.focused = focused;
            let reset = ui.hovered(clear) || (focused && ui.input.right_pressed);
            if reset {
                self.field.set(String::new());
            }
            refresh = focused || reset;
        }
        if self.focused {
            if ui.input.text_edits.is_empty() {
                self.field.insert(&ui.input.text, 1000);
                if ui.input.backspace {
                    self.field.erase(false, false);
                }
                refresh |= !ui.input.text.is_empty() || ui.input.backspace;
            }
            for edit in &ui.input.text_edits {
                self.field.edit(edit, 1000, chat);
                refresh = true;
            }
        }
        self.field.draw(ui, field, "Search...", self.focused, tick);
        // The page calls ButtonElement.mouseClicked directly, bypassing the screen's sound.
        if ui.button(clear, "X", true) {
            ui.clicks -= 1;
        }
        let lang = &ctx.assets.lang;
        let found = lang
            .translate("guidebook.section.search.result.found")
            .replace("%s", &results.to_string());
        let title = lang.translate("guidebook.section.search.info.modifiers.title");
        for (dy, line) in [(10., found.as_str()), (70., title)] {
            ui.text_flat(
                centered_left(x + 79., ui.width(line)),
                y + dy,
                line,
                CONTAINER_TEXT,
            );
        }
        for i in 1..=9 {
            let key = format!("guidebook.section.search.info.modifiers.{i}");
            let dy = if i == 9 { 170. } else { 75. + 10. * i as f32 };
            ui.text_flat(x + 10., y + dy, lang.translate(&key), CONTAINER_TEXT);
        }
        refresh
    }
}

#[derive(Debug, PartialEq)]
enum Mode {
    All,
    Recipe,
    Usage,
}

pub(super) struct Query {
    mode: Mode,
    scope: Option<String>,
    group: bool,
    text: String,
    strict: bool,
}

impl Query {
    pub(super) fn matches_name(&self, name: &str) -> bool {
        !self.group && self.matches_mob(name)
    }
    pub(super) fn matches_mob(&self, name: &str) -> bool {
        if self.strict {
            name.to_lowercase() == self.text.to_lowercase()
        } else {
            name.to_lowercase().contains(&self.text.to_lowercase())
        }
    }
    pub(super) fn parse(raw: &str) -> Self {
        let mode = match raw.as_bytes() {
            [b'r' | b'R', b':', ..] => Mode::Recipe,
            [b'u' | b'U', b':', ..] => Mode::Usage,
            _ => Mode::All,
        };
        // Java detects mode at the start, then removes every occurrence.
        let rest = raw
            .replace("r:", "")
            .replace("u:", "")
            .replace("R:", "")
            .replace("U:", "");
        let scope = rest
            .starts_with('@')
            .then(|| rest.split(' ').next().unwrap_or_default().replace('@', ""));
        let text = rest
            .replace(&format!("@{}", scope.as_deref().unwrap_or_default()), "")
            .trim_matches(|c| c <= ' ')
            .replace('!', "");
        let group = text.starts_with('#');
        Self {
            mode,
            scope,
            group,
            text: if group {
                text.replace('#', "")
            } else {
                text.to_lowercase()
            },
            strict: raw.ends_with('!'),
        }
    }

    fn in_scope(&self, recipe: &str) -> bool {
        let Some(scope) = self.scope.as_deref() else {
            return true;
        };
        if scope.contains(':') {
            recipe.split('/').next() == scope.split('/').next()
        } else {
            recipe.split(':').next() == Some(scope)
        }
    }
}

pub(crate) fn matching(book: &RecipeBook, assets: &PreparedAssets, raw: &str) -> Vec<usize> {
    let query = Query::parse(raw);
    let reg = &assets.registry;
    let name_matches = |stack: ItemStack| {
        let name = stack_name(assets, stack).to_lowercase();
        if query.strict {
            name == query.text
        } else {
            name.contains(&query.text)
        }
    };
    let special = |id: &str, meta| {
        resolve(
            reg,
            &ItemStackSpec {
                id: id.to_owned(),
                amount: 1,
                meta,
            },
        )
        .is_some_and(name_matches)
    };
    let recipes = reg
        .recipes
        .iter()
        .filter(|r| Category::of(&r.recipe_type).is_some());
    book.entries
        .iter()
        .zip(recipes)
        .enumerate()
        .filter_map(|(i, (entry, def))| {
            if !query.in_scope(&def.name) {
                return None;
            }
            if query.group {
                // ItemStack has identity equality. RecipeSymbol.resolve shares the
                // group's instances only for group inputs. Furnace, blast and
                // trommel usage checks compare the output even in usage mode.
                let uses_group = query.mode != Mode::Recipe
                    && entry.category == Category::Crafting
                    && !query.text.is_empty()
                    && reg.item_groups.contains_key(&query.text)
                    && def.inputs.iter().chain(def.symbols.values()).any(|input| {
                        input
                            .group
                            .as_deref()
                            .is_some_and(|g| g.trim_start_matches('#') == query.text)
                    });
                return uses_group.then_some(i);
            }
            let output = || match entry.recipe_type.as_str() {
                "procedural:RecipeEntryLabelDye" => special("minecraft:item/label", 0),
                "procedural:RecipeEntryMapDuplication" => special("minecraft:item/map", 0),
                "minecraft:crafting/dyeing" => {
                    let [material, dyes] = entry.inputs.as_slice() else {
                        return false;
                    };
                    dyes.options.iter().any(|&dye| {
                        let mut grid = [None; 9];
                        grid[0] = material.shown(0);
                        grid[1] = Some(dye);
                        book.craft(i, &mut grid).is_some_and(name_matches)
                    })
                }
                _ => {
                    entry.output.is_some_and(name_matches)
                        || entry.weighted.iter().any(|w| name_matches(w.stack))
                }
            };
            let usage = || match entry.recipe_type.as_str() {
                "procedural:RecipeEntryLabel" => special("minecraft:item/label", 0),
                "procedural:RecipeEntryLabelDye" => {
                    special("minecraft:item/label", 0) || special("minecraft:item/dye", -1)
                }
                "procedural:RecipeEntryMapDuplication" => special("minecraft:item/map", 0),
                // RecipeEntryDyeing.matchesUsage explicitly checks wet sponge.
                "minecraft:crafting/dyeing" => {
                    special("minecraft:block/sponge_wet", 0)
                        || entry
                            .inputs
                            .first()
                            .is_some_and(|c| c.options.iter().copied().any(name_matches))
                }
                _ => entry
                    .inputs
                    .iter()
                    .any(|c| c.options.iter().copied().any(name_matches)),
            };
            ((query.mode != Mode::Usage && output()) || (query.mode != Mode::Recipe && usage()))
                .then_some(i)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_search_modifiers() {
        let q = Query::parse("R:@minecraft:workbench Stone!");
        assert_eq!(q.mode, Mode::Recipe);
        assert!(q.in_scope("minecraft:workbench/stone"));
        assert!(!q.in_scope("minecraft:furnace/stone"));
        assert_eq!(q.text, "stone");
        assert!(q.strict);
        let q = Query::parse("u:#minecraft:planks");
        assert_eq!(q.mode, Mode::Usage);
        assert!(q.group);
        assert_eq!(q.text, "minecraft:planks");
        let q = Query::parse("u:r:foo! ");
        assert_eq!(q.mode, Mode::Usage);
        assert_eq!(q.text, "foo");
        assert!(!q.strict);
        assert_eq!(Query::parse("r:Oak @wood").text, "oak wood");
        assert_eq!(
            Query::parse("@minecraft!").scope.as_deref(),
            Some("minecraft!")
        );
    }
}
