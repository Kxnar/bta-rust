//! Language.getRandomWorldName and WorldNameGenerator (8.0.1).
use bta_assets::{PreparedAssets, packs::find_language};
use bta_core::rng::JavaRandom;
use std::cell::RefCell;

const DEFAULT: &str = "assets/minecraft/lang/en_US/worldnames.txt";

pub(super) fn generate(assets: &PreparedAssets, language: &str) -> Option<String> {
    thread_local! {
        static RANDOM: RefCell<JavaRandom> = RefCell::new(JavaRandom::new(crate::cli::random_seed()));
    }
    let draw =
        |bytes: &[u8]| RANDOM.with_borrow_mut(|rng| name(&String::from_utf8_lossy(bytes), rng));
    if language != "en_US"
        && let Some(source) = find_language(&crate::packs::language_dir(), language).source
        && let Ok(files) = source.files()
    {
        // Language replaces the generator on each successful load.
        for path in files
            .iter()
            .rev()
            .filter(|path| path.ends_with("worldnames.txt"))
        {
            if let Ok(Some(bytes)) = source.read(path)
                && let Some(result) = draw(&bytes)
            {
                return Some(result);
            }
        }
    }
    draw(&std::fs::read(assets.cache_dir.join(DEFAULT)).ok()?)
}

fn name(text: &str, rng: &mut JavaRandom) -> Option<String> {
    let headers = ["[adjectives]", "[nouns]", "[place-nouns]", "[formats]"];
    let mut lists: [Vec<&str>; 4] = Default::default();
    let mut section = None;
    for line in text.split(['\n', '\r']) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(i) = headers.iter().position(|&header| line == header) {
            lists[i].clear();
            section = Some(i);
        } else if let Some(i) = section {
            lists[i].push(line);
        }
    }
    if lists.iter().any(Vec::is_empty) {
        return None;
    }
    // Draw all four in declaration order even when a format omits a token.
    let [adjective, noun, place, format] =
        lists.map(|words| words[rng.next_int_bounded(words.len() as i32) as usize]);
    Some(
        format
            .replace("%a", &capitalize(adjective))
            .replace("%n", &capitalize(noun))
            .replace("%p", &capitalize(place)),
    )
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    let mut result = chars.next().unwrap().to_uppercase().to_string();
    result.push_str(chars.as_str());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_name_generation_and_translation() {
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let text = std::fs::read_to_string(cache.join(DEFAULT)).unwrap();
            let mut rng = JavaRandom::new(0);
            for expected in [
                "Big Park",
                "The Impartial Canyon",
                "The Hamlet of Piano",
                "Creek of the Glad",
            ] {
                assert_eq!(name(&text, &mut rng).as_deref(), Some(expected));
            }
        }
        {
            let data = "[formats]\r%a %p %n %n\r[nouns]\nmar\n[adjectives]\r\n# skip\nélevé\n[place-nouns]\nold\n[place-nouns]\nîle ";
            let mut rng = JavaRandom::new(1);
            assert_eq!(name(data, &mut rng).as_deref(), Some("Élevé Île  Mar Mar"));
            assert_eq!(name("[formats]\n%p", &mut rng), None);
        }
    }
}
