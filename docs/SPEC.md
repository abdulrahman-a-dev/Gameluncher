# Game launcher: complete spec

Written 2026-12-28 so a new chat can build the real app without the old conversation.
**Status:** the owner approved the mockup ("this is a perfect UI until now, I like everything about it"). Step 0 (the proof) passed on 2026-12-28, see section 12. **The job now is the real application, Rust only.**

**How to use this file**
1. Read it all, and look at every picture in `docs/shots/`.
2. Run the mockup and play with it: `node mockups/serve.js`, then http://localhost:4174. It is the exact reference for look and movement. If this text and the mockup disagree, the mockup wins, except where this file says "mockup only".
3. The mockup is throwaway web code. Rebuild it in Rust, do not port or embed it. Read its CSS and script for any value this file leaves out.
4. **The final app must look and move the same as the mockup**, and be a complete app around it: more settings, more customization, more of everything (owner). Do not redesign what exists.

"Owner" marks what the owner decided. "Proposed" marks details filled in for them, which they can still change.

---

## 1. What it is and why
A Windows game launcher in **pure Rust**. The owner uses Playnite and dislikes two things: the interface feels **sluggish**, and good quality art is **hard to get**.

Owner's goals:
- Finds games in ordinary folders, not only store games, and works out which exe runs the game.
- Drop in a shortcut or exe to add a game. Name and all art arrive by themselves.
- Art in the best quality that exists: cover, background, logo, icon. Also trailers, music, and the Steam description with its moving pictures.
- Very smooth, clean, premium. **It must not look like PlayStation or Apple.** Those were only examples of how smooth and clean it should feel.
- One app with everything inside it, **not separate pages**.
- Normal mode and full screen mode. Mouse, keyboard and **any** controller (the owner has an Xbox one).
- Swappable themes that other people can make and share.
- Low memory use, almost nothing while a game runs.
- For the owner first, but easy to share: nothing tied to this PC.

It fails if it stutters, if it adds a wrong game, exe or blurry picture without saying so, or if it slows down the game being played.

Not in the first version (proposed): Mac, Linux, buying games, friends, emulators, finding Riot and Xbox games automatically (drop a shortcut instead).

## 2. Things the owner rejected (do not bring back)
| Rejected | Wanted instead |
|---|---|
| PlayStation or Apple look | its own look |
| Taking a wrong or unsure match silently | say "Not sure" and make the owner choose |
| Glow in normal mode opening a game as a pop-up | a side panel |
| Names showing the game in half the window ("small and cluttered") | the page fills the whole window |
| Having to click a name to change the page | hovering is enough |
| Any wait before hover reacts (an earlier 100 ms rest rule) | the game changes as the mouse moves over it, section 6 |
| The page changing when the mouse only passes over another name | the context-menu triangle rule, section 6 |
| The Lock border (corner pieces) | Light, Spill or Combined |
| **Any border in normal mode** | none, also not for keyboard focus |
| A thin line drawing itself around the cover ("super generic") | a futuristic light border, full screen only, section 5 |
| Slices **zooming** into the page | it only widens left and right, section 7 |
| **The list scrolling by itself** when a game opens, closes or changes (2026-12-29) | the list stays where the mouse left it, section 9d, Camera |
| Search refreshing the list | games glide to their new place, section 8 |
| Web-based interface | pure Rust |

## 2b. What "finished" means (owner)
Not a UI mockup. A real Windows program the owner installs and uses every day, and that can be given to other people.
- Everything faked in the mockup is real: scanning, adding, art, trailers, descriptions, music download and playback, playtime, launching, Playnite copy.
- Everything the mockup does looks and moves the same.
- On top of that: full settings and customization (section 9b), app behavior (section 9c).

## 3. Themes and modes
One theme is chosen for normal mode and one for full screen, both in Settings.

| Theme | Normal mode | Full screen | How a game opens |
|---|---|---|---|
| **Glow** | yes (default) | yes | normal: side panel. Full screen: pop-up from the bottom |
| **Slices** | no | yes (default) | the slice widens until it is the page |
| **Names** | yes | yes | the page is always there, behind the names |

Shared by all themes:
- **Selecting** a game (hover, arrows, controller) changes the accent color and the background picture, which cross-fades in 600 ms.
- **Accent color:** the most colorful pixel of the cover, shrunk to 24x36, gives the hue. On dark: HSL(hue, 72%, 74%) with near-black text. On light (a theme that sets `Look.light`; none of ours since Names is dark): HSL(hue, 62%, 30%) with white text.
- **An open game shows:** logo, Play, hours played and last played, beside them a star for favorite (only the star, owner 2026-12-29) and the backup cloud, then Trailer, Edit, Hide, About. There is no download-music button on the game page (owner). Below: short description, Made by / Released / Type, then the full Steam description with pictures and videos. Description videos play only while visible.
- **Trailer:** the picture shows first. After **1 second** the trailer fades in over 900 ms, **silent**, looping. Prefer gameplay trailers over ones full of review quotes (proposed).
- **Sound button** (owner): a **round button with a speaker icon** (48 px, dark, white icon) in the **bottom left corner of the trailer**; the logo sits above it. One press turns the sound on or off, and the choice stays for the next games. Trailers start silent. Hidden when the game has no trailer. In Names it is visible once the names have slid away, and resting on it does not bring them back. On hover or focus the circle **stretches to the right into a volume slider** (48 to 196 px, 300 ms, ease); clicking the icon still mutes. Dragging to zero mutes, and unmuting returns to the last volume. With a controller: right from the button enters the slider, left and right change it by 10.
- **Music:** plays softly while a game is open.
- Trailers and music can each be turned off, for everything or per game, and downloaded per game or for all.
- Settings, Add games and Edit are always pop-ups over the library.

### Fonts and colors
| | Glow | Slices | Names |
|---|---|---|---|
| Font (open license, in `mockups/fonts`) | Onest | Archivo, names condensed to 75% width | Schibsted Grotesk |
| Background | #0D0F12 | #050505 | #10161A (dark since 2026-12-29, owner; the mockup and its pictures still show the light one) |
| Text | #EEF0F3 | #EEF0F3 | #F2F5F7 |
| Quiet text | #A3AAB4 | #A3AAB4 | #9BA7B1 |
| Panels | #171A1F | #121212 | #1A2126 |
| Button corners | 10 px | 3 px | 20 px |
| Pop-up corners | 22 px | 4 px | 30 px |

Names' game page is dark: background #0C1013, white text.

### Named movements
| Name | Value |
|---|---|
| ease | cubic-bezier(0.2, 0.9, 0.25, 1) |
| spring | goes slightly past the end: 0, 0.42 at 14%, 0.86 at 28%, 1.025 at 44%, 1.012 at 58%, then 1 |
| widen | cubic-bezier(0.7, 0, 0.15, 1) |

If Windows is set to reduce motion, replace every movement with a 100 ms fade.

### Holding a button: everything keeps pace (owner, very important)
All themes, above all full screen: a player holds a direction on the controller or keyboard, and movement and effects must stay smooth and **move as fast as the player does**. Also applies to sweeping the mouse quickly.
- **One rhythm** while held: first repeat after 380 ms (controller), then a step about every 90 ms. Keyboard repeats are limited to the same pace.
- **Moving fast** = two selections less than 240 ms apart, ending after 200 ms of rest. Then everything has a short version: background cross-fade 250 ms; cover grow, neighbors and dimming 120 ms; light race 160 ms, sheet of light 220 ms, bloom 180 ms; slice width 320 ms (soft curve); names 120 ms.
- **The camera never snaps** (owner): slow steps give a slow glide, holding gives a fast but equally smooth one. Scrolling is a critically damped spring (stiffness 11 rad/s) whose speed carries over between steps; it is never restarted or given a short version. The selection is kept in the middle part of the screen (margin up to 35%) so the camera's lag never hides it.
- **Heavy work waits for landing:** trailer loading (200 ms of rest) and the description (220 ms).
- Backgrounds are decoded before they are needed.
- Target: holding through the whole library, selected game on screen and under 1 in 100 late frames.

## 4. Glow, normal mode
![Glow, normal mode](shots/01-glow-normal.jpg)
- Grid of covers, each at least 172 px wide, 2:3, corners 12 px, gaps 22 px sideways and 30 px down. Name and "31 hours, today" below.
- Background: the selected game's picture, heavily blurred (50 px) under a 72% dark layer. Make the blur once per game and save it, never live.
- Floating bar at the bottom center: Search, sort, Favorites, Hidden, Add games, Settings, Full screen.
- **Selected cover:** grows to 105.5% in 350 ms (spring) with a soft shadow in the game's color. **No border.**

**Opening a game: side panel**
![Side panel open](shots/02-glow-normal-open.jpg)
![Panel frames](shots/a4-glow-normal-panel.jpg)
- Panel **46% of the window's width**, at least 420 px (owner, 2026-12-30: more of the trailer, less of it behind the logo; it was 420 px). Its left edge can be **dragged** from 420 px to 60% of the window (owner, 2026-12-30); a double click goes back. Kept for each theme. Nothing about the page's size is fixed in the program: a theme sets it, and the launcher makes the pictures to fit (`Grip`, `GamePage` in the theme guide). The trailer on it is 16:9, at most 55% of the window's height, the logo at most 300 × 130 px. In a narrow window the bar's search box gets shorter, then the whole bar smaller. 16 px from the window edges, slides in from the right in 500 ms (ease).
- At the same time the covers glide to their new places in 500 ms (ease), and the bottom bar re-centers in the space left. Nothing jumps.
- Clicking another game while it is open changes the panel, with a 450 ms picture fade. Hover does not change it.
- Close with the X or Esc. Everything glides back and the same game stays selected.

## 5. Glow, full screen
![Glow full screen](shots/03-glow-full-light.jpg)
- The sharp background picture fills the screen, fading to dark towards the bottom. One row of 210 px covers at the bottom, 26 px apart. Button hints bottom right.
- The search bar is hidden in full screen in the mockup. The app needs search here too, with an on-screen keyboard for controllers (proposed).

**The light around the selected cover** is built only for full screen. All three start with a glow behind the cover, made from the **cover's own blurred colors** (30 px blur, saturation 190%, brightness 125%; grows 80% to 112% to 104% in 900 ms), and a **sheet of light** that crosses the cover once, diagonally, in 850 ms after 120 ms. When selection leaves, the light fades in 220 ms.

**Light (default, owner likes it very much)**
![Light frames](shots/a1-border-light.jpg)
1. 0 ms: two white sparks appear at the bottom center.
2. They race up both sides at once and meet at the top center at **680 ms**, curve (0.62, 0.02, 0.18, 1). Each has a tail 46 degrees long.
3. Behind them the rim stays lit: 3 px wide, 7 px outside the cover, corners 18 px. Its color is **taken from the cover right next to it** (blurred cover, saturation 260%, brightness 170%), so the bottom can be green while the top is blue.
4. The sparks fade between 660 and 1000 ms.
5. From 800 ms one soft highlight keeps circling the rim, one round in **5.5 seconds**.

**Spill** (owner also likes it: the bigger cover and the smoothness)
![Spill](shots/03-glow-full-spill.jpg)
![Spill frames](shots/a3-border-spill.jpg)
No line. The cover grows to 112% and its colors light up the area around it (58 px blur). The others go to 42% brightness and step 16 px aside in 450 ms.

**Combined**
![Combined](shots/03-glow-full-combined.jpg)
![Combined frames](shots/a9-border-combined.jpg)
Spill's bigger cover, dimmed neighbors and room light, with Light's rim racing around the bigger cover.

**Settings choice (owner):** Light, Spill or Combined. In the mockup the yellow buttons switch between them. Lock was rejected.

**Opening a game: pop-up from the bottom**
![Pop-up open](shots/04-glow-full-open.jpg)
![Pop-up frames](shots/a6-glow-full-popup.jpg)
Full width, up to 88% of the height, rises from below the screen in 600 ms (ease) while the screen behind darkens to 60% black in 300 ms. Closing slides it down in 300 ms.

## 6. Names
![Names](shots/07-names.jpg)
- Big names on the left, each with the **game's icon** beside it. Name size: 3.3% of the window width, 28 to 50 px (full screen 4.4%, 40 to 76 px), bold, tight letter spacing.
- The selected name is white, moves 16 px right (spring, 350 ms) and shows its hours below. The others are gray with icons at 60%.
- The game page **fills the whole window behind the names**. The list sits on a dark panel that fades out to the right.
- **Hovering a name changes the page behind it. No click.** The picture cross-fades in 600 ms, and the trailer starts 1 second later.

**Names hide and return**
![Names hidden](shots/08-names-page.jpg)
![Hide frames](shots/a8-names-hide.jpg)
- When the mouse leaves the list to the right, list and top bar slide away in 550 ms (ease). The trailer has the whole window. Play is bottom left, quiet buttons bottom right.
- A small "Games" tab stays at the left edge.
- They slide back when the mouse is within 5% of the left edge, the tab is clicked, or left is pressed on keyboard or controller.
- Clicking a name, or A / Enter, hides the list and puts focus on Play. B or Esc brings the list back.
- Scrolling down shows the description over a dark background:
![Description](shots/09-names-about.jpg)

**Hover is instant, everywhere** (owner, 2026-12-28: a delay before the launcher notices the mouse is "so annoying"). In every theme and mode, the game under the mouse is selected at once, on each game the mouse passes. No rest timer.

**One exception, Names only: moving sideways to the page**
![Triangle rule](shots/10-names-hover-triangle.jpg)

When the mouse goes from a name towards the page, it crosses other names. Those must not take over.
1. Remember where the mouse was up to **120 ms** ago (point A).
2. Draw a triangle from A to the top and bottom of the list's right edge.
3. The mouse is **aiming at the page** only if it is inside that triangle, moved at least 3 px right, and moved **more sideways than up or down**: keep the current game.
4. If it stops on another name while aiming, change **120 ms** after the last movement.
5. Otherwise change immediately.

Full screen uses the same layout with larger names:
![Names full screen](shots/15-names-full.jpg)

## 7. Slices (full screen only)
![Slices](shots/05-slices.jpg)
- Every game is a full-height strip of its cover, at least 58 px wide with 4 px gaps, at 50% brightness. The name runs up the strip in condensed bold.
- The selected strip opens to show the whole cover (width = 2/3 of the height) in 550 ms (ease), at full brightness. A small accent label at its bottom shows the hours. The cover picture itself never changes size.

**Opening a game: it widens, it does not zoom**
![Slice frames](shots/a7-slices-open.jpg)

760 ms, curve "widen". The slice already fills the screen from top to bottom, so **only left and right move**.
1. The slice's left edge travels to the left of the screen and its right edge to the right of the screen, both arriving together.
2. The other slices are **pushed out** by those edges at the same speed. They are not covered and not darkened.
3. The game page is already in place behind, at its final size, and is uncovered as the slice widens. **Nothing scales.**
4. The cover stays exactly where it was. Its left and right sides soften (0 to 18% by 30% of the time), then it dissolves into the page picture, gone by 85%.
5. The logo fades up 18 px from 60% of the time, and Play and the buttons from 70%.
6. The trailer starts 1 second after opening.

Closing plays the same thing backwards in 560 ms, ending on the same slice.
![Slices page](shots/06-slices-open.jpg)

## 8. Search, sort, favorites, hidden
![Search frames](shots/a5-search.jpg)
- Typing anywhere in normal mode starts searching at once.
- A click on the search box shows the text cursor in it (owner, 2026-12-30: a click did nothing). A text field that is taken away while it is written in gives the keyboard back, so typing searches again.
- The list never refreshes:
  - games that stay **glide** from their old place to the new one in 520 ms (ease), above the others
  - games that leave fade out and shrink to 86% where they stood, in 240 ms
  - games that come back fade in from 86% in 380 ms, after 90 ms
- Typing fast must work: each new movement starts from where things are at that moment.
- Sorting, Favorites, Hidden, and adding games move the same way. New games rise 60 px into place in 700 ms (spring).
- Sort: last played (default), name, playtime. Last played: every game that was played comes before those that never were; among those, the newest added first (2026-12-29; before, a game added today came before one played last month).

## 9. Pop-ups and launch
| Add games | Settings |
|---|---|
| ![Add games](shots/11-add-games.jpg) | ![Settings](shots/12-settings.jpg) |

| Edit: art | Edit: music | Volume slider |
|---|---|---|
| ![Edit art](shots/13-edit-art.jpg) | ![Edit music](shots/16-edit-music.jpg) | ![Volume](shots/17-volume-slider.jpg) |

- **Music, Trailers and Small sounds** (Settings > Music and trailers) are each Off, Window, Full screen or Both (owner, 2026-12-30).
- In normal mode a pop-up grows out of the button that opened it, from 20% size to full in 550 ms (spring), and shrinks back in 300 ms; the screen behind darkens to 60% black in 300 ms. In full screen it rises from the bottom in 600 ms (ease). A click outside, the X, Esc or B closes it.
- **Add games** lists everything found. "Ready" games need nothing. "Not sure" games come first and must be answered. The button says "Choose for 2 more", then "Add all 5". Rows rise in one after another, 120 ms apart.
  - Added while building (proposed): pointing at "Ready" or "Not sure" shows **Leave out**, and a game left out is not offered again. The bottom of the pop-up, always in view, holds the game folders (click to take one off), folders found on this PC to add with one click, and "Choose a folder". The Add games button in the bar shows how many new games wait.
  - Dropping an exe, shortcut, Steam shortcut or game folder adds it at once and selects it; an unsure one opens the pop-up; a folder with several games in it becomes a game folder. A short message says what happened.
- **Edit** (owner; it replaces "Change art") is one pop-up titled "Edit <game>" with tabs **Background, Cover, Logo, Music**. Art tabs show the **real pixel size** under each picture; the chosen one has an accent outline.
  - Added while building (proposed): "Choose your own" or a dropped picture; and at the bottom of the pop-up "Which game is this on Steam?", for games without a sure match or with a wrong one.
- **Music tab:** a search box already filled with "<name> main theme" (owner, 2026-12-29; it was "soundtrack") that searches on opening; typing anything else works too. Results show picture, title, channel, length and views, everything YouTube returns. **Listen** plays one inside the pop-up (the trailer pauses; closing stops it). **Download** saves that one as the game's music, and the pop-up shows which is chosen.
- In the mockup the search is real and the download is faked. The app uses yt-dlp for search and download, and plays the audio itself.
- **Launch:**
![Launch](shots/14-launch.jpg)
  The game's picture fills the screen (from 118% to 100%) and the logo grows in from 80%, in 1.1 seconds. The picture stays until the game's window is there (owner, 2026-12-30), then both fade and the launcher closes. Esc or B goes back to the library while the game goes on opening.

## 9b. Settings and customization
The owner asked for more settings, more customization and more of everything. Everything marked here beyond the mockup is **proposed**: build it, keep each default equal to the mockup, and show the owner.
**No explanations on the screen; things that belong together stand together, and names say what they do** (owner, 2026-12-29). A drop-down is a real menu over the page, it never pushes lines apart.
One pop-up like today's, with sections down the left side. Every change shows at once, no Save button. Each section has "Reset to default".

| Section | Settings (default) |
|---|---|
| Look | theme for normal mode (Glow) and for full screen (Slices), each a drop-down list (owner); full screen border: **Light**, Spill, Combined (owner); accent color from each cover (on) or one fixed color; cover size in the grid (172 px) and row (210 px); names under covers (on); hours under covers (on); background blur strength (50 px) and darkness (72%); interface size 80 to 150% (100) |
| Motion | animation speed 50 to 150% (100); reduce motion (follow Windows); cover shine sweep (on); circling highlight (on); camera softness (mockup value) |
| Sound | trailer volume and mute (muted); game music (on) and volume (30%); interface sounds for moving and opening (off) |
| Trailers and music | trailers on; delay before a trailer starts (1 s); keep on disk or stream; download all; per-game on/off lives on the game; full screen: music (on) and trailer (off) of the game that is only rested on |
| Library | game folders (add, remove, rescan); ignored folders and exes; check for new games at start (on); hidden games; default sort; custom collections shown as filters; Playnite playtime copy |
| Art | SteamGridDB key; preferred source per picture kind; refetch missing art; refetch all; storage used and clear cache |
| Controls | change keys and controller buttons; button icons: automatic, Xbox, PlayStation; repeat delay (380 ms) and speed (90 ms); vibration (off) |
| Backup | see section 10, Backups |
| Storage | see section 10, Storage |
| App | start with Windows (off); start in full screen (off); open in full screen when a controller is pressed (off); tray icon (off); what happens while a game runs (close, owner) ; data folder; back up and restore the library; check for updates; about, "Made with Slint", licenses |
| Themes | list of installed themes with preview; add from a zip or folder; open themes folder; reload; "How to make one" opens a folder holding one file to give an AI (guide and the launcher's theme files) and a starter theme |

Added while building (proposed): Settings also has "Speed of movements" 50 to 150%, "Scrolling" Soft, Normal or Quick, the light that crosses the cover (**off**: in the mockup the cover hides it, so off is what the mockup shows), and which source comes first for covers, backgrounds and logos once a SteamGridDB key is there. "Back up" makes one zip without trailers and prepared copies; "Restore" puts what it replaces into the folder `replaced`. Answers that delete something are asked twice ("Really?").

**Edit a game** also gets (proposed), as a further tab "Game": name, exe to start, launch arguments, run as administrator, working folder, hours played correction, collections, trailer and music on/off, open folder, remove from library (never deletes game files), delete the game (asks first, section 10).

## 9c. Being an app (proposed unless marked)
- Built: the exe is its own installer. `release.ps1` makes `dist\Gameluncher-Setup.exe` with all files inside; started under that name, or without its files beside it, it installs into `%LOCALAPPDATA%\Programs\Gameluncher`. `--uninstall` asks, asks again about the library (No is the default) and touches nothing it did not make. Not signed, so Windows warns the first time.
- Updates (owner, 2026-12-29): from the releases of the GitHub repository named as `repository` in Cargo.toml, looked for at the start and every 6 hours. **Update** in the bar downloads the new version while the launcher goes on; its installer then closes the launcher, takes its place and opens it again. The version before and the downloaded installer are deleted. If something fails, the old version stays and comes back. A new version is used only if its SHA-256 matches the one GitHub gives.
- The repository is public: files of a private one can only be downloaded by people who were invited (owner: private only if friends can download without that).
- One `.exe` with its own icon, an installer for one user without administrator rights, and an uninstaller that asks before removing the library.
- Only one copy runs; starting it again brings the window forward.
- Remembers window size, position, mode, theme and the selected game.
- Correct at any window size from 900x600 to 4K, any Windows scaling, several monitors, any refresh rate. Movement is timed in milliseconds, never in frames.
- First run: choose game folders (common ones suggested), scan, answer "Not sure" games, optionally add the SteamGridDB key and copy Playnite hours. No folder is assumed.
- Drag and drop an exe, shortcut or folder anywhere. A game can also be started from a jump list on the taskbar.
- A log file in the data folder; after a crash the next start offers to open it. No telemetry.
- Text kept in one place so other languages can be added; English first.
- Empty library, offline, and first-download states are designed, not blank.

### Controls
| | Controller | Keyboard |
|---|---|---|
| Move | D-pad or left stick, one direction at a time; repeats every 110 ms after 380 ms | arrows |
| Open / press | A | Enter |
| Back | B | Esc |
| Favorite | X | |
| Search | Y | type |
| Full screen on/off | View | F11 |
| Settings | Menu | |
| Jump 5 games; open game: the one before or after; pop-up: next section or tab | LB, RB | Page up, Page down |
| Scroll an open game's description | right stick | wheel |
| On-screen keyboard: delete, space, done | X, Y, View or Menu | |

Changed by the owner, 2026-12-29 ("rework the buttons for a typical user"): Y was full screen and View was search.

- Moving goes to the nearest item in that direction. Items in line with the current one come first, by distance. Without that rule, down in Names skipped games.
- In an open game, down past the last button scrolls the description, and up scrolls back.
- After closing anything, focus returns to the same game.
- Show button icons for the controller being used (Xbox or PlayStation style).

## 9d. Every animation and movement in one place
ease = cubic-bezier(.2,.9,.25,1). spring and widen are defined in section 3. "Fast" = while moving fast (section 3, Holding a button).

| What | From, to | Time and curve | Fast |
|---|---|---|---|
| Background picture change | cross-fade | 600 ms | 250 ms |
| Grid cover selected (normal) | scale 1 to 1.055, shadow to game color | 350 ms spring; shadow 300 ms | 120 ms |
| Side panel in and out | from 100% + 24 px right | 500 ms ease | |
| Grid and bottom bar making room | old place to new | 500 ms ease | |
| Panel picture on another game | fade | 450 ms | 120 ms |
| Full screen row, neighbors step aside (Spill) | 16 px | 450 ms ease | 120 ms |
| Full screen cover grow | 1 to 1.055, Spill 1.12 from bottom (85%) | 450 ms spring | 120 ms |
| Spill dimming | 100% to 42% brightness, 70% saturation | 350 ms | 100 ms |
| Light bloom | scale .8, 1.12 at 45%, 1.04 | 900 ms ease | 180 ms |
| Sheet of light | crosses once | 850 ms after 120 ms, cubic-bezier(.4,0,.2,1) | 220 ms, no wait |
| Rim race | 0 to 181 degrees both sides | 680 ms cubic-bezier(.62,.02,.18,1) | 160 ms |
| Sparks | full to 66%, then fade | 1 s linear | 240 ms |
| Circling highlight | one turn | 5.5 s linear, forever, from 800 ms | from 200 ms |
| Light leaving | fade | 220 ms | 100 ms |
| Glow full screen pop-up | from below the screen; backdrop to 60% | 600 ms ease; 300 ms | |
| Slice selected | 58 px min to 2/3 of height | 550 ms ease | 320 ms cubic-bezier(.3,.6,.4,1) |
| Slice brightness | 50% to 100% | 400 ms | 100 ms |
| Slice hours label | fade in | 300 ms after 300 ms | 100 ms |
| Slice opening / closing | widens to the screen, section 7 | 760 ms widen / 560 ms back | |
| Name selected | 0 to 16 px right, gray to dark | 350 ms spring; color 200 ms | 120 ms; 80 ms |
| Name hours line | height 0 to 28 px | 300 ms ease | 100 ms |
| Names list hide and show | slides off left | 550 ms ease, fade 400 ms | |
| "Games" tab | slides in | 400 ms ease after 200 ms | |
| Game page controls (Names, Slices) | rise and fade | 600 ms ease after 120 ms | |
| Trailer | picture, then video fades in | after 1 s, 900 ms | loads only after 200 ms rest |
| Sound button to slider | 48 to 196 px | 300 ms ease; slider fades 200 ms | |
| Search, sort, filter: stays / leaves / returns | section 8 | 520 ms / 240 ms / 380 ms after 90 ms | |
| New game arrives | 60 px up, 85% size | 700 ms spring | |
| Pop-up (normal mode) | from its button at 20% | in 550 ms spring, out 300 ms ease | |
| Button pressed | scale .97 | | |
| Launch | picture 118 to 100%, logo 80 to 100% | 1.1 s ease, leave at 2.2 s | |

**Camera (all scrolling caused by keys or controller).** Critically damped spring: `v += (W*W*(target - pos) - 2*W*v)*dt; pos += v*dt` with W = 11, sub-steps of at most 8 ms. Position and speed **carry over** when the target changes. Margin m = max(0, min(35% of the view, (view - item)/2)); the target moves only when the item is closer than m to an edge; clamp to the ends and zero the speed there. The mouse wheel or a click cancels it. Moving the mouse alone never moves the camera.

**With the mouse the list never moves by itself** (owner, 2026-12-29). The middle part of the screen is only for keys and controller. When something changes, the list moves only if the selected game went out of sight, and then no further than needed. When the side panel or the window's width changes the number of columns, the list goes exactly along with the selected cover, so that stays where it is on the screen and closing brings everything back to where it was (`Camera::go_along`).

## 10. How it works inside

### Finding games
1. The owner picks game folders once. Steam's library files are read as well.
2. Look at every exe inside each subfolder. Ignore installers and helpers: names with unins, setup, redist, vcredist, vc_redist, dxsetup, dxwebsetup, dotnet, physx, crash, crs-, prereq, quicksfv, rapidcrc, createdump, language changer, notification_helper, steamshim, cef/webhelper.
3. Score the rest: name close to the folder name, near the top of the folder, known engine layout. **Never use "the biggest exe"**: in Deltarune and Stardew Valley that is an installer.
4. Unreal games have a small exe at the top and a big "-Shipping" exe deeper. Use the small one.
5. One clear winner: Ready. Close scores, two copies, or two games in one folder: Not sure, and ask.
6. Name: use a Steam id file in the folder if there is one, otherwise clean the folder name (drop versions, "AnkerGames", "Incl.ALL.DLC", dots, "(2)", and names of groups at the end such as "Kryoto"). If Steam has no game of that name, try again without the last words (not when the name has a ":", which no folder name can have); only an equal name counts.
7. Match on Steam only when the cleaned names are equal; the exact spelling wins ("OneShot" before "One Shot"). Several matches: ask. An id found in the folder that Steam does not know is made up: match by name instead (Fae Farm). "OneShot" returned *OneShot: The Pancake Episode* first; the right one is id 420530.
8. Check folders again at each start and offer new games.

**Test it against the owner's real folders** (`C:\Games`, `D:\Games`, `F:\Games`, 32 subfolders). Special cases:
| Folder | Expected |
|---|---|
| Stardew Valley (D: and F:) | one game, ask which copy |
| Baldur's Gate 3 | ask: bg3.exe or bg3_dx11.exe |
| The.Messenger.v2.0.2.4 | two games: The Messenger and The Wandering Village |
| Factorio | bin\x64\factorio.exe, not Win32 |
| Elden-Ring-AnkerGames | not sure: eldenring.exe, start_protected_game.exe, and a co-op mod is installed |
| Riot Games | League of Legends, not sure |
| Mad Max | AVAMain.exe, whose name does not match |
| Palworld | the Xbox/PC Game Pass kind (WinGDK) |
| OneShot | oneshot.exe, right Steam id |
| Petit Planet | not on Steam: exe icon plus other sources |
| Minecraft mods, Recomp Library | no exe near the top, ignore |

### Art
| Kind | Best size found (27 of the owner's games) | Source |
|---|---|---|
| Cover | 600x900 for all | Steam; SteamGridDB goes to 660x930 |
| Background | 3840x1240 for 23, 1920x620 for 4 | Steam |
| Logo | 1280 wide for 22, small for 1, none for 4 | Steam, then SteamGridDB |
| Icon | 256x256 for all 18 tried | inside the exe |
| Trailer | all, up to 1920 wide | Steam |

- **Compare real pixels and pick the best for the job.** The owner warned that SteamGridDB (they have an account) is often poor for full screen backgrounds, so it never wins there just by being present.
- Steam screenshots are also offered as backgrounds.
- Never enlarge a picture and call it sharp. Only Real-ESRGAN may make one larger, see below. When a game opens big, use the background, not the cover.
- Keep originals on disk. Load smaller copies sized for the screen.
- No picture anywhere: use the exe icon on the accent color, and let the owner drop in their own.

Addresses that worked on 2026-12-28, none needs a key:
- Search: `https://store.steampowered.com/api/storesearch/?cc=us&l=en&term=NAME`
- Art and trailers: `https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json=...` with `include_assets`, `include_trailers`, `include_screenshots`
- Pictures: `https://shared.akamai.steamstatic.com/store_item_assets/` + `asset_url_format` with `library_capsule_2x`, `library_hero_2x`. If missing, try `steam/apps/ID/library_600x900_2x.jpg`, `logo_2x.png`, `logo.png`
- Trailers: `https://video.akamai.steamstatic.com/store_trailers/` + `cdn_path` (HLS H.264, or DASH)
- Description: `https://store.steampowered.com/api/appdetails?l=english&appids=ID`. Pictures are AVIF, videos WebM, often MP4 too. Turn it into our own headings, text, lists, pictures and videos. Never run Steam's page code.
- SteamGridDB: `https://www.steamgriddb.com/api/v2`, needs the user's own key.

IGDB was left out: it needs a secret that cannot safely ship inside a shared app.

**Blurry pictures** (owner, 2026-12-29): Real-ESRGAN, model `realesrgan-x4plus`, on the player's graphics card, about 2.4 s for a picture. Chosen after comparing: the anime model made faces look like plastic. "Sharpen this cover" and "Undo sharpening" in Edit for one picture; Settings > Pictures does all covers under 900 px high and backgrounds under 80% of the screen's height, by itself if turned on (off). The original is kept as `before-*`. Edit always says whether the picture in use is sharpened, from which size to which, and Settings how many are; "Undo all" there brings every original back (owner, 2026-12-29: it was not clear what was sharpened, and whether for one picture or all).

### Playing
1. Launch animation, start the game.
2. The interface **exits completely**. A tiny watcher without a window stays (proposed).
3. The watcher counts time while any program from the game's folder is running. This covers games that start a second exe, and Steam games.
4. When the game's **window** is gone, the launcher opens again on that game's page, about a second later (owner, 2026-12-30: it took 8 seconds and more). Programs of the game that still end are waited for in the background; only then the time is counted and the saves are backed up. A window without a title bar that does not cover the screen is a loading picture, unless it stays for 4 seconds. A small window that was there under 30 seconds can be a launcher: 4 seconds are left for the game to follow it.
5. If nothing starts within 60 seconds, come back and say so.

**Play stats** (owner, 2026-12-29): on the game page above the description: played in total, last played, times played, usually, longest, and bars for the last 12 weeks, or 12 months for what goes back further. Pointing at a bar says how much. Every session is kept in the library. Older ones come from Playnite's add-on GameActivity, read only; sessions that begin within two minutes of each other count once.

### Downloads and other work
A card at the top right for each thing that is downloaded or worked on (owner, 2026-12-29): what, how much of how much, a bar. Its second line says what is happening now (owner, 2026-12-30): for trailers and music the game, then "Trailer" or "Music" with what it does (looking, searching, waiting for YouTube) or the amount and speed. It belongs to no menu, so it stays when one closes. At most three, the rest is counted. Nothing under 400 ms shows. (`src/progress.rs`)

### Backups
Owner, 2026-12-29: saves and library, on this PC and in the player's own Google Drive. (`src/backup.rs`)
- **Ludusavi** finds the saves (26 of the owner's 38 games, 477 MB, 17 s); the last 5 of each game stay. **rclone** copies to Google Drive.
- **A save folder chosen by hand** (owner, 2026-12-30), for games whose saves it does not find: in Edit > Saves, paste a folder or browse to one; games with "No saves found" also offer it in Settings > Backup. It is backed up, synced and restored like any other. Folders that hold much more than one game's saves are refused, and nothing in a chosen folder is ever deleted with a game. On a second PC the folder is chosen there too. Found on the owner's PC without saves although they exist: BOOST VECTOR EX, Moon Sweepers, Fae Farm, tModLoader, One-armed cook.
- After every game and when the launcher closes, once turned on (off). The library as one zip a day, the last ten stay.
- **On this PC by default; online is off and turned on per game** (owner, 2026-12-29). Each time such a game closes, its copy in Google Drive is replaced by the newest one (rclone `sync` of that one folder; what it replaces stays 30 days in Drive's trash). Nothing is sent for a game that has no backup on this PC. Games that went online by themselves before count as "This PC", and say so even while an old copy is in Drive; that copy stays until the player deletes it.
- **The same save on every PC** (owner, 2026-12-29): for games set to Google Drive, Drive is asked at the start and every 5 minutes. A newer save from another PC takes the place of the one here, which is kept. If both PCs were played since they last agreed, nothing is replaced: the player chooses, and the other save stays in the list. **Nothing of this happens while any game runs.** Pressing Play while a newer save is on its way waits for it, 15 seconds at most.
- **"Save current state"** (owner, 2026-12-29): the player names it, any number, in `backups/named`, on this PC only. No automatic backup and no "Delete its backups" touches them.
- **A small cloud on each game's page, beside the playtime** (owner, 2026-12-29): a tick for "In Google Drive", an X for not, with the reason in two or three words; the X is red when something should be there and is not. A click opens **Edit > Saves**: what is backed up where and when, whether this game goes to the PC and Google Drive, only the PC, or never, going back to an older save, and deleting its backups here or there.
- What is known about each game is in `backup.json`. Two entries of one game share their saves; the stricter choice counts. "This PC" and "Never" leave what is already there.
- Going back to an older save: what it replaces is first kept in `before-restore`; if that fails nothing is replaced. An "Undo" button then brings it back.
- Settings > Backup lists every game with the same choice, those in the same place together.
- Google asks on its own page. The launcher only sees files it made itself. The answer is kept by Windows, never in our files. The owner's Google ID and secret are built into the app, so everybody only presses **Sign in** (owner, 2026-12-29). `release.ps1` reads them from where this PC's launcher keeps them; they are never in the repository. A build without them asks each player for their own: paste client ID and secret, press **Connect**, no Enter. The launcher asks Google whether the two are right. If so the boxes turn into a line "They work", the browser opens for the account, and the line says "Connected" only after Google Drive itself answered. If not, it says which one is wrong. A button opens a step by step page (`docs/google-id.html`).
- Removing the launcher together with the library forgets the Google sign-in, but leaves the folder `backups`.
- While a backup goes to Google Drive a small cloud shows at the top right; it turns into a tick when it is there, or says that it did not get there.
- **The launcher deletes nothing in Google Drive by itself**: an empty new PC must not empty the only copy. Only the player does, asked twice: "Delete with all saves" below, and "Delete its backups" in Edit > Saves, which also sets that game to "This PC".

### Storage
Owner, 2026-12-29. Settings > Storage shows what each game, trailer and music file takes, and the room on each drive with a game folder. (`src/manage.rs`, `src/app/storage.rs`)
- **Delete a game:** only its own folder directly inside one of the player's game folders, never another game's files. Asks first: keep the saves (backed up first) or delete them too, with their backups here and in Google Drive. Steam games are handed to Steam.
- **Move a game** to another game folder. Across drives it is copied, compared, and only then removed.
- Trailers and music can be deleted per game or all at once, and are not fetched again by themselves.

### Decided, not built yet
Owner, 2026-12-29. Move each point to its own section once it is built.
- **Stores:** connect Steam, Epic, GOG and others. Games that are owned but not installed never show in the library, only on a page of their own, "Install games", with darkened pictures and a search. Sign-in is on each store's own page in a small window, kept by Windows.

### Tools of others
yt-dlp, Ludusavi, rclone and Real-ESRGAN are downloaded from their own pages, after a click that says so. The last three always in one tested version, checked by SHA-256. (`src/tools.rs`)

### Music
- While a result is listened to, a bar under it jumps anywhere in the song, with Pause, back and on 10 s (owner, 2026-12-29).
- All songs are about equally loud (owner): the loudness is measured once per file and louder ones are turned down to -22 dB.
- **YouTube** shuts the door ("confirm you're not a bot") after about five questions within 20 seconds, for about 40 seconds. So: questions at least 5 s apart; a song is fetched once (`cache/songs`, a week) and listening again or choosing it asks nothing; when told to wait, wait 45 s and try again, twice; offer a newer yt-dlp only when GitHub has one. Never get around the check.

From YouTube (owner), using the separate tool yt-dlp, which the launcher offers to download the first time (never silently). Search with `ytsearchN:`, save audio only, keep one track per game, loop it softly, fade out when a game starts. This breaks YouTube's rules and can stop working, so it stays optional.
- Music is silent while the trailer's sound is on, and in a minimized window.
- "Download all" takes the first result only if its title has the game's name in it and it is between 1 minute and 2 hours long; other games get none.

### Trailers
Use the full trailer with sound: `trailers.highlights[].adaptive_trailers` (HLS H.264). The `microtrailer` files are 6 seconds with **no sound**; do not use them. Never start loading a trailer while the player is still moving.
- Names decide which one: gameplay first, then launch, official; review quotes and updates last.
- A kept trailer is the same small files from Steam (1080 lines, about 100 MB), handed to Windows' player by a tiny server inside the launcher that only this PC can reach.
- One video player does everything: the trailer, and once that is scrolled away, the description's video in the middle of the window. A second player would cost 85 MB.
- Steam's description pictures are AVIF; Windows decodes them.

### Data
In the user's app data folder: one library file (saved safely, one backup), one settings file, folders for art, trailers, music and themes. SteamGridDB key in Windows' credential store. Playnite playtime is copied **once, read only; Playnite is never changed**. Its data is in `%APPDATA%\Playnite\library`.

### When things go wrong
- Offline: library and Play work, art waits.
- Drive or folder missing: keep the game, mark it "Can't find it", offer to locate it.
- Failed download: only that item offers retry.
- Broken theme: say what is wrong and use Glow.

## 11. Technology
**Pure Rust with Slint** (owner chose pure Rust; Slint is proposed). Checked: Slint 1.19.1, `slint-interpreter` loads `.slint` files while the app runs, which is what lets other people make themes. Free for desktop apps that say they use Slint, so Settings shows "Made with Slint". **License: GPL 3** (owner, 2026-12-30), for the launcher and for its use of Slint: Slint's free license for closed apps does not allow one that lets others write themes in its language. The owner also accepts that the Google ID and secret inside the installer can be read. Slint has official video and wgpu examples. Controllers: `gilrs`.

**Theme = a folder:** `theme.json` (name, maker, version, modes, how a game opens), `theme.slint` (layout, colors, motion), pictures and fonts.
- The app gives every theme the same data and actions. Themes only decide look and movement.
- Glow, Slices and Names load the same way as anyone else's theme, so each is an example to copy.
- Themes cannot start programs. Refuse files and links outside the theme folder. (built: `src/app/themes.rs` reads every `.slint` file before loading it)
- Only the two chosen themes stay loaded. `preview.jpg` in the theme folder is its picture in Settings.

Hard parts in Slint. All proven in step 0 (the trailer streamed straight from Steam, with sound) except listening to YouTube audio and the hover triangle:
- blur and color boosts: make these pictures once in Rust and save them
- the lit rim: a prepared blurred cover shown through a ring, with an animated conic gradient
- the spring curve and gliding lists: may need positions worked out in Rust
- trailers: decode with Windows' own video decoder (check that it plays Steam's HLS with sound) and hand frames to Slint
- listening to a YouTube result inside the app: Slint has no web view, so play the audio stream that yt-dlp gives
- the camera spring and hover triangle are plain Rust; keep them in the app, not in themes

Suggested crates (proposed, check current versions): `slint`, `slint-interpreter`, `gilrs`, `serde`, `serde_json`, `ureq` or `reqwest`, `image`, `windows`, `keyring`. Use git from the first commit.

## 12. Order of work
**Targets on the owner's PC** (RTX 3060 Ti, 1920x1080, 165 Hz, Windows 11), measured in step 0 on 2026-12-28 with `gameluncher --proof`:

| What | Target | Measured |
|---|---|---|
| Late frames during animation | under 1 in 100 | holding a direction: grid 0.2%, light border 0.0%, slices 0.4%; slice opening 1.0%; trailer 0%. Search 1.2%, switching screens 2.1 to 2.7% (see below) |
| Memory, 50 games open | under 200 MB | 145 to 168 MB (199 for a moment while starting) |
| Memory, trailer playing | under 300 MB | 234 MB |
| Memory while playing a game | under 15 MB, processor near 0% | 1.8 MB, empty stand-in; measure again with the real watcher |
| Opening the launcher | under 1 second | first picture 0.54 s, all covers 0.99 s |
| Scanning the 32 folders | right exe or "Not sure", never a wrong "Ready" | passed (test `the_owners_games`) |

**After step 4** (two full runs, 2026-12-28, all three themes): holding a direction 0.1 to 1.1% late, slice opening 0.0 to 0.2%, trailer 0.0 to 0.1%, pop-up 0.5 to 0.7%, side panel 0.5%, Settings, Edit and Add 0.4 to 0.5%. **Still above the targets:** search 2.7 to 3.7% on the first letters (Names 1.2 to 2.5%), changing screen or theme 0.6 to 2.7% with one picture of about 50 ms when entering full screen, and memory with a trailer in Names 307 to 341 MB (Slices 259 to 283). First idea for the memory: all three themes stay loaded at about 30 MB each, only the two chosen ones are needed.

**After step 8** (the release build, 2026-12-28): holding a direction 0.0 to 0.2% late, slice opening 0.8%, trailer 0.1%, search 0.3 to 1.9% and pop-up 0.3 to 2.3% over three runs (two of three under 1%), side panel 0.0 to 1.3%, Settings, Edit and Add 0.9%. **Still above the target:** changing screen or theme 2.4 to 3.3% (one picture of about 60 ms), and a single picture of about 26 ms on the first letter of a search. First picture 0.47 to 0.69 s, all 50 covers 1.33 s. Memory with 40 real games: Glow 157 to 182 MB, with a trailer 254; Names, which always has its page open, 213 to 262, with a trailer 290. `--proof` shows more because it loads all three themes. The real watcher: 0.1 MB, 125 ms of processor time in its first 4 seconds.

**How the first-use stutters went away:** Skia writes its graphics programs as text while it draws, and Windows took 30 to 100 ms to make each. `src/programs.rs` answers that call from saved results, shipped in `src/programs.bin`. New ones are added to `programs.bin` in the data folder. After visual changes or a Slint update, walk through every screen and append that file to the shipped one.

**In themes, everything outside the window must be `visible: false`.** Slint does not draw it, but still walks through all its parts on every picture: it cost 1 ms of the 6 ms there are.

**Slint's accessibility is switched off** (Cargo.toml). With it on, Slint rebuilt its screen reader tree on every movement, 5 to 10 ms each time, whenever any program on the PC asked for it: 20 to 47% late frames. The cost is that screen readers cannot read the launcher.

0. **Proof (done 2026-12-28, passed).** One window, 50 covers, a theme loaded from a file, the full screen light border, the gliding search, holding a direction with the gliding camera, the slice widening, one trailer with sound. Measure every target. **If Slint misses them, stop and talk to the owner.**
1. App skeleton: window, data folder, settings, single instance, logging. (done 2026-12-28; data is in `%APPDATA%\Gameluncher`, or the folder in `GAMELUNCHER_DATA`)
2. Scanning, adding, library, search, Steam, drag and drop, first run. (done 2026-12-28; the owner's folders give 30 games, 4 of them "Not sure", plus 10 from Steam)
3. Art and the Edit pop-up. (done 2026-12-28, 38 of the owner's 40 games matched by themselves; the Music tab comes with step 6, the Game tab with step 7. SteamGridDB is written but not tested: it needs the owner's key)
4. Glow, then Slices, then Names; full screen; keyboard, mouse and controller. (built 2026-12-28; the owner still has to judge the motion, a real controller is not tested, and a few long descriptions break their lines a little differently from the mockup)
5. Play, watcher, playtime, Playnite copy. (built 2026-12-28; the Playnite reader found 30 games in a copy of the owner's library, 21 with hours. Playnite must be closed while its hours are copied)
6. Trailers with sound, descriptions, music search, listening and download. (built 2026-12-28; **yt-dlp itself is not tested**: it is not on the owner's PC, a stand-in answered instead)
7. All settings and customization (9b), app behavior (9c). (built 2026-12-28; **not tested by hand yet**: a real controller with vibration and changed buttons, the tray icon, starting with Windows. All text is still in the code where it is used, not in one place for translation)
8. Theme guide, installer, updates, polish. (built 2026-12-28: `docs/theme-guide.txt`, whose example a test loads as the starter theme; `release.ps1`; install, update over a running launcher and removal tested in a throwaway folder. The first release is 0.2.1, published on the owner's word, 2026-12-30. Open: an update from one real release to the next)

Each step ends with something the owner can open and try, committed in git. Compare each screen with its picture in `docs/shots/`, and each movement with the mockup, before calling it done. The mockup is done only when the owner says so: motion is judged by eye, so show it, do not just report numbers.

**Never let a `FocusScope` over the window take clicks** (`focus-on-click: false`): it swallowed the first click whenever another window had the keyboard. **Pop-ups keep their size** while they are open: one that shrinks moves away from under the mouse, and the next click closes it.

## 13. Still open
1. **Which full screen border is the default:** Light until the owner picks. All three are a setting.
2. The proposed settings and app behavior in 9b and 9c: build, show, let the owner change them.
3. Ideas not asked for yet, ask before building: Xbox and Riot auto-detection, achievements.

Not tested in the mockup: a real controller. Fake in the mockup: playtimes, scanning, downloads, the Playnite copy, game music playing, dropping files, search in full screen. The yellow buttons are mockup only. Known small flaw to fix in the app: in full screen Slices the button hints can cover the hours label.
