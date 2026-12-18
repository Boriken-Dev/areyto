//! What a game's file name says, in the GoodTools and No-Intro styles: `Title (Region) (Languages) (Rev 1)`
//! with GoodTools' bracketed dump flags (`[!]`, `[b1]`, `[T+Eng]`) and a release-list number before it
//! (`1636 - Title`).

/// What a name says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    /// The title, an article moved back to the front (`Addams Family, The` is `The Addams Family`).
    pub title: String,
    /// Regions, lowercase words: `usa`, `japan`, `europe`, `world`.
    pub regions: Vec<String>,
    /// Languages as ISO 639-1 codes, lowercase.
    pub languages: Vec<String>,
    /// Dump and release flags, lowercase words: `verified`, `bad`, `hack`, `translation`, `beta`, `color`.
    pub flags: Vec<String>,
    /// The revision or version written: `1`, `1.1`.
    pub revision: Option<String>,
    /// The disc number, for a game on several discs.
    pub disc: Option<u32>,
    /// The number in a release list, written before the title.
    pub release: Option<u32>,
}

/// GoodTools and No-Intro region words and codes, and the regions each means.
const REGIONS: &[(&str, &[&str])] = &[
    ("u", &["usa"]),
    ("us", &["usa"]),
    ("usa", &["usa"]),
    ("j", &["japan"]),
    ("japan", &["japan"]),
    ("e", &["europe"]),
    ("eu", &["europe"]),
    ("europe", &["europe"]),
    ("w", &["world"]),
    ("world", &["world"]),
    ("ue", &["usa", "europe"]),
    ("ju", &["japan", "usa"]),
    ("uj", &["usa", "japan"]),
    ("jue", &["japan", "usa", "europe"]),
    ("je", &["japan", "europe"]),
    ("f", &["france"]),
    ("fr", &["france"]),
    ("france", &["france"]),
    ("g", &["germany"]),
    ("germany", &["germany"]),
    ("s", &["spain"]),
    ("spain", &["spain"]),
    ("i", &["italy"]),
    ("italy", &["italy"]),
    ("k", &["korea"]),
    ("korea", &["korea"]),
    ("b", &["brazil"]),
    ("brazil", &["brazil"]),
    ("a", &["australia"]),
    ("australia", &["australia"]),
    ("asia", &["asia"]),
    ("ch", &["china"]),
    ("china", &["china"]),
    ("canada", &["canada"]),
    ("nl", &["netherlands"]),
    ("netherlands", &["netherlands"]),
    ("sw", &["sweden"]),
    ("sweden", &["sweden"]),
    ("uk", &["uk"]),
    ("hong kong", &["hong kong"]),
    ("taiwan", &["taiwan"]),
    ("russia", &["russia"]),
    ("scandinavia", &["scandinavia"]),
];

/// Languages a No-Intro name lists (`En,Fr`) and GoodTools translations name (`T+Eng`), as ISO 639-1 codes.
const LANGUAGES: &[(&str, &str)] = &[
    ("en", "en"),
    ("eng", "en"),
    ("fr", "fr"),
    ("fre", "fr"),
    ("de", "de"),
    ("ger", "de"),
    ("es", "es"),
    ("spa", "es"),
    ("it", "it"),
    ("ita", "it"),
    ("nl", "nl"),
    ("pt", "pt"),
    ("por", "pt"),
    ("sv", "sv"),
    ("no", "no"),
    ("da", "da"),
    ("fi", "fi"),
    ("ja", "ja"),
    ("jap", "ja"),
    ("zh", "zh"),
    ("chi", "zh"),
    ("ko", "ko"),
    ("pl", "pl"),
    ("ru", "ru"),
    ("rus", "ru"),
];

/// Parenthesised words that are flags.
const PAREN_FLAGS: &[(&str, &str)] = &[
    ("beta", "beta"),
    ("proto", "prototype"),
    ("prototype", "prototype"),
    ("demo", "demo"),
    ("sample", "demo"),
    ("kiosk", "demo"),
    ("unl", "unlicensed"),
    ("unlicensed", "unlicensed"),
    ("hack", "hack"),
    ("pirate", "pirate"),
    ("c", "color"),
    ("sgb", "super_game_boy"),
    ("virtual console", "virtual_console"),
    ("pd", "public_domain"),
];

fn region(word: &str) -> Option<&'static [&'static str]> {
    let word = word.trim().to_lowercase();
    REGIONS
        .iter()
        .find(|(code, _)| *code == word)
        .map(|(_, regions)| *regions)
}

fn language(word: &str) -> Option<&'static str> {
    let word = word.trim().to_lowercase();
    LANGUAGES
        .iter()
        .find(|(code, _)| *code == word)
        .map(|(_, iso)| *iso)
}

fn push(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|v| v == value) {
        list.push(value.to_string());
    }
}

/// `Title, The` as `The Title`, for the articles a sorted list moves to the end.
fn front_article(title: &str) -> String {
    for article in [
        "The", "A", "An", "Les", "Le", "La", "Die", "Der", "Das", "El",
    ] {
        let tail = format!(", {article}");
        if let Some(rest) = title.strip_suffix(&tail) {
            return format!("{article} {rest}");
        }
        // `Legend of Zelda, The - A Link to the Past`
        let middle = format!(", {article} - ");
        if let Some((head, rest)) = title.split_once(&middle) {
            return format!("{article} {head} - {rest}");
        }
    }
    title.to_string()
}

/// A release-list number written before the title: four digits, `1636 - ` (`007 - ` is a title).
fn release_number(stem: &str) -> (Option<u32>, &str) {
    let digits = stem.chars().take_while(char::is_ascii_digit).count();
    if digits != 4 {
        return (None, stem);
    }
    let rest = &stem[digits..];
    match rest.strip_prefix(" - ") {
        Some(rest) if !rest.is_empty() => (stem[..digits].parse().ok(), rest),
        _ => (None, stem),
    }
}

/// One `(…)` group.
fn paren(name: &mut Name, inner: &str) {
    let lower = inner.trim().to_lowercase();
    // `(USA, Europe)`, `(U)`, `(JU)`
    let parts: Vec<&str> = inner.split([',', '+']).map(str::trim).collect();
    if parts.iter().all(|p| region(p).is_some()) {
        for p in parts {
            for r in region(p).unwrap_or_default() {
                push(&mut name.regions, r);
            }
        }
        return;
    }
    // `(En,Fr,De)`: every part a two-letter code.
    if parts.iter().all(|p| p.len() == 2 && language(p).is_some()) {
        for p in parts {
            if let Some(code) = language(p) {
                push(&mut name.languages, code);
            }
        }
        return;
    }
    if let Some((_, flag)) = PAREN_FLAGS.iter().find(|(word, _)| *word == lower) {
        push(&mut name.flags, flag);
        return;
    }
    for word in ["rev ", "v"] {
        if let Some(rest) = lower.strip_prefix(word) {
            let rest = rest.trim();
            let plain = rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
            let numbered = rest.starts_with(|c: char| c.is_ascii_digit()) || word == "rev ";
            if !rest.is_empty() && plain && numbered {
                name.revision = Some(rest.to_string());
                return;
            }
        }
    }
    for word in ["disc ", "disk ", "cd "] {
        if let Some(rest) = lower.strip_prefix(word) {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse() {
                name.disc = Some(n);
                return;
            }
        }
    }
    if lower.starts_with("beta") {
        push(&mut name.flags, "beta");
    }
    // Anything else (a dumping group's name, a date, a serial) says nothing this reads.
}

/// One `[…]` group: GoodTools' dump codes.
fn bracket(name: &mut Name, inner: &str) {
    let inner = inner.trim();
    if inner == "!" {
        push(&mut name.flags, "verified");
        return;
    }
    if let Some(rest) = inner
        .strip_prefix("T+")
        .or_else(|| inner.strip_prefix("T-"))
    {
        push(&mut name.flags, "translation");
        let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        if let Some(code) = language(&word) {
            push(&mut name.languages, code);
        }
        return;
    }
    let mut chars = inner.chars();
    let (Some(code), rest) = (chars.next(), chars.as_str()) else {
        return;
    };
    if !rest.is_empty()
        && !rest
            .chars()
            .all(|c| c.is_ascii_digit() || c == '+' || c == ' ')
    {
        return;
    }
    let flag = match code {
        'b' => "bad",
        'h' => "hack",
        'a' => "alternate",
        'o' => "overdump",
        'f' => "fixed",
        'p' => "pirate",
        't' => "trainer",
        'x' => "bad_checksum",
        'C' => "color",
        'S' => "super_game_boy",
        _ => return,
    };
    push(&mut name.flags, flag);
}

/// What a file stem says (no extension, no folders).
pub fn parse(stem: &str) -> Name {
    let mut name = Name::default();
    let (release, stem) = release_number(stem.trim());
    name.release = release;
    let cut = stem.find(['(', '[']).unwrap_or(stem.len());
    let title = stem[..cut].trim().trim_end_matches(['-', '_']).trim();
    let title = if title.contains(' ') || !title.contains('_') {
        title.to_string()
    } else {
        title.replace('_', " ")
    };
    name.title = front_article(&title);
    let mut rest = &stem[cut..];
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(end) = rest[open + 1..].find(close) else {
            break;
        };
        let inner = &rest[open + 1..open + 1 + end];
        if close == ')' {
            paren(&mut name, inner);
        } else {
            bracket(&mut name, inner);
        }
        rest = &rest[open + end + 2..];
    }
    name
}
