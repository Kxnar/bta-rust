//! Command suggestions: the Brigadier tree BTA registers, its parse walk and the
//! `listSuggestions` rules of each argument type.
use super::{
    DAY_TIMES, SEASONS, WEATHER_NAMES, dimension::double_text, has_admin, matches_key,
    matches_namespace, mobspawning, numeric_char, ordinary_command, particle, seasons_cycle, sound,
};
use bta_assets::sounds::SoundIndex;
use bta_world::{BlockPos, Gamemode, Sim};

/// What `ClientCommandSource` reads from the running client.
#[derive(Clone, Copy, Default)]
pub(crate) struct Source<'a> {
    pub(crate) sim: Option<&'a Sim>,
    pub(crate) player: &'a str,
    pub(crate) sounds: Option<&'a SoundIndex>,
}

/// Completed lines, and the offset where their replaced text begins.
#[derive(Default)]
pub(crate) struct Completions {
    pub(crate) start: usize,
    pub(crate) lines: Vec<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    Literal(&'static str),
    Achievement,
    Biome,
    Block,
    Bool,
    Chunk,
    Damage,
    Dimension,
    Entity { single: bool, players: bool },
    FireSpread,
    Gamemode,
    Greedy,
    Integer { min: i32, max: i32 },
    Item,
    Feature,
    Number,
    Particle,
    Quotable,
    RuleInteger,
    Season,
    Sound,
    SoundCategory,
    Summon,
    Tile,
    Time,
    Vector,
    Weather,
}
use Kind::Literal as L;

struct Node(Kind, &'static [Node]);

const END: &[Node] = &[];
const ANY_INT: Kind = Kind::Integer {
    min: i32::MIN,
    max: i32::MAX,
};
const HEALTH: Kind = Kind::Integer { min: 0, max: 32768 };
const ENTITIES: Kind = Kind::Entity {
    single: false,
    players: false,
};
const PLAYERS: Kind = Kind::Entity {
    single: false,
    players: true,
};
const BOOL: &[Node] = &[Node(Kind::Bool, END)];
const RULE_INTEGER: &[Node] = &[Node(Kind::RuleInteger, END)];
const TILE: &[Node] = &[Node(Kind::Tile, END)];
const ACHIEVEMENT: &[Node] = &[Node(Kind::Achievement, END), Node(L("*"), END)];
const MOVE_MODES: &[Node] = &[
    Node(L("force"), END),
    Node(L("move"), END),
    Node(L("normal"), END),
];
const CLONE_TO: Node = Node(
    Kind::Tile,
    &[
        Node(L("replace"), MOVE_MODES),
        Node(L("masked"), MOVE_MODES),
        Node(L("filtered"), &[Node(Kind::Block, MOVE_MODES)]),
    ],
);
const CLONE: Node = Node(
    Kind::Tile,
    &[Node(
        Kind::Tile,
        &[
            CLONE_TO,
            Node(L("to"), &[Node(Kind::Dimension, &[CLONE_TO])]),
        ],
    )],
);
const FILL: &[Node] = &[Node(
    Kind::Tile,
    &[Node(
        Kind::Tile,
        &[Node(
            Kind::Block,
            &[
                Node(L("replace"), &[Node(Kind::Block, END)]),
                Node(L("hollow"), END),
                Node(L("outline"), END),
                Node(L("keep"), END),
                Node(L("destroy"), END),
            ],
        )],
    )],
)];
const GAMERULE: &[Node] = &[
    Node(L("allowSleeping"), BOOL),
    Node(L("allowSprinting"), BOOL),
    Node(L("doDaylightCycle"), BOOL),
    Node(L("doExplosionGriefing"), BOOL),
    Node(L("doFireBurn"), BOOL),
    Node(L("doInstantHealing"), BOOL),
    Node(L("doLightningBurn"), BOOL),
    Node(L("doMobGriefing"), BOOL),
    Node(L("doNightmares"), BOOL),
    Node(L("doSeasonalGrowth"), BOOL),
    Node(L("doWeatherCycle"), BOOL),
    Node(L("dwarfMode"), BOOL),
    Node(L("fireSpread"), &[Node(Kind::FireSpread, END)]),
    Node(L("itemDespawnDelay"), RULE_INTEGER),
    Node(L("keepInventory"), BOOL),
    Node(L("playerItemDespawnDelay"), RULE_INTEGER),
    Node(L("randomTickSpeed"), RULE_INTEGER),
    Node(L("treecapitator"), BOOL),
];
const MESSAGE: &[Node] = &[Node(PLAYERS, &[Node(Kind::Greedy, END)])];
const PARTICLE_MOTION: &[Node] = &[Node(
    Kind::Vector,
    &[Node(ANY_INT, &[Node(Kind::Number, END)])],
)];
const PLACE: &[Node] = &[Node(Kind::Feature, TILE)];
const TELEPORT: &[Node] = &[
    Node(Kind::Dimension, &[Node(Kind::Vector, END)]),
    Node(Kind::Vector, END),
    Node(
        ENTITIES,
        &[
            Node(Kind::Vector, END),
            Node(
                Kind::Entity {
                    single: true,
                    players: false,
                },
                END,
            ),
        ],
    ),
];
const VOLUME_PITCH: &[Node] = &[Node(Kind::Number, &[Node(Kind::Number, END)])];
const WEATHER: &[Node] = &[
    Node(L("clear"), END),
    Node(
        Kind::Weather,
        &[Node(Kind::Time, &[Node(Kind::Number, END)])],
    ),
];
const ROOT: &[Node] = &[
    Node(
        L("achievement"),
        &[
            Node(L("grant"), ACHIEVEMENT),
            Node(L("revoke"), ACHIEVEMENT),
        ],
    ),
    Node(
        L("biome"),
        &[
            Node(L("set"), &[Node(Kind::Biome, END)]),
            Node(L("get"), TILE),
            Node(L("locate"), &[Node(Kind::Biome, END)]),
        ],
    ),
    Node(L("chunk"), &[Node(L("reset"), &[Node(Kind::Chunk, END)])]),
    Node(L("clear"), &[Node(PLAYERS, &[Node(Kind::Item, END)])]),
    Node(
        L("clone"),
        &[CLONE, Node(L("from"), &[Node(Kind::Dimension, &[CLONE])])],
    ),
    Node(
        L("damage"),
        &[Node(ENTITIES, &[Node(Kind::Damage, &[Node(HEALTH, END)])])],
    ),
    Node(L("fill"), FILL),
    Node(
        L("gamemode"),
        &[Node(Kind::Gamemode, &[Node(PLAYERS, END)])],
    ),
    Node(L("gamerule"), GAMERULE),
    Node(L("gen"), PLACE),
    Node(L("generate"), PLACE),
    Node(
        L("give"),
        &[Node(
            PLAYERS,
            &[Node(
                Kind::Item,
                &[Node(Kind::Integer { min: 1, max: 6400 }, END)],
            )],
        )],
    ),
    Node(L("gr"), GAMERULE),
    Node(L("heal"), &[Node(ENTITIES, &[Node(HEALTH, END)])]),
    Node(L("help"), &[Node(Kind::Greedy, END)]),
    Node(L("kill"), &[Node(ENTITIES, END)]),
    Node(L("message"), MESSAGE),
    Node(
        L("mobspawning"),
        &[
            Node(L("list"), END),
            Node(L("set"), &[Node(Kind::Summon, BOOL)]),
            Node(L("passive"), BOOL),
            Node(L("hostile"), BOOL),
        ],
    ),
    Node(L("msg"), MESSAGE),
    Node(
        L("particle"),
        &[Node(
            Kind::Particle,
            &[
                Node(Kind::Vector, PARTICLE_MOTION),
                Node(ENTITIES, PARTICLE_MOTION),
            ],
        )],
    ),
    Node(L("place"), PLACE),
    Node(
        L("playsound"),
        &[Node(
            Kind::Sound,
            &[Node(
                Kind::SoundCategory,
                &[
                    Node(Kind::Vector, VOLUME_PITCH),
                    Node(ENTITIES, VOLUME_PITCH),
                ],
            )],
        )],
    ),
    Node(L("say"), &[Node(Kind::Greedy, END)]),
    Node(L("seed"), END),
    Node(
        L("setblock"),
        &[Node(Kind::Tile, &[Node(Kind::Block, END)])],
    ),
    Node(L("setspawn"), TILE),
    Node(L("setworldspawn"), TILE),
    Node(L("spawn"), &[Node(PLAYERS, END), Node(L("get"), END)]),
    Node(
        L("structure"),
        &[
            Node(
                L("save"),
                &[Node(
                    Kind::Quotable,
                    &[Node(Kind::Tile, &[Node(Kind::Tile, TILE)])],
                )],
            ),
            Node(L("load"), &[Node(Kind::Quotable, TILE)]),
        ],
    ),
    Node(
        L("summon"),
        &[Node(
            Kind::Summon,
            &[Node(
                Kind::Vector,
                &[Node(Kind::Integer { min: 1, max: 255 }, END)],
            )],
        )],
    ),
    Node(L("teleport"), TELEPORT),
    Node(L("tell"), MESSAGE),
    Node(L("tellraw"), MESSAGE),
    Node(
        L("testfor"),
        &[
            Node(L("entity"), &[Node(ENTITIES, END)]),
            Node(
                L("block"),
                &[Node(Kind::Block, TILE), Node(Kind::Tile, TILE)],
            ),
        ],
    ),
    Node(
        L("time"),
        &[
            Node(
                L("query"),
                &[
                    Node(L("daytime"), END),
                    Node(L("gametime"), END),
                    Node(L("day"), END),
                ],
            ),
            Node(
                L("set"),
                &[
                    Node(Kind::Time, END),
                    Node(L(DAY_TIMES[0].0), END),
                    Node(L(DAY_TIMES[1].0), END),
                    Node(L(DAY_TIMES[2].0), END),
                    Node(L(DAY_TIMES[3].0), END),
                    Node(Kind::Season, &[Node(ANY_INT, END)]),
                ],
            ),
            Node(L("add"), &[Node(Kind::Time, END)]),
        ],
    ),
    Node(L("tp"), TELEPORT),
    Node(L("w"), WEATHER),
    Node(L("weather"), WEATHER),
    Node(L("whisper"), MESSAGE),
];

const DAMAGE_TYPES: [&str; 6] = [
    "damagetype.blast",
    "damagetype.combat",
    "damagetype.drown",
    "damagetype.fall",
    "damagetype.fire",
    "damagetype.generic",
];
const DIMENSIONS: [&str; 3] = ["overworld", "nether", "drift"];
const FIRE_SPREAD: [&str; 3] = ["all", "foliage", "none"];

/// `CommandHelper.init` registers these without the class prefix. The letters are the
/// longest constructor's parameters: `i`nt, `s`tring, `b`lock, or `x` for the types
/// `WorldFeatureParameterTypes` cannot read.
const WORLD_FEATURES: [(&str, &str); 53] = [
    ("Algae", ""),
    ("Cactus", ""),
    ("CherryTreeFancy", "iii"),
    ("Clay", "ib"),
    ("DeadBush", "i"),
    ("Dungeon", "iis"),
    ("Fire", "bb"),
    ("Flowers", "iix"),
    ("Glowstone", ""),
    ("GrassPatch", "ii"),
    ("HangingDungeonBasalt", ""),
    ("HangingDungeonGloomstone", ""),
    ("HangingDungeonNetherrack", ""),
    ("HangingDungeonSlate", ""),
    ("Labyrinth", ""),
    ("Lake", "i"),
    ("Liquid", "i"),
    ("Meadow", "x"),
    ("MudPatch", ""),
    ("NetherSpring", "i"),
    ("Ore", "ii"),
    ("Permaice", "ib"),
    ("Pumice", "ib"),
    ("Pumpkin", ""),
    ("RichScorchedDirt", "i"),
    ("SpinifexPatch", ""),
    ("Sponge", ""),
    ("SpoonerTree", "iiiii"),
    ("SpoonerTreeBamboo", "iiiii"),
    ("SpoonerTreeCone", "iiiii"),
    ("SpoonerTreeMangrove", "iiiii"),
    ("SpoonerTreeNormal", "iiiii"),
    ("SpoonerTreePalm", "iiiii"),
    ("SpoonerTreeProcedural", "iiiii"),
    ("SpoonerTreeRainforest", "iiiii"),
    ("SpoonerTreeRound", "iiiii"),
    ("SpoonerTreeStick", "iiiii"),
    ("SugarCane", ""),
    ("SugarCaneTall", ""),
    ("TallGrass", "i"),
    ("Tree", "iii"),
    ("TreeCaatinga", "ii"),
    ("TreeCherry", "iii"),
    ("TreeEucalyptus", "ii"),
    ("TreeFancy", "iii"),
    ("TreeFancyRainforest", "iii"),
    ("TreePalm", "bbxxx"),
    ("TreeShapeSwamp", "iii"),
    ("TreeShrub", "ii"),
    ("TreeTaigaBushy", "ii"),
    ("TreeTaigaTall", "ii"),
    ("TreeTall", "ii"),
    ("TreeThorn", "iiiii"),
];

pub(crate) fn completions(line: &str, source: Source<'_>) -> Completions {
    if !line.starts_with('/') {
        return Completions::default();
    }
    let walk = walk(ROOT, line, 1, source);
    let mut found = Suggestions {
        line,
        found: vec![],
    };
    for node in walk.children.iter().filter(|node| usable(node, source)) {
        suggest(node.0, walk.start, source, &mut found);
    }
    found.finish()
}

fn usable(node: &Node, source: Source<'_>) -> bool {
    // Only the roots carry a `hasAdmin` requirement.
    !matches!(node.0, L(name) if ROOT.iter().any(|root| matches!(root.0, L(root) if root == name))
        && !ordinary_command(name)
        && !has_admin(source.sim))
}

struct Walk {
    children: &'static [Node],
    start: usize,
    exhausted: bool,
    failed: bool,
}

// CommandDispatcher.parseNodes, then CommandContextBuilder.findSuggestionContext at the end.
fn walk(children: &'static [Node], line: &str, start: usize, source: Source<'_>) -> Walk {
    let word = line[start..].split(' ').next().unwrap_or_default();
    let literal = children
        .iter()
        .position(|node| matches!(node.0, L(name) if name == word));
    let relevant = literal.map_or(children, |i| &children[i..=i]);
    let mut best: Option<Walk> = None;
    let mut failed = false;
    for node in relevant {
        if literal.is_none() && matches!(node.0, L(_)) || !usable(node, source) {
            continue;
        }
        let mut reader = Reader { text: line, start };
        if parse(node.0, &mut reader, source).is_none()
            || !matches!(reader.peek(), None | Some(' '))
        {
            failed = true;
            continue;
        }
        let end = reader.start;
        let next = if line.len() >= end + 2 {
            walk(node.1, line, end + 1, source)
        } else if end == line.len() {
            Walk {
                children,
                start,
                exhausted: true,
                failed: false,
            }
        } else {
            Walk {
                children: node.1,
                start: end + 1,
                exhausted: false,
                failed: false,
            }
        };
        let rank = |walk: &Walk| (!walk.exhausted, walk.failed);
        if best.as_ref().is_none_or(|best| rank(&next) < rank(best)) {
            best = Some(next);
        }
    }
    best.unwrap_or(Walk {
        children,
        start,
        exhausted: false,
        failed,
    })
}

struct Suggestions<'a> {
    line: &'a str,
    found: Vec<(usize, String)>,
}

impl Suggestions<'_> {
    fn rest(&self, start: usize) -> String {
        self.line[start..].to_lowercase()
    }

    // SuggestionsBuilder.suggest drops text that is already typed.
    fn add(&mut self, start: usize, text: impl Into<String>) {
        let text = text.into();
        if self.line[start..] != text {
            self.found.push((start, text));
        }
    }

    // CommandHelper.getStringToSuggest: the full id, else the part after ':' or '.'.
    fn add_key(&mut self, start: usize, key: &str) {
        let rest = self.rest(start);
        if let Some(text) = key_to_suggest(key, &rest) {
            self.add(start, text);
        }
    }

    // CommandHelper.suggest, which also matches after each underscore.
    fn add_word(&mut self, start: usize, word: &str) {
        let rest = self.rest(start);
        let lower = word.to_lowercase();
        if lower.starts_with(&rest)
            || lower
                .match_indices('_')
                .any(|(i, _)| lower[i + 1..].starts_with(&rest))
        {
            self.add(start, word);
        }
    }

    // Suggestions.create widens every range to a common one and sorts ignoring case.
    fn finish(self) -> Completions {
        let Some(start) = self.found.iter().map(|(start, _)| *start).min() else {
            return Completions::default();
        };
        let mut lines: Vec<String> = self
            .found
            .iter()
            .map(|(at, text)| format!("{}{text}", &self.line[..*at]))
            .collect();
        lines.sort_by_cached_key(|line| (line.to_lowercase(), line.clone()));
        lines.dedup();
        Completions { start, lines }
    }
}

fn key_to_suggest<'a>(key: &'a str, rest: &str) -> Option<&'a str> {
    let lower = key.to_lowercase();
    if lower.starts_with(rest) {
        return Some(key);
    }
    let at = lower.find(':').or_else(|| lower.find('.'))? + 1;
    (at < key.len() && lower[at..].starts_with(rest)).then(|| &key[at..])
}

/// Brigadier's `StringReader`. `None` stands for a syntax exception.
#[derive(Clone, Copy)]
struct Reader<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<char> {
        self.text[self.start..].chars().next()
    }

    fn eat(&mut self, expected: char) -> Option<()> {
        (self.peek() == Some(expected)).then(|| self.start += expected.len_utf8())
    }

    fn take_while(&mut self, allowed: impl Fn(char) -> bool) -> &'a str {
        let rest = &self.text[self.start..];
        let taken = &rest[..rest.find(|c| !allowed(c)).unwrap_or(rest.len())];
        self.start += taken.len();
        taken
    }

    fn space(&mut self) {
        self.take_while(char::is_whitespace);
    }

    fn unquoted(&mut self) -> &'a str {
        self.take_while(unquoted_char)
    }

    fn string(&mut self) -> Option<String> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return Some(self.unquoted().to_owned());
        };
        self.start += 1;
        let mut out = String::new();
        let mut escaped = false;
        while let Some(c) = self.peek() {
            if escaped && c != quote && c != '\\' {
                return None;
            }
            self.start += c.len_utf8();
            if !escaped && c == quote {
                return Some(out);
            }
            escaped = !escaped && c == '\\';
            if !escaped {
                out.push(c);
            }
        }
        None
    }

    fn number<T: std::str::FromStr>(&mut self) -> Option<T> {
        let start = self.start;
        let number = self.take_while(numeric_char).parse().ok();
        if number.is_none() {
            self.start = start;
        }
        number
    }

    // Ids with a namespace and slashes, ended by metadata, a tag or a space.
    fn id(&mut self) -> &'a str {
        self.take_while(|c| !matches!(c, '[' | '{' | ' '))
    }

    fn coordinate<T: std::str::FromStr>(&mut self) -> Option<()> {
        if self.take_one(['~', '#']) && matches!(self.peek(), None | Some(' ')) {
            return Some(());
        }
        self.number::<T>().map(|_| ())
    }

    fn take_one<const N: usize>(&mut self, any: [char; N]) -> bool {
        any.into_iter().any(|c| self.eat(c).is_some())
    }

    fn coordinates<T: std::str::FromStr>(&mut self, count: usize) -> Option<()> {
        self.coordinate::<T>()?;
        for _ in 1..count {
            // A float or double suffix is read on every coordinate but the last.
            self.take_one(['f', 'd']);
            self.eat(' ')?;
            self.coordinate::<T>()?;
        }
        Some(())
    }

    // NbtHelper.parseNbt, for validity only.
    fn compound(&mut self) -> Option<()> {
        if self.eat('{').is_none() {
            return Some(());
        }
        self.space();
        while !matches!(self.peek(), None | Some('}')) {
            self.string()?;
            self.space();
            self.eat(':')?;
            self.space();
            self.tag()?;
            self.space();
            if self.eat(',').is_none() {
                break;
            }
            self.space();
        }
        self.eat('}')
    }

    fn tag(&mut self) -> Option<()> {
        match self.peek()? {
            '{' => self.compound(),
            '[' => {
                self.start += 1;
                self.space();
                self.list()
            }
            _ => self.string().map(|_| ()),
        }
    }

    fn list(&mut self) -> Option<()> {
        let array = match self.peek()? {
            c @ ('B' | 'S' | 'D') => {
                self.start += 1;
                self.space();
                // An empty byte array leaves its bracket unread.
                if self.peek()? == ']' && c == 'B' {
                    return Some(());
                }
                if self.peek() != Some(']') {
                    self.eat(';')?;
                }
                Some(c)
            }
            _ => None,
        };
        while !matches!(self.peek(), None | Some(']')) {
            self.space();
            match array {
                None => self.tag()?,
                Some(kind) => array_element(kind, &self.string()?)?,
            }
            self.space();
            if self.eat(',').is_none() {
                break;
            }
        }
        self.space();
        self.eat(']')
    }
}

fn unquoted_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+')
}

fn array_element(kind: char, text: &str) -> Option<()> {
    let lower = text.to_ascii_lowercase();
    if kind == 'D' {
        let number = lower.strip_suffix('d').or_else(|| {
            lower
                .split('e')
                .next()
                .is_some_and(|n| n.contains('.'))
                .then_some(lower.as_str())
        })?;
        return number.parse::<f64>().ok()?.is_finite().then_some(());
    }
    let number = lower.strip_suffix(kind.to_ascii_lowercase())?;
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    if kind == 'B' {
        number.parse::<i8>().ok().map(|_| ())
    } else {
        number.parse::<i16>().ok().map(|_| ())
    }
}

/// The suggestion state a hand-written argument parser ends in.
#[derive(Clone, Copy, PartialEq)]
enum Hint {
    None,
    /// Whole names, replacing from the argument's start.
    Names,
    NamesOrSelectors,
    Selectors,
    /// Characters offered only when nothing is left to read.
    AtEnd(&'static [&'static str]),
    Always(&'static str),
    BlockKeys,
    Options,
    Type {
        inverted: bool,
    },
    Sort,
    Gamemode,
}

// ArgumentParser.parseMetadata and the optional tag shared by blocks and items.
fn metadata_and_tag(reader: &mut Reader<'_>, hint: &mut Hint) -> Option<()> {
    *hint = Hint::AtEnd(&["[", "{"]);
    if reader.peek() == Some('[') {
        *hint = Hint::None;
        reader.start += 1;
        reader.space();
        if reader.number::<i32>()? < 0 {
            return None;
        }
        reader.space();
        *hint = Hint::AtEnd(&["]"]);
        reader.eat(']')?;
        *hint = Hint::AtEnd(&["{"]);
    }
    if reader.peek() == Some('{') {
        *hint = Hint::None;
        reader.compound()?;
    }
    Some(())
}

fn block(reader: &mut Reader<'_>, source: Source<'_>, hint: &mut Hint) -> Option<()> {
    *hint = Hint::Names;
    let name = reader.id();
    let known = matches_namespace(AIR, name)
        || source.sim.is_some_and(|sim| {
            let blocks = &sim.registry.blocks;
            blocks
                .iter()
                .any(|def| matches_namespace(&def.namespace_id, name))
        });
    known.then_some(())?;
    metadata_and_tag(reader, hint)
}
const AIR: &str = "minecraft:block/air";

fn item(reader: &mut Reader<'_>, source: Source<'_>, hint: &mut Hint) -> Option<()> {
    *hint = Hint::Names;
    let name = reader.id();
    source
        .sim?
        .registry
        .items
        .iter()
        .any(|def| matches_namespace(&def.namespace_id, name))
        .then_some(())?;
    metadata_and_tag(reader, hint)
}

fn feature(reader: &mut Reader<'_>, source: Source<'_>, hint: &mut Hint) -> Option<()> {
    *hint = Hint::Names;
    let name = reader.string()?;
    let (_, parameters) = WORLD_FEATURES.iter().find(|(key, _)| *key == name)?;
    if parameters.is_empty() {
        return (reader.peek() != Some('[')).then_some(());
    }
    *hint = Hint::Always("[");
    if reader.peek().is_some() {
        *hint = Hint::None;
    }
    reader.eat('[')?;
    for (i, kind) in parameters.char_indices() {
        *hint = Hint::None;
        reader.space();
        match kind {
            'i' => _ = reader.number::<i32>()?,
            's' => _ = reader.string()?,
            'b' => {
                *hint = Hint::BlockKeys;
                let start = reader.start;
                let key = reader.string()?;
                let blocks = &source.sim?.registry.blocks;
                if !blocks
                    .iter()
                    .any(|def| matches_key(&def.translation_key, &key))
                {
                    reader.start = start;
                    return None;
                }
            }
            _ => return None,
        }
        let close = if i + 1 == parameters.len() { "]" } else { "," };
        reader.space();
        if reader.peek().is_none() {
            *hint = Hint::Always(close);
        }
        reader.eat(if close == "]" { ']' } else { ',' })?;
    }
    *hint = Hint::None;
    Some(())
}

/// `EntitySelectorParser`, keeping what suggestions and argument checks read back.
struct Selector {
    hint: Hint,
    many: bool,
    entities: bool,
    current: bool,
    used: Vec<&'static str>,
    type_inverted: bool,
    name_inverted: bool,
}

const OPTIONS: [&str; 13] = [
    "x", "y", "z", "dx", "dy", "dz", "name", "distance", "type", "limit", "sort", "gamemode", "nbt",
];

impl Selector {
    fn new() -> Self {
        Self {
            hint: Hint::NamesOrSelectors,
            many: false,
            entities: false,
            current: false,
            used: vec![],
            type_inverted: false,
            name_inverted: false,
        }
    }

    fn can_use(&self, option: &str) -> bool {
        !self.used.contains(&option) && !(option == "limit" && self.current)
    }

    fn parse(&mut self, reader: &mut Reader<'_>, selectors: bool) -> Option<()> {
        if reader.peek() != Some('@') {
            if reader.peek().is_some() {
                self.hint = Hint::Names;
            }
            self.entities = reader.string()?.starts_with("entity.");
            return Some(());
        }
        if !selectors {
            return None;
        }
        reader.start += 1;
        self.hint = Hint::Selectors;
        let kind = reader.peek()?;
        reader.start += kind.len_utf8();
        match kind {
            'a' => self.many = true,
            'e' => (self.many, self.entities) = (true, true),
            'p' | 'r' => {}
            's' => (self.entities, self.current) = (true, true),
            _ => return None,
        }
        if matches!(kind, 'a' | 'p' | 'r') {
            self.used.push("type"); // limitToType is already Player
        }
        self.hint = Hint::AtEnd(&["["]);
        if reader.eat('[').is_some() {
            self.options(reader)?;
        }
        if !matches!(reader.peek(), None | Some(' ')) {
            self.hint = Hint::None;
        }
        Some(())
    }

    fn options(&mut self, reader: &mut Reader<'_>) -> Option<()> {
        self.hint = Hint::Options;
        reader.space();
        while !matches!(reader.peek(), None | Some(']')) {
            reader.space();
            let start = reader.start;
            let key = reader.string()?;
            let Some(&option) = OPTIONS.iter().find(|name| **name == key) else {
                reader.start = start;
                return None;
            };
            if !self.can_use(option) {
                return None;
            }
            reader.space();
            if reader.eat('=').is_none() {
                reader.start = start;
                return None;
            }
            reader.space();
            self.hint = Hint::None;
            self.value(option, reader)?;
            reader.space();
            self.hint = Hint::AtEnd(&[",", "]"]);
            if reader.eat(',').is_none() {
                break;
            }
            self.hint = Hint::Options;
        }
        reader.eat(']')?;
        self.hint = Hint::None;
        Some(())
    }

    fn value(&mut self, option: &'static str, reader: &mut Reader<'_>) -> Option<()> {
        let start = reader.start;
        let mut inverted = || {
            reader.space();
            let found = reader.eat('!').is_some();
            if found {
                reader.space();
            }
            found
        };
        match option {
            "name" => {
                let inverted = inverted();
                reader.string()?;
                if self.name_inverted && !inverted {
                    return None;
                }
                self.name_inverted |= inverted;
                if inverted {
                    return Some(());
                }
            }
            "nbt" => {
                let inverted = inverted();
                reader.compound()?;
                if inverted {
                    return Some(());
                }
            }
            "type" => {
                let inverted = inverted();
                self.hint = Hint::Type { inverted };
                let name = reader.take_while(|c| c == ':' || unquoted_char(c));
                let known = name == "Player"
                    || mobspawning::ENTITIES
                        .iter()
                        .any(|id| *id == name || id.strip_prefix("minecraft:") == Some(name));
                if !known || self.type_inverted && !inverted {
                    reader.start = start;
                    return None;
                }
                self.type_inverted |= inverted;
            }
            "sort" => {
                self.hint = Hint::Sort;
                if !SORTS.contains(&reader.unquoted()) {
                    reader.start = start;
                    return None;
                }
            }
            "gamemode" => {
                // The value is read as an unquoted string, which cannot hold the '/' in
                // every registered id, so Java rejects all of them.
                self.hint = Hint::Gamemode;
                return None;
            }
            "limit" => {
                let limit = reader.number::<i32>()?;
                if limit < 1 {
                    return None;
                }
                self.many = limit > 1;
            }
            "distance" => distance(reader)?,
            _ => _ = reader.number::<f64>()?,
        }
        self.used.push(option);
        Some(())
    }
}
const SORTS: [&str; 4] = ["nearest", "furthest", "random", "arbitrary"];

// MinMaxBounds.Doubles.fromReader with the option's negative check.
fn distance(reader: &mut Reader<'_>) -> Option<()> {
    let bound = |reader: &mut Reader<'_>| -> Option<Option<f64>> {
        let rest = &reader.text[reader.start..];
        let end = rest
            .char_indices()
            .find(|&(i, c)| !numeric_char(c) || rest[i..].starts_with(".."))
            .map_or(rest.len(), |(i, _)| i);
        reader.start += end;
        if end == 0 {
            return Some(None);
        }
        rest[..end].parse().ok().map(Some)
    };
    let min = bound(reader)?;
    let max = if reader.text[reader.start..].starts_with("..") {
        reader.start += 2;
        bound(reader)?
    } else {
        min
    };
    let valid = match (min, max) {
        (None, None) => false,
        (Some(min), Some(max)) => min >= 0. && min <= max,
        (min, max) => min.or(max).is_some_and(|n| n >= 0.),
    };
    valid.then_some(())
}

fn parse(kind: Kind, reader: &mut Reader<'_>, source: Source<'_>) -> Option<()> {
    let registry = source.sim.map(|sim| &sim.registry);
    let mut hint = Hint::None;
    let known = match kind {
        L(name) => {
            reader.start += name.len();
            true
        }
        Kind::Achievement => {
            let key = reader.string()?;
            registry?
                .achievements
                .iter()
                .any(|def| matches_key(&def.name_key, &key))
        }
        Kind::Biome => {
            let key = reader.take_while(|c| {
                c.is_ascii_digit()
                    || c.is_ascii_lowercase()
                    || matches!(c, '_' | ':' | '/' | '.' | '-')
            });
            registry?
                .biomes
                .iter()
                .any(|def| matches_key(&def.registry_key, key))
        }
        Kind::Block => return block(reader, source, &mut hint),
        Kind::Item => return item(reader, source, &mut hint),
        Kind::Feature => return feature(reader, source, &mut hint),
        Kind::Bool => matches!(&*reader.string()?, "true" | "false"),
        Kind::Chunk => return reader.coordinates::<i32>(2),
        Kind::Tile => return reader.coordinates::<i32>(3),
        Kind::Vector => return reader.coordinates::<f64>(3),
        Kind::Damage => {
            let key = reader.string()?;
            DAMAGE_TYPES.iter().any(|name| matches_key(name, &key))
        }
        Kind::Dimension => {
            let key = reader.string()?;
            DIMENSIONS.contains(&&*key) || matches!(&*key, "0" | "1" | "2")
        }
        Kind::Entity { single, players } => {
            let mut selector = Selector::new();
            selector.parse(reader, true)?;
            !(single && selector.many || players && selector.entities && !selector.current)
        }
        Kind::FireSpread => {
            let value = reader.string()?;
            FIRE_SPREAD.iter().any(|v| v.eq_ignore_ascii_case(&value))
        }
        Kind::Gamemode => {
            let name = reader.id();
            Gamemode::from_argument(name).is_some() || name.parse::<i32>().is_ok()
        }
        Kind::Greedy => {
            reader.start = reader.text.len();
            true
        }
        Kind::Integer { min, max } => (min..=max).contains(&reader.number()?),
        Kind::Number => reader.number::<f64>().is_some(),
        Kind::Particle => {
            let id = reader.string()?;
            particle::IDS
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&id))
        }
        Kind::Quotable => reader.string().is_some(),
        // A value that is not a number falls back to the rule's default.
        Kind::RuleInteger => {
            let start = reader.start;
            reader.string()?;
            reader.start > start
        }
        Kind::Season => {
            let id = reader.string()?;
            SEASONS
                .iter()
                .chain(&super::OTHER_SEASONS)
                .any(|season| season.eq_ignore_ascii_case(&id))
        }
        Kind::Sound => {
            let id = reader.string()?;
            source
                .sounds?
                .events
                .keys()
                .any(|key| key.eq_ignore_ascii_case(&id))
        }
        Kind::SoundCategory => {
            let name = reader.string()?;
            sound::CATEGORIES
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(&name))
        }
        Kind::Summon => {
            let id = reader.id();
            mobspawning::ENTITIES
                .iter()
                .any(|name| matches_namespace(name, id))
        }
        Kind::Time => {
            reader.number::<f32>()?;
            matches!(reader.unquoted(), "" | "d" | "s" | "t")
        }
        Kind::Weather => {
            let key = reader.string()?;
            WEATHER_NAMES
                .iter()
                .any(|(name, _)| matches_key(&format!("weather.{name}"), &key))
        }
    };
    known.then_some(())
}

// ClientCommandSource.getBlockCoordinates: the targeted tile, else the player's feet.
fn tile_origin(sim: &Sim) -> [String; 3] {
    let hit = sim.target();
    let pos = hit
        .filter(|_| sim.hovered_entity(hit, 1.).is_none())
        .map_or_else(
            || BlockPos::from_coords(sim.player.position.to_array()),
            |hit| hit.pos,
        );
    [pos.x, pos.y, pos.z].map(|n| n.to_string())
}

fn suggest_coordinates<T: std::str::FromStr>(
    start: usize,
    origin: &[String],
    out: &mut Suggestions<'_>,
) {
    let rest = &out.line[start..];
    // Java's split drops trailing empty strings.
    let typed: Vec<&str> = rest.trim_end_matches(' ').split(' ').collect();
    let typed = if rest.is_empty() { &[] } else { &*typed };
    if typed == [""] || typed.len() >= origin.len() {
        return;
    }
    let tail = &origin[typed.len()..];
    let mut words: Vec<&str> = typed.to_vec();
    words.extend(tail.iter().map(String::as_str));
    let all = words.join(" ");
    let mut reader = Reader {
        text: &all,
        start: 0,
    };
    if reader.coordinates::<T>(origin.len()).is_some() {
        for count in typed.len() + 1..=words.len() {
            out.add(start, words[..count].join(" "));
        }
    }
}

fn suggest(kind: Kind, start: usize, source: Source<'_>, out: &mut Suggestions<'_>) {
    let mut reader = Reader {
        text: out.line,
        start,
    };
    let registry = source.sim.map(|sim| &sim.registry);
    match kind {
        L(name) => {
            if name.to_lowercase().starts_with(&out.rest(start)) {
                out.add(start, name);
            }
        }
        Kind::Achievement => {
            for def in registry.iter().flat_map(|r| &r.achievements) {
                out.add_key(start, &def.name_key);
            }
        }
        Kind::Biome => {
            for def in registry.iter().flat_map(|r| &r.biomes) {
                out.add_key(start, &def.registry_key);
            }
        }
        Kind::Block => {
            let mut hint = Hint::None;
            let _ = block(&mut reader, source, &mut hint);
            if hint == Hint::Names {
                for def in registry.iter().flat_map(|r| &r.blocks) {
                    out.add_key(start, &def.namespace_id);
                }
                out.add_key(start, AIR);
            } else {
                suggest_hint(hint, reader, source, out);
            }
        }
        Kind::Item => {
            let mut hint = Hint::None;
            let _ = item(&mut reader, source, &mut hint);
            if hint == Hint::Names {
                for def in registry.iter().flat_map(|r| &r.items) {
                    out.add_key(start, &def.namespace_id);
                }
            } else {
                suggest_hint(hint, reader, source, out);
            }
        }
        Kind::Feature => {
            let mut hint = Hint::None;
            let _ = feature(&mut reader, source, &mut hint);
            if hint == Hint::Names {
                for (name, _) in WORLD_FEATURES {
                    out.add_word(start, name);
                }
            } else {
                suggest_hint(hint, reader, source, out);
            }
        }
        Kind::Entity { players, .. } => {
            let mut selector = Selector::new();
            let _ = selector.parse(&mut reader, has_admin(source.sim));
            if matches!(selector.hint, Hint::Names | Hint::NamesOrSelectors) {
                out.add_word(start, source.player);
                let hovered = source
                    .sim
                    .filter(|_| !players)
                    .and_then(|sim| sim.hovered_entity(sim.target(), 1.));
                if let Some((id, ..)) = hovered {
                    out.add_word(start, &format!("entity.{id}"));
                }
            }
            match selector.hint {
                Hint::NamesOrSelectors => add_selectors(start, out),
                Hint::Options => {
                    let rest = out.rest(reader.start);
                    for option in OPTIONS {
                        if selector.can_use(option) && option.starts_with(&rest) {
                            out.add(reader.start, format!("{option}="));
                        }
                    }
                }
                hint => suggest_hint(hint, reader, source, out),
            }
        }
        Kind::Bool => {
            for value in ["true", "false"] {
                if value.starts_with(&out.rest(start)) {
                    out.add(start, value);
                }
            }
        }
        Kind::Chunk => {
            if let Some(sim) = source.sim {
                let [x, _, z] =
                    tile_origin(sim).map(|n| n.parse::<i32>().unwrap_or_default().div_euclid(16));
                suggest_coordinates::<i32>(start, &[x, z].map(|n| n.to_string()), out);
            }
        }
        Kind::Tile => {
            if let Some(sim) = source.sim {
                suggest_coordinates::<i32>(start, &tile_origin(sim), out);
            }
        }
        Kind::Vector => {
            if let Some(sim) = source.sim {
                let origin = sim.player.position.to_array().map(double_text);
                suggest_coordinates::<f64>(start, &origin, out);
            }
        }
        Kind::Damage => {
            for name in DAMAGE_TYPES {
                out.add_key(start, name);
            }
        }
        Kind::Dimension => {
            for name in DIMENSIONS {
                out.add_key(start, name);
            }
        }
        Kind::FireSpread => {
            for value in FIRE_SPREAD {
                if value.starts_with(&out.rest(start)) {
                    out.add(start, value);
                }
            }
        }
        Kind::Gamemode => {
            for mode in GAMEMODES {
                out.add_key(start, mode);
            }
        }
        Kind::Particle => {
            for id in particle::IDS {
                if id.to_lowercase().starts_with(&out.rest(start)) {
                    out.add(start, *id);
                }
            }
        }
        Kind::Season => {
            // ArgumentTypeSeason does not filter by the typed text.
            if source.sim.is_none_or(seasons_cycle) {
                for season in SEASONS {
                    out.add(start, season);
                }
            }
        }
        Kind::Sound => {
            for id in source.sounds.iter().flat_map(|sounds| sounds.events.keys()) {
                if id.starts_with(&out.rest(start)) {
                    out.add(start, id.as_str());
                }
            }
        }
        Kind::SoundCategory => {
            for (name, _) in sound::CATEGORIES {
                if name.starts_with(&out.rest(start)) {
                    out.add(start, name.to_uppercase());
                }
            }
        }
        Kind::Summon => {
            for id in mobspawning::ENTITIES {
                out.add_key(start, id);
            }
        }
        Kind::Time => {
            if reader.number::<f32>().is_some() {
                for unit in ["d", "s", "t"] {
                    out.add_word(reader.start, unit);
                }
            }
        }
        Kind::Weather => {
            for (name, _) in WEATHER_NAMES {
                out.add_key(start, &format!("weather.{name}"));
            }
        }
        Kind::Greedy | Kind::Integer { .. } | Kind::Number | Kind::Quotable | Kind::RuleInteger => {
        }
    }
}
const GAMEMODES: [&str; 5] = ["survival", "creative", "hardcore", "adventure", "spectator"];

fn add_selectors(start: usize, out: &mut Suggestions<'_>) {
    for selector in ["@p", "@a", "@r", "@s", "@e"] {
        out.add(start, selector);
    }
}

fn suggest_hint(hint: Hint, reader: Reader<'_>, source: Source<'_>, out: &mut Suggestions<'_>) {
    let start = reader.start;
    match hint {
        // Java backs up one character: to the '@', or past it once a bad kind was read.
        Hint::Selectors => {
            let back = out.line[..start].chars().next_back();
            add_selectors(start - back.map_or(0, char::len_utf8), out);
        }
        Hint::AtEnd(symbols) if reader.peek().is_none() => {
            for symbol in symbols {
                out.add(start, *symbol);
            }
        }
        Hint::Always(symbol) => out.add(start, symbol),
        Hint::BlockKeys => {
            for def in source.sim.iter().flat_map(|sim| &sim.registry.blocks) {
                out.add_key(start, &def.translation_key);
            }
        }
        Hint::Sort => {
            for sort in SORTS {
                out.add_word(start, sort);
            }
        }
        Hint::Type { inverted } => {
            let rest = out.rest(start);
            let name = rest.strip_prefix('!').unwrap_or(&rest);
            out.add_word(start, "!Player");
            out.add_word(start, "Player");
            for id in mobspawning::ENTITIES {
                let short = id.trim_start_matches("minecraft:");
                if id.starts_with(name) || short.starts_with(name) {
                    out.add_word(start, &format!("!{id}"));
                    if !inverted {
                        out.add_word(start, short);
                        out.add_word(start, id);
                    }
                }
            }
        }
        Hint::Gamemode => {
            let rest = out.rest(start);
            let (name, negated) = rest
                .strip_prefix('!')
                .map_or((&*rest, false), |n| (n, true));
            for mode in GAMEMODES {
                let id = format!("minecraft:gamemode/{mode}");
                let Some(text) = key_to_suggest(&id, name) else {
                    continue;
                };
                if negated || rest.is_empty() {
                    out.add(start, format!("!{text}"));
                }
                if !negated {
                    out.add(start, text);
                }
            }
        }
        _ => {}
    }
}
