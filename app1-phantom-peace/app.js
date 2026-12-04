// Phantom Peace.
// One ES module. The first half is story data and pure helpers, exported so
// selftest.html can check them. The second half runs only on index.html.
//
// The story is voice-first: characters speak through the Web Speech API and
// sound effects, with no dialogue boxes. Every line also goes to a hidden
// screen-reader live region, and to a caption strip that shows only when the
// user turns captions on or sound is off.

// ---------- Steps ----------
export const STEPS = Object.freeze([
  'STEP_1', 'STEP_2', 'STEP_3', 'STEP_4', 'STEP_5', 'STEP_6', 'STEP_7', 'FINALE', 'COMPLETE',
]);
const NEXT = Object.freeze({
  STEP_1: 'STEP_2', STEP_2: 'STEP_3', STEP_3: 'STEP_4', STEP_4: 'STEP_5',
  STEP_5: 'STEP_6', STEP_6: 'STEP_7', STEP_7: 'FINALE', FINALE: 'COMPLETE',
});

export const NAME_MAX = 24;
export const COUNSEL_MAX = 500;
export const COUNSEL_TIMEOUT_MS = 8000;
export const VOICE_TIMEOUT_MS = 15000;
export const RECORD_MAX_MS = 20000;
/** If the chocolate is not taken by then, the girl hands it over herself. */
export const CHOCOLATE_AUTO_MS = 10000;
export const MUSIC_VOLUME = 0.25;
export const DUCKED_VOLUME = 0.1;
const SOUND_KEY = 'Phantom-Peace.sound';
const CAPTIONS_KEY = 'Phantom-Peace.captions';
const FADE_MS = 600;
const REDUCED_FADE_MS = 80;
const LINE_GAP_MS = 650;
/** Words per second a voice speaks at rate 1, used for lip cadence and silent reading time. */
const WORDS_PER_SEC = 2.6;

export const THEMES = Object.freeze([
  Object.freeze({ name: 'Crimson Moon', slug: 'crimson-moon' }),
  Object.freeze({ name: 'Twilight Mist', slug: 'twilight-mist' }),
  Object.freeze({ name: 'Candlelit Crypt', slug: 'candlelit-crypt' }),
  Object.freeze({ name: 'Obsidian Forest', slug: 'obsidian-forest' }),
  Object.freeze({ name: 'Frostbitten Graveyard', slug: 'frostbitten-graveyard' }),
]);
export const CHARACTERS = Object.freeze(['Cute Girl', 'Spooky Woman', 'Old Uncle', 'Old Aunt']);
export const AVATARS = Object.freeze({
  'Cute Girl': Object.freeze({ cls: 'art-girl', img: 'assets/avatar-girl.png' }),
  'Spooky Woman': Object.freeze({ cls: 'art-woman', img: 'assets/avatar-woman.png' }),
  'Old Uncle': Object.freeze({ cls: 'art-uncle', img: 'assets/avatar-uncle.png' }),
  'Old Aunt': Object.freeze({ cls: 'art-aunt', img: 'assets/avatar-aunt.png' }),
});

// ---------- Local art in public/assets ----------
// Each piece: its file, natural size, how its edges feather into the night
// ('soft' for cut-outs, 'strong' for pictures with their own background,
// 'none'), and for speaking characters where the painted mouth is, as
// fractions of the image (centre x, centre y, width). The viseme layer is
// drawn there, so the lips move on the picture without distorting it.
const art = (src, w, h, feather, mouth = null) => Object.freeze({ src, w, h, feather, mouth: mouth && Object.freeze(mouth) });
export const ART = Object.freeze({
  ghost: art('assets/little-ghost.png', 481, 639, 'soft', { x: 0.53, y: 0.48, w: 0.08 }),
  witch: art('assets/main_witch.png', 666, 871, 'soft', { x: 0.573, y: 0.287, w: 0.05 }),
  girl: art('assets/little_pumpkin_driver.png', 295, 427, 'strong', { x: 0.665, y: 0.487, w: 0.05 }),
  owl: art('assets/owl.png', 499, 580, 'soft', { x: 0.468, y: 0.305, w: 0.045 }),
  pumpkin: art('assets/spooky_pumpkin.jpeg', 736, 1104, 'strong', { x: 0.5, y: 0.65, w: 0.56, glow: true }),
  'flying-witch': art('assets/flying_witches.png', 301, 543, 'soft'),
  // The pumpkins lining the road in Step 2: the same carved jack-o'-lantern as the Scary Pumpkin mentor. It is a JPEG on a dark
  // background, so 'auto' feathers it, and CSS blends it into the road so only the glow and the pumpkin show.
  'road-pumpkin': art('assets/spooky_pumpkin.jpeg', 736, 1104, 'auto'),
  'cat-walking': art('assets/black-cat_walking.png', 651, 682, 'soft'),
  'cat-sitting': art('assets/black-cat_sitting.png', 352, 589, 'soft'),
  carriage: art('assets/pumpkin-carriage.png', 1081, 658, 'strong'),
  chocolate: art('assets/chocolate.png', 427, 601, 'none'),
  mirror: art('assets/mirror.png', 499, 700, 'strong'),
  'gift-table': art('assets/gift_table.png', 403, 706, 'strong'),
});

/** The theme's own backdrop for 'road' or 'castle' ("assets/theme-crimson-moon_road.jpeg"), or '' for no theme. */
export function themeBackdrop(themeName, place) {
  const theme = THEMES.find((t) => t.name === themeName);
  return theme && (place === 'road' || place === 'castle') ? `assets/theme-${theme.slug}_${place}.jpeg` : '';
}

/** The looping clips: the Step 1 backdrop and the Ugly Man's walk home. */
export const VIDEOS = Object.freeze({ starter: 'assets/starter-animation.mp4', escort: 'assets/ugly-man-escort.mp4' });

// Two laughs, each with its own audio file and its own synthesized fallback:
// the witch's high cackle and the Ugly Man's low, slow, rattling laugh.
export const LAUGHS = Object.freeze({
  witch: Object.freeze({ audio: 'witch-laugh-audio', actor: 'witch', base: 640, fall: 30, formant: 1250, bursts: 10, burst: 0.12, vibrato: 17 }),
  skeleton: Object.freeze({ audio: 'ugly-man-laugh-audio', actor: 'skeleton', base: 190, fall: 8, formant: 560, bursts: 8, burst: 0.2, vibrato: 8 }),
});
/** Who laughs on a line: its `laugher` when known, else the witch; null when the line has no laugh. */
export function laugherFor(line) {
  if (!line || line.sfx !== 'laugh') return null;
  return has(LAUGHS, line.laugher) ? line.laugher : 'witch';
}

// ---------- Pronouns: one resolver for every line about the traveller ----------
const SHE = Object.freeze({ subj: 'she', obj: 'her', poss: 'her' });
const HE = Object.freeze({ subj: 'he', obj: 'him', poss: 'his' });
const THEY = Object.freeze({ subj: 'they', obj: 'them', poss: 'their' });
export const AVATAR_PRONOUNS = Object.freeze({
  'Cute Girl': SHE,
  'Spooky Woman': SHE,
  'Old Uncle': HE,
  'Old Aunt': SHE,
});
/** Pronouns for the chosen avatar; "they" before an avatar is chosen. */
export function pronounsFor(character) {
  return Object.prototype.hasOwnProperty.call(AVATAR_PRONOUNS, character) ? AVATAR_PRONOUNS[character] : THEY;
}

export const GIFTS = Object.freeze([
  Object.freeze({ name: 'Teddy Bear', icon: '\u{1F9F8}' }),
  Object.freeze({ name: 'Book', icon: '\u{1F4D6}' }),
  Object.freeze({ name: 'Rose', icon: '\u{1F339}' }),
]);
export const MIRROR_WORDS = Object.freeze(['Hatred', 'Desires', 'Anger', 'Greed', 'Attachment', 'Ego', 'Jealousy']);

// ---------- Voices ----------
export const SPEAKER_NAMES = Object.freeze({
  ghost: 'Little White Ghost', narrator: '', witch: 'The Witch', girl: 'The Little Girl',
  owl: 'The Owl', skeleton: 'The Ugly Man', mentor: 'Your mentor',
});
// Each profile names the kind of voice to pick from speechSynthesis.getVoices():
// 'child' (a child voice if the system has one, else the lightest female),
// 'female' or 'male'. The horror voices are whispery and slow; mentors turn
// warm only once the traveller sits at the table.
const profile = (voice, pitch, rate, volume) => Object.freeze({ voice, pitch, rate, volume });
export const VOICE_PROFILES = Object.freeze({
  narrator: profile('male', 0.7, 0.86, 0.8),     // hushed storyteller
  ghost: profile('child', 0.35, 0.75, 0.7),      // child spirit, dragged down: hollow and slow
  girl: profile('child', 0.4, 0.8, 0.85),        // a little girl's voice gone wrong: low, slow, eerie
  witch: profile('female', 0.3, 0.7, 0.9),       // deepest and slowest: raspy, cold
  skeleton: profile('male', 0.42, 0.74, 0.9),    // the ugly man: very deep, gravelly
  owl: profile('male', 0.6, 0.75, 0.75),
  pumpkin: profile('male', 0.55, 0.8, 0.85),
  batghost: profile('male', 0.7, 0.7, 0.7),
});
// The consolation oracle: warm, calm and grounded (pitch 0.95, rate 0.90).
export const WARM_PROFILES = Object.freeze({
  witch: profile('female', 0.95, 0.9, 0.9),
  ghost: profile('child', 0.95, 0.9, 0.85),
  batghost: profile('male', 0.95, 0.9, 0.85),
  pumpkin: profile('male', 0.95, 0.9, 0.9),
});

export const MENTORS = Object.freeze([
  { name: 'Witch', icon: '\u{1F9D9}\u{200D}\u{2640}\u{FE0F}', voice: 'witch',
    greeting: 'Sit, child. I have read a thousand sorrows in the candle smoke, and the words of Lord Krishna made every one of them small. Speak yours, and watch it lose its teeth.' },
  { name: 'Bat-Ghost', icon: '\u{1F987}', voice: 'batghost',
    greeting: 'I hang between the living and the dead, and I hear everything. Whisper it. All I know of peace, I learned from Lord Krishna, and He keeps every secret kindly.' },
  { name: 'Scary Pumpkin', icon: '\u{1F383}', voice: 'pumpkin',
    greeting: 'My face was carved to frighten, but the fire inside me is warm, and Lord Krishna lit it. Speak, and warm your hands by it.' },
  { name: 'Little White Ghost', icon: '\u{1F47B}', voice: 'ghost',
    greeting: 'It is me. Here, at this table, nothing can follow us. Tell me what hurts, and the words of Lord Krishna will help us hold it together.' },
].map(Object.freeze));
export const MENTOR_PROMPT = 'Tell me what weighs on you tonight. Say it aloud, or write it down, and I will answer you with the words of Lord Krishna.';
/** Spoken before every verse (the server sends the same text as `krishna_intro`). */
export const KRISHNA_INTRO = 'Lord Krishna, the Supreme Personality of Godhead and the lover of every soul, says:';
/** The mentor's closing line on every consolation (the server sends it as `chant`). */
export const CHANT = 'Chant His name, child. The name of Lord Krishna is the purifier of the fallen and every other soul. Let His name wash away this pain.';
/** What the table says when speech recognition cannot hear the user (keys are SpeechRecognition error codes). */
export const LISTEN_ERRORS = Object.freeze({
  'no-speech': 'I heard only breath. Tap the microphone and speak again, or type instead.',
  'not-allowed': 'Microphone access is blocked. Allow it in the browser, or type instead.',
  'service-not-allowed': 'Speech recognition is turned off in this browser. You can type instead.',
  'audio-capture': 'No microphone was found. You can type instead.',
  network: 'Speech recognition needs a network connection. You can type instead.',
  'language-not-supported': 'Speech recognition does not support this language here. You can type instead.',
  unsupported: 'This browser cannot turn speech into text. You can type instead.',
});
export const SEATED_LINE = 'You sit. The candle on the table steadies, and for the first time tonight, the air feels warm.';

// ---------- Story text ----------
// A line may carry: cue (a CSS class cue-<name> added to the scene), act (a
// scene action run while the line is spoken), gate (a scene promise awaited
// before the line starts, such as a click on a prop), sfx ('laugh', played
// before the line) and hold (extra pause after it, in ms).
// {name} is the traveller's name; {subj}, {obj} and {poss} are the
// traveller's pronouns, resolved from the chosen avatar.

// The companion ghost is haunted by this place: dread first, comfort only at the table.
export const PATHWAY_LINES = Object.freeze([
  { speaker: 'ghost', text: '{name}... you came. I hoped you would not. Stay close to me, and whatever you hear, do not stop walking.' },
  { speaker: 'ghost', text: 'Do not look at the pumpkins. They turn their faces when you pass. I have watched them do it for a hundred years.' },
  { speaker: 'narrator', text: 'Far ahead, a castle stands black against the red moon. Bats circle its towers, and something on a broomstick crosses the moon without casting a shadow.' },
  { speaker: 'ghost', text: 'The cats are not watching the road. They are watching you. They never blink when they are counting.' },
  { speaker: 'ghost', text: 'The signs say turn back. The last traveller who read them aloud is still here, somewhere. Listen... can you hear someone breathing?' },
  { speaker: 'ghost', text: 'Those shapes between the trees are not shadows. Shadows need something to fall from.' },
  { speaker: 'ghost', text: 'There is a witch at the end of this road. She has waited a hundred winters, and she can smell the sorrow on you from here.' },
  { speaker: 'ghost', text: 'And if a thin, ugly man with a lantern offers to walk you home... do not look at his face for too long. I did. That is why I am like this.' },
  { speaker: 'ghost', text: 'Hush. Something is rolling toward us through the leaves. It already knows your name, {name}.' },
].map(Object.freeze));

// The quoted lines marked SCRIPT are copied verbatim from Appendix A; in the
// girl's line only the traveller's pronouns follow the chosen avatar.
export const CARRIAGE_LINES = Object.freeze([
  { speaker: 'narrator', cue: 'carriage-arrive', act: 'arrive', text: 'The leaves part. A carriage carved from a giant pumpkin glides out of the mist without a sound, and stops beside you. Its lanterns breathe orange light.' },
  { speaker: 'girl', text: 'Get in, get in! The castle does not like to wait, and neither do I.' },
  { speaker: 'narrator', cue: 'board', act: 'board', text: 'The little door swings open by itself. You climb inside and sit down in the dark of the cabin.' },
  { speaker: 'narrator', cue: 'chocolate', text: "The little girl in the black witch hat twists around in the driver's seat and holds out a chocolate wrapped in gold." },
  { speaker: 'ghost', text: 'Oh, is it because {name} is stressed?' }, // SCRIPT
  { speaker: 'girl', gate: 'chocolate', cue: 'took-chocolate', act: 'giveChocolate', text: "You idiot! It's not simply to create dopamine in {poss} mind—it's because it's the prasadam of Lord Jagannath, and that will help {obj} to heal {poss} soul internally, intentionally, and deeply, and will act as a divine purifier!" }, // SCRIPT
  { speaker: 'narrator', cue: 'drive', act: 'drive', text: 'She snaps the reins. Only now do the wheels begin to turn, and the crooked trees rush past like bony fingers.' },
  { speaker: 'narrator', cue: 'arrive-castle', act: 'arriveCastle', text: 'The road climbs toward a castle that claws at the red moon. The wheels slow, and the carriage stops before its iron gate.' },
  { speaker: 'narrator', cue: 'owl-swoop', act: 'owlSwoop', text: 'Something drops out of the dark sky on silent wings, and settles on the gate.' },
  { speaker: 'owl', text: 'Hoo... hoo. Another lost one has come. Good. Come closer.' },
  { speaker: 'narrator', cue: 'witch-appear', text: 'Something moves beyond the gate. A witch steps out of the shadows, older than the stones, her eyes burning like two old candles.' },
  { speaker: 'witch', text: 'Ahhh... I have waited a hundred winters for you, little one. I smelled your sorrow from across the hills.' },
  { speaker: 'witch', text: "Oh my poor child! I know you are so consumed and tired of this cruel world. But don't worry anymore, you're at the right place!" }, // SCRIPT
  { speaker: 'narrator', sfx: 'laugh', cue: 'witch-fly', text: 'Her laughter rattles every window in the castle, and she rises into the red sky on her broom.' },
  { speaker: 'narrator', cue: 'companions-leave', act: 'alight', text: 'The little ghost and the little girl wave once, then drift up after her into the night. You step down onto the cold stones. Only the owl remains.' },
].map(Object.freeze));

export const HALL_LINES = Object.freeze([
  { speaker: 'owl', text: 'Do not knock. Doors are for the living. Walk through, as I do.' },
  { speaker: 'narrator', cue: 'phase', text: 'The owl glides straight at the iron gate, and you follow. The bars pass through you like cold water. You are inside.' },
  { speaker: 'narrator', cue: 'halls', text: 'Candles crowd the crooked halls, hundreds of them, weeping wax onto the stone. Lamps sway on chains that no hand is holding.' },
  { speaker: 'owl', text: 'Here. The room of gifts. Take what calls to you, at least one. Whatever you take stays with you until the very end.' },
].map(Object.freeze));

export const MIRROR_LINES = Object.freeze([
  { speaker: 'narrator', text: 'A tall mirror waits in the corridor. Something is writing on it from the other side.' },
].map(Object.freeze));

export const TABLE_LINES = Object.freeze([
  { speaker: 'narrator', text: 'Past the mirror, four shapes wait around a crooked wooden table and two crooked chairs. Each of them turns to look at you.' },
  { speaker: 'narrator', text: 'Choose who will sit with you.' },
].map(Object.freeze));

export const HOMEWARD_LINES = Object.freeze([
  { speaker: 'narrator', cue: 'cat', act: 'catArrive', text: 'When you rise from the crooked table, a black cat is waiting. Its eyes sparkle like two green stars.' },
  { speaker: 'narrator', cue: 'ride', act: 'ride', text: 'It lowers its back. You climb on, and it carries you through the walls, down the halls, all the way back to the main gate.' },
  { speaker: 'narrator', cue: 'skeleton', act: 'escort', text: 'Beyond the gate stands a thin, ugly man, all bones and torn cloth, holding a lantern that never stops shivering.' },
  { speaker: 'skeleton', text: 'Do not flinch, child. The living always flinch. My face is a ruin, but my feet remember every road. I will walk you home.' },
  { speaker: 'narrator', cue: 'home', text: 'He leads you down a road you have walked a thousand times, and yet never like this. At its end waits a small gate. Your home.' },
  { speaker: 'skeleton', sfx: 'laugh', laugher: 'skeleton', text: 'This is where my road ends and yours begins again. Go on. The night has finished with you... for now.' },
  { speaker: 'narrator', cue: 'smoke', act: 'smoke', text: 'His bones loosen into smoke, lit at every edge like dying embers, and it twists into the air and becomes a bat that flaps away over the rooftops.' },
  { speaker: 'narrator', cue: 'at-gate', act: 'touchGate', text: 'Your hand is on the gate of home. But someone is standing beside it.' },
].map(Object.freeze));

// Note 101: the witch's two quoted passages, copied verbatim from Appendix A.
// The lead-in before them is a stage direction and is not spoken.
export const NOTE_101_QUOTES = Object.freeze([
  "What happened? You're not afraid of leaving those gifts despite being the one who chose them? Why? Just 'cause you know you're not actually that chosen character itself. And therefore, when the body isn't you, what is there to say of the bodily benefits? You know this body will die at the end of the session, and therefore, you stayed detached all the while. Ain't I right? Then, isn't life the same thing? It will expire the moment your last breath runs out—so why are you crying over the things that don't even belong to you? If people don't value you, ask yourself: are they permanent? Do they themselves know who they really are? (Pure souls, not contaminated minds; they experience hatred, glory, happiness, and sorrow from...) Here, what belongs to you? Exactly nothing—just like these temporary gifts!",
  "Dear, you came with empty hands, right? Well, that is how you'll leave too. You have no right over this body, as it's not you, and it's not yours either. You are the soul: complete, all-potent, and free from any desires or needs. You never take birth, nor do you ever die. 'You' are the eternal one who stays all the time. Honey! The soul is never contaminated. It's the mind—the interface between the body and soul—which gets impure through materialistic exposure.",
]);
// The witch's last word after Note 101 (added; Note 101 itself stays verbatim).
export const FINALE_SHELTER_LINE = 'So take shelter of the holy name of Lord Krishna, child. Chant His name, and He will carry you home.';
export const FINALE_LINES = Object.freeze(
  [...NOTE_101_QUOTES.flatMap((quote) => splitIntoLines(quote)), FINALE_SHELTER_LINE]
    .map((text) => Object.freeze({ speaker: 'witch', text })),
);

// Offline replies (server unreachable): the teachings of Lord Krishna in the Bhagavad Gita.
export const MOCK_REPLIES = Object.freeze([
  'Child of the long night, Lord Krishna tells us the soul is never born and never dies. What weeps in you tonight is the mind, not the one who watches it.',
  'Lord Krishna says: do the work that is yours, then open your hands. The fruit was never yours to hold, and the hand that does not clutch cannot be burned.',
  'Lord Krishna teaches that as a body changes its worn cloak for a new one, so the self moves on untouched. Let this sorrow be a cloak. You may take it off.',
  'The wind of the senses shakes the lamp, Lord Krishna says, but the flame of the self does not flicker. Sit still a while, and see which of you is moving.',
  'Lord Krishna says of the soul: neither fire burns it, nor water drowns it, nor wind dries it out. That is what you are. Every grief you carry is a guest, and guests go home.',
]);

// ---------- Pure helpers ----------
const has = (obj, key) => Object.prototype.hasOwnProperty.call(obj, key);

export function nextStep(step) {
  return has(NEXT, step) ? NEXT[step] : null;
}

/** The step after a transition request: the target if it is the immediate successor, else unchanged. */
export function stepAfterRequest(current, requested) {
  const expected = nextStep(current);
  return expected !== null && requested === expected ? expected : current;
}

/** Trimmed, 1 to 24 code points, Unicode letters (with their combining marks) and spaces. */
export function validateName(raw) {
  const value = String(raw ?? '').trim();
  const length = Array.from(value).length;
  if (length < 1 || length > NAME_MAX) return { ok: false, error: `Please use 1 to ${NAME_MAX} characters.` };
  if (!/^[\p{L}\p{M} ]+$/u.test(value)) return { ok: false, error: 'Please use letters and spaces only.' };
  return { ok: true, value };
}

export function canContinueStep1(s) {
  return validateName(s.userName).ok && Boolean(s.selectedAesthetic) && Boolean(s.selectedCharacter);
}

/**
 * Fills {name}, the traveller's pronouns {subj} {obj} {poss}, and other {key}
 * values from state; unknown keys stay as written.
 */
export function formatLine(template, s) {
  const pronouns = pronounsFor(s.selectedCharacter);
  return String(template).replace(/\{(\w+)\}/g, (match, key) => {
    if (key === 'name') return String(s.userName ?? '');
    if (has(pronouns, key)) return pronouns[key];
    return has(s, key) ? String(s[key]) : match;
  });
}

/** Voice profile for a speaker, or null for anything unknown. */
export function voiceFor(speaker) {
  if (speaker === 'mentor') return VOICE_PROFILES.ghost;
  return has(VOICE_PROFILES, speaker) ? VOICE_PROFILES[speaker] : null;
}

export function mentorFor(name) { return MENTORS.find((m) => m.name === name) ?? null; }
/** The warm voice a mentor uses at the table. */
export function mentorVoice(name) {
  const mentor = mentorFor(name);
  return mentor ? WARM_PROFILES[mentor.voice] : WARM_PROFILES.ghost;
}

/** The voice for a line: mentors are warm at the table, everyone else uses their own profile. */
export function profileForLine(line, s) {
  return line.speaker === 'mentor' ? mentorVoice(s.selectedMentor) : voiceFor(line.speaker);
}

/** What to say for a line, or null when nothing should be spoken. */
export function speechPlan(line, s, soundOn) {
  if (!soundOn) return null;
  const profile = profileForLine(line, s);
  if (!profile) return null;
  const text = formatLine(line.text, s);
  return text.trim() ? { text, profile } : null;
}

/** How long to wait for speech that never reports its end. */
export function speechFallbackMs(text, profile) {
  const words = String(text).trim().split(/\s+/).filter(Boolean).length;
  const rate = profile && profile.rate > 0 ? profile.rate : 1;
  // Short eerie phrases must not wait seconds each when a voice never reports its end.
  const ms = (words / (2.5 * rate)) * 1000 + 1200;
  return Math.min(Math.max(Math.round(ms), 1500), 90000);
}

/** No single utterance may hold the story longer than this, whatever the browser's TTS does. */
export const UTTERANCE_MAX_MS = 15000;

/** When to give up on an utterance that has not ended: its expected length, never past UTTERANCE_MAX_MS. */
export function utteranceTimeoutMs(text, profile) {
  return Math.min(speechFallbackMs(text, profile), UTTERANCE_MAX_MS);
}

/** How long a line takes to "say" when it cannot be spoken aloud. */
export function readingMs(text, profile) {
  const words = String(text).trim().split(/\s+/).filter(Boolean).length;
  const rate = profile && profile.rate > 0 ? profile.rate : 1;
  return Math.round((words / (WORDS_PER_SEC * rate)) * 1000) + 400;
}

/** Splits text at sentence ends into lines of about maxChars; joining with spaces restores it. */
export function splitIntoLines(text, maxChars = 260) {
  const sentences = String(text).split(/(?<=[.?!])\s+(?=[A-Z'(])/u);
  const lines = [];
  let current = '';
  for (const sentence of sentences) {
    if (current && current.length + 1 + sentence.length > maxChars) {
      lines.push(current);
      current = sentence;
    } else {
      current = current ? `${current} ${sentence}` : sentence;
    }
  }
  if (current) lines.push(current);
  return lines;
}

/** The pause after a horror-phase phrase: longest after an ellipsis, shortest after a comma (300 to 500 ms). */
export function eeriePause(chunk) {
  const c = String(chunk).trim();
  if (/(\.\.\.|\u2026)$/.test(c)) return 500;
  if (/[.?!]$/.test(c)) return 450;
  if (/[;:\u2014]$/.test(c)) return 380;
  return 300;
}

/**
 * Horror-phase speech: the line broken at every comma, ellipsis and sentence
 * end, each phrase followed by an eerie pause. Joining the texts with spaces
 * restores the line; the last phrase has no pause.
 */
export function eerieChunks(text) {
  const parts = String(text).trim().split(/(?<=\.\.\.|\u2026|[,;:.?!])\s+/u).filter((p) => p.trim());
  return parts.map((p, i) => ({ text: p, pause: i === parts.length - 1 ? 0 : eeriePause(p) }));
}

// Names the common system and browser voices use (Windows, macOS, Android, Chrome, Edge).
const CHILD_VOICE = /\b(child|kid|junior|boy|girl|ana)\b/i;
const FEMALE_VOICE = /\b(female|woman|zira|susan|samantha|victoria|karen|moira|tessa|fiona|hazel|heera|jenny|aria|sonia|libby|emma|olivia|ava|allison|kate|serena|veena|catherine|eva|linda|joanna|salli|kimberly|ivy|amy|natasha|clara|michelle|sara|nicole|google us english|google uk english female)\b/i;
const MALE_VOICE = /\b(male|man|david|mark|george|daniel|alex|fred|james|guy|ryan|thomas|oliver|arthur|brian|matthew|joey|justin|russell|rishi|ravi|aaron|eric|christopher|roger|william|google uk english male)\b/i;

/** 'child', 'female', 'male' or '' (unknown) for a SpeechSynthesisVoice, judged by its name. */
export function voiceGender(voice) {
  const name = String(voice?.name ?? '');
  if (CHILD_VOICE.test(name)) return 'child';
  if (FEMALE_VOICE.test(name)) return 'female';
  if (MALE_VOICE.test(name)) return 'male';
  return '';
}

// Voices that sound thin, breathy or radio-like when pitched down, tried in
// order before any other voice of their kind (browsers have no true whisper voice).
export const EERIE_VOICES = Object.freeze({
  female: Object.freeze([/\bzira\b/i, /\bhazel\b/i]),
  male: Object.freeze([/\bgoogle uk english male\b/i]),
});

/**
 * The best English voice of each kind: an EERIE_VOICES match first, then
 * voices that run on the device. A child voice falls back to a female one,
 * and every kind falls back to any English voice, so a missing kind never
 * silences a character.
 */
export function pickVoices(voices) {
  const english = (Array.isArray(voices) ? voices : []).filter((v) => /^en([-_]|$)/i.test(v?.lang ?? ''));
  const ordered = [...english.filter((v) => v.localService), ...english.filter((v) => !v.localService)];
  const eerie = (kind) => {
    for (const pattern of EERIE_VOICES[kind] ?? []) {
      const voice = ordered.find((v) => pattern.test(String(v?.name ?? '')));
      if (voice) return voice;
    }
    return null;
  };
  const first = (kind) => eerie(kind) ?? ordered.find((v) => voiceGender(v) === kind) ?? null;
  const any = ordered[0] ?? null;
  const female = first('female');
  const male = first('male');
  return { child: first('child') ?? female ?? any, female: female ?? any, male: male ?? any, any };
}

/** One chunk per sentence, so no single utterance runs long enough to stall Chrome. */
export function speechChunks(text) {
  return splitIntoLines(String(text).trim(), 1).filter((chunk) => chunk.trim());
}

// ---------- Lip shapes ----------
export const VISEMES = Object.freeze(['rest', 'closed', 'half', 'wide', 'round']);

/** Mouth shape for one letter, or null for letters that barely move the lips. */
export function visemeFor(ch) {
  const c = String(ch).toLowerCase();
  if (c === 'a') return 'wide';
  if ('ouwq'.includes(c) && c) return 'round';
  if ('eiy'.includes(c) && c) return 'half';
  if ('mbp'.includes(c) && c) return 'closed';
  return null;
}

/** Up to four mouth shapes for a word: its vowels and lip-closing consonants, without repeats. */
export function visemeSequence(word) {
  const seq = [];
  for (const ch of String(word)) {
    const v = visemeFor(ch);
    if (v && seq[seq.length - 1] !== v) seq.push(v);
    if (seq.length === 4) break;
  }
  return seq.length ? seq : ['half'];
}

const isGift = (name) => GIFTS.some((g) => g.name === name);
export function giftFor(name) { return GIFTS.find((g) => g.name === name) ?? null; }

/** Adds or removes one gift; unknown names and duplicates are dropped. */
export function toggleGift(gifts, gift) {
  const list = Array.isArray(gifts) ? gifts.filter((g, i, all) => isGift(g) && all.indexOf(g) === i) : [];
  if (!isGift(gift)) return list;
  return list.includes(gift) ? list.filter((g) => g !== gift) : [...list, gift];
}

export function canLeaveGiftRoom(s) {
  return Array.isArray(s.selectedGifts) && s.selectedGifts.some(isGift);
}

export function avatarFor(character) { return has(AVATARS, character) ? AVATARS[character] : null; }

export function validateCounselInput(raw) {
  const value = String(raw ?? '').trim();
  const length = Array.from(value).length;
  if (length < 1 || length > COUNSEL_MAX) return { ok: false, error: `Please write 1 to ${COUNSEL_MAX} characters.` };
  return { ok: true, value };
}

/** A fixed mock reply for a text, so tests can predict it. */
export function pickMockReply(text) {
  let hash = 0;
  for (const ch of String(text)) hash = (hash * 31 + ch.codePointAt(0)) >>> 0;
  return MOCK_REPLIES[hash % MOCK_REPLIES.length];
}

/** The public demo routes; the server answers them only when run with SWITCH_DEMO=1. */
export const COUNSEL_URL = '/ghost?demo=true';
export const VOICE_URL = '/ghost/voice?demo=true';

/** "Bhagavad Gita 2.47" from a /ghost reply, or '' when chapter or verse is missing. */
export function verseSource(body) {
  const ok = (n) => Number.isInteger(n) && n > 0;
  return body && ok(body.chapter) && ok(body.verse) ? `Bhagavad Gita ${body.chapter}.${body.verse}` : '';
}

/**
 * The spoken consolation from a /ghost reply, in three parts and a chant:
 * the empathy that names the pain, the verse in Lord Krishna's name with its
 * plain meaning, the conclusion tying it to the pain, then the chant. Older
 * replies without a conclusion use the application instead; a reply with
 * only `healing_message` is spoken as it is. Every result ends with the
 * chant. Null when the body has nothing usable.
 */
export function counselLines(body) {
  if (!body || typeof body !== 'object') return null;
  const str = (v) => (typeof v === 'string' ? v.trim() : '');
  const [empathy, verseText, meaning] = [body.empathy, body.verse_text, body.meaning].map(str);
  const conclusion = str(body.conclusion) || str(body.application);
  const chant = str(body.chant) || CHANT;
  if (empathy && verseText && meaning && conclusion && verseSource(body)) {
    const intro = str(body.krishna_intro) || KRISHNA_INTRO;
    return [
      empathy,
      `In the Bhagavad Gita, chapter ${body.chapter}, verse ${body.verse}, ${intro} ${verseText}`,
      `In plain words: ${meaning}`,
      conclusion,
      chant,
    ];
  }
  const message = str(body.healing_message);
  if (!message) return null;
  return message.endsWith(chant) ? [message] : [message, chant];
}

/** The fetch to use: options.fetchFn when given (null means no network), else the browser's fetch. */
function fetcher(options) {
  if ('fetchFn' in options) return options.fetchFn;
  return typeof fetch === 'function' ? fetch.bind(globalThis) : null;
}

/** Races a promise against a timeout; the timeout resolves to null and aborts the request. */
async function withTimeout(start, timeoutMs) {
  const controller = typeof AbortController === 'function' ? new AbortController() : null;
  let timer = null;
  const timeout = new Promise((resolve) => {
    timer = setTimeout(() => { controller?.abort(); resolve(null); }, timeoutMs);
  });
  try {
    return await Promise.race([start(controller?.signal).catch(() => null), timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/** The offline oracle reply for `text`, in the same shape as a server reply. */
function mockCounsel(text) {
  const reply = pickMockReply(text);
  return { text: reply, lines: [reply, CHANT], mock: true, source: '', safety: false };
}

/** A usable consolation from a /ghost or /ghost/voice reply body, or null. */
function counselFromBody(body) {
  const lines = counselLines(body);
  if (!lines) return null;
  return { text: lines.join(' '), lines, mock: false, source: verseSource(body), safety: body.safety === true };
}

/**
 * Sends the counselling text to the Ghost Brain through COUNSEL_URL, without a
 * token. Never rejects: any failure, non-2xx status, bad body or timeout gives
 * an oracle mock reply.
 */
export async function requestCounsel(text, options = {}) {
  const fetchFn = fetcher(options);
  const timeoutMs = options.timeoutMs ?? COUNSEL_TIMEOUT_MS;
  const mock = () => mockCounsel(text);
  if (!fetchFn) return mock();
  const result = await withTimeout(async (signal) => {
    const response = await fetchFn(COUNSEL_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
      body: JSON.stringify({ query: text }),
      signal,
    });
    if (!response || !response.ok) return null;
    return counselFromBody(await response.json());
  }, timeoutMs);
  return result ?? mock();
}

/**
 * Sends a transcript the browser recognised from the user's speech to the
 * voice route as UTF-8 text, without a token. The route returns the same
 * tailored consolation as /ghost, plus the transcript it received. Never
 * rejects: any failure or timeout gives an oracle mock reply.
 */
export async function counselFromSpeech(transcript, options = {}) {
  const fetchFn = fetcher(options);
  const text = String(transcript ?? '').trim();
  const mock = () => ({ ...mockCounsel(text), transcript: text });
  if (!fetchFn) return mock();
  const result = await withTimeout(async (signal) => {
    const response = await fetchFn(VOICE_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain; charset=utf-8', Accept: 'application/json' },
      body: text, // fetch encodes a string body as UTF-8
      signal,
    });
    if (!response || !response.ok) return null;
    const body = await response.json();
    const counsel = counselFromBody(body);
    if (!counsel) return null;
    return { ...counsel, transcript: typeof body.transcript === 'string' && body.transcript.trim() ? body.transcript.trim() : text };
  }, options.timeoutMs ?? VOICE_TIMEOUT_MS);
  return result ?? mock();
}

/** The browser's speech recognition constructor, or null when it has none. */
export function speechRecognitionCtor(win = globalThis) {
  return (win && (win.SpeechRecognition || win.webkitSpeechRecognition)) || null;
}

// ---------- Browser app (index.html only) ----------
const state = {
  currentStep: 'STEP_1',
  selectedAesthetic: '',
  selectedCharacter: '',
  selectedGifts: [],
  selectedMentor: '',
  userName: '',
};
const renderers = [];
let scenes = {};
let transitioning = false;

/** `?pace=fast` shortens silent reading time and pauses, for automated walkthroughs. */
const PACE = (() => {
  try { return new URLSearchParams(globalThis.location?.search ?? '').get('pace') === 'fast' ? 0.08 : 1; } catch { return 1; }
})();
const paced = (ms) => Math.round(ms * PACE);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The only writer of App_State. */
function setState(patch) {
  Object.assign(state, patch);
  for (const render of renderers) render(state);
}

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
const section = (step) => $(`.scene[data-step="${step}"]`);
const reducedMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
const motionMs = (ms) => (reducedMotion() ? Math.min(ms, 200) : ms);

function goTo(step) {
  if (transitioning) {
    console.warn(`Transition to ${step} ignored: another transition is running.`);
    return false;
  }
  const target = stepAfterRequest(state.currentStep, step);
  if (target === state.currentStep) {
    console.warn(`Rejected transition ${state.currentStep} -> ${step}.`);
    return false;
  }
  transition(state.currentStep, target);
  return true;
}

/** Runs `done` once the element's fade ends, or after a timeout if no event arrives. */
function afterFade(el, done) {
  let finished = false;
  const finish = () => {
    if (finished) return;
    finished = true;
    el.removeEventListener('transitionend', onEnd);
    clearTimeout(timer);
    done();
  };
  const onEnd = (event) => { if (event.target === el && event.propertyName === 'opacity') finish(); };
  el.addEventListener('transitionend', onEnd);
  const timer = setTimeout(finish, (reducedMotion() ? REDUCED_FADE_MS : FADE_MS) * 1.5);
}

/** Resolves when `el` finishes a transition of `prop`, or after `maxMs`. */
function transitionDone(el, prop, maxMs) {
  return new Promise((resolve) => {
    const finish = () => { el.removeEventListener('transitionend', onEnd); clearTimeout(timer); resolve(); };
    const onEnd = (event) => { if (event.target === el && (!prop || event.propertyName === prop)) finish(); };
    el.addEventListener('transitionend', onEnd);
    const timer = setTimeout(finish, reducedMotion() ? 50 : maxMs);
  });
}

function transition(from, to) {
  transitioning = true;
  const fromEl = section(from);
  const toEl = section(to);
  fromEl.classList.remove('is-visible');
  afterFade(fromEl, () => {
    scenes[from].exit();
    fromEl.hidden = true;
    setState({ currentStep: to });
    Atmosphere.set(SCENE_MOODS[to]);
    toEl.hidden = false;
    void toEl.offsetWidth; // start the fade-in from opacity 0
    Player.place(toEl);
    $$('.optional-image', toEl).forEach(loadOptionalImage); // every scene's pictures, whatever kind of scene it is
    scenes[to].enter();
    toEl.classList.add('is-visible');
    window.scrollTo(0, 0);
    $('.scene-title, .complete-title, [tabindex="-1"]', toEl)?.focus({ preventScroll: true });
    transitioning = false;
  });
}

/** setTimeout calls a scene can cancel all at once when it exits. */
function timers() {
  const ids = new Set();
  return {
    after(ms, fn) {
      const id = setTimeout(() => { ids.delete(id); fn(); }, ms);
      ids.add(id);
      return id;
    },
    clear() { ids.forEach(clearTimeout); ids.clear(); },
  };
}

function clearCues(el) {
  [...el.classList].filter((c) => c.startsWith('cue-')).forEach((c) => el.classList.remove(c));
}

/** Radio-group keyboard behaviour: arrows move and select, one tab stop. */
function radioGroup(group, onSelect) {
  const radios = $$('[role="radio"]', group);
  radios.forEach((radio, i) => { radio.tabIndex = i === 0 ? 0 : -1; });
  const choose = (radio) => {
    radios.forEach((r) => { r.tabIndex = r === radio ? 0 : -1; });
    onSelect(radio);
  };
  group.addEventListener('click', (event) => {
    const radio = event.target.closest('[role="radio"]');
    if (radio && group.contains(radio)) choose(radio);
  });
  group.addEventListener('keydown', (event) => {
    const i = radios.indexOf(document.activeElement);
    if (i < 0) return;
    const keys = { ArrowRight: i + 1, ArrowDown: i + 1, ArrowLeft: i - 1, ArrowUp: i - 1, Home: 0, End: radios.length - 1 };
    if (!(event.key in keys)) return;
    event.preventDefault();
    const next = radios[(keys[event.key] + radios.length) % radios.length];
    next.focus();
    choose(next);
  });
}

/** Shows a real image when the file exists; otherwise the CSS art stays. */
function loadOptionalImage(el) {
  const url = el.dataset.img;
  if (!url || el.dataset.imgState) return;
  el.dataset.imgState = 'loading';
  const img = new Image();
  img.onload = () => {
    if (el.dataset.img !== url) return;
    el.style.backgroundImage = `url("${url}")`;
    // The picture's own shape, so a standing figure gets a tall box instead of a square.
    if (img.naturalWidth && img.naturalHeight) el.style.setProperty('--art-ratio', `${img.naturalWidth} / ${img.naturalHeight}`);
    el.classList.add('has-image');
    el.dataset.imgState = 'loaded';
  };
  img.onerror = () => { if (el.dataset.img === url) el.dataset.imgState = 'missing'; };
  img.src = url;
}

// ---------- Art: local pictures laid over the CSS drawings ----------
// An element with data-art="key" (or several keys, one per pose) gets one
// feathered picture frame per key that loads. Speaking characters also get a
// mouth layer placed on the painted mouth, driven by the same visemes as the
// CSS mouths. Until a picture loads, or if it is missing, the drawing stays.
const Art = {
  mount(el) {
    if (el.dataset.artState) return;
    const keys = String(el.dataset.art).split(/\s+/).filter((k) => has(ART, k));
    if (!keys.length) return;
    el.dataset.artState = 'loading';
    const speaking = Boolean(el.closest('[data-actor]'));
    keys.forEach((key, i) => {
      const spec = ART[key];
      const img = new Image();
      img.onload = () => {
        const frame = document.createElement('span');
        // 'auto': a picture with a transparent background is used as it is; one with its own background is feathered.
        const feather = spec.feather === 'auto' ? (Art.hasTransparentCorners(img) ? 'none' : 'strong') : spec.feather;
        frame.className = `art-frame feather-${feather}`;
        frame.dataset.artKey = key;
        frame.setAttribute('aria-hidden', 'true');
        img.className = 'art-img';
        img.alt = '';
        img.draggable = false;
        frame.append(img);
        if (spec.mouth && speaking) {
          const mouth = document.createElement('i');
          mouth.className = spec.mouth.glow ? 'art-mouth mouth is-glow' : 'art-mouth mouth';
          mouth.style.left = `${spec.mouth.x * 100}%`;
          mouth.style.top = `${spec.mouth.y * 100}%`;
          mouth.style.width = `${spec.mouth.w * 100}%`;
          frame.append(mouth);
        }
        el.prepend(frame);
        if (i === 0) el.style.setProperty('--art-ratio', img.naturalWidth && img.naturalHeight ? `${img.naturalWidth} / ${img.naturalHeight}` : `${spec.w} / ${spec.h}`);
        if (!el.dataset.pose) el.dataset.pose = keys[0];
        el.classList.add('has-art');
        el.dataset.artState = 'loaded';
      };
      img.onerror = () => { if (!el.classList.contains('has-art')) el.dataset.artState = 'missing'; };
      img.src = spec.src;
    });
  },

  mountAll(root = document) { $$('[data-art]', root).forEach((el) => this.mount(el)); },

  /** True when all four corners of the loaded picture are (nearly) see-through; false when opaque or unreadable. */
  hasTransparentCorners(img) {
    try {
      const canvas = document.createElement('canvas');
      canvas.width = 8;
      canvas.height = 8;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      ctx.drawImage(img, 0, 0, 8, 8);
      return [[0, 0], [7, 0], [0, 7], [7, 7]].every(([x, y]) => ctx.getImageData(x, y, 1, 1).data[3] < 24);
    } catch {
      return false;
    }
  },

  /** Shows the `key` pose of a multi-pose element, if that picture loaded; otherwise keeps the current one. */
  pose(el, key) {
    if (el && $(`.art-frame[data-art-key="${CSS.escape(key)}"]`, el)) el.dataset.pose = key;
  },
};

// The theme's own road and castle pictures, swapped in when the theme changes.
const ThemePhotos = {
  theme: null,
  apply(themeName) {
    if (themeName === this.theme) return;
    this.theme = themeName;
    $$('[data-theme-photo]').forEach((el) => {
      el.classList.remove('has-image');
      el.style.backgroundImage = '';
      delete el.dataset.imgState;
      el.dataset.img = themeBackdrop(themeName, el.dataset.themePhoto);
      loadOptionalImage(el);
    });
  },
};

// ---------- Clips: muted looping videos that fall back to the CSS scene ----------
const Clips = {
  /** Starts loading `video`; it is shown only while it actually plays, so a missing file changes nothing. */
  prepare(video) {
    if (!video || video.dataset.clip) return;
    video.dataset.clip = 'loading';
    video.muted = true;
    const missing = () => { video.dataset.clip = 'missing'; video.classList.remove('is-playing'); };
    video.addEventListener('error', missing);
    $$('source', video).forEach((s) => s.addEventListener('error', missing));
    video.addEventListener('playing', () => { video.dataset.clip = 'ready'; video.classList.add('is-playing'); });
    video.addEventListener('pause', () => video.classList.remove('is-playing'));
    video.load();
  },
  play(video) {
    if (!video || video.dataset.clip === 'missing' || reducedMotion()) return;
    video.muted = true;
    try { video.play()?.catch?.(() => {}); } catch { /* autoplay refused: the CSS scene stays */ }
  },
  stop(video) {
    if (!video) return;
    try { video.pause(); } catch { /* ignore */ }
    video.classList.remove('is-playing');
  },
};

function readPref(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}
function writePref(key, value) {
  try { localStorage.setItem(key, value); } catch { /* storage blocked: keep it in memory */ }
}

// ---------- Sound: one preference for music, voices and effects ----------
const Sound = {
  pref: true,
  unlocked: false,
  musicAvailable: true,
  toggle: null,
  onFirstGesture: null,

  get on() { return this.pref && this.unlocked; },

  init() {
    this.toggle = $('#audio-toggle');
    this.pref = readPref(SOUND_KEY) !== 'off';
    this.musicAvailable = Boolean(window.AudioContext || window.webkitAudioContext);
    this.toggle.addEventListener('click', () => this.onToggle());
    this.armFirstGesture();
    this.render();
  },

  // Browsers block audio until a user gesture, so sound starts on the first
  // click or key press anywhere. The same gesture unlocks speech and WebAudio.
  armFirstGesture() {
    if (this.onFirstGesture) return;
    this.onFirstGesture = (event) => {
      SpeechManager.unlock();
      if (this.toggle.contains(event.target)) return;
      this.disarmFirstGesture();
      if (this.pref) this.unlock();
    };
    document.addEventListener('click', this.onFirstGesture, true);
    document.addEventListener('keydown', this.onFirstGesture, true);
  },

  disarmFirstGesture() {
    if (!this.onFirstGesture) return;
    document.removeEventListener('click', this.onFirstGesture, true);
    document.removeEventListener('keydown', this.onFirstGesture, true);
    this.onFirstGesture = null;
  },

  unlock() {
    this.disarmFirstGesture();
    SpeechManager.unlock();
    const ctx = SpeechManager.audioContext();
    this.unlocked = true;
    Music.start();
    this.render();
    // Without a real gesture the AudioContext stays suspended: then sound is
    // still off, and the next gesture tries again.
    setTimeout(() => {
      if (ctx && ctx.state !== 'running') {
        this.unlocked = false;
        Music.stop();
        this.armFirstGesture();
        this.render();
      }
    }, 400);
  },

  onToggle() {
    if (this.on) {
      this.pref = false;
      writePref(SOUND_KEY, 'off');
      Music.stop();
      Whisper.stop();
      SpeechManager.stop();
      this.render();
    } else {
      this.pref = true;
      writePref(SOUND_KEY, 'on');
      this.unlock();
    }
  },

  /** Music drops while a character speaks or laughs. */
  duck(on) { Music.duck(on); },

  render() {
    const on = this.on;
    this.toggle.setAttribute('aria-pressed', String(on));
    $('.audio-label', this.toggle).textContent = on ? 'Sound on' : 'Sound off';
    $('.audio-note', this.toggle).hidden = this.musicAvailable;
    const music = this.musicAvailable ? '' : ' Music is unavailable, voices still work.';
    this.toggle.setAttribute(
      'aria-label',
      on ? `Sound on.${music} Activate to turn sound off.` : `Sound off.${music} Activate to turn music and voices on.`,
    );
    Captions.render();
  },
};

/** A looping buffer of white noise, shared by the wind, the whisper and the breath. */
function noiseBuffer(ctx) {
  if (ctx.__noise) return ctx.__noise;
  const buffer = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
  const data = buffer.getChannelData(0);
  for (let i = 0; i < data.length; i++) data[i] = Math.random() * 2 - 1;
  ctx.__noise = buffer;
  return buffer;
}

function noiseSource(ctx) {
  const src = ctx.createBufferSource();
  src.buffer = noiseBuffer(ctx);
  src.loop = true;
  return src;
}

function lfo(ctx, freq, depth, target) {
  const osc = ctx.createOscillator();
  osc.frequency.value = freq;
  const gain = ctx.createGain();
  gain.gain.value = depth;
  osc.connect(gain).connect(target);
  osc.start();
  return osc;
}

// The built-in score, used when the MP3s are not there.
const Score = {
  /** Dark drone, moving wind and a dissonant music box that chimes now and then. */
  horror(ctx, out) {
    const nodes = [];
    const drone = ctx.createBiquadFilter();
    drone.type = 'lowpass';
    drone.frequency.value = 220;
    drone.Q.value = 6;
    const droneGain = ctx.createGain();
    droneGain.gain.value = 0.22;
    drone.connect(droneGain).connect(out);
    for (const f of [55, 58.3, 82.4]) { // A, a sour B-flat above it, and a fifth: unsettled
      const osc = ctx.createOscillator();
      osc.type = 'sawtooth';
      osc.frequency.value = f;
      osc.connect(drone);
      osc.start();
      nodes.push(osc);
    }
    nodes.push(lfo(ctx, 0.07, 90, drone.frequency));
    const sub = ctx.createOscillator();
    sub.frequency.value = 41.2;
    const subGain = ctx.createGain();
    subGain.gain.value = 0.18;
    sub.connect(subGain).connect(out);
    sub.start();
    nodes.push(sub);

    const wind = noiseSource(ctx);
    const windFilter = ctx.createBiquadFilter();
    windFilter.type = 'bandpass';
    windFilter.frequency.value = 620;
    windFilter.Q.value = 0.8;
    const windGain = ctx.createGain();
    windGain.gain.value = 0.1;
    wind.connect(windFilter).connect(windGain).connect(out);
    wind.start();
    nodes.push(wind, lfo(ctx, 0.11, 420, windFilter.frequency), lfo(ctx, 0.05, 0.06, windGain.gain));

    const echo = ctx.createDelay(1);
    echo.delayTime.value = 0.38;
    const feedback = ctx.createGain();
    feedback.gain.value = 0.42;
    echo.connect(feedback).connect(echo);
    echo.connect(out);
    const notes = [739.99, 783.99, 987.77, 1046.5, 1479.98, 1567.98]; // F#5 G5 B5 C6 F#6 G6: minor seconds
    let timer = null;
    const chime = () => {
      if (Music.mood === 'horror') {
        const t = ctx.currentTime + 0.02;
        const f = notes[Math.floor(Math.random() * notes.length)];
        for (const detune of [0, 9]) {
          const osc = ctx.createOscillator();
          osc.frequency.value = f;
          osc.detune.value = detune;
          const env = ctx.createGain();
          env.gain.setValueAtTime(0.0001, t);
          env.gain.exponentialRampToValueAtTime(0.07, t + 0.006);
          env.gain.exponentialRampToValueAtTime(0.0001, t + 1.9);
          osc.connect(env);
          env.connect(out);
          env.connect(echo);
          osc.start(t);
          osc.stop(t + 2);
        }
      }
      timer = setTimeout(chime, 2200 + Math.random() * 3200);
    };
    timer = setTimeout(chime, 1500);
    return { stop() { clearTimeout(timer); nodes.forEach((n) => { try { n.stop(); } catch { /* already stopped */ } }); } };
  },

  /** A slow, warm pad moving through gentle major-seventh chords. */
  warm(ctx, out) {
    const chords = [[261.63, 329.63, 392.0, 493.88], [220.0, 261.63, 329.63, 392.0], [174.61, 220.0, 261.63, 329.63], [196.0, 246.94, 293.66, 369.99]];
    const filter = ctx.createBiquadFilter();
    filter.type = 'lowpass';
    filter.frequency.value = 1300;
    filter.connect(out);
    let i = 0;
    let timer = null;
    const play = () => {
      if (Music.mood === 'warm') {
        const t = ctx.currentTime + 0.05;
        for (const f of chords[i % chords.length]) {
          for (const detune of [-5, 5]) {
            const osc = ctx.createOscillator();
            osc.type = 'triangle';
            osc.frequency.value = f;
            osc.detune.value = detune;
            const env = ctx.createGain();
            env.gain.setValueAtTime(0.0001, t);
            env.gain.linearRampToValueAtTime(0.035, t + 2.2);
            env.gain.linearRampToValueAtTime(0.03, t + 5);
            env.gain.linearRampToValueAtTime(0.0001, t + 7.5);
            osc.connect(env).connect(filter);
            osc.start(t);
            osc.stop(t + 7.6);
          }
        }
        i += 1;
      }
      timer = setTimeout(play, 6000);
    };
    play();
    return { stop() { clearTimeout(timer); } };
  },
};

// ---------- Dread: the horror-game layer over the horror music ----------
// A slow heartbeat, a random dissonant stinger every 18 to 35 s, and creaks
// from somewhere in the house. It plays into the horror track's gain, so it
// fades with the mood whether the MP3 or the built-in score is playing.
export const HEARTBEAT_BPM = 62;
export const STINGER_GAP_MS = Object.freeze([18000, 35000]);
export const CREAK_GAP_MS = Object.freeze([9000, 20000]);
const between = ([lo, hi]) => lo + Math.random() * (hi - lo);

const Dread = {
  start(ctx, out) {
    const live = () => Sound.on && Music.mood === 'horror';
    const panned = (pan) => {
      if (typeof ctx.createStereoPanner !== 'function') return out;
      const panner = ctx.createStereoPanner();
      panner.pan.value = pan;
      panner.connect(out);
      return panner;
    };
    const thump = (t, freq, level) => {
      const osc = ctx.createOscillator();
      osc.frequency.setValueAtTime(freq, t);
      osc.frequency.exponentialRampToValueAtTime(freq * 0.55, t + 0.16);
      const env = ctx.createGain();
      env.gain.setValueAtTime(0.0001, t);
      env.gain.exponentialRampToValueAtTime(level, t + 0.012);
      env.gain.exponentialRampToValueAtTime(0.0001, t + 0.22);
      osc.connect(env).connect(out);
      osc.start(t);
      osc.stop(t + 0.25);
    };
    const heartbeat = () => {
      if (live()) {
        const t = ctx.currentTime + 0.02;
        thump(t, 58, 0.5);
        thump(t + 0.13, 50, 0.36);
      }
    };
    const stinger = () => {
      if (live()) {
        const t = ctx.currentTime + 0.02;
        const out2 = panned(Math.random() * 1.2 - 0.6);
        for (const f of [1244.5, 1318.5, 1396.9, 92.5]) { // D#6 E6 F6 clustered, over a low F#2 boom
          const osc = ctx.createOscillator();
          osc.type = f < 200 ? 'sine' : 'sawtooth';
          osc.frequency.setValueAtTime(f, t);
          osc.frequency.linearRampToValueAtTime(f * (f < 200 ? 0.7 : 1.03), t + 2.6);
          const env = ctx.createGain();
          env.gain.setValueAtTime(0.0001, t);
          env.gain.exponentialRampToValueAtTime(f < 200 ? 0.45 : 0.05, t + 0.35);
          env.gain.exponentialRampToValueAtTime(0.0001, t + 2.8);
          osc.connect(env).connect(out2);
          osc.start(t);
          osc.stop(t + 2.9);
        }
      }
      timers.stinger = setTimeout(stinger, between(STINGER_GAP_MS));
    };
    const creak = () => {
      if (live()) {
        const t = ctx.currentTime + 0.02;
        const dur = 0.8 + Math.random() * 1.2;
        const osc = ctx.createOscillator();
        osc.type = 'sawtooth';
        const base = 70 + Math.random() * 40;
        osc.frequency.setValueAtTime(base, t);
        osc.frequency.linearRampToValueAtTime(base * 1.7, t + dur * 0.6);
        osc.frequency.linearRampToValueAtTime(base * 1.3, t + dur);
        const band = ctx.createBiquadFilter();
        band.type = 'bandpass';
        band.frequency.value = 700 + Math.random() * 500;
        band.Q.value = 9;
        const env = ctx.createGain();
        env.gain.setValueAtTime(0.0001, t);
        env.gain.linearRampToValueAtTime(0.16, t + 0.08);
        env.gain.setValueAtTime(0.16, t + dur - 0.15);
        env.gain.linearRampToValueAtTime(0.0001, t + dur);
        const rattle = lfo(ctx, 17 + Math.random() * 9, 0.1, env.gain); // the wood catching and slipping
        osc.connect(band).connect(env).connect(panned(Math.random() * 1.6 - 0.8));
        osc.start(t);
        osc.stop(t + dur + 0.05);
        rattle.stop(t + dur + 0.05);
      }
      timers.creak = setTimeout(creak, between(CREAK_GAP_MS));
    };
    const timers = {
      heart: setInterval(heartbeat, 60000 / HEARTBEAT_BPM),
      stinger: setTimeout(stinger, between(STINGER_GAP_MS)),
      creak: setTimeout(creak, between(CREAK_GAP_MS)),
    };
    return {
      stop() {
        clearInterval(timers.heart);
        clearTimeout(timers.stinger);
        clearTimeout(timers.creak);
      },
    };
  },
};

/** A generated stone-hall impulse: stereo noise fading out over `seconds`. */
function hallImpulse(ctx, seconds = 3.2, decay = 2.8) {
  const length = Math.max(1, Math.floor(ctx.sampleRate * seconds));
  const buffer = ctx.createBuffer(2, length, ctx.sampleRate);
  for (let ch = 0; ch < 2; ch += 1) {
    const data = buffer.getChannelData(ch);
    for (let i = 0; i < length; i += 1) data[i] = (Math.random() * 2 - 1) * (1 - i / length) ** decay;
  }
  return buffer;
}

// ---------- Music: horror underscore and warm music, crossfaded by mood ----------
const MUSIC_FADE_S = 2.5;
/** How much of the music (and the whisper) is sent through the hall reverb. */
export const REVERB_WET = 0.35;
const Music = {
  ctx: null,
  master: null,
  mood: 'horror',
  tracks: {},
  started: false,
  ducked: false,

  start() {
    const ctx = SpeechManager.audioContext();
    if (!ctx) return;
    if (!this.started) {
      this.ctx = ctx;
      this.master = ctx.createGain();
      this.master.gain.value = 0;
      this.master.connect(ctx.destination);
      this.reverb = this.createReverb(ctx);
      if (this.reverb) this.master.connect(this.reverb);
      for (const [mood, id] of [['horror', '#bg-horror-music'], ['warm', '#bg-warm-music']]) {
        const gain = ctx.createGain();
        gain.gain.value = mood === this.mood ? 1 : 0;
        gain.connect(this.master);
        this.tracks[mood] = { gain, el: $(id), source: null, score: null };
      }
      this.dread = Dread.start(ctx, this.tracks.horror.gain);
      this.started = true;
    }
    for (const [mood, track] of Object.entries(this.tracks)) this.playTrack(mood, track);
    this.setLevel();
  },

  /** The hall reverb's input (convolver, then REVERB_WET, then the speakers), or null if unsupported. */
  createReverb(ctx) {
    if (typeof ctx.createConvolver !== 'function') return null;
    try {
      const convolver = ctx.createConvolver();
      convolver.buffer = hallImpulse(ctx);
      const wet = ctx.createGain();
      wet.gain.value = REVERB_WET;
      convolver.connect(wet).connect(ctx.destination);
      return convolver;
    } catch {
      return null;
    }
  },

  /** Plays the MP3 through the mood's gain; if it is missing, starts the built-in score instead. */
  playTrack(mood, track) {
    const fallback = () => {
      if (!track.score) track.score = Score[mood](this.ctx, track.gain);
    };
    if (track.score || !track.el) { fallback(); return; }
    try {
      if (!track.source) {
        track.source = this.ctx.createMediaElementSource(track.el);
        track.source.connect(track.gain);
        track.el.addEventListener('error', fallback, { once: true });
      }
      const attempt = track.el.play();
      attempt?.catch?.(fallback);
    } catch {
      fallback();
    }
  },

  /** Crossfades to 'horror' or 'warm' over MUSIC_FADE_S seconds. */
  setMood(mood) {
    this.mood = mood;
    if (!this.started) return;
    const t = this.ctx.currentTime;
    for (const [name, track] of Object.entries(this.tracks)) {
      track.gain.gain.cancelScheduledValues(t);
      track.gain.gain.setValueAtTime(track.gain.gain.value, t);
      track.gain.gain.linearRampToValueAtTime(name === mood ? 1 : 0, t + MUSIC_FADE_S);
    }
  },

  duck(on) {
    this.ducked = on;
    this.setLevel(0.25);
  },

  setLevel(seconds = 1.2) {
    if (!this.started) return;
    const level = Sound.on ? (this.ducked ? DUCKED_VOLUME : MUSIC_VOLUME) : 0;
    const t = this.ctx.currentTime;
    this.master.gain.cancelScheduledValues(t);
    this.master.gain.setValueAtTime(this.master.gain.value, t);
    this.master.gain.linearRampToValueAtTime(level, t + seconds);
  },

  stop() {
    if (!this.started) return;
    this.ducked = false;
    const t = this.ctx.currentTime;
    this.master.gain.cancelScheduledValues(t);
    this.master.gain.setValueAtTime(this.master.gain.value, t);
    this.master.gain.linearRampToValueAtTime(0, t + 0.4);
    Object.values(this.tracks).forEach((track) => track.el?.pause());
  },
};

// ---------- Whisper: a breathy resonance layered under horror speech ----------
// speechSynthesis cannot be routed through Web Audio, so the whisper is a
// separate band of filtered breath noise that swells while a horror line is
// spoken, trembling faster for the child spirits.
const Whisper = {
  gain: null,
  tremble: null,

  start(profile) {
    if (!Sound.on) return;
    const ctx = SpeechManager.audioContext();
    if (!ctx) return;
    if (!this.gain) {
      const breath = noiseSource(ctx);
      const band = ctx.createBiquadFilter();
      band.type = 'bandpass';
      band.frequency.value = 3200;
      band.Q.value = 0.9;
      const air = ctx.createBiquadFilter();
      air.type = 'highpass';
      air.frequency.value = 900;
      this.gain = ctx.createGain();
      this.gain.gain.value = 0;
      breath.connect(air).connect(band).connect(this.gain).connect(ctx.destination);
      if (Music.reverb) this.gain.connect(Music.reverb); // the breath echoes in the same hall
      breath.start();
      this.trembleOsc = ctx.createOscillator();
      this.tremble = ctx.createGain();
      this.tremble.gain.value = 0;
      this.trembleOsc.connect(this.tremble).connect(this.gain.gain);
      this.trembleOsc.start();
    }
    const t = ctx.currentTime;
    const child = profile?.voice === 'child';
    this.trembleOsc.frequency.setValueAtTime(child ? 7 : 3.5, t);
    this.tremble.gain.setTargetAtTime(child ? 0.012 : 0.006, t, 0.05);
    this.gain.gain.setTargetAtTime(child ? 0.03 : 0.024, t, 0.08);
  },

  stop() {
    if (!this.gain) return;
    const t = SpeechManager.ctx.currentTime;
    this.gain.gain.setTargetAtTime(0, t, 0.12);
    this.tremble.gain.setTargetAtTime(0, t, 0.12);
  },
};

// ---------- Atmosphere: horror until the table, warm in the gift room, at the table and at home ----------
const SCENE_MOODS = Object.freeze({
  STEP_1: 'horror', STEP_2: 'horror', STEP_3: 'horror', STEP_4: 'horror', STEP_5: 'horror',
  STEP_6: 'horror', STEP_7: 'horror', FINALE: 'horror', COMPLETE: 'warm',
});
const Atmosphere = {
  mood: 'horror',
  set(mood) {
    this.mood = mood;
    document.body.dataset.mood = mood;
    Music.setMood(mood);
  },
  get horror() { return this.mood === 'horror'; },
};

// ---------- Captions: hidden by default, always given to screen readers ----------
const Captions = {
  el: null,
  speakerEl: null,
  textEl: null,
  sr: null,
  toggle: null,
  pref: false,
  current: false,

  /** Shown when the user asks for captions, or when the story cannot be heard. */
  get visible() { return this.pref || !Sound.on; },

  init() {
    this.el = $('#captions');
    this.speakerEl = $('.caption-speaker', this.el);
    this.textEl = $('.caption-text', this.el);
    this.sr = $('#sr-live');
    this.toggle = $('#cc-toggle');
    this.pref = readPref(CAPTIONS_KEY) === 'on';
    this.toggle.addEventListener('click', () => {
      this.pref = !this.pref;
      writePref(CAPTIONS_KEY, this.pref ? 'on' : 'off');
      this.render();
    });
    this.render();
  },

  show(label, text) {
    this.sr.textContent = label ? `${label}: ${text}` : text;
    this.speakerEl.textContent = label;
    this.textEl.textContent = text;
    this.current = true;
    this.render();
  },

  clear() {
    this.current = false;
    this.render();
  },

  render() {
    if (!this.el) return;
    this.el.hidden = !(this.visible && this.current);
    this.toggle.setAttribute('aria-pressed', String(this.pref));
    this.toggle.setAttribute('aria-label', this.pref ? 'Captions on. Activate to hide captions.' : 'Captions off. Activate to show captions.');
  },
};

// ---------- SpeechManager: a reliable wrapper around window.speechSynthesis ----------
// Chrome drops speech when an utterance runs too long, when speak() follows
// cancel() too closely, or when no gesture unlocked it. So: unlock on the first
// click, speak one sentence per utterance, wait 50 ms after any cancel, and
// resume the engine if the browser pauses it between scenes.
const SpeechManager = {
  synth: null,
  voice: null,
  ctx: null,
  token: 0,
  lastCancel: 0,
  unlocked: false,
  keepAlive: null,

  get available() { return Boolean(this.synth) && typeof SpeechSynthesisUtterance === 'function'; },

  init() {
    try { this.synth = window.speechSynthesis || null; } catch { this.synth = null; }
    if (!this.synth) return;
    this.pickVoice();
    try { this.synth.addEventListener('voiceschanged', () => this.pickVoice()); } catch { /* older engines */ }
  },

  /** Sorts the system voices into child, female and male, so characters sound distinct. */
  pickVoice() {
    try {
      this.voices = pickVoices(this.synth.getVoices());
      this.voice = this.voices.any;
    } catch {
      this.voices = null;
      this.voice = null;
    }
  },

  voiceFor(profile) {
    return (this.voices && (this.voices[profile.voice] || this.voices.any)) || this.voice || null;
  },

  /** Called from the first user gesture: primes speech and the AudioContext. */
  unlock() {
    if (this.unlocked) return;
    this.unlocked = true;
    if (this.available) {
      try {
        const primer = new SpeechSynthesisUtterance(' ');
        primer.volume = 0;
        this.synth.speak(primer);
      } catch { /* ignore */ }
      this.keepAlive = setInterval(() => {
        try { if (this.synth.paused) this.synth.resume(); } catch { /* ignore */ }
      }, 4000);
    }
    this.audioContext();
  },

  /** The shared AudioContext (created and resumed on demand), or null. */
  audioContext() {
    try {
      const Ctx = window.AudioContext || window.webkitAudioContext;
      if (!Ctx) return null;
      this.ctx = this.ctx || new Ctx();
      if (this.ctx.state === 'suspended') this.ctx.resume().catch(() => {});
      return this.ctx;
    } catch {
      return null;
    }
  },

  /** Stops whatever is speaking. The engine itself stays alive for the next scene. */
  stop() {
    this.token += 1;
    this.lastCancel = performance.now();
    try { this.synth?.cancel(); } catch { /* ignore */ }
    Sound.duck(false);
  },

  /**
   * Speaks `text` as a queue of sentence chunks. Resolves to 'done',
   * 'cancelled' or 'failed'. Hooks: onChunkStart(chunk), onWord(word), onChunkEnd().
   */
  async speak(text, profile, hooks = {}, { eerie = false } = {}) {
    if (!this.available || !profile) return 'failed';
    const my = ++this.token;
    try {
      if (this.synth.speaking || this.synth.pending) {
        this.synth.cancel();
        this.lastCancel = performance.now();
      }
      if (this.synth.paused) this.synth.resume();
    } catch { /* ignore */ }
    const since = performance.now() - this.lastCancel;
    if (since < 50) await sleep(50 - since);
    // Horror lines break at every comma and ellipsis, with an eerie pause after each phrase.
    const chunks = eerie ? eerieChunks(text) : speechChunks(text).map((t) => ({ text: t, pause: 0 }));
    for (const chunk of chunks) {
      if (my !== this.token) return 'cancelled';
      const result = await this.speakChunk(chunk.text, profile, hooks, my);
      if (result !== 'done') return result;
      if (chunk.pause) await sleep(chunk.pause);
    }
    return my === this.token ? 'done' : 'cancelled';
  },

  speakChunk(chunk, profile, hooks, my) {
    return new Promise((resolve) => {
      let settled = false;
      let timer = null;
      const finish = (result) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        hooks.onChunkEnd?.();
        Sound.duck(false);
        resolve(my === this.token ? result : 'cancelled');
      };
      try {
        const utter = new SpeechSynthesisUtterance(chunk);
        utter.pitch = profile.pitch;
        utter.rate = profile.rate;
        utter.volume = profile.volume;
        const voice = this.voiceFor(profile);
        if (voice) {
          utter.voice = voice;
          utter.lang = voice.lang;
        }
        utter.onstart = () => { Sound.duck(true); hooks.onChunkStart?.(chunk); };
        utter.onboundary = (event) => {
          if (event.name && event.name !== 'word') return;
          const word = chunk.slice(event.charIndex).match(/^[\p{L}\p{N}']+/u);
          if (word) hooks.onWord?.(word[0]);
        };
        utter.onend = () => finish('done');
        utter.onerror = (event) => finish(event && /interrupted|canceled/.test(event.error) ? 'cancelled' : 'failed');
        // Safeguard: a stuck or silent utterance is cut off and the story moves on.
        timer = setTimeout(() => {
          if (settled) return;
          finish('done'); // settle first, so the cancel's own error event changes nothing
          if (my === this.token) {
            try { this.synth.cancel(); } catch { /* ignore */ }
            this.lastCancel = performance.now();
          }
        }, utteranceTimeoutMs(chunk, profile));
        this.synth.speak(utter);
      } catch {
        finish('failed');
      }
    });
  },
};

// ---------- Lips: mouth shapes driven by speech events ----------
// While a character speaks, each word boundary plays that word's mouth shapes
// (closed, half-open, wide, rounded). Voices that send no boundary events get
// the same shapes on a cadence that follows the voice's rate. The mouth
// returns to rest the moment the voice goes silent.
const Lips = {
  actorsFor(sceneEl, speaker) {
    if (!sceneEl || !speaker || speaker === 'narrator') return [];
    if (speaker === 'mentor') {
      const name = state.selectedMentor;
      return name ? $$(`[data-mentor="${CSS.escape(name)}"]`, sceneEl) : [];
    }
    return $$(`[data-actor="${CSS.escape(speaker)}"]`, sceneEl);
  },

  start(actors, profile) {
    const rate = profile && profile.rate > 0 ? profile.rate : 1;
    const wordMs = 1000 / (WORDS_PER_SEC * rate);
    let shapeTimers = [];
    let cadence = null;
    let watchdog = null;
    let heardBoundary = false;
    const set = (v) => actors.forEach((a) => { a.dataset.viseme = v; });
    const clearShapes = () => { shapeTimers.forEach(clearTimeout); shapeTimers = []; };
    const word = (w) => {
      clearShapes();
      const seq = visemeSequence(w);
      const step = Math.max(55, (wordMs * 0.85) / seq.length);
      seq.forEach((v, i) => shapeTimers.push(setTimeout(() => set(v), i * step)));
      shapeTimers.push(setTimeout(() => set('closed'), seq.length * step));
    };
    const stopCadence = () => { clearTimeout(cadence); cadence = null; };
    const runCadence = (text) => {
      stopCadence();
      const words = String(text).split(/\s+/).filter(Boolean);
      let i = 0;
      const tick = () => {
        if (i >= words.length) { set('rest'); return; }
        const w = words[i++];
        word(w);
        cadence = setTimeout(tick, wordMs * (/[,.;:!?\u2014]$/.test(w) ? 1.7 : 1));
      };
      tick();
    };
    actors.forEach((a) => { a.classList.add('is-talking'); a.dataset.viseme = 'rest'; });
    const silence = () => { clearTimeout(watchdog); stopCadence(); clearShapes(); set('rest'); };
    return {
      /** A spoken chunk started: wait briefly for boundary events, else use the cadence. */
      chunkStart(chunk) {
        heardBoundary = false;
        clearTimeout(watchdog);
        watchdog = setTimeout(() => { if (!heardBoundary) runCadence(chunk); }, 320);
      },
      word(w) {
        if (!heardBoundary) { heardBoundary = true; clearTimeout(watchdog); stopCadence(); }
        word(w);
      },
      silence,
      /** Moves the lips without sound for `ms` (sound off or speech unavailable). */
      async mime(text, ms) {
        runCadence(text);
        await sleep(ms);
        silence();
      },
      /**
       * Laughing: with `level` (a 0 to 1 loudness reading), the mouth opens
       * with each burst of the laugh; without it, it alternates wide and half.
       */
      laughing(level = null) {
        stopCadence();
        clearShapes();
        let open = false;
        cadence = setInterval(() => {
          if (level) {
            const v = level();
            set(v > LAUGH_WIDE ? 'wide' : v > LAUGH_HALF ? 'half' : 'closed');
          } else {
            open = !open;
            set(open ? 'wide' : 'half');
          }
        }, level ? 60 : 115);
      },
      stop() {
        clearInterval(cadence);
        silence();
        actors.forEach((a) => a.classList.remove('is-talking'));
      },
    };
  },
};

// ---------- Laughs: an audio file hook per laugher, each with a synthesized fallback ----------
const LAUGH_WIDE = 0.16;
const LAUGH_HALF = 0.06;
const Laugh = {
  /** Per laugher: { el, broken, analyser } */
  hooks: {},

  init() {
    for (const [who, spec] of Object.entries(LAUGHS)) {
      const el = document.getElementById(spec.audio);
      const hook = { el, broken: !el, analyser: null };
      el?.addEventListener('error', () => { hook.broken = true; });
      this.hooks[who] = hook;
    }
  },

  /**
   * Plays `who`'s laugh ('witch' or 'skeleton') while that character in
   * `sceneEl` (if any) laughs, its mouth opening with each burst of sound.
   */
  async play(sceneEl, who = 'witch') {
    const spec = LAUGHS[who] ?? LAUGHS.witch;
    const lips = Lips.start(Lips.actorsFor(sceneEl, spec.actor), VOICE_PROFILES[spec.actor]);
    try {
      if (!Sound.on) { lips.laughing(); await sleep(Math.max(paced(1800), 400)); return; }
      Sound.duck(true);
      if (!(await this.playFile(who, lips))) await this.synthesize(spec, lips);
    } finally {
      lips.stop();
      Sound.duck(false);
    }
  },

  /** A 0 to 1 loudness reading from an AnalyserNode. */
  levelOf(analyser) {
    const data = new Uint8Array(analyser.fftSize);
    return () => {
      analyser.getByteTimeDomainData(data);
      let sum = 0;
      for (const v of data) sum += ((v - 128) / 128) ** 2;
      return Math.sqrt(sum / data.length);
    };
  },

  /** Routes the file through an analyser once, so the mouth can follow it; null if the browser refuses. */
  analyserFor(hook) {
    if (hook.analyser) return hook.analyser;
    const ctx = SpeechManager.audioContext();
    if (!ctx) return null;
    try {
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      ctx.createMediaElementSource(hook.el).connect(analyser).connect(ctx.destination);
      hook.analyser = analyser;
    } catch {
      hook.analyser = null;
    }
    return hook.analyser;
  },

  async playFile(who, lips) {
    const hook = this.hooks[who];
    const el = hook?.el;
    if (!el || hook.broken || el.error || el.networkState === 3) return false;
    const analyser = this.analyserFor(hook);
    try {
      el.currentTime = 0;
      el.volume = 1;
      await el.play();
    } catch {
      return false;
    }
    lips.laughing(analyser ? this.levelOf(analyser) : null);
    await new Promise((resolve) => {
      const done = () => { el.removeEventListener('ended', done); clearTimeout(timer); resolve(); };
      el.addEventListener('ended', done);
      const timer = setTimeout(() => { el.pause(); done(); }, 9000);
    });
    return true;
  },

  /** A laugh built from falling, formant-filtered bursts with an echo, shaped by `spec`. */
  async synthesize(spec, lips) {
    const ctx = SpeechManager.audioContext();
    if (!ctx) { lips.laughing(); await sleep(1800); return; }
    const out = ctx.createGain();
    out.gain.value = 0.35;
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 512;
    out.connect(analyser);
    lips.laughing(this.levelOf(analyser));
    const echo = ctx.createDelay(1);
    echo.delayTime.value = 0.23;
    const feedback = ctx.createGain();
    feedback.gain.value = 0.38;
    echo.connect(feedback).connect(echo);
    echo.connect(out);
    out.connect(ctx.destination);
    const formant = ctx.createBiquadFilter();
    formant.type = 'bandpass';
    formant.frequency.value = spec.formant;
    formant.Q.value = 2.5;
    formant.connect(out);
    formant.connect(echo);
    let t = ctx.currentTime + 0.05;
    const bursts = spec.bursts;
    for (let i = 0; i < bursts; i++) {
      const last = i === bursts - 1;
      const f = spec.base - i * spec.fall + Math.random() * spec.base * 0.06;
      const len = last ? spec.burst * 4.5 : spec.burst + Math.random() * spec.burst * 0.25;
      const osc = ctx.createOscillator();
      osc.type = 'sawtooth';
      osc.frequency.setValueAtTime(f * 1.2, t);
      osc.frequency.exponentialRampToValueAtTime(f * (last ? 0.6 : 0.82), t + len);
      const vib = ctx.createOscillator();
      vib.frequency.value = spec.vibrato;
      const vibDepth = ctx.createGain();
      vibDepth.gain.value = (last ? 0.065 : 0.035) * spec.base;
      vib.connect(vibDepth).connect(osc.frequency);
      const env = ctx.createGain();
      env.gain.setValueAtTime(0.0001, t);
      env.gain.exponentialRampToValueAtTime(0.9, t + 0.018);
      env.gain.exponentialRampToValueAtTime(0.0001, t + len);
      osc.connect(env).connect(formant);
      osc.start(t); vib.start(t);
      osc.stop(t + len + 0.03); vib.stop(t + len + 0.03);
      t += len + 0.055;
    }
    await sleep((t - ctx.currentTime) * 1000 + 900);
    try { out.disconnect(); } catch { /* ignore */ }
  },
};

// ---------- Saying a line ----------
function speakerLabel(speaker) {
  if (speaker === 'mentor') return state.selectedMentor || SPEAKER_NAMES.mentor;
  return SPEAKER_NAMES[speaker] ?? '';
}

/** Speaks one line with lip sync; resolves when it has been heard (or mimed). */
async function sayLine(sceneEl, line, alive) {
  const text = formatLine(line.text, state);
  const profile = profileForLine(line, state);
  Captions.show(speakerLabel(line.speaker), text);
  const lips = Lips.start(Lips.actorsFor(sceneEl, line.speaker), profile);
  // Before the table, every voice is paced like a whisper in the dark.
  const eerie = Atmosphere.horror && line.speaker !== 'mentor';
  try {
    let result = 'failed';
    if (Sound.on && profile) {
      result = await SpeechManager.speak(text, profile, {
        onChunkStart: (chunk) => { lips.chunkStart(chunk); if (eerie) Whisper.start(profile); },
        onWord: (word) => lips.word(word),
        onChunkEnd: () => { lips.silence(); Whisper.stop(); },
      }, { eerie });
    }
    if (result === 'failed' && alive()) await lips.mime(text, Math.max(paced(readingMs(text, profile)), 250));
  } finally {
    lips.stop();
    Whisper.stop();
  }
}

/** Plays lines in order without any dialogue box; each scene owns one script. */
function createScript(sceneEl, { actions = {}, gates = {} } = {}) {
  let token = 0;
  return {
    async play(lines) {
      const my = ++token;
      const alive = () => my === token;
      for (const line of lines) {
        if (!alive()) return false;
        if (line.gate) {
          await gates[line.gate]?.();
          if (!alive()) return false;
        }
        if (line.cue) sceneEl.classList.add(`cue-${line.cue}`);
        const laugher = laugherFor(line);
        if (laugher) {
          await Laugh.play(sceneEl, laugher);
          if (!alive()) return false;
        }
        const acting = line.act && actions[line.act] ? Promise.resolve(actions[line.act]()) : null;
        await sayLine(sceneEl, line, alive);
        if (acting) await acting;
        if (!alive()) return false;
        await sleep(paced(LINE_GAP_MS + (line.hold ?? 0)));
      }
      if (alive()) Captions.clear();
      return alive();
    },
    stop() {
      token += 1;
      SpeechManager.stop();
      Captions.clear();
      $$('.is-talking', sceneEl).forEach((a) => { a.classList.remove('is-talking'); a.dataset.viseme = 'rest'; });
    },
  };
}

// ---------- Smoke: glowing particles that spiral up into a bat and fly away ----------
// Right wing outline (x right, y up negative), scalloped along the trailing edge;
// the left wing mirrors it. Units are pixels at scale 1 (a wingspan of about 260 px).
const BAT_WING = [[14, -8], [40, -26], [70, -38], [100, -44], [128, -40], [112, -22], [104, -8], [90, -14], [78, 2], [62, -6], [48, 12], [34, 4], [18, 14]];
const BAT_BODY = [[0, -20], [-6, -31], [6, -31], [-3, -26], [3, -26], [0, -10], [-5, -2], [5, -2], [0, 4], [-4, 12], [4, 12], [0, 22]];
/** When the smoke bat is formed, and when it has flown away (ms after the burst). */
const SMOKE_FORMED_MS = 2550;
const SMOKE_FLY_MS = 2850;
export const SMOKE_BAT_MS = 5300;

/**
 * Points of a bat silhouette, each tagged with its part: 'l' and 'r' wings
 * (outline, edge midpoints and an inner row for fill) and 'b' for the body
 * and ears. Coordinates are relative to the bat's centre, multiplied by `scale`.
 */
export function batPoints(scale = 1) {
  const points = [];
  for (const [part, side] of [['l', -1], ['r', 1]]) {
    const wing = BAT_WING.map(([x, y]) => [x * side, y]);
    wing.forEach(([x, y], i) => {
      const [nx, ny] = wing[(i + 1) % wing.length];
      points.push({ part, x, y }, { part, x: (x + nx) / 2, y: (y + ny) / 2 }, { part, x: x * 0.55, y: y * 0.55 + 2 });
    });
  }
  BAT_BODY.forEach(([x, y]) => points.push({ part: 'b', x, y }));
  return points.map((p) => ({ ...p, x: p.x * scale, y: p.y * scale }));
}

const Smoke = {
  /**
   * Turns `container` into a smoke bat: bright, rim-lit sparks rise from the
   * vanishing figure along their own spirals, gather into the bat's shape,
   * then the bat beats its wings and flies away. palette: 'ember' (ash and
   * amber) or 'violet' (the witch).
   */
  burst(container, { palette = 'ember' } = {}) {
    if (!container) return;
    this.clear(container);
    const rand = (a, b) => a + Math.random() * (b - a);
    const px = (n) => `${n.toFixed(1)}px`;
    const scale = Math.min(1.25, Math.max(0.6, window.innerWidth / 1100));
    const rise = Math.round(Math.min(window.innerHeight * 0.36, 300));
    const tones = palette === 'violet' ? ['violet', 'ash', 'violet', 'amber'] : ['amber', 'ash', 'amber', 'ash'];
    const bat = document.createElement('div');
    bat.className = 'smoke-bat';
    bat.style.setProperty('--by', `${rise}px`);
    const groups = {};
    for (const [part, cls] of [['l', 'sb-wing l'], ['r', 'sb-wing r'], ['b', 'sb-body']]) {
      groups[part] = document.createElement('div');
      groups[part].className = cls;
      bat.appendChild(groups[part]);
    }
    batPoints(scale).forEach((p, i) => {
      // A spiral that climbs to the bat, widening mid-way and closing on the spark's place in the shape.
      const a0 = rand(0, Math.PI * 2);
      const dir = i % 2 ? 1 : -1;
      const turns = rand(1.1, 1.9);
      const at = (t) => {
        const angle = a0 + dir * turns * Math.PI * 2 * t;
        const r = (24 + 70 * Math.sin(Math.PI * t)) * scale;
        return [Math.cos(angle) * r + p.x * t * t, -rise * t + Math.sin(angle) * r * 0.35 + p.y * t * t];
      };
      const [x1, y1] = at(0.25);
      const [x2, y2] = at(0.5);
      const [x3, y3] = at(0.75);
      const spark = document.createElement('i');
      spark.className = `spark t-${tones[i % tones.length]}`;
      spark.style.cssText = `--x1:${px(x1)};--y1:${px(y1)};--x2:${px(x2)};--y2:${px(y2)};--x3:${px(x3)};--y3:${px(y3)};` +
        `--tx:${px(p.x)};--ty:${px(p.y - rise)};--sz:${px(rand(7, 13) * scale)};--d:${rand(0, 0.35).toFixed(2)}s;--t:${rand(1.9, 2.2).toFixed(2)}s`;
      groups[p.part].appendChild(spark);
    });
    for (let i = 0; i < 12; i++) {
      const wisp = document.createElement('b');
      wisp.className = 'wisp';
      wisp.style.cssText = `--x1:${px(rand(-60, 60))};--y1:${px(-rise * 0.3)};--x2:${px(rand(-120, 120))};--y2:${px(-rise * 0.8)};` +
        `--d:${rand(0, 0.8).toFixed(2)}s;--t:${rand(2.4, 3.2).toFixed(2)}s;--sz:${px(rand(40, 70) * scale)}`;
      bat.appendChild(wisp);
    }
    container.dataset.palette = palette;
    container.dataset.phase = 'forming';
    container.appendChild(bat);
    void bat.offsetWidth;
    bat.classList.add('is-forming');
    container.__timers = [
      setTimeout(() => { container.dataset.phase = 'formed'; }, SMOKE_FORMED_MS),
      setTimeout(() => { bat.classList.add('is-flying'); container.dataset.phase = 'flying'; }, SMOKE_FLY_MS),
    ];
  },
  clear(container) {
    if (!container) return;
    (container.__timers || []).forEach(clearTimeout);
    delete container.dataset.phase;
    container.replaceChildren();
  },
};

// ---------- The player (the avatar chosen in Step 1) ----------
const Player = {
  el: null,
  art: null,
  gifts: null,
  home: null,
  init() {
    this.el = $('#player');
    this.art = $('.player-art', this.el);
    this.gifts = $('.player-gifts', this.el);
    this.home = $('#player-home');
    renderers.push((s) => this.render(s));
  },
  render(s) {
    const avatar = avatarFor(s.selectedCharacter);
    for (const a of Object.values(AVATARS)) this.art.classList.toggle(a.cls, a === avatar);
    if (avatar && this.art.dataset.img !== avatar.img) {
      this.art.dataset.img = avatar.img;
      delete this.art.dataset.imgState;
      this.art.classList.remove('has-image');
      this.art.style.backgroundImage = '';
      loadOptionalImage(this.art);
    }
    this.gifts.textContent = s.selectedGifts.map((g) => giftFor(g)?.icon ?? '').join(' ');
    const carrying = s.selectedGifts.length ? `, carrying ${s.selectedGifts.join(' and ')}` : '';
    this.art.setAttribute('aria-label', avatar ? `You, the ${s.selectedCharacter}${carrying}` : 'You');
  },
  /** Moves the player into a scene's slot, or hides it when the scene has none. */
  place(container) {
    const isSlot = (el) => el && (el.classList.contains('player-slot') || el.classList.contains('player-slot-alt'));
    const slot = isSlot(container) ? container : container?.querySelector('.player-slot');
    this.el.classList.remove('is-running', 'is-walking', 'is-entering', 'is-arriving', 'is-reaching');
    this.el.style.transform = '';
    this.el.style.transition = '';
    if (!slot) {
      this.home.appendChild(this.el);
      this.el.hidden = true;
      return;
    }
    slot.appendChild(this.el);
    this.el.hidden = false;
  },
  /** Walks the player from where it stands into `slot` (FLIP), so it never teleports. */
  async moveTo(slot, ms = 1500) {
    const el = this.el;
    if (!slot || el.hidden) { this.place(slot); return; }
    const first = el.getBoundingClientRect();
    slot.appendChild(el);
    const last = el.getBoundingClientRect();
    if (reducedMotion() || !first.width || !last.width) return;
    const scale = first.width / last.width;
    el.style.transition = 'none';
    el.style.transformOrigin = '0 0';
    el.style.transform = `translate(${first.left - last.left}px, ${first.top - last.top}px) scale(${scale})`;
    void el.offsetWidth;
    el.classList.add('is-walking');
    el.style.transition = `transform ${ms}ms cubic-bezier(0.45, 0.05, 0.3, 1)`;
    el.style.transform = '';
    await transitionDone(el, 'transform', ms + 300);
    el.classList.remove('is-walking');
    el.style.transition = '';
  },
};

/** Moves `el` (any absolutely placed prop) so its centre lands on `target`'s centre. */
function flyTo(el, target, { ms = 1200, scale = 1 } = {}) {
  const a = el.getBoundingClientRect();
  const b = target.getBoundingClientRect();
  el.style.transition = `translate ${ms}ms cubic-bezier(0.5, 0, 0.3, 1), scale ${ms}ms ease, opacity 400ms ease ${ms - 300}ms`;
  el.style.translate = `${(b.left + b.width / 2 - (a.left + a.width / 2)).toFixed(0)}px ${(b.top + b.height / 2 - (a.top + a.height / 2)).toFixed(0)}px`;
  el.style.scale = String(scale);
  return transitionDone(el, 'translate', ms + 300);
}

// ---------- Scenes ----------
const Step1 = {
  touched: false,
  init() {
    const input = $('#user-name');
    input.addEventListener('input', () => {
      this.touched = true;
      setState({ userName: input.value.trim() });
    });
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' && canContinueStep1(state)) goTo('STEP_2');
    });
    radioGroup($('#theme-group'), (radio) => setState({ selectedAesthetic: radio.dataset.value }));
    radioGroup($('#avatar-group'), (radio) => setState({ selectedCharacter: radio.dataset.value }));
    $('#step1-continue').addEventListener('click', () => { if (canContinueStep1(state)) goTo('STEP_2'); });
    $$('.scene-choose .optional-image').forEach(loadOptionalImage);
    this.video = $('.starter-video');
    Clips.prepare(this.video);
    Clips.play(this.video);
    renderers.push((s) => this.render(s));
  },
  render(s) {
    for (const theme of THEMES) document.body.classList.toggle(`theme-${theme.slug}`, theme.name === s.selectedAesthetic);
    ThemePhotos.apply(s.selectedAesthetic);
    $$('#theme-group [role="radio"]').forEach((r) => r.setAttribute('aria-checked', String(r.dataset.value === s.selectedAesthetic)));
    $$('#avatar-group [role="radio"]').forEach((r) => r.setAttribute('aria-checked', String(r.dataset.value === s.selectedCharacter)));
    const check = validateName(s.userName);
    const showError = this.touched && !check.ok;
    $('#name-error').textContent = showError ? check.error : '';
    $('#user-name').setAttribute('aria-invalid', String(showError));
    $('#step1-continue').disabled = !canContinueStep1(s);
  },
  enter() { Clips.play(this.video); },
  exit() { Clips.stop(this.video); },
};

/** A full-screen scene played as spoken lines; each line can fire a cue or an action. */
function cineScene(step, { lines, onDone, actions, gates, onEnter, onExit, init }) {
  const scene = {
    el: section(step),
    t: timers(),
    script: null,
    init() {
      this.script = createScript(this.el, { actions: actions?.(this), gates: gates?.(this) });
      init?.(this);
    },
    enter() {
      clearCues(this.el);
      $$('.optional-image', this.el).forEach(loadOptionalImage);
      onEnter?.(this);
      // A breath of silence before the first line, while the scene fades in.
      this.t.after(motionMs(700), async () => {
        if (await this.script.play(lines)) onDone(this);
      });
    },
    exit() {
      this.script.stop();
      this.t.clear();
      onExit?.(this);
    },
  };
  return scene;
}

const Pathway = cineScene('STEP_2', {
  lines: PATHWAY_LINES,
  init: (s) => s.el.classList.add('is-paused'),
  onEnter: (s) => s.el.classList.remove('is-paused'),
  onExit: (s) => s.el.classList.add('is-paused'),
  onDone: () => goTo('STEP_3'),
});

// The carriage: it glides in and stops, the traveller walks in and sits, the
// chocolate is taken from the girl's hand, and only then do the wheels turn.
const Carriage = cineScene('STEP_3', {
  lines: CARRIAGE_LINES,
  init: (s) => {
    s.chocolate = $('.chocolate-prop', s.el);
    s.chocolate.addEventListener('click', (event) => { event.stopPropagation(); s.onChocolate?.('click'); });
    // While she offers it, a click on the girl or the carriage also takes it.
    $('.carriage', s.el).addEventListener('click', () => s.onChocolate?.('carriage'));
  },
  onEnter: (s) => {
    const c = s.chocolate;
    c.disabled = true;
    c.classList.remove('is-offered');
    c.style.cssText = '';
    Player.el.classList.remove('has-chocolate');
    const ghost = $('.carriage-party .ghost-guide', s.el);
    ghost.style.translate = '';
  },
  actions: (s) => ({
    arrive: () => transitionDone($('.carriage', s.el), 'translate', 3200),
    board: async () => {
      const ghost = $('.carriage-party .ghost-guide', s.el);
      const roof = $('.carriage-stem', s.el);
      const g = ghost.getBoundingClientRect();
      const r = roof.getBoundingClientRect();
      ghost.style.translate = `${(r.left + r.width / 2 - (g.left + g.width / 2)).toFixed(0)}px ${(r.top - g.bottom + 8).toFixed(0)}px`;
      await Player.moveTo($('.cabin-seat', s.el), 1700);
    },
    // The drive lasts a fixed time on screen, so the wheels and road are seen turning.
    drive: () => sleep(motionMs(5000)),
    giveChocolate: async () => {
      await flyTo(s.chocolate, Player.art, { ms: 1400, scale: 0.45 });
      s.chocolate.style.opacity = '0';
      Player.el.classList.add('has-chocolate');
    },
    arriveCastle: () => sleep(motionMs(2600)),
    owlSwoop: () => sleep(motionMs(2300)),
    alight: async () => {
      await sleep(motionMs(1200));
      await Player.moveTo($('.carriage-party .player-slot', s.el), 1300);
    },
  }),
  gates: (s) => ({
    // The story waits for the user to take the chocolate from her hand, but
    // never forever: after CHOCOLATE_AUTO_MS she presses it into their hand.
    chocolate: () => new Promise((resolve) => {
      const c = s.chocolate;
      delete c.dataset.takenBy;
      c.disabled = false;
      c.classList.add('is-offered');
      s.el.classList.add('is-offering');
      c.focus({ preventScroll: true });
      $('#sr-live').textContent = 'The little girl holds out a chocolate wrapped in gold. Take it from her hand.';
      const auto = setTimeout(() => s.onChocolate?.('auto'), CHOCOLATE_AUTO_MS);
      s.onChocolate = (how) => {
        s.onChocolate = null;
        clearTimeout(auto);
        c.dataset.takenBy = how;
        c.disabled = true;
        c.classList.remove('is-offered');
        s.el.classList.remove('is-offering');
        resolve();
      };
      s.cancelChocolate = () => { clearTimeout(auto); s.onChocolate = null; s.el.classList.remove('is-offering'); };
    }),
  }),
  onExit: (s) => { s.cancelChocolate?.(); s.onChocolate = null; },
  onDone: () => goTo('STEP_4'),
});

const Gifts = {
  init() {
    $$('.gift').forEach((btn) => btn.addEventListener('click', () => {
      setState({ selectedGifts: toggleGift(state.selectedGifts, btn.dataset.gift) });
    }));
    $('#gifts-continue').addEventListener('click', () => { if (canLeaveGiftRoom(state)) goTo('STEP_5'); });
    renderers.push((s) => this.render(s));
  },
  render(s) {
    $$('.gift').forEach((b) => b.setAttribute('aria-pressed', String(s.selectedGifts.includes(b.dataset.gift))));
    $('#gifts-continue').disabled = !canLeaveGiftRoom(s);
    $('.gift-count').textContent = s.selectedGifts.length
      ? `You carry: ${s.selectedGifts.join(', ')}.`
      : 'Choose at least one gift.';
  },
  reset(sceneEl) {
    sceneEl.classList.remove('show-gifts');
    $('.gift-room', sceneEl).hidden = true;
  },
  open(sceneEl) {
    Atmosphere.set('warm');
    sceneEl.classList.add('show-gifts');
    $('.gift-room', sceneEl).hidden = false;
    Player.moveTo($('.player-slot-alt', sceneEl), 1200);
    $('.gift', sceneEl)?.focus({ preventScroll: true });
  },
};

const Halls = cineScene('STEP_4', {
  lines: HALL_LINES,
  onEnter: (s) => Gifts.reset(s.el),
  onDone: (s) => Gifts.open(s.el),
});

const Mirror = {
  el: null,
  t: timers(),
  script: null,
  init() {
    this.el = section('STEP_5');
    this.script = createScript(this.el);
    $('.run-away', this.el).addEventListener('click', () => this.run());
  },
  enter() {
    const list = $('.mirror-words', this.el);
    const run = $('.run-away', this.el);
    list.replaceChildren();
    run.hidden = true;
    run.disabled = false;
    this.el.classList.remove('is-shaking', 'is-flashing');
    this.t.after(motionMs(500), () => this.script.play(MIRROR_LINES));
    // The words are written one by one. Only when all of them are on the glass
    // does the room shake, the laugh echo, and the way out appear.
    const start = 1400;
    const gap = reducedMotion() ? 700 : 1100;
    MIRROR_WORDS.forEach((word, i) => this.t.after(start + i * gap, () => {
      const li = document.createElement('li');
      li.className = 'blood-word';
      li.textContent = word;
      list.appendChild(li);
    }));
    const allShown = start + (MIRROR_WORDS.length - 1) * gap;
    this.t.after(allShown + 1600, () => {
      this.el.classList.add('is-shaking', 'is-flashing');
      Laugh.play(this.el);
    });
    this.t.after(allShown + 3000, () => {
      this.el.classList.remove('is-shaking');
      run.hidden = false;
      run.focus({ preventScroll: true });
    });
  },
  run() {
    const run = $('.run-away', this.el);
    if (run.disabled) return;
    run.disabled = true;
    Player.el.classList.add('is-running');
    this.t.after(motionMs(750), () => goTo('STEP_6'));
  },
  exit() {
    this.script.stop();
    this.t.clear();
    this.el.classList.remove('is-shaking', 'is-flashing');
  },
};

// The consolation: a real wooden table and two chairs. The tone turns warm
// only once the traveller sits down with the chosen mentor.
const Table = {
  el: null,
  t: timers(),
  script: null,
  seated: false,
  pending: false,
  recognizer: null,
  listenTimer: null,
  init() {
    this.el = section('STEP_6');
    this.script = createScript(this.el);
    radioGroup($('#mentor-group'), (radio) => this.choose(radio.dataset.value));
    $('.table-continue', this.el).addEventListener('click', () => { if (state.selectedMentor) goTo('STEP_7'); });
    $('#counsel-form').addEventListener('submit', (event) => {
      event.preventDefault();
      this.submitText();
    });
    // The mic is offered only where the browser can recognise speech itself.
    const mic = $('#mic-button');
    mic.hidden = !speechRecognitionCtor(window);
    mic.addEventListener('click', () => this.toggleListening());
    renderers.push((s) => this.render(s));
  },
  render(s) {
    $$('#mentor-group [role="radio"]').forEach((r) => r.setAttribute('aria-checked', String(r.dataset.value === s.selectedMentor)));
  },
  enter() {
    this.seated = false;
    this.pending = false;
    clearCues(this.el);
    $('.counsel-bar', this.el).hidden = true;
    $('.table-continue', this.el).hidden = true;
    $('.safety-note', this.el).hidden = true;
    $('.verse-ref', this.el).textContent = '';
    $('#counsel-status').textContent = '';
    $('#counsel-error').textContent = '';
    $$('.mentor', this.el).forEach((m) => { m.classList.remove('is-chosen', 'is-dismissed'); m.disabled = false; });
    this.t.after(motionMs(600), async () => {
      if (await this.script.play(TABLE_LINES)) {
        this.el.classList.add('cue-choosing');
        if (!this.seated) $('#mentor-group [tabindex="0"]')?.focus({ preventScroll: true });
      }
    });
  },
  async choose(name) {
    if (this.seated || !mentorFor(name)) return;
    this.seated = true;
    this.script.stop();
    setState({ selectedMentor: name });
    this.el.classList.add('cue-chosen');
    $$('.mentor', this.el).forEach((m) => {
      const chosen = m.dataset.value === name;
      m.classList.toggle('is-chosen', chosen);
      m.classList.toggle('is-dismissed', !chosen);
      m.disabled = !chosen;
    });
    await Player.moveTo($('.seat-user', this.el), 1700);
    if (state.currentStep !== 'STEP_6') return;
    this.el.classList.add('cue-seated');
    Atmosphere.set('warm');
    const ok = await this.script.play([
      { speaker: 'narrator', text: SEATED_LINE },
      { speaker: 'mentor', text: mentorFor(name).greeting },
      { speaker: 'mentor', text: MENTOR_PROMPT },
    ]);
    if (!ok) return;
    $('.counsel-bar', this.el).hidden = false;
    $('#counsel-input').focus({ preventScroll: true });
  },
  setBusy(busy, status = '') {
    this.pending = busy;
    $('#counsel-send').disabled = busy;
    $('#mic-button').disabled = busy && !this.recognizer;
    $('#counsel-status').textContent = status;
    this.el.classList.toggle('is-listening', busy);
  },
  async submitText() {
    if (this.pending || !this.seated) return;
    const input = $('#counsel-input');
    const check = validateCounselInput(input.value);
    if (!check.ok) {
      $('#counsel-error').textContent = check.error;
      input.setAttribute('aria-invalid', 'true');
      return;
    }
    $('#counsel-error').textContent = '';
    input.setAttribute('aria-invalid', 'false');
    input.value = '';
    await this.consult(check.value);
  },
  /** Asks for consolation; spoken words go through the voice route, typed words through /ghost. */
  async consult(text, { spoken = false } = {}) {
    this.setBusy(true, 'The candle flames lean toward you, listening...');
    this.script.stop();
    const result = spoken ? await counselFromSpeech(text) : await requestCounsel(text);
    if (state.currentStep !== 'STEP_6') return;
    this.setBusy(false, result.mock ? 'An offline reflection' : '');
    $('.verse-ref', this.el).textContent = result.source;
    $('.safety-note', this.el).hidden = !result.safety;
    this.el.classList.toggle('cue-verse', Boolean(result.source));
    const ok = await this.script.play(result.lines.map((t) => ({ speaker: 'mentor', text: t })));
    if (ok) {
      $('.table-continue', this.el).hidden = false;
      $('#counsel-status').textContent = result.mock ? 'An offline reflection' : '';
    }
  },
  /**
   * Tap to speak, tap again to finish. The browser's speech recognition turns
   * the words into text (shown in the field as they are heard), and that text
   * goes as UTF-8 to /ghost/voice?demo=true for the consolation.
   */
  toggleListening() {
    if (this.recognizer) { this.recognizer.stop(); return; }
    if (this.pending || !this.seated) return;
    const Recognition = speechRecognitionCtor(window);
    const mic = $('#mic-button');
    const input = $('#counsel-input');
    const status = $('#counsel-status');
    if (!Recognition) { status.textContent = LISTEN_ERRORS.unsupported; return; }
    let recognizer;
    try { recognizer = new Recognition(); } catch { status.textContent = LISTEN_ERRORS.unsupported; return; }
    this.script.stop(); // the mentor falls silent, so the recogniser hears only the user
    recognizer.lang = navigator.language || 'en-US';
    recognizer.interimResults = true;
    recognizer.continuous = false;
    recognizer.maxAlternatives = 1;
    let finalText = '';
    let failure = '';
    recognizer.onresult = (event) => {
      let interim = '';
      for (let i = event.resultIndex; i < event.results.length; i++) {
        const result = event.results[i];
        const text = result[0]?.transcript ?? '';
        if (result.isFinal) finalText += text;
        else interim += text;
      }
      input.value = `${finalText}${interim}`.trim();
    };
    recognizer.onerror = (event) => { failure = event?.error || 'error'; };
    recognizer.onend = () => {
      clearTimeout(this.listenTimer);
      if (this.recognizer === recognizer) this.recognizer = null;
      mic.setAttribute('aria-pressed', 'false');
      mic.classList.remove('is-recording');
      if (state.currentStep !== 'STEP_6' || failure === 'aborted') return;
      // Stopping early keeps what was heard so far.
      const heard = validateCounselInput(finalText || (failure ? '' : input.value));
      if (heard.ok) {
        input.value = '';
        this.consult(heard.value, { spoken: true });
        return;
      }
      status.textContent = LISTEN_ERRORS[failure] ?? LISTEN_ERRORS['no-speech'];
      input.focus({ preventScroll: true });
    };
    this.recognizer = recognizer;
    try {
      recognizer.start();
    } catch {
      this.recognizer = null;
      status.textContent = LISTEN_ERRORS.unsupported;
      return;
    }
    mic.setAttribute('aria-pressed', 'true');
    mic.classList.add('is-recording');
    $('#counsel-error').textContent = '';
    status.textContent = 'Listening... speak now. Tap the microphone again when you are done.';
    this.listenTimer = setTimeout(() => { if (this.recognizer === recognizer) recognizer.stop(); }, RECORD_MAX_MS);
  },
  exit() {
    this.script.stop();
    this.t.clear();
    clearTimeout(this.listenTimer);
    if (this.recognizer) { this.recognizer.abort(); this.recognizer = null; }
  },
};

/** How long the black cat walks in before it sits and waits. */
export const CAT_WALK_IN_MS = 2200;
const Homeward = cineScene('STEP_7', {
  lines: HOMEWARD_LINES,
  init: (s) => {
    s.cat = $('.cat-big', s.el);
    s.escort = $('.escort-video', s.el);
    Clips.prepare(s.escort);
  },
  onEnter: (s) => {
    Smoke.clear($('.skel-smoke', s.el));
    Art.pose(s.cat, 'cat-walking');
  },
  onExit: (s) => Clips.stop(s.escort),
  actions: (s) => ({
    // The cat walks in, then sits and waits for the traveller.
    catArrive: async () => {
      Art.pose(s.cat, 'cat-walking');
      await sleep(motionMs(CAT_WALK_IN_MS));
      if (state.currentStep === 'STEP_7') Art.pose(s.cat, 'cat-sitting');
    },
    // The Ugly Man walks the traveller home: his clip plays behind them until he turns to smoke.
    escort: () => Clips.play(s.escort),
    // The traveller walks from the left to the cat in the middle and sits on
    // its back; the cat carries them off to the right; they arrive at the gate.
    ride: async () => {
      Art.pose(s.cat, 'cat-walking');
      await Player.moveTo($('.cat-saddle', s.el), 1800);
      if (state.currentStep !== 'STEP_7') return;
      s.el.classList.add('cue-ride-off');
      await sleep(motionMs(2700));
      if (state.currentStep !== 'STEP_7') return;
      Player.place($('.companions .player-slot', s.el));
      Player.el.classList.add('is-arriving');
    },
    // The smoke spirals up into a bat and flies away before the story moves on, whatever the narration pace.
    smoke: () => {
      Clips.stop(s.escort);
      Smoke.burst($('.skel-smoke', s.el), { palette: 'ember' });
      return sleep(motionMs(SMOKE_BAT_MS));
    },
    // "Your hand is on the gate of home": the traveller walks up to it and reaches out.
    touchGate: async () => {
      await Player.moveTo($('.gate-slot', s.el), 2000);
      Player.el.classList.add('is-reaching');
      await sleep(motionMs(1000));
    },
  }),
  onDone: () => goTo('FINALE'),
});

// The witch's monologue (Note 101) is spoken in full before she leaves, and
// the door of home can be opened only after she is gone.
const Finale = cineScene('FINALE', {
  lines: FINALE_LINES,
  onEnter: (s) => {
    $('#finale-gate').hidden = true;
    Smoke.clear($('.witch-smoke', s.el));
    // The scene opens where Step 7 ended: the traveller's hand on the gate.
    Player.el.classList.add('is-reaching');
    s.t.after(motionMs(1800), () => Player.el.classList.remove('is-reaching'));
    s.t.after(motionMs(200), () => s.el.classList.add('cue-witch-in'));
  },
  onDone: async (s) => {
    s.el.classList.add('cue-vanish');
    Smoke.burst($('.witch-smoke', s.el), { palette: 'violet' });
    Player.el.classList.add('gifts-gone');
    await Laugh.play(s.el);
    s.t.after(motionMs(1600), () => {
      s.el.classList.add('cue-door');
      const door = $('#finale-gate');
      door.hidden = false;
      door.focus({ preventScroll: true });
      $('#sr-live').textContent = 'The door of home is glowing. Open it.';
    });
  },
});

const Complete = {
  el: null,
  t: timers(),
  init() { this.el = section('COMPLETE'); },
  enter() {
    this.el.classList.remove('cue-inside', 'cue-banner');
    $$('.optional-image', this.el).forEach(loadOptionalImage);
    this.t.after(motionMs(900), async () => {
      await Player.moveTo($('.home-door-slot', this.el), 2600);
      Player.el.classList.add('is-entering');
      this.el.classList.add('cue-inside');
      this.t.after(motionMs(1400), () => this.el.classList.add('cue-banner'));
    });
  },
  exit() { this.t.clear(); },
};

/** Each drifting layer needs two identical tiles for a seamless loop. */
function cloneStripTiles() {
  $$('.strip').forEach((strip) => {
    const tile = $('.tile', strip);
    if (tile && strip.children.length === 1) strip.append(tile.cloneNode(true));
  });
}

function boot() {
  cloneStripTiles();
  Atmosphere.set('horror');
  Captions.init();
  SpeechManager.init();
  Sound.init();
  Laugh.init();
  Art.mountAll();
  Player.init();
  Gifts.init();
  scenes = {
    STEP_1: Step1,
    STEP_2: Pathway,
    STEP_3: Carriage,
    STEP_4: Halls,
    STEP_5: Mirror,
    STEP_6: Table,
    STEP_7: Homeward,
    FINALE: Finale,
    COMPLETE: Complete,
  };
  Object.values(scenes).forEach((scene) => scene.init());
  renderers.push((s) => { document.body.dataset.scene = s.currentStep; });
  // Enter and Space open every story gate. Native buttons already do this; the
  // listener covers any gate that is not a <button>, now or later.
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const gate = event.target instanceof Element ? event.target.closest('[data-gate]') : null;
    if (!gate || gate.tagName === 'BUTTON' || gate.hidden || gate.getAttribute('aria-disabled') === 'true') return;
    event.preventDefault();
    gate.click();
  });
  $('#finale-gate').addEventListener('click', () => goTo('COMPLETE'));
  setState({});
}

if (typeof document !== 'undefined' && document.getElementById('stage')) {
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
}
