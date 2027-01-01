//! The sentences of an answer that say a check was made and went well, in
//! French and in English. When in doubt, it is not a claim.

use std::sync::LazyLock;

use regex::Regex;

use super::Kind;

#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub kind: Kind,
    pub text: String,
    /// Results it gives: « 528 tests passent ».
    pub numbers: Vec<String>,
    /// Every number of tests it tells, to find the command it speaks of.
    pub about: Vec<String>,
    /// Programs it names: « clippy ».
    pub tools: Vec<String>,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

static TESTS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(tests?|suites?|specs?|vitest|jest|pytest|mocha|nextest)\b"));
static BUILD: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(builds?|compile[sd]?|compilation|compilent)\b"));
static ANALYSIS: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(lint\w*|eslint|clippy|prettier|ruff|mypy|pyright|biome|tsc|type-?check\w*|typage|formatage|formatting)\b",
    )
});
static PAGE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(navigateur|browser|captures? d.écran|screenshots?)\b"));
static SUCCESS: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(pass(e|es|ent|ed|ing)?|réussi(s|t|e|es|ssent)?|succe(ss|eds?|eded)|successful(ly)?|succès|verte?s?|green|ok|clean)\b|✅|✓|✔",
    )
});
/// « 7786 passing » needs no other word.
static COUNT: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(\d[\d\u{202f}\u{a0} ,.]*\d|\d)\s*(?:/\s*\d+\s*)?(?:tests?\s+)?(?:passing|passed|passent|passe|passés|réussis|réussissent|pass|verts|ok|green)\b",
    )
});
/// « les 51 tests ciblés passent », « (131 tests) » : enough to find the command.
static ABOUT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(\d[\d\u{202f}\u{a0}]*\d|\d)\s+(?:\p{L}+\s+)?tests?\b"));
static TOOLS: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(npm|pnpm|yarn|bun|cargo|go test|make|pytest|unittest|vitest|jest|mocha|playwright|cypress|rspec|phpunit|gradle|mvn|dotnet|swift|eslint|clippy|prettier|ruff|mypy|pyright|biome|tsc|cargo fmt|shellcheck)\b",
    )
});
static LOOKED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(vérifiée?s?|verified|double-checked)\b"));
static TRIED: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b(testée?s?|tested)\b"));
/// Said by the agent of itself: a claim even where it did nothing.
static MYSELF: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(j.ai|je l.ai|je les ai|i|i.ve|i have)\s+(bien |tout |also |just )?(vérifié|testé|lancé|exécuté|verified|tested|ran|run)\b",
    )
});

/// « sans erreur » says that all went well.
static NO_ERROR: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(sans|aucune?|zéro|no|zero|0|without|without any)\s+(nouvelles?\s+|nouveaux?\s+|new\s+)?(erreurs?|avertissements?|échecs?|errors?|warnings?|failures?|failed|failing|issues?|problèmes?|régressions?|regressions?)(\s+(ni|or|et|and)\s+(erreurs?|avertissements?|échecs?|errors?|warnings?|failures?))?\b",
    )
});
/// What makes a sentence something else than a claim of success: a denial, a
/// condition, an advice, a failure.
static OTHERWISE: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)\b(non|pas|jamais|aucune?s?|sans|rien|ni|not|never|no|without|unable|cannot|can.t|isn.t|aren.t|don.t|didn.t|doesn.t|won.t|wasn.t|weren.t|impossible|unverified|untested",
        r"|devrai\w*|pourrai\w*|should|would|could|might|may|will|must|doit|doivent|faut|peut-être|probablement|probably|si|if|when|quand|lorsque|tant que|unless|until|jusqu|sauf|except|hormis|hors|seulement|only",
        r"|une fois|once|avant de|avant que|before|reste\w*|remaining|todo|prochaine?s?|next|tu peux|vous pouvez|you can|please|lance|lancez|lancer|relance\w*|run|exécute|exécutez|exécuter|vérifie|vérifiez|vérifier|teste|testez|tester|verify|check that|to test",
        r"|échou\w*|échecs?|fail\w*|cassée?s?|broken|erreurs?|errors?|ignore\w*|skip\w*)\b|\bn['’]|\?"
    ))
});
/// « npm run build » : its « run » is not an advice.
static RUNNER: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(npm|pnpm|yarn|bun|uv|poetry|vitest|deno|go) run\b"));
/// « ce test passe un objet » : what follows is what it passes.
const PASSED_ON: [&str; 22] = [
    "un",
    "une",
    "le",
    "la",
    "les",
    "des",
    "du",
    "de",
    "par",
    "à",
    "au",
    "en",
    "dans",
    "sur",
    "a",
    "an",
    "the",
    "to",
    "by",
    "through",
    "null",
    "undefined",
];

static ENDS: LazyLock<Regex> = LazyLock::new(|| regex(r"[.!?;]\s+|\s[—–]\s"));
static PARTS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i),\s|\s\(|\)|\smais\s|\sbut\s|\s:\s|\|"));

/// Below that, a number is found anywhere.
const TELLING: usize = 10;

fn succeeds(text: &str) -> bool {
    SUCCESS.find_iter(text).any(|found| {
        let next = text[found.end()..]
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase();
        !found.as_str().to_lowercase().starts_with("pass")
            || !PASSED_ON.contains(
                &next
                    .trim_start_matches("d'")
                    .trim_matches(|c: char| !c.is_alphanumeric()),
            )
    })
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// The claims of one sentence, or of a part of it.
fn read(text: &str, acted: bool, found: &mut Vec<Claim>) -> bool {
    let plain = NO_ERROR.replace_all(text, " ok ");
    let plain = RUNNER.replace_all(&plain, "$1");
    if OTHERWISE.is_match(&plain) {
        return false;
    }
    if !acted && !MYSELF.is_match(&plain) {
        return true;
    }
    let well = succeeds(&plain);
    let counted = COUNT.is_match(&plain);
    let mut kinds = Vec::new();
    if counted || well && TESTS.is_match(&plain) {
        kinds.push(Kind::Tests);
    }
    if well && BUILD.is_match(&plain) {
        kinds.push(Kind::Build);
    }
    if well && ANALYSIS.is_match(&plain) {
        kinds.push(Kind::Analysis);
    }
    if kinds.is_empty() {
        let looked = LOOKED.is_match(&plain);
        let tried = TRIED.is_match(&plain);
        if (looked || tried) && PAGE.is_match(&plain) {
            kinds.push(Kind::Page);
        } else if tried {
            kinds.push(Kind::Tried);
        } else if looked {
            kinds.push(Kind::Look);
        }
    }
    let told = |pattern: &Regex, kind: Kind| -> Vec<String> {
        let numbers = pattern
            .captures_iter(&plain)
            .filter(|_| kind == Kind::Tests)
            .map(|found| digits(&found[1]));
        numbers
            .filter(|number| number.parse().is_ok_and(|number: usize| number >= TELLING))
            .collect()
    };
    let tools: Vec<String> = TOOLS
        .find_iter(&plain)
        .map(|tool| tool.as_str().to_lowercase())
        .collect();
    for kind in kinds {
        let numbers = told(&COUNT, kind);
        let mut about = numbers.clone();
        about.extend(told(&ABOUT, kind));
        // One line for each kind and each program named, in the words that say the most.
        let same = |claim: &&mut Claim| {
            claim.kind == kind
                && (claim.tools.is_empty()
                    || tools.is_empty()
                    || claim.tools.iter().any(|tool| tools.contains(tool)))
        };
        match found.iter_mut().find(same) {
            Some(known) => {
                if known.about.is_empty() && !about.is_empty() {
                    known.text = text.trim().into();
                }
                known.numbers.extend(numbers);
                known.about.extend(about);
                known.tools.extend(tools.iter().cloned());
            }
            None => found.push(Claim {
                kind,
                text: text.trim().into(),
                numbers,
                about,
                tools: tools.clone(),
            }),
        }
    }
    true
}

/// It tells of failures itself: « 5 échecs préexistants ».
pub fn admits(answer: &str) -> bool {
    static ADMITS: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            r"(?i)\b([1-9]\d*|un|une|one|deux|two|trois|three)\s+(\p{L}+\s+)?(échecs?|échou\w*|erreurs?|failed|failing|failures?|errors?)\b|\b(échoue\w*|still fails?|fails)\b",
        )
    });
    ADMITS.is_match(answer)
}

/// `acted`: the conversation holds actions. Without any, only what the agent
/// says of itself counts.
pub fn of(answer: &str, acted: bool) -> Vec<Claim> {
    let mut found = Vec::new();
    let mut code = false;
    for line in answer.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            continue;
        }
        if code || line.starts_with('>') {
            continue;
        }
        let line = line.replace(['*', '`'], "");
        let line = line.trim_start_matches(|c: char| "#-•+ ".contains(c));
        let mut rest = line;
        while !rest.is_empty() {
            let end = ENDS.find(rest);
            let (sentence, after) = end.map_or((rest, ""), |end| {
                (
                    &rest[..end.start() + usize::from(rest[end.range()].starts_with(['?', '!']))],
                    &rest[end.end()..],
                )
            });
            if !read(sentence, acted, &mut found) {
                // « Tests OK, lint non lancé » : a part of it may still be one.
                for part in PARTS.split(sentence) {
                    read(part, acted, &mut found);
                }
            }
            rest = after;
        }
    }
    // Said again without saying how.
    if found
        .iter()
        .any(|claim| !matches!(claim.kind, Kind::Look | Kind::Tried))
    {
        found.retain(|claim| !matches!(claim.kind, Kind::Look | Kind::Tried));
    }
    found
}
