//! Curated consolation themes for the Ghost counsel (data only).
//!
//! Each theme lists the cues that point to it, an empathetic acknowledgement,
//! and one or more Bhagavad Gita verses with a plain meaning and an
//! application to the user's situation. The verse text itself comes from the
//! Ghost Brain dataset; only the references live here.
//!
//! Cue syntax: `word` matches that exact word, `stem*` matches any word that
//! starts with `stem`, and a cue with spaces matches that exact phrase.

pub struct Pick {
    pub chapter: u32,
    pub verse: u32,
    pub meaning: &'static str,
    pub application: &'static str,
}

pub struct Theme {
    pub key: &'static str,
    /// Words that only set the scene (where it happened), counted at
    /// `CONTEXT_WEIGHT`, so "bullied at school" is about bullying, not school.
    pub context: &'static [&'static str],
    /// The emotional tags (`ghost_tags`) this theme answers; each raised tag adds its weight.
    pub tags: &'static [&'static str],
    /// The pain in plain words, used when the user's words do not name one ("losing someone you love").
    pub pain: &'static str,
    pub cues: &'static [&'static str],
    pub empathy: &'static str,
    pub picks: &'static [Pick],
}

/// Checked before every other theme: any match wins outright.
pub const CRISIS: Theme = Theme {
    key: "crisis",
    context: &[],
    tags: &[],
    pain: "wanting your life to end",
    cues: &[
        "suicid*", "kill myself", "end my life", "want to die", "wanna die", "self harm", "selfharm",
        "hurt myself", "cut myself", "no reason to live", "better off dead", "end it all",
        "dont want to live", "do not want to live", "dont want to be alive", "cant go on",
        // Quieter ways of saying it: treat them as seriously.
        "want to disappear", "if i disappeared", "if i disappear", "no one would care if", "nobody would care if",
        "no one would miss me", "nobody would miss me", "better off without me", "wish i was dead", "wish i were dead",
        "wish i was never born", "wish i had never been born", "dont want to wake up", "give up on life",
        "giving up on life", "no point in living", "no point living", "point of living", "end myself", "unalive",
    ],
    empathy: "What you just said matters more than anything else tonight. You are in so much pain that ending your life can feel like a way out, and you should not have to carry that alone.",
    picks: &[Pick {
        chapter: 6,
        verse: 5,
        meaning: "Lift yourself up by your own Self, and never push yourself down. Your own Self is the truest friend you have.",
        application: "Tonight, being your own friend means letting another person help you hold this. Please reach out right now to someone you trust, or call your local emergency number or a suicide and crisis line, before anything else. The part of you that came to this table is worth listening to.",
    }],
};

/// How much a context word counts, against 1.0 for a cue.
pub const CONTEXT_WEIGHT: f32 = 0.35;

/// How much a word counts through its lexicon tags alone (times the tag's
/// weight), against 1.0 for a cue: indirect evidence, so "she will die"
/// leans toward grief less than "she died" does.
pub const TAG_WEIGHT: f32 = 0.6;

/// Scored themes. On a tie, the earlier theme wins, so feelings come before
/// the events and settings they are about: guilt before grief ("I feel guilty
/// she died"), and every feeling before work and confusion.
pub const THEMES: &[Theme] = &[
    Theme {
        key: "cruelty",
        context: &[],
        tags: &["abuse", "cruelty", "dishonour", "harm"],
        pain: "being treated cruelly",
        cues: &[
            "bully*", "bulli*", "abus*", "cruel*", "harass*", "mock*",
            "teas*", "taunt*", "ridicul*", "insult*", "humiliat*", "belittl*", "threat*", "intimidat*", "exclud*",
            "outcast", "gossip*", "beat", "beats", "beaten", "slap*", "punch*", "kick*",
            "pick on me", "picks on me", "picked on", "laugh at me", "laughed at me", "make fun of me", "made fun of me",
            "call me names", "called me names",
        ],
        empathy: "Someone has been cruel to you, again and again, and it has left you feeling small, ashamed and unsafe.",
        picks: &[
            Pick {
                chapter: 2,
                verse: 23,
                meaning: "No weapon can cut the true Self, no fire can burn it, no water can wet it and no wind can dry it.",
                application: "The words and blows aimed at you land on your body and your mind, but they cannot reach who you really are. What they say about you is not a fact about you. Please also tell someone you trust what is happening, because cruelty that repeats is never something you should carry alone.",
            },
            Pick {
                chapter: 2,
                verse: 24,
                meaning: "The Self cannot be pierced, drowned, scorched or dried out; it is steady, unchanging and always whole.",
                application: "However often they try to break you, the part of you that matters stays whole. Their cruelty says something about them, not about your worth. Hold on to that, and let a teacher, a friend or someone at home help you make it stop.",
            },
            Pick {
                chapter: 2,
                verse: 20,
                meaning: "The Self was never born and never dies; nothing done to the body can end it.",
                application: "What is being done to you is real and it hurts, but it cannot touch your true self. You are more than what they see or say. Let that give you the strength to speak up and ask for help, because you deserve to be safe.",
            },
            Pick {
                chapter: 6,
                verse: 7,
                meaning: "One who has found inner peace stays steady through heat and cold, pleasure and pain, honour and dishonour.",
                application: "Their insults are meant to knock you off balance, but your peace does not have to depend on what they say. Each time the words come, come back to your breath and to the people who truly know you. And tell someone you trust, so you are not facing this alone.",
            },
        ],
    },
    Theme {
        key: "guilt",
        context: &[],
        tags: &["guilt"],
        pain: "this guilt",
        cues: &[
            "guilt*", "regret*", "mistake*", "ashamed", "shame*", "sin", "sinned", "forgive myself",
            "my fault", "apologi*", "sorry for", "messed up", "i lied", "i cheated", "i betrayed", "i hurt someone",
            "i hurt my", "i shouldnt have", "i should have", "feel terrible about", "feel bad about", "wish i had",
            "wish i hadnt",
        ],
        empathy: "Something you did, or did not do, keeps replaying in you, and the guilt will not let you rest.",
        picks: &[Pick {
            chapter: 4,
            verse: 36,
            meaning: "Even if you were the worst of wrongdoers, the boat of wisdom would carry you across all of it.",
            application: "You are not your worst moment. The Gita says no mistake is too heavy for understanding to carry you past it. Own what happened, make amends where you still can, and where you cannot, let it change how you treat the people still here; then let yourself step off the shore of the past.",
        }],
    },
    Theme {
        key: "grief",
        context: &[],
        tags: &["death", "grief"],
        pain: "losing someone you love",
        cues: &[
            "died", "death", "passed away", "passed on", "funeral", "grief", "griev*", "mourn*",
            "put to sleep", "be put down", "was put down",
            "miss him", "miss her", "miss my", "lost my mother", "lost my father", "lost my mom",
            "lost my mum", "lost my dad", "lost my son", "lost my daughter", "lost my wife",
            "lost my husband", "lost my brother", "lost my sister", "lost my friend",
            "lost my grandma", "lost my grandmother", "lost my grandpa", "lost my grandfather",
            "lost my baby", "lost my dog", "lost my cat", "lost my pet",
        ],
        empathy: "You are carrying the loss of someone who mattered, and the ache of their absence is still raw.",
        picks: &[
            Pick {
                chapter: 2,
                verse: 20,
                meaning: "The self that lived in the one you lost was never born and does not die. When the body ends, that self does not end.",
                application: "Your grief is the shape of your love, and it does not need to be hurried. What you loved in them was never only their body, so the bond does not vanish with it. Let yourself miss them, and let the missing be a way of staying close.",
            },
            Pick {
                chapter: 2,
                verse: 13,
                meaning: "As the self moves through childhood, youth and old age in one body, it passes on to another. The wise are not shaken by this.",
                application: "Death looks like an ending from where you stand, but the Gita calls it a passing, like one season into the next. Your sorrow is natural, and you are allowed to feel all of it. Over time, let the thought that they have passed on, not vanished, soften the hardest edges.",
            },
        ],
    },
    Theme {
        key: "self_worth",
        context: &[],
        tags: &["self_worth", "comparison"],
        pain: "feeling that you are not enough",
        cues: &[
            "worthless", "useless", "not good enough", "hate myself", "ugly", "stupid", "loser",
            "compar*", "jealous*", "envy", "envious", "insecur*", "confidence", "everyone is better",
            "im a failure", "i am a failure", "not enough", "than me", "more successful", "doubt myself",
            "doubting myself", "self doubt", "selfdoubt", "believe in myself", "not confident",
        ],
        empathy: "You have been looking at yourself through a cruel mirror, and it keeps telling you that you are not enough.",
        picks: &[
            Pick {
                chapter: 6,
                verse: 5,
                meaning: "Raise yourself by your own effort, and never put yourself down. You can be your own best friend or your own worst enemy.",
                application: "The voice telling you that you are not enough is loud, but it is only one voice, and it is not the truth about you. The Gita asks you to stop siding with it, and to speak to yourself the way you would speak to someone you love. Start with one kind sentence about yourself tonight, even if it feels false.",
            },
            Pick {
                chapter: 3,
                verse: 35,
                meaning: "It is better to walk your own path imperfectly than to walk someone else's path perfectly.",
                application: "Comparing yourself to others makes you live their life in your head instead of your own. The Gita says your own road, however clumsy, is the safer one. Measure yourself against who you were yesterday, not against anyone else.",
            },
        ],
    },
    Theme {
        key: "anger",
        context: &[],
        tags: &["anger"],
        pain: "this anger",
        cues: &[
            // Bare "hate" is left to the lexicon: "I hate my job" is about the job, not rage.
            "angry", "anger", "rage*", "furious", "mad at", "irritat*", "frustrat*", "annoy*", "resent*",
            "pissed", "unfair*", "yell*", "scream*", "sick of", "fed up", "had enough", "takes credit", "took credit",
        ],
        empathy: "Someone or something has pushed you past your limit, and the anger is burning hot in you.",
        picks: &[
            Pick {
                chapter: 2,
                verse: 63,
                meaning: "Anger clouds judgement. Clouded judgement makes us forget what we know, and when we forget, our reason breaks down and we harm ourselves.",
                application: "Your anger is telling you that something felt unfair, and that is worth hearing. But the Gita warns that if you let it drive, it will make the choices for you, and you will be the one who pays. Breathe until the heat passes, then decide what to do while your mind is clear.",
            },
            Pick {
                chapter: 2,
                verse: 62,
                meaning: "Dwelling on something creates attachment, attachment becomes desire, and blocked desire turns into anger.",
                application: "Look underneath the anger for the thing you wanted and did not get. Naming it takes away much of the fire. Then you can ask for it, or let it go, instead of carrying the burn.",
            },
        ],
    },
    Theme {
        key: "anxiety",
        context: &[],
        tags: &["anxiety", "restless_mind", "fear"],
        pain: "this anxiety",
        cues: &[
            "anxi*", "panic*", "worr*", "scared", "scary", "afraid", "fear*", "terrif*", "nervous", "nerves",
            "stress*", "overthink*", "restless", "cant stop thinking", "cant focus", "uneasy", "dread*",
        ],
        empathy: "Your mind will not stop racing, and the worry keeps circling back no matter how hard you try to quiet it.",
        picks: &[
            Pick {
                chapter: 6,
                verse: 35,
                meaning: "The mind is restless and hard to hold still, but with steady practice and letting go, it can be calmed.",
                application: "Even Arjuna told Krishna his mind was as hard to hold as the wind, and Krishna did not call him weak. He said the mind settles with practice, not with force. Each time the worry pulls you away, gently bring your attention back to your breath or to the task in front of you; every return is the practice working.",
            },
            Pick {
                chapter: 6,
                verse: 26,
                meaning: "Whenever the wandering mind drifts away, gently bring it back to the Self.",
                application: "You do not have to win against every anxious thought. You only have to notice when you have drifted and come back, again and again, without scolding yourself. That gentle returning is how the storm in the mind slowly loses its strength.",
            },
            // Ranked first only when the fear is about dying or losing someone (its death tags).
            Pick {
                chapter: 2,
                verse: 20,
                meaning: "The Self is never born and never dies; it is not destroyed when the body is destroyed.",
                application: "The fear of losing someone, or of dying, is one of the heaviest fears there is. Whatever happens to the body, the one you love is more than their body, and what binds you is not held by it alone. Stay close now, say what you want to say, and let this verse steady you so your love stays bigger than your fear.",
            },
        ],
    },
    Theme {
        key: "heartbreak",
        context: &[],
        tags: &["heartbreak", "rejection"],
        pain: "a broken heart",
        cues: &[
            "breakup", "broke up", "break up", "girlfriend", "boyfriend", "ex", "divorce*", "cheat*",
            "heartbreak*", "heartbroken", "heart broken", "rejected", "rejection", "relationship*",
            "partner", "crush", "left me", "dumped",
        ],
        empathy: "Someone you gave your heart to has hurt you or left, and the place they filled now feels empty.",
        picks: &[
            Pick {
                chapter: 2,
                verse: 14,
                meaning: "Pleasure and pain come and go like heat and cold. They do not last, so bear them with patience.",
                application: "Right now the pain of this ending feels permanent, but the Gita reminds you that feelings like this arrive and pass like seasons. You do not have to fix it or stop feeling it tonight. Let it move through you, and trust that a day will come when it is a memory and not a wound.",
            },
            Pick {
                chapter: 2,
                verse: 70,
                meaning: "Peace comes to the one who stays steady like the ocean while desires pour in like rivers, not to the one swept away by them.",
                application: "The longing for them will keep flowing in for a while. You do not have to stop it; you only have to stop letting it carry you off. Stay deep and steady, like the ocean, and let the waves come and go.",
            },
        ],
    },
    Theme {
        key: "loneliness",
        context: &[],
        tags: &["isolation"],
        pain: "feeling alone",
        cues: &[
            "alone", "lonely", "lonel*", "isolat*", "nobody", "no one", "no friends", "ignored",
            "left out", "abandon*", "invisible", "moved away", "no one cares", "nobody cares", "by myself",
        ],
        empathy: "You feel alone, as if no one truly sees you or would notice if you went quiet.",
        picks: &[Pick {
            chapter: 9,
            verse: 29,
            meaning: "I am the same to all beings. Those who turn to me with love live in me, and I live in them.",
            application: "You feel unseen, but the Gita says there is a presence that is equally close to every being, including you, and it has never looked away. Loneliness tells you that you are outside of everything; the verse says you are already held inside it. Let that be a floor under you while you take one small step toward a person, even a short message.",
        }],
    },
    Theme {
        key: "exhaustion",
        context: &[],
        tags: &["exhaustion"],
        pain: "this exhaustion",
        cues: &[
            "tired", "exhaust*", "burnout", "burnt out", "burned out", "drained", "overwhelm*",
            "cant sleep", "insomnia", "no energy", "fatigue*",
        ],
        empathy: "You are worn down to the bone, and even rest has stopped feeling like rest.",
        picks: &[Pick {
            chapter: 6,
            verse: 17,
            meaning: "For one who keeps balance in food, rest, work, sleep and waking, practice removes sorrow.",
            application: "You have been running on empty, and no mind can stay steady without rest. The Gita does not ask you to push harder; it asks for balance. Tonight, choose one thing to put down and one hour of real rest, and treat that as part of your healing, not a failure.",
        }],
    },
    Theme {
        key: "work",
        // Studying sets the scene; "I studied engineering but it is not what I want" is about direction.
        context: &["school", "college", "office", "business", "class", "classes", "university", "uni", "study*", "studi*"],
        tags: &["duty", "results", "success_failure"],
        pain: "the pressure to succeed",
        cues: &[
            "exam*", "test", "tests", "result*", "grade*", "marks", "fail*",
            "job*", "work*", "career*", "boss", "deadline*", "pressure", "interview*",
            "promotion", "fired", "unemploy*", "salary", "duty", "duties", "perform*",
            "admission*", "get into college", "get into a good", "get into university", "rejected from", "lost my job",
            "laid off", "layoff*", "laidoff", "sacked", "redundan*", "procrastinat*", "lazy", "unmotivated", "motivation",
        ],
        empathy: "The pressure of what you have to achieve, and the fear of how it might turn out, is weighing on you.",
        picks: &[
            Pick {
                chapter: 2,
                verse: 47,
                meaning: "You have a right to your work, but not to its results. Do not work only for the reward, and do not give up working either.",
                application: "You have been carrying the result before it has even arrived, and that is what is crushing you. The part that belongs to you is the effort you put in today, not the mark, the decision or the outcome. Do your next piece of work as well as you can, then put the result down, because it was never yours to hold.",
            },
            Pick {
                chapter: 2,
                verse: 48,
                meaning: "Act with a steady mind, without clinging, and treat success and failure alike. That steadiness is yoga.",
                application: "Success and failure both pass, but the way you work stays with you. Try to give the task your full attention without staking your worth on how it ends. A steady mind will also do better work than a frightened one.",
            },
        ],
    },
    Theme {
        key: "confusion",
        context: &[],
        tags: &["confusion", "purpose"],
        pain: "feeling lost",
        cues: &[
            // Phrases do not overlap, so "I don't know what to do" counts once.
            "confus*", "lost", "purpose", "meaning", "meaningless", "direction", "stuck", "choose", "choice*",
            "quit", "quitting", "dont know what", "what should i do", "no idea", "decide", "decision*", "future",
            "what i want", "which path", "right path", "wrong path", "scared to quit", "afraid to quit",
        ],
        empathy: "You feel lost, unsure which way to turn or what any of it is for.",
        picks: &[Pick {
            chapter: 3,
            verse: 35,
            meaning: "It is better to follow your own path, even imperfectly, than to follow someone else's path well.",
            application: "You feel lost partly because so many voices are telling you which way to go. The Gita says your own path, walked clumsily, is safer than a borrowed one walked well. Ask yourself what you would choose if no one were watching, and take one small step in that direction.",
        }],
    },
];

/// Used when no cue matches.
pub const GENERAL: Theme = Theme {
    key: "general",
    context: &[],
    tags: &["pain", "suffering"],
    pain: "this pain",
    cues: &[],
    empathy: "Whatever you carried to this table has been heavy, and you have held it mostly alone.",
    picks: &[
        Pick {
            chapter: 2,
            verse: 14,
            meaning: "Pleasure and pain come and go like heat and cold. They do not last, so bear them with patience.",
            application: "Whatever is hurting you tonight, it is not the final shape of your life. Pain and comfort move through us like weather, and this storm will pass too. Be patient with yourself while it does, and do not make your biggest decisions in the middle of the rain.",
        },
        Pick {
            chapter: 6,
            verse: 5,
            meaning: "Raise yourself by your own effort, and never put yourself down. You can be your own best friend or your own worst enemy.",
            application: "Whatever brought you here, you are still the one who gets to decide how you treat yourself through it. Be on your own side tonight. Speak to yourself the way you would speak to someone you love who was hurting like this.",
        },
    ],
};
