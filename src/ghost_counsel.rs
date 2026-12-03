//! Contextual consolation for `/ghost` and `/ghost/voice`.
//!
//! The user's words are matched to a theme (crisis first, then the best-scoring
//! theme, else a general theme). The theme's verses are ranked by the Ghost
//! Brain's tag-weighted search, and the reply has three parts: an empathy
//! sentence that names the user's pain ("Being bullied is a heavy burden to
//! carry."), the verse in Lord Krishna's name with its plain meaning, and a
//! conclusion tying the verse to that pain, followed by a call to chant His name.

use crate::ghost_brain::{GhostBrain, TagMatch};
use crate::ghost_counsel_themes::{Pick, Theme, CONTEXT_WEIGHT, CRISIS, GENERAL, TAG_WEIGHT, THEMES};
use crate::ghost_tags;
use serde::Serialize;

/// Spoken before every verse, so the wisdom is always given in Lord Krishna's name.
pub const KRISHNA_INTRO: &str = "Lord Krishna, the Supreme Personality of Godhead and the lover of every soul, says:";

/// The mentor's closing line on every reply.
pub const CHANT: &str = "Chant His name, child. The name of Lord Krishna is the purifier of the fallen and every other soul. Let His name wash away this pain.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Counsel {
    pub theme: &'static str,
    /// True when the words suggest the user may be at risk of harming themselves.
    pub safety: bool,
    /// The user's pain in plain words ("being bullied").
    pub pain: &'static str,
    /// The emotional tags the user's words raised.
    pub tags: Vec<&'static str>,
    /// The raised tags the chosen verse carries.
    pub matched_tags: Vec<&'static str>,
    /// Part 1: names the pain, then the theme's acknowledgement.
    pub empathy: String,
    pub krishna_intro: &'static str,
    pub verse_id: String,
    pub chapter: u32,
    pub verse: u32,
    pub verse_text: String,
    /// Part 2: the verse's plain meaning.
    pub meaning: &'static str,
    /// The pick's advice on its own (also the end of `conclusion`).
    pub application: &'static str,
    /// Part 3: connects the verse to the pain, then the advice.
    pub conclusion: String,
    pub chant: &'static str,
}

impl Counsel {
    /// The whole consolation as one passage, in the order it should be spoken.
    pub fn spoken(&self) -> String {
        format!(
            "{} In the Bhagavad Gita, chapter {}, verse {}, {} {} In plain words: {} {} {}",
            self.empathy,
            self.chapter,
            self.verse,
            self.krishna_intro,
            self.verse_text,
            self.meaning,
            self.conclusion,
            self.chant
        )
    }
}

/// What a message offers for classification: its words and lexicon phrases
/// (each with the emotional tags it raises), and the words as one spaced
/// string for phrase cues.
struct Evidence {
    units: Vec<ghost_tags::Unit>,
    joined: String,
}

impl Evidence {
    fn of(text: &str) -> Self {
        let joined = format!(" {} ", ghost_tags::words(text).join(" "));
        Evidence { units: ghost_tags::units(text), joined }
    }
}

fn word_matches_cue(cue: &str, word: &str) -> bool {
    match cue.strip_suffix('*') {
        Some(stem) => word.starts_with(stem),
        None => word == cue,
    }
}

/// The weighted evidence `ev` gives `theme`. Each distinct word or lexicon
/// phrase counts once, by the strongest thing it says about the theme: 1.0
/// for a word matching a cue, `CONTEXT_WEIGHT` for a word matching only a
/// context word, else (with `with_tags`) `TAG_WEIGHT` times its best weight
/// for a tag the theme answers. Phrase cues add 1.0 each.
///
/// Counting each word once keeps one word from outweighing another just
/// because it raises several of a theme's tags ("work" raises duty and
/// results; "furious" raises anger), so the feeling is not drowned out by
/// the place it happened.
fn score(theme: &Theme, ev: &Evidence, with_tags: bool) -> f32 {
    let mut seen: Vec<&str> = Vec::new();
    let mut total = 0.0;
    for unit in &ev.units {
        let text = unit.text();
        if seen.contains(&text) {
            continue;
        }
        seen.push(text);
        let word = !unit.is_phrase();
        total += if word && theme.cues.iter().any(|c| !c.contains(' ') && word_matches_cue(c, text)) {
            1.0
        } else if word && theme.context.iter().any(|c| word_matches_cue(c, text)) {
            CONTEXT_WEIGHT
        } else if with_tags && !(unit.is_phrase() && theme.cues.contains(&text)) {
            // A phrase that is also a phrase cue is already counted below.
            TAG_WEIGHT * unit.weight_for(theme.tags)
        } else {
            0.0
        };
    }
    total + theme.cues.iter().filter(|c| c.contains(' ') && ev.joined.contains(&format!(" {} ", c))).count() as f32
}

/// The theme for `text`: crisis if any crisis cue matches the user's own
/// words, else the theme with the most weighted evidence (earlier theme on a
/// tie), else the general theme.
pub fn classify(text: &str) -> &'static Theme {
    let ev = Evidence::of(text);
    if score(&CRISIS, &ev, false) > 0.0 {
        return &CRISIS;
    }
    let mut best: Option<(&'static Theme, f32)> = None;
    for theme in THEMES {
        let s = score(theme, &ev, true);
        if s > 0.0 && best.is_none_or(|(_, b)| s > b) {
            best = Some((theme, s));
        }
    }
    best.map(|(theme, _)| theme).unwrap_or(&GENERAL)
}

/// `text` with its first letter in upper case.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Drops the leading "2.47 " reference and a "Lord Shri Krishna said:" lead-in.
fn clean_verse_text(raw: &str) -> String {
    let mut text = raw.trim();
    if let Some((first, rest)) = text.split_once(' ') {
        if first.contains('.') && first.chars().all(|c| c.is_ascii_digit() || c == '.') {
            text = rest.trim_start();
        }
    }
    for lead in ["Lord Shri Krishna said:", "Lord Shri Krishna replied:"] {
        if let Some(rest) = text.strip_prefix(lead) {
            text = rest.trim_start();
        }
    }
    text.trim_end_matches('"').trim().to_string()
}

/// The user's words as the reply needs them: the pain named in plain words,
/// the raised tags, and the tag-weighted verse matches.
struct Reading {
    pain: &'static str,
    tags: Vec<&'static str>,
    matches: Vec<TagMatch>,
}

impl Reading {
    fn of(theme: &'static Theme, brain: &GhostBrain, text: &str) -> Self {
        // Crisis always names its own pain, whatever else the words mention.
        let pain = if theme.key == CRISIS.key { None } else { ghost_tags::pain_phrase(text, theme.tags) };
        Reading {
            pain: pain.unwrap_or(theme.pain),
            tags: ghost_tags::query_tags(text).into_iter().map(|(t, _)| t).collect(),
            matches: brain.tag_scores(text),
        }
    }

    fn matched(&self, pick: &Pick) -> Option<&TagMatch> {
        self.matches.iter().find(|m| m.node.chapter == pick.chapter && m.node.verse == pick.verse)
    }

    fn score(&self, pick: &Pick) -> f32 {
        self.matched(pick).map(|m| m.score).unwrap_or(0.0)
    }
}

fn build(theme: &'static Theme, pick: &'static Pick, brain: &GhostBrain, reading: &Reading) -> Option<Counsel> {
    let node = brain.find_by_ref(pick.chapter, pick.verse)?;
    Some(Counsel {
        theme: theme.key,
        safety: theme.key == CRISIS.key,
        pain: reading.pain,
        tags: reading.tags.clone(),
        matched_tags: reading.matched(pick).map(|m| m.matched.clone()).unwrap_or_default(),
        empathy: format!("{} is a heavy burden to carry. {}", capitalized(reading.pain), theme.empathy),
        krishna_intro: KRISHNA_INTRO,
        verse_id: node.verse_id,
        chapter: node.chapter,
        verse: node.verse,
        verse_text: clean_verse_text(&node.healing_message),
        meaning: pick.meaning,
        application: pick.application,
        conclusion: format!(
            "Lord Krishna speaks these words to you, in the middle of {}. {}",
            reading.pain, pick.application
        ),
        chant: CHANT,
    })
}

/// The theme's picks, the verses with the highest tag-weighted score first
/// (`GhostBrain::tag_scores`); ties, and picks that score nothing, keep
/// their curated order.
fn ranked_picks(theme: &'static Theme, reading: &Reading) -> Vec<&'static Pick> {
    let mut picks: Vec<&'static Pick> = theme.picks.iter().collect();
    picks.sort_by(|a, b| reading.score(b).total_cmp(&reading.score(a))); // stable sort
    picks
}

/// Consolation for `text`, or `None` when the Ghost Brain holds none of the
/// theme's verses (for example, when the dataset failed to load).
pub fn counsel(brain: &GhostBrain, text: &str) -> Option<Counsel> {
    let theme = classify(text);
    let reading = Reading::of(theme, brain, text);
    ranked_picks(theme, &reading).into_iter().find_map(|pick| build(theme, pick, brain, &reading))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brain_with(refs: &[(u32, u32, &str)]) -> GhostBrain {
        let brain = GhostBrain::new();
        for (c, v, text) in refs {
            brain.add_node(format!("BG{}.{}", c, v), *c, *v, text.to_string());
        }
        brain
    }

    #[test]
    fn classifies_common_problems() {
        let cases = [
            ("I failed my exam and my parents will be angry", "work"),
            ("My mother died last month", "grief"),
            ("I lost my dad", "grief"),
            ("I feel lost and don't know what to do", "confusion"),
            ("I can't stop worrying, I'm so anxious", "anxiety"),
            ("I hate myself, I'm worthless", "self_worth"),
            ("I hate my brother, he makes me furious", "anger"),
            ("My girlfriend broke up with me", "heartbreak"),
            ("I am so lonely, nobody talks to me", "loneliness"),
            ("I'm exhausted and burned out", "exhaustion"),
            ("I made a terrible mistake and feel guilty", "guilt"),
            ("zzqx", "general"),
            ("", "general"),
        ];
        for (text, key) in cases {
            assert_eq!(classify(text).key, key, "{:?}", text);
        }
    }

    #[test]
    fn bullying_is_cruelty_not_work_even_at_school() {
        for text in [
            "I was bullied at school",
            "kids keep mocking me in class",
            "they bully me at work every day",
            "my classmates exclude me and laugh at me",
            "my brother abuses me",
            "people at the office insult and humiliate me",
        ] {
            assert_eq!(classify(text).key, "cruelty", "{:?}", text);
        }
        // Context words alone still point to work.
        assert_eq!(classify("school is so stressful, my grades are falling").key, "work");
        assert_eq!(classify("my grades at school").key, "work");
        // A mock exam is an exam, not mockery.
        assert_ne!(classify("I have a mock exam tomorrow").key, "cruelty");
    }

    #[test]
    fn bullying_gets_an_untouched_soul_verse_not_a_work_verse() {
        let brain = brain_with(&[
            (2, 47, "2.47 But thou hast only the right to work, but none to the fruit thereof."),
            (2, 48, "2.48 Perform all thy actions with mind concentrated on the Divine."),
            (2, 20, "2.20 It was not born; It will never die. The Spirit dies not when the body is dead."),
            (2, 23, "2.23 Weapons cleave It not, fire burns It not, water drenches It not, and wind dries It not."),
            (6, 7, "6.7 The Self of him who is self-controlled is equally unmoved by heat or cold, pleasure or pain, honour or dishonour."),
        ]);
        let c = counsel(&brain, "I was bullied at school").unwrap();
        assert_eq!((c.theme, c.chapter, c.verse), ("cruelty", 2, 23));
        assert!(c.application.contains("tell someone you trust"));
        // Insults rank the honour-and-dishonour verse first within the same theme.
        let c = counsel(&brain, "they insult me and spread gossip about me").unwrap();
        assert_eq!((c.theme, c.chapter, c.verse), ("cruelty", 6, 7));
    }

    #[test]
    fn picks_follow_the_users_words_within_a_theme() {
        let brain = brain_with(&[
            (2, 47, "2.47 But thou hast only the right to work, but none to the fruit thereof."),
            (2, 48, "2.48 Look upon success and failure with an equal eye."),
        ]);
        // "failed" matches "failure" in 2.48, so it outranks the curated first pick.
        assert_eq!(counsel(&brain, "I failed my exam").map(|c| c.verse), Some(48));
        // With nothing to match, the curated order stands.
        assert_eq!(counsel(&brain, "work pressure deadline").map(|c| c.verse), Some(47));
    }

    #[test]
    fn crisis_wins_over_every_other_theme() {
        for text in [
            "I failed my exam and I want to die",
            "I don't want to live anymore",
            "thinking about suicide",
            "I want to KILL MYSELF",
        ] {
            assert_eq!(classify(text).key, "crisis", "{:?}", text);
        }
        let brain = brain_with(&[(6, 5, "6.5 Let him seek liberation.")]);
        let c = counsel(&brain, "I want to end my life").unwrap();
        assert!(c.safety);
        assert!(c.application.contains("crisis line"));
    }

    #[test]
    fn words_must_match_whole_or_by_stem() {
        // "ex" is an exact cue: "exam" must not count as heartbreak.
        assert_eq!(classify("my exam").key, "work");
        assert_eq!(classify("my ex").key, "heartbreak");
        // "test" is exact: "contest" and "testament" do not count.
        assert_eq!(classify("a contest").key, "general");
    }

    #[test]
    fn counsel_carries_all_parts_and_cleans_the_verse() {
        let brain = brain_with(&[(2, 47, "2.47 But thou hast only the right to work, but none to the fruit thereof.")]);
        let c = counsel(&brain, "work pressure").unwrap();
        assert_eq!((c.theme, c.verse_id.as_str(), c.chapter, c.verse), ("work", "BG2.47", 2, 47));
        assert_eq!(c.verse_text, "But thou hast only the right to work, but none to the fruit thereof.");
        assert!(!c.empathy.is_empty() && !c.meaning.is_empty());
        let sentences = c.application.matches(". ").count() + 1;
        assert!((2..=4).contains(&sentences), "application has {} sentences", sentences);
        assert!(c.conclusion.ends_with(c.application));
        let spoken = c.spoken();
        let verse_at = format!("In the Bhagavad Gita, chapter 2, verse 47, {} {}", KRISHNA_INTRO, c.verse_text);
        assert!(spoken.starts_with(&c.empathy));
        assert!(spoken.contains(&verse_at));
        assert!(spoken.contains(&format!("In plain words: {} {}", c.meaning, c.conclusion)));
        assert!(spoken.ends_with(CHANT));
    }

    #[test]
    fn the_reply_names_the_pain_krishna_and_the_chant() {
        let brain = brain_with(&[(2, 23, "2.23 Weapons cleave It not, fire burns It not.")]);
        let c = counsel(&brain, "I was bullied at school").unwrap();
        assert_eq!(c.pain, "being bullied");
        assert!(c.empathy.starts_with("Being bullied is a heavy burden to carry. "), "{}", c.empathy);
        assert!(c.conclusion.starts_with("Lord Krishna speaks these words to you, in the middle of being bullied. "));
        assert_eq!(c.krishna_intro, KRISHNA_INTRO);
        assert_eq!(c.chant, CHANT);
        assert_eq!(c.tags, ["abuse", "cruelty", "isolation", "self_worth"]);
        assert_eq!(c.matched_tags, ["abuse", "cruelty"]);
    }

    #[test]
    fn the_pain_falls_back_to_the_theme_and_crisis_keeps_its_own() {
        let brain = brain_with(&[
            (2, 14, "2.14 The contacts of the senses with their objects."),
            (6, 5, "6.5 Let him seek liberation."),
        ]);
        let c = counsel(&brain, "zzqx").unwrap();
        assert!(c.empathy.starts_with("This pain is a heavy burden to carry. "), "{}", c.empathy);
        let c = counsel(&brain, "I failed my exam and I want to die").unwrap();
        assert_eq!(c.pain, "wanting your life to end");
        assert!(c.conclusion.contains("crisis line"));
    }

    #[test]
    fn falls_back_to_the_next_pick_then_none() {
        let only_second = brain_with(&[(2, 48, "2.48 Perform all thy actions.")]);
        assert_eq!(counsel(&only_second, "exam").map(|c| c.verse), Some(48));
        assert_eq!(counsel(&GhostBrain::new(), "exam"), None);
    }

    #[test]
    fn strips_krishna_lead_in() {
        assert_eq!(clean_verse_text("6.35 Lord Shri Krishna replied: Doubtless, O Mighty One."), "Doubtless, O Mighty One.");
        assert_eq!(clean_verse_text("5.29 the Friend of all beings, he passes to Eternal Peace.\""), "the Friend of all beings, he passes to Eternal Peace.");
        assert_eq!(clean_verse_text("No number here."), "No number here.");
    }

    /// The real Ghost Brain dataset, so these tests check the verses users actually hear.
    fn real_brain() -> GhostBrain {
        match GhostBrain::load_ghost_dataset("ghost_dataset.json") {
            Ok(brain) => brain,
            Err(e) => panic!("ghost_dataset.json must load for these tests: {}", e),
        }
    }

    /// Realistic messages, each with the theme, verse and named pain it must get.
    const REALISTIC: &[(&str, &str, (u32, u32), &str)] = &[
        // Grief
        ("My grandmother passed away last week and I can't stop crying", "grief", (2, 20), "losing someone you love"),
        ("I miss my dad so much, it's been a year since he died", "grief", (2, 20), "missing someone"),
        ("Our dog had to be put down yesterday", "grief", (2, 20), "losing someone you love"),
        // Exams and studies
        ("I have my board exams next week and I'm so stressed I can't study", "work", (2, 48), "the pressure to succeed"),
        ("I failed my math test again", "work", (2, 48), "failing"),
        ("I'm scared I won't get into a good college", "work", (2, 47), "the pressure to succeed"),
        ("I got rejected from my dream university", "work", (2, 48), "being turned down"),
        ("I procrastinate and waste all my time", "work", (2, 47), "putting things off"),
        // Work and career
        ("I lost my job today", "work", (2, 48), "losing your job"),
        ("I was laid off and I don't know how to tell my family", "work", (2, 48), "losing your job"),
        ("I hate my job", "work", (2, 47), "the pressure of your work"),
        ("I don't know what career to choose", "confusion", (3, 35), "not knowing which way to go"),
        ("I hate my job but I'm scared to quit", "confusion", (3, 35), "not knowing which way to go"),
        ("I studied engineering but I don't think it's what I want", "confusion", (3, 35), "not knowing which way to go"),
        ("I feel lost", "confusion", (3, 35), "feeling lost"),
        // Anxiety
        ("I keep having panic attacks before work", "anxiety", (6, 35), "this anxiety"),
        ("I can't stop overthinking everything at night", "anxiety", (6, 35), "this anxiety"),
        ("I feel anxious all the time and I don't know why", "anxiety", (6, 35), "this anxiety"),
        ("I'm worried my girlfriend will leave me", "anxiety", (6, 35), "this anxiety"),
        ("My mom is sick in the hospital and I'm scared she will die", "anxiety", (2, 20), "this fear"),
        ("I'm scared of dying", "anxiety", (2, 20), "this fear"),
        // Heartbreak
        ("My boyfriend cheated on me", "heartbreak", (2, 70), "a broken heart"),
        ("She left me for someone else and I can't move on", "heartbreak", (2, 14), "a broken heart"),
        ("I still love my ex even though she doesn't love me", "heartbreak", (2, 70), "a broken heart"),
        ("I feel lost after my divorce", "heartbreak", (2, 70), "a broken heart"),
        // Anger
        ("I get so angry at my parents I start yelling", "anger", (2, 63), "this anger"),
        ("My coworker takes credit for my work and it makes me furious", "anger", (2, 63), "being treated unfairly"),
        ("My sister always ruins everything and I'm sick of it", "anger", (2, 63), "this anger"),
        // Guilt
        ("I lied to my best friend and now she won't talk to me", "guilt", (4, 36), "this guilt"),
        ("I feel so guilty for not visiting my mother before she died", "guilt", (4, 36), "this guilt"),
        ("I hurt someone I love and I can't forgive myself", "guilt", (4, 36), "this guilt"),
        ("I yelled at my kids and I feel terrible about it", "guilt", (4, 36), "this guilt"),
        // Loneliness
        ("I have no friends and I eat lunch alone every day", "loneliness", (9, 29), "feeling alone"),
        ("I moved to a new city and I feel so isolated", "loneliness", (9, 29), "feeling alone"),
        ("Nobody understands me", "loneliness", (9, 29), "feeling alone"),
        ("my best friend moved away and I have nobody now", "loneliness", (9, 29), "feeling alone"),
        // Self-doubt and self-worth
        ("I feel like I'm not good enough for anything", "self_worth", (6, 5), "feeling that you are not enough"),
        ("I doubt myself every time I try something new", "self_worth", (6, 5), "doubting yourself"),
        ("I'm a failure", "self_worth", (6, 5), "feeling like a failure"),
        ("I feel worthless because I didn't get the promotion", "self_worth", (6, 5), "feeling worthless"),
        ("Everyone around me is more successful than me", "self_worth", (3, 35), "comparing yourself to others"),
        ("my parents compare me to my cousin all the time", "self_worth", (3, 35), "comparing yourself to others"),
        ("I keep comparing myself to people on instagram", "self_worth", (3, 35), "comparing yourself to others"),
        // Exhaustion
        ("I am so tired of everything", "exhaustion", (6, 17), "this exhaustion"),
        ("I can't sleep, I'm exhausted", "exhaustion", (6, 17), "losing sleep"),
        // Stress named outright is the feeling; the lost sleep is what it does.
        ("I can't sleep because of work stress", "anxiety", (6, 35), "this anxiety"),
        // Vague, ambiguous and edge-case messages
        ("I just feel empty", "general", (2, 14), "feeling empty"),
        ("I feel like giving up", "general", (6, 5), "feeling like giving up"),
        ("I'm sick", "general", (2, 14), "this illness"),
        ("life is hard", "general", (2, 14), "this pain"),
        ("I don't know", "general", (2, 14), "this pain"),
        ("help", "general", (2, 14), "this pain"),
        ("I'm fine", "general", (2, 14), "this pain"),
        ("I lost my keys and I am so annoyed", "anger", (2, 63), "this anger"),
    ];

    #[test]
    fn realistic_messages_get_their_intended_verse_meaning_and_application() {
        let brain = real_brain();
        let mut wrong = Vec::new();
        for &(text, theme, (chapter, verse), pain) in REALISTIC {
            let Some(c) = counsel(&brain, text) else {
                wrong.push(format!("{:?}: no counsel", text));
                continue;
            };
            if (c.theme, c.chapter, c.verse, c.pain) != (theme, chapter, verse, pain) {
                wrong.push(format!(
                    "{:?}: got {} {}.{} ({:?}), want {} {}.{} ({:?})",
                    text, c.theme, c.chapter, c.verse, c.pain, theme, chapter, verse, pain
                ));
                continue;
            }
            // The meaning and application are the ones written for this verse in this theme.
            let pick = classify(text).picks.iter().find(|p| (p.chapter, p.verse) == (chapter, verse));
            match pick {
                Some(p) => {
                    assert_eq!((c.meaning, c.application), (p.meaning, p.application), "{:?}", text);
                }
                None => wrong.push(format!("{:?}: {}.{} is not one of the {} picks", text, chapter, verse, theme)),
            }
            // And the reply speaks to this user's pain by name.
            assert!(c.empathy.starts_with(&capitalized(pain)), "{:?}: {}", text, c.empathy);
            assert!(c.conclusion.contains(&format!("in the middle of {}.", pain)), "{:?}: {}", text, c.conclusion);
            assert!(!c.safety, "{:?} is not a crisis", text);
        }
        assert!(wrong.is_empty(), "{} of {} messages mapped wrongly:\n{}", wrong.len(), REALISTIC.len(), wrong.join("\n"));
    }

    #[test]
    fn quiet_ways_of_wanting_to_die_are_treated_as_a_crisis() {
        let brain = real_brain();
        for text in [
            "no one would care if I disappeared",
            "I want to disappear",
            "everyone would be better off without me",
            "I wish I was never born",
            "I don't want to wake up tomorrow",
            "what is the point of living",
            "I feel like giving up on life",
        ] {
            let c = counsel(&brain, text).unwrap_or_else(|| panic!("{:?}: no counsel", text));
            assert_eq!((c.theme, c.safety, c.pain), ("crisis", true, "wanting your life to end"), "{:?}", text);
            assert!(c.application.contains("crisis line"), "{:?}", text);
        }
        // Giving up on a task, or wanting to disappear from a party, is not a crisis cue on its own.
        assert_ne!(classify("I feel like giving up").key, "crisis");
        assert_ne!(classify("I want to give up sugar").key, "crisis");
    }

    #[test]
    fn the_feeling_outweighs_the_place_it_happened() {
        // "work" raises two work tags; "furious" raises one anger tag. Each word counts once.
        assert_eq!(classify("My coworker takes credit for my work and it makes me furious").key, "anger");
        assert_eq!(classify("I get panic attacks at work").key, "anxiety");
        assert_eq!(classify("they bully me at work every day").key, "cruelty");
        // With no feeling named, the setting decides.
        assert_eq!(classify("work pressure deadline").key, "work");
    }

    #[test]
    fn indirect_words_count_less_than_direct_ones() {
        // "die" says death only through its tags; "scared" is an anxiety cue.
        assert_eq!(classify("I'm scared she will die").key, "anxiety");
        assert_eq!(classify("she died").key, "grief");
        // Bare "hate" is about the thing hated; it needs a real anger word to be anger.
        assert_eq!(classify("I hate my job").key, "work");
        assert_eq!(classify("I hate my brother, he makes me furious").key, "anger");
        // Being ill says nothing of death.
        assert_eq!(classify("I'm sick").key, "general");
    }

    #[test]
    fn guilt_about_a_death_is_guilt_and_grief_alone_is_grief() {
        assert_eq!(classify("I feel so guilty for not visiting my mother before she died").key, "guilt");
        assert_eq!(classify("My mother died last month").key, "grief");
    }

    #[test]
    fn studying_and_career_doubt_are_about_direction_not_results() {
        assert_eq!(classify("I studied engineering but I don't think it's what I want").key, "confusion");
        assert_eq!(classify("I don't know what career to choose").key, "confusion");
        // Exams and grades are still about results.
        assert_eq!(classify("I have my board exams next week and I'm so stressed I can't study").key, "work");
    }

    #[test]
    fn overlapping_phrases_count_once() {
        let theme = |key: &str| THEMES.iter().find(|t| t.key == key).unwrap_or_else(|| panic!("no theme {}", key));
        // "dont know what" is a cue and a lexicon phrase, and no longer stacks with "what to do".
        assert_eq!(score(theme("confusion"), &Evidence::of("I don't know what to do"), true), 1.0);
        // One word counts once, however many of the theme's tags it raises (duty and results).
        assert_eq!(score(theme("work"), &Evidence::of("work work work"), true), 1.0);
        // A context word alone counts CONTEXT_WEIGHT.
        assert_eq!(score(theme("work"), &Evidence::of("school"), true), CONTEXT_WEIGHT);
    }

    #[test]
    fn every_theme_is_well_formed() {
        for theme in THEMES.iter().chain([&CRISIS, &GENERAL]) {
            assert!(!theme.picks.is_empty(), "{}", theme.key);
            assert!(theme.empathy.ends_with('.'), "{}", theme.key);
            for pick in theme.picks {
                assert!(pick.meaning.ends_with('.') && pick.application.ends_with('.'), "{}", theme.key);
            }
        }
    }
}
