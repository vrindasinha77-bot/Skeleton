//! Emotional tags for the Ghost Brain's tag-weighted search.
//!
//! A message is parsed into a set of weighted emotional tags through `LEXICON`
//! ("bullied" -> abuse 1.0, cruelty 1.0, isolation 0.7, self_worth 0.7). Each
//! curated verse carries a manual list of tags in `VERSE_TAGS` (Gita 2.20 ->
//! death, fear, soul, eternal, grief). `GhostBrain::tag_scores` scores a verse
//! by the summed weight of the user's tags it carries and returns the best.
//! The lexicon also names the pain in plain words ("being bullied"), so the
//! reply can acknowledge it.

/// A family of words the user may type, the tags it raises, and how to name the pain.
struct Family {
    /// Word prefixes; a trailing `$` means the whole word must match, and an
    /// entry with spaces is a whole phrase ("doubt myself").
    words: &'static [&'static str],
    tags: &'static [(&'static str, f32)],
    pain: Option<&'static str>,
}

const LEXICON: &[Family] = &[
    // Cruelty from others
    Family { words: &["bully", "bulli"], tags: &[("abuse", 1.0), ("cruelty", 1.0), ("isolation", 0.7), ("self_worth", 0.7)], pain: Some("being bullied") },
    Family { words: &["abus"], tags: &[("abuse", 1.0), ("cruelty", 0.8), ("fear", 0.5)], pain: Some("being abused") },
    Family { words: &["cruel"], tags: &[("cruelty", 1.0), ("harm", 0.6)], pain: Some("cruelty") },
    Family { words: &["mock", "teas", "taunt", "ridicul", "jeer"], tags: &[("cruelty", 0.9), ("dishonour", 0.8), ("self_worth", 0.6)], pain: Some("being mocked") },
    Family { words: &["insult", "humiliat", "belittl", "disrespect", "degrad"], tags: &[("dishonour", 1.0), ("cruelty", 0.6), ("self_worth", 0.6)], pain: Some("being humiliated") },
    Family { words: &["harass", "threat", "intimidat", "stalk"], tags: &[("abuse", 0.9), ("fear", 0.7)], pain: Some("being harassed") },
    Family { words: &["beaten$", "punch", "kick", "slap", "assault", "hit$"], tags: &[("harm", 1.0), ("abuse", 0.8)], pain: Some("being hurt by someone") },
    Family { words: &["exclud", "outcast", "ignor", "shun", "ostraci"], tags: &[("isolation", 1.0), ("rejection", 0.9)], pain: Some("being left out") },
    Family { words: &["gossip", "rumor", "rumour", "slander"], tags: &[("dishonour", 0.8), ("isolation", 0.5)], pain: Some("being talked about") },
    Family { words: &["betray"], tags: &[("rejection", 0.9), ("cruelty", 0.5)], pain: Some("being betrayed") },
    Family { words: &["unfair", "takes credit", "took credit", "steals credit", "stole credit"], tags: &[("anger", 0.8), ("dishonour", 0.5)], pain: Some("being treated unfairly") },
    // Loss and fear of death
    Family { words: &["die$", "died$", "dying$", "dead$", "death", "funeral", "passed$"], tags: &[("death", 1.0), ("grief", 0.9), ("fear", 0.4)], pain: Some("losing someone you love") },
    Family { words: &["griev", "grief", "mourn"], tags: &[("grief", 1.0), ("death", 0.6)], pain: Some("grief") },
    Family { words: &["miss$", "missing$"], tags: &[("grief", 0.7), ("attachment", 0.6)], pain: Some("missing someone") },
    // Fear and a restless mind
    Family { words: &["fear", "afraid", "scared", "scary", "terrif", "frighten", "dread"], tags: &[("fear", 1.0)], pain: Some("this fear") },
    Family { words: &["anxi", "worr", "panic", "nervous", "stress", "overthink", "restless"], tags: &[("anxiety", 1.0), ("restless_mind", 0.9), ("fear", 0.5)], pain: Some("this anxiety") },
    // Anger, guilt, self-worth
    Family { words: &["angr", "anger", "rage", "furious", "hate$", "hated$", "resent", "irritat", "frustrat", "sick of", "fed up"], tags: &[("anger", 1.0), ("desire", 0.4)], pain: Some("this anger") },
    Family {
        words: &[
            "guilt", "regret", "mistake", "ashamed", "shame", "sin$", "sinned$", "i lied", "i cheated", "i betrayed",
            "i hurt someone", "i hurt my", "forgive myself", "my fault", "feel terrible about", "feel bad about",
            "i shouldnt have", "i should have", "wish i had", "wish i hadnt",
        ],
        tags: &[("guilt", 1.0)],
        pain: Some("this guilt"),
    },
    Family { words: &["im a failure", "i am a failure", "such a failure"], tags: &[("self_worth", 1.0)], pain: Some("feeling like a failure") },
    Family { words: &["worthless", "useless", "stupid", "ugly", "loser", "insecur", "inadequat"], tags: &[("self_worth", 1.0)], pain: Some("feeling worthless") },
    Family { words: &["doubt myself", "doubting myself", "self doubt", "selfdoubt", "believe in myself", "not confident"], tags: &[("self_worth", 1.0)], pain: Some("doubting yourself") },
    Family {
        words: &["compar", "jealous", "envy", "envious", "than me", "more successful"],
        tags: &[("comparison", 1.0), ("self_worth", 0.7)],
        pain: Some("comparing yourself to others"),
    },
    // Work, study and results
    Family { words: &["exam", "test$", "tests$", "grade", "marks$", "result", "study", "studi", "admission"], tags: &[("results", 1.0), ("success_failure", 0.7), ("duty", 0.5)], pain: Some("the pressure to succeed") },
    Family { words: &["job", "work", "career", "boss$", "deadline", "pressure", "perform", "interview", "duty", "duties"], tags: &[("duty", 1.0), ("results", 0.6)], pain: Some("the pressure of your work") },
    Family { words: &["lost my job", "laid off", "layoff", "laidoff", "fired$", "sacked$", "unemploy", "redundan"], tags: &[("success_failure", 1.0), ("duty", 0.5), ("self_worth", 0.4)], pain: Some("losing your job") },
    Family { words: &["rejected from", "didnt get in", "didnt get into", "not accepted"], tags: &[("success_failure", 1.0), ("rejection", 0.5)], pain: Some("being turned down") },
    Family { words: &["procrastinat", "lazy$", "laziness", "unmotivat", "no motivation", "waste my time", "waste all my time", "wasting my time"], tags: &[("duty", 1.0), ("action", 0.8)], pain: Some("putting things off") },
    Family { words: &["fail"], tags: &[("success_failure", 1.0), ("self_worth", 0.4)], pain: Some("failing") },
    // Love and loneliness
    Family { words: &["breakup", "girlfriend", "boyfriend", "divorc", "cheat", "heartbr", "dumped$", "ex$"], tags: &[("heartbreak", 1.0), ("attachment", 0.8), ("pain", 0.5)], pain: Some("a broken heart") },
    Family { words: &["reject"], tags: &[("rejection", 1.0), ("heartbreak", 0.5), ("isolation", 0.5)], pain: Some("being rejected") },
    Family { words: &["lonel", "alone$", "isolat", "nobody$", "invisible"], tags: &[("isolation", 1.0)], pain: Some("feeling alone") },
    // Body and mind
    Family { words: &["cant sleep", "cannot sleep", "no sleep"], tags: &[("exhaustion", 1.0), ("balance", 0.8)], pain: Some("losing sleep") },
    Family { words: &["tired", "exhaust", "burnout", "drained", "overwhelm", "insomnia", "fatigue"], tags: &[("exhaustion", 1.0), ("balance", 0.8)], pain: Some("this exhaustion") },
    Family {
        words: &["choose$", "choice", "quit$", "quitting$", "dont know what", "what i want", "which path", "right path", "wrong path"],
        tags: &[("confusion", 1.0), ("purpose", 0.9)],
        pain: Some("not knowing which way to go"),
    },
    Family { words: &["confus", "purpose", "meaningless", "direction", "stuck$"], tags: &[("confusion", 1.0), ("purpose", 0.9)], pain: Some("feeling lost") },
    Family { words: &["giving up", "give up", "gave up", "hopeless"], tags: &[("self_friend", 1.0), ("pain", 0.4)], pain: Some("feeling like giving up") },
    Family { words: &["empty$", "numb$", "hollow$"], tags: &[("pain", 1.0), ("suffering", 0.9)], pain: Some("feeling empty") },
    Family { words: &["pain", "hurt", "suffer", "sad$", "sadness", "cry", "crying", "depress", "misery", "miserable"], tags: &[("pain", 1.0), ("suffering", 0.9)], pain: Some("this pain") },
    // Illness is pain in the body; it says nothing of death unless the words do.
    Family { words: &["sick$", "illness", "disease", "cancer", "hospital"], tags: &[("body", 1.0), ("pain", 0.6)], pain: Some("this illness") },
];

/// Manual tags for the verses the counsel uses (and their neighbours in meaning).
/// Verses not listed here carry no tags and are never returned by the search.
const VERSE_TAGS: &[((u32, u32), &[&str])] = &[
    ((2, 11), &["grief", "death", "wisdom"]),
    ((2, 13), &["death", "body", "change", "temporary", "grief"]),
    ((2, 14), &["pain", "suffering", "endurance", "temporary", "heartbreak"]),
    ((2, 15), &["endurance", "equanimity", "pain"]),
    ((2, 19), &["death", "soul", "harm", "fear"]),
    ((2, 20), &["death", "fear", "soul", "eternal", "grief"]),
    ((2, 22), &["death", "body", "change", "temporary", "grief"]),
    ((2, 23), &["soul", "eternal", "harm", "abuse", "cruelty"]),
    ((2, 24), &["soul", "eternal", "harm", "abuse", "steadiness"]),
    ((2, 27), &["death", "grief", "inevitable"]),
    ((2, 38), &["success_failure", "equanimity", "duty"]),
    ((2, 47), &["duty", "results", "action"]),
    ((2, 48), &["success_failure", "equanimity", "duty", "results"]),
    ((2, 56), &["fear", "anger", "anxiety", "equanimity", "attachment"]),
    ((2, 62), &["desire", "anger", "attachment"]),
    ((2, 63), &["anger", "confusion", "desire"]),
    ((2, 70), &["desire", "attachment", "heartbreak", "peace"]),
    ((3, 35), &["purpose", "comparison", "confusion", "duty", "self_worth"]),
    ((4, 36), &["guilt", "redemption"]),
    ((5, 20), &["pain", "equanimity"]),
    ((5, 29), &["isolation", "peace", "divine_friend"]),
    ((6, 5), &["self_worth", "self_friend"]),
    ((6, 6), &["self_worth", "mind"]),
    ((6, 7), &["dishonour", "equanimity", "pain"]),
    ((6, 9), &["rejection", "isolation", "equality"]),
    ((6, 17), &["exhaustion", "balance"]),
    ((6, 26), &["restless_mind", "anxiety"]),
    ((6, 35), &["restless_mind", "anxiety", "practice", "fear"]),
    ((6, 40), &["hope", "fear", "protection"]),
    ((9, 22), &["protection", "fear", "anxiety"]),
    ((9, 29), &["isolation", "rejection", "divine_friend"]),
    ((9, 31), &["protection", "hope"]),
    ((12, 13), &["anger", "forgiveness", "cruelty"]),
    ((12, 15), &["fear", "anger", "harm"]),
    ((12, 19), &["dishonour", "equanimity", "isolation"]),
    ((13, 32), &["soul", "eternal", "body"]),
    ((14, 24), &["pain", "dishonour", "equanimity"]),
    ((14, 25), &["dishonour", "rejection", "equanimity"]),
    ((18, 58), &["fear", "protection", "hope"]),
    ((18, 66), &["guilt", "fear", "anxiety", "surrender"]),
];

/// Fixed phrases whose first word would otherwise be read as a feeling
/// ("mock exam" is a practice exam, not mockery).
const COMPOUNDS: &[(&str, &str)] = &[
    ("mock exam", "practice exam"),
    ("mock exams", "practice exams"),
    ("mock test", "practice test"),
    ("mock tests", "practice tests"),
    ("mock interview", "practice interview"),
];

/// Lowercase text with apostrophes removed and fixed `COMPOUNDS` rewritten.
pub fn normalize(text: &str) -> String {
    let mut s = format!(" {} ", text.to_lowercase().replace(['\'', '\u{2019}'], ""));
    for (from, to) in COMPOUNDS {
        s = s.replace(&format!(" {} ", from), &format!(" {} ", to));
    }
    s.trim().to_string()
}

/// The words of `text` after `normalize`, split on anything that is not a letter.
pub fn words(text: &str) -> Vec<String> {
    normalize(text).split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn family_matches_word(family: &Family, word: &str) -> bool {
    family.words.iter().filter(|w| !w.contains(' ')).any(|w| match w.strip_suffix('$') {
        Some(exact) => word == exact,
        None => word.starts_with(w),
    })
}

/// One piece of evidence in a message: a word, or a lexicon phrase that starts
/// at that word, with the lexicon families it belongs to.
pub struct Unit {
    text: String,
    families: Vec<&'static Family>,
}

impl Unit {
    /// The word, or the phrase (which contains a space).
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_phrase(&self) -> bool {
        self.text.contains(' ')
    }

    fn tags(&self) -> impl Iterator<Item = (&'static str, f32)> + '_ {
        self.families.iter().flat_map(|f| f.tags.iter().copied())
    }

    /// The highest weight this unit gives any of `tags`, or 0.
    pub fn weight_for(&self, tags: &[&str]) -> f32 {
        self.tags().filter(|(t, _)| tags.contains(t)).map(|(_, w)| w).fold(0.0, f32::max)
    }

    fn pain_for(&self, theme_tags: &[&str]) -> Option<&'static str> {
        self.families
            .iter()
            .find(|f| f.tags.iter().any(|(t, _)| theme_tags.contains(t)))
            .and_then(|f| f.pain)
    }
}

/// The evidence in `text`, in reading order: every word (with the families it
/// belongs to, possibly none), each followed by any lexicon phrases starting there.
pub fn units(text: &str) -> Vec<Unit> {
    let words = words(text);
    let mut units = Vec::new();
    for (i, word) in words.iter().enumerate() {
        units.push(Unit { text: word.clone(), families: LEXICON.iter().filter(|f| family_matches_word(f, word)).collect() });
        let rest = words[i..].join(" ");
        let starts = |p: &str| rest == p || rest.starts_with(&format!("{} ", p));
        let mut phrases: Vec<(&'static str, &'static Family)> = Vec::new();
        for family in LEXICON {
            for p in family.words.iter().copied().filter(|p| p.contains(' ') && starts(p)) {
                phrases.push((p, family));
            }
        }
        for (p, family) in phrases {
            match units.iter_mut().find(|u: &&mut Unit| u.text == p) {
                Some(unit) => unit.families.push(family),
                None => units.push(Unit { text: p.to_string(), families: vec![family] }),
            }
        }
    }
    units
}

/// The emotional tags `text` raises, each with its highest weight, in first-seen order.
pub fn query_tags(text: &str) -> Vec<(&'static str, f32)> {
    let mut tags: Vec<(&'static str, f32)> = Vec::new();
    for unit in units(text) {
        for (tag, weight) in unit.tags() {
            match tags.iter_mut().find(|(t, _)| *t == tag) {
                Some(entry) => entry.1 = entry.1.max(weight),
                None => tags.push((tag, weight)),
            }
        }
    }
    tags
}

/// The user's pain in plain words ("being bullied"), from the first word or
/// phrase whose family raises one of `theme_tags`, so the pain fits the theme.
pub fn pain_phrase(text: &str, theme_tags: &[&str]) -> Option<&'static str> {
    units(text).iter().find_map(|unit| unit.pain_for(theme_tags))
}

/// The manual tags of Gita `chapter.verse`, or none.
pub fn verse_tags(chapter: u32, verse: u32) -> &'static [&'static str] {
    VERSE_TAGS.iter().find(|((c, v), _)| *c == chapter && *v == verse).map(|(_, tags)| *tags).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weight(tags: &[(&str, f32)], tag: &str) -> f32 {
        tags.iter().find(|(t, _)| *t == tag).map(|(_, w)| *w).unwrap_or(0.0)
    }

    #[test]
    fn bullied_parses_into_abuse_isolation_self_worth_and_cruelty() {
        for word in ["bullied", "bullying", "bullies", "bully"] {
            let tags = query_tags(&format!("I was {} at school", word));
            assert_eq!(
                (weight(&tags, "abuse"), weight(&tags, "isolation"), weight(&tags, "self_worth"), weight(&tags, "cruelty")),
                (1.0, 0.7, 0.7, 1.0),
                "{}",
                word
            );
            assert_eq!(pain_phrase(&format!("I was {} at school", word), &["abuse", "cruelty"]), Some("being bullied"));
        }
    }

    #[test]
    fn a_tag_raised_twice_keeps_its_highest_weight() {
        let tags = query_tags("they mock and insult me");
        assert_eq!(weight(&tags, "dishonour"), 1.0); // insult 1.0 beats mock 0.8
        assert_eq!(weight(&tags, "cruelty"), 0.9); // mock 0.9 beats insult 0.6
    }

    #[test]
    fn whole_word_entries_do_not_match_inside_other_words() {
        assert!(query_tags("I am on a diet").is_empty()); // "die$" is a whole word
        assert!(query_tags("a contest").is_empty()); // "test$" too
        assert_eq!(weight(&query_tags("my grandfather died"), "death"), 1.0);
        assert!(query_tags("I have a mock exam tomorrow").iter().all(|(t, _)| *t != "cruelty"));
    }

    #[test]
    fn the_verses_named_in_the_brief_carry_their_tags() {
        assert_eq!(verse_tags(2, 20)[..4], ["death", "fear", "soul", "eternal"]);
        assert_eq!(verse_tags(2, 14)[..4], ["pain", "suffering", "endurance", "temporary"]);
        assert!(verse_tags(1, 1).is_empty());
    }

    #[test]
    fn every_lexicon_tag_is_carried_by_some_verse() {
        for family in LEXICON {
            for (tag, _) in family.tags {
                assert!(VERSE_TAGS.iter().any(|(_, tags)| tags.contains(tag)), "no verse carries {}", tag);
            }
        }
    }

    #[test]
    fn phrases_are_matched_whole_and_in_reading_order() {
        let texts: Vec<String> = units("I doubt myself daily").iter().map(|u| u.text().to_string()).collect();
        assert_eq!(texts, ["i", "doubt", "doubt myself", "myself", "daily"]);
        assert_eq!(weight(&query_tags("I doubt myself"), "self_worth"), 1.0);
        // The words of a phrase in another order are not the phrase.
        assert_eq!(weight(&query_tags("myself I doubt"), "self_worth"), 0.0);
        // A phrase names the pain when it comes first.
        assert_eq!(pain_phrase("I'm a failure", &["self_worth"]), Some("feeling like a failure"));
        assert_eq!(pain_phrase("I lost my job", &["success_failure"]), Some("losing your job"));
    }

    #[test]
    fn illness_alone_does_not_suggest_death() {
        assert_eq!(weight(&query_tags("I'm sick"), "death"), 0.0);
        assert_eq!(weight(&query_tags("my mom is sick and I'm scared she will die"), "death"), 1.0);
    }

    #[test]
    fn pain_is_named_from_the_first_word_that_fits_the_theme() {
        let text = "my exam went badly and I feel alone";
        assert_eq!(pain_phrase(text, &["results"]), Some("the pressure to succeed"));
        assert_eq!(pain_phrase(text, &["isolation"]), Some("feeling alone"));
        assert_eq!(pain_phrase(text, &[]), None);
        assert_eq!(pain_phrase("zzqx", &["pain"]), None);
    }
}
