# Story assets

The app uses the files below by these exact names. Sounds and most pictures
are optional: until a file loads (or if it is missing), the app uses a CSS
shape, gradient or Web Audio sound instead.

**These pictures are not optional, because nothing is drawn in CSS for them any more:** the
witch (`main_witch.png`), the flying witch, the black cat (`black-cat_*.png`), the pumpkin carriage
(`pumpkin-carriage.png`), the little girl (`little_pumpkin_driver.png`), every outdoor backdrop
(`theme-*_road.jpeg`, `theme-*_castle.jpeg`, `road_backToHome.jpeg`, `home.jpeg`) and the Ugly Man's
clip (`ugly-man-escort.mp4`). Without them those scenes show no witch, cat, carriage, girl or
Ugly Man, and no ground, house or sky.

**The outdoor stage.** Steps 2, 3, 7, the finale and the ending stand in a 9:16 stage, the shape of
the pictures, so the whole picture shows (moon to road) with `background-size: cover` and
`background-position: bottom center`. On a wide window the rest of the screen shows the same picture,
dimmed. To make the picture full-bleed instead (the top is then cropped on wide windows), set
`--stage-w: 100vw` in `styles.css`. Characters stand 10% up from the bottom (`--feet`).

**Baked into `home.jpeg`:** the picture itself contains a witch, a cauldron, a wolf and a ghost. They
are part of the picture, not drawn in CSS, so they cannot be removed without another image.

## Characters (feathered into the scene; speaking ones get a lip-sync mouth layer)

| File | Used for | Mouth layer |
|---|---|---|
| `little-ghost.png` | The Little White Ghost (Steps 2 and 3, and as a mentor) | yes |
| `little_pumpkin_driver.png` | The little girl driving the carriage (Step 3) | yes |
| `main_witch.png` | The witch (Step 3, the finale, and as a mentor) | yes |
| `owl.png` | The owl (Steps 3 and 4) | yes |
| `spooky_pumpkin.jpeg` | The Scary Pumpkin mentor (Step 6), and also the seven pumpkins scattered along the bottom of the road in Step 2. It is a JPEG on a dark background, so each road pumpkin is cropped to the pumpkin, feathered, and the group is blended into the road with `mix-blend-mode: screen` | glowing grin |
| `flying_witches.png` | The witch flying on her broom (Steps 2 and 3) | no |
| `black-cat_walking.png`, `black-cat_sitting.png` | The black cat: walking in and carrying you, sitting while it waits (Step 7); the path cats (Step 2) sit | no |
| `avatar-girl.png`, `avatar-woman.png`, `avatar-uncle.png`, `avatar-aunt.png` | The four traveller avatars. They must be transparent PNGs (the self-test checks all four corners are clear). The player is drawn with `background-size: contain; background-repeat: no-repeat`, anchored at the bottom, with no box, and stands about a fifth of the stage tall | no |

`avatar-woman.png` is a copy of `avatar-woman (1).png` with the bottom 84px trimmed off (that strip held a baked-in "AI modified" badge) and the hem faded to nothing, because the original picture is cut off mid-skirt. Keep `avatar-woman (1).png` as the untouched original; if you replace the woman, save the new picture as `avatar-woman.png`.

The mouth positions are set per picture in `ART` in `app.js` (centre x, centre y
and width, as fractions of the picture). Replacing a character picture with a
different one means measuring its mouth again.

## Props

| File | Used for |
|---|---|
| `pumpkin-carriage.png` | The carriage (Step 3), shown mirrored so the horses lead |
| `chocolate.png` | The chocolate the girl holds out, and the one you carry |
| `mirror.png` | The mirror that writes on itself (Step 5) |
| `gift_table.png` | The gift table close up, in front of the gift room, under the gifts (Step 4) |


## Backdrops

| File | Used for |
|---|---|
| `theme-<theme>_road.jpeg` | The road in Step 2 and in Step 3 until the castle, for the theme chosen in Step 1 (`crimson-moon`, `twilight-mist`, `candlelit-crypt`, `obsidian-forest`, `frostbitten-graveyard`) |
| `theme-<theme>_castle.jpeg` | Step 3 from the arrival at the castle |
| `flyingWitches.jpeg` | Step 3, while the witch flies off |
| `castle_gate.jpeg`, `castle_hall.jpeg` | Step 4: the gate, then the halls once inside |
| `gift_room.jpeg` | The gift room interior (Step 4) |
| `flying_background_ghosts.jpeg` | The mirror corridor (Step 5) |
| `crooked_tableChait_setUp.jpeg` | The crooked table chamber (Step 6) |
| `road_backToHome.jpeg` | The way home (Step 7) |
| `bg_flyingBats.jpeg` | Step 7, as the Ugly Man turns to smoke and a bat |
| `home.jpeg` | The gate of home (end of Step 7 and the finale) |
| `background_forThankYouBanner.jpeg` | The card behind the closing banner |

## Clips (muted, looping, shown only while they play)

| File | Used for |
|---|---|
| `starter-animation.mp4` | The Step 1 backdrop behind the choices |
| `ugly-man-escort.mp4` | Step 7, while the Ugly Man walks you home, until he turns to smoke |

Clips are hidden when the browser asks for reduced motion.

## Audio (`audio/`)

| File | Used for | If missing |
|---|---|---|
| `audio/freesound_community-witch-laugh-95203.mp3` | The witch's laugh (Step 3, the mirror, the finale) | a synthesized high cackle |
| `audio/audiovisuaiseu-spooky-wizard-laugh-02-253265 (1).mp3` | The Ugly Man's laugh before his last words (Step 7) | a synthesized low laugh |
| `audio/horror-bg.mp3` | Horror scenes | a Web Audio drone, wind and music-box score |
| `audio/warm-bg.mp3` | The gift room, the table once seated, and the ending home | a soft Web Audio pad |

You are responsible for the licences of the files you add, including the two
clips downloaded from Pinterest.
