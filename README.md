# Repo City

Use Repo City to find a file in an unfamiliar Git repository, read its
source, and inspect the changes in a pull request. In the 3D city,
directories form districts, and files are buildings with source, diff,
and blame walls.

[Open Repo City Web](https://repo-city.meta-uber-engineer.dev/) · [Desktop previews](https://github.com/bobishh/repo-city/releases)

![Repo City looking down a street between source-file buildings](docs/repo-city-desktop.webp)

## Try it in your browser

Use a browser with WebGPU or WebGL 2. Safari starts with WebGL 2. Add
`renderer=webgl2` to the URL to select it explicitly. You can explore this
public example without signing in.

1. Open [Repo City Web](https://repo-city.meta-uber-engineer.dev/) and paste
   `rails/solid_queue`. Select the repository, then choose **Open city**.
2. Close the controls tour. Press **/** to open and focus file search.
   Search for `concurrency_controls.rb` and select it to fly to its source wall.
3. Click the Repo City logo and open
   [Rails Solid Queue PR #831](https://github.com/rails/solid_queue/pull/831).
   Paste the URL into the picker to load its comparison. Press **F** to
   show changed files and **G** at a file to see its diff.

In the city, aim at a highlighted import or a road between related files.
Right-click or long-press and choose **Save connection**. VibePad's
**Connections** tab opens the saved links in the **Canvas** or highlights
them in the **City**. Use **,** and **.** or the mobile connection arrows
to step through the route with VibePad put away.

Connections supports local Rust, JavaScript, TypeScript, and Go imports. Go
resolves imports inside the containing module's `go.mod`. Connections lists a
package when it can identify the folder and offers source jumps for unique
declarations found through qualified references. The
[connection grammar catalog](config/connection-grammars.json) identifies
the parser, extraction query, and resolver for each language. Web and macOS
also follow quoted C/C++ includes to headers beside the source or through
relative paths. They download missing parsers on demand and cache verified
WASM by SHA-256.

Large public GitHub repositories can load file inventories through Git's
blobless transport. Individual file contents load when opened. Building sizes
use a common minimum when the inventory omits blob sizes.

[Watch the 32-second walkthrough](docs/repo-city-demo.mp4).

The [desktop app](#on-your-mac) opens local Git checkouts and worktrees. It
includes an integrated terminal and exposes local review notes through MCP.

## Workspace

- `crates/repository` owns repository snapshots, comparisons and source analysis (`repo-world`).
- `crates/game/src/repo_city/lib.rs` exposes the shared engine as `repo_city_core`.
- `repo-city` is the browser entry point; `vibe-city` is the desktop entry point.
- `web` supplies browser storage, GitHub access and speech through a service bridge.
  Bevy renders the tablet screen and widgets on desktop and in the browser.

Use one release commit for the browser deployment and desktop packages.
From macOS, run `rust-release` with the shared local command on `PATH`.
It builds the commit already pushed to `origin/main`, runs the production web
workflow, and checks the revision served by production before installing the
signed app in `dist` and `/Applications`. The temporary Cargo cache is removed
when the command exits.

Desktop adapters stay native-only; browser builds do not contain the local terminal.
The former `bobishh/vibe-city` repository is superseded by this workspace.

## Open a repository

### On your Mac

Download a macOS preview from [GitHub Releases](https://github.com/bobishh/repo-city/releases),
or install Rust and CMake to build the app and its bundled Opus codec.

```sh
git clone https://github.com/bobishh/repo-city.git
cd repo-city
./scripts/build-macos.sh
open "dist/Repo City.app"
```

Run `"/Applications/Repo City.app/Contents/MacOS/repo-city" --version` to print
the app version and build commit.

Click the **Repo City** logo and choose **Repository…**, or press **Cmd+O**.
Choose **Change…** to select a different repository. Paste a local path,
`owner/repo`, a GitHub URL, or a pull request URL into the same field.
On macOS, **Local folder…** opens the system folder picker.
For terminal use, `./scripts/run-native.sh`
opens Repo City's checkout by default and accepts another checkout path as its
first argument.

The revision picker lists branches, tags, recent commits, and pull requests.
Enter a branch, a tag, a commit SHA, or a PR number written as `#456`.
Use **Compare with…** to choose a base for a snapshot. Pull requests use their
GitHub base. A checkout with a GitHub origin lists its PRs alongside local refs.

Local folders default to **Live worktree**, which compares the working directory
with `HEAD`. Choosing a commit opens a snapshot in Repo City. Saves update changed buildings, and new non-ignored files appear in
the city. An update appears briefly above the city controls. Click it or press
**L** to fly to the last changed file. Press **Tab** to open the changed files
tablet and see earlier changes. Press **F** to show only changed buildings and
**G** at a changed file to read its diff. From the command line,
run `./scripts/run-native.sh /path/to/checkout --live`.

In the City world, right-click and choose **Demolition mode** to remove a file
from the live worktree. Aim at its building, fire, and confirm the file path.
The city shows the deletion as a worktree change. Press **Esc** to leave the mode.

The script runs the Rust development build. The watcher updates the city when
the inspected checkout changes. Restart the program to load changes to Repo City's
Rust code. The desktop tablet uses watcher or file modification times for worktrees
and commit times for Git comparisons. The browser uses GitHub commit history
where available.

**Sign in with GitHub** opens the verification page. Click the
device code to copy it, then paste it in the browser. Once signed in, the picker
suggests your repositories, forks, and starred repositories as you type.
The app uses Git to fetch snapshots and the GitHub API for review comments.

In large repositories the city loads nearby buildings as you fly. File search
still covers the entire comparison.

On desktop, the City opens on the project map. Click a folder to zoom into its
contents, then click a building to open its code. **M** returns from a nested
folder to the project map, and **Esc** returns to the flight view. A commit or
pull request with changes starts with only changed files visible. Press **F**
to show the whole city again.

### Repo Polis

Add `?world=repo-polis` to the web URL to open the library directly, or
enable the world selector in the repository picker with `?world-picker=1`.
On desktop, launch with `--world-picker` to choose a world before opening
the explorer. To skip the chooser on a Mac, use
`open -n -a "Repo City" --args --repo /path/to/checkout --world-set repo-polis`.
On desktop, append `--file src/main.rs --line 120` to open a scroll at a line.
Walk between the courtyards with **WASD**, or take off with **Space** and
land with **O**. Turn with **Left/Right** or drag with the right mouse
button. Right-click without dragging opens the actions menu, as does
**Shift+F10**. **Esc** releases the cursor. Each folder occupies a reading room. Its
cabinets hold files in alphabetical order. Press **M** to see every file in
the current folder. Press **M** again to fit all repository files on the
terrain map. Top-level directories occupy separate districts. Hover over
a reading room or a scroll to see its folder. Click the terrace to open
the folder map, or select a scroll to land at the entrance of its reading
room. Click the scroll on its shelf or press **Enter** to read it.
Zoom with the mouse wheel, pan with right drag, and press **Esc** to close
the map or cancel a flight.
Use **/** or **\\** to search the repository or the open scroll. Press
**Enter** to open the selected file and read the parchment from directly
above. Use the wheel, **Page Up/Down**, or **J** to move through the file.
Press **WASD** or **Esc** to step away from the scroll.
Choose a paint with **1–9** and drag across readable lines to mark them.
The map shows marks in their paint color. Right-click a marked line and
choose **Review notes** to open its note. In the browser, sign in and open
a pull request to save a draft.

The library reads the same snapshots as Code City and shares visited-file
progress. Its scrolls show source, including the previous snapshot for removed
files.

### Repo Reef

Open the [Repo Reef repository picker](https://repo-city.meta-uber-engineer.dev/?world=repo-reef)
or run `./scripts/run-native.sh /path/to/checkout --world-set repo-reef`.
Append `--file src/main.rs --line 52` to begin at a specific local source line.
An engineer pilots a twin-headlamp bathyscaphe among file stations on a
dark seabed with seapunk coral, shell plating, and pearl lights.
The back of each station has a mirror that shows the engineer as you approach.
Large reefs open on the project chart when there is no saved reading position.
Click a district to explore it, or press **Esc** to dive beside the selected
station. **M** cycles between the district chart, project chart, and dive.
Click the scene to take the controls. Use **WASD**
for thrust, **Space / Ctrl** to ascend or descend, and **Shift** to boost.
Release thrust to coast. Click a distant station or aim at it and press **E** to approach it.
Press **O** to drop a private survey buoy, or press **O** beside a buoy
to retrieve it. On touch devices, open **Tools** and select **Buoy**.
Tap **Boost** before using the movement stick. Releasing the stick ends the boost.
Buoys stay in this dive across visits and work without signing in.

While travelling, headlamps light nearby surfaces and distant stations remain
visible in silhouette. The map lights the area under the pointer.
At a station the active reading surface lights evenly. Keep a source block
in view for the configured reading time. Read lines
retain a faint phosphorescent glow when you turn away.
Choose a paint with **1–9**, then drag across readable lines to leave a
review mark. In the browser, paint notes require a signed-in pull request.
**J** opens review notes and **U** edits paints. Reading
progress and notes use the same repository and comparison as Code City.
The bathyscaphe has its own saved reading position.

### Adding a world set

To add a world in Rust, give it a Bevy presentation module under
`world_set/` and register its installer and bundled JSON descriptor in
`world_set.rs`. An installer owns the scene and controls and uses the
repository by path and line. The descriptor selects the registered
representation and locomotion and supplies a palette. A custom descriptor
can also be selected on desktop through `--world-set /path/to/world.json`.
For the browser, add the bundled world's ID to the world selector in
`web/index.html`.
See the [world set contract](docs/world-sets.md) for shared capabilities and
presentation requirements.

### On Linux or Windows

Both desktop ports require Git on `PATH` and a graphics driver supported by
Bevy: Vulkan on Linux, DirectX 12 or Vulkan on Windows. GitHub access uses the
app's sign-in flow; `gh` is not required.
On Linux and Windows, enter an absolute checkout path in **Repository…** and
choose **Open city**. You can also pass
`--repo /path/to/checkout --live` from a terminal.

On Debian or Ubuntu, install the native build dependencies before building:

```sh
sudo apt install build-essential cmake pkg-config libasound2-dev libudev-dev \
  libfontconfig-dev libwayland-dev libxkbcommon-dev libx11-dev libxkbcommon-x11-0
./scripts/build-linux.sh
```

The script creates `dist/RepoCity-<target>.tar.gz`. Extract it and launch
`repo-city`; the package lists its runtime dependencies. Build with Rust 1.98
or newer. On Windows, install Rust with the MSVC toolchain, Visual Studio C++
Build Tools, CMake, and Git for Windows, then run:

```powershell
./scripts/build-windows.ps1
```

Extract the resulting `dist/RepoCity-x86_64-pc-windows-msvc.zip` and launch
`RepoCity.exe`. The Windows script accepts `-Target`, `-BuildProfile`, and
`-OutputDirectory`. The Linux script accepts `CARGO_BUILD_TARGET`,
`VIBE_CITY_BUILD_PROFILE`, and `VIBE_CITY_OUTPUT_DIR`; cross builds need a
matching C compiler and platform libraries. Both packages include license
notices.

Settings and local notes use `%APPDATA%/Repo City` on Windows and
`${XDG_CONFIG_HOME:-~/.config}/Repo City` on Linux. System voice speech and
secure sign-in restoration currently use macOS services; Linux and Windows
keep the GitHub session for the current app run.

### In your browser

Open [Repo City Web](https://repo-city.meta-uber-engineer.dev/) in a browser with
WebGPU. Paste an `owner/repository` name, a GitHub repository URL, or a GitHub
pull request URL. For a repository, choose a branch, tag, or commit from the
suggestions. Pick a comparison base to review a branch from its merge base.
With no base specified, Repo City compares the revision with its first parent.
**F** filters this comparison in flight and in map views, including
ordinary repository URLs.
A pull request opens its head tree and highlights changed lines in place. The
diff wall also shows deleted lines. Paste a pull request URL or choose **Pull
requests** after selecting its repository. Closed and merged pull requests
show their historical changes and comments. Signed-in reviewers can annotate
open, closed and merged pull requests. Publishing requires GitHub write access
to pull requests and valid anchors on the PR's head revision.
Press **F** or choose **Only changes** from the right-click menu to lower
untouched buildings below the street and filter the file picker. Press **F**
again or choose **Show all files** to restore the full city.

Use **Sign in with GitHub** below the search to find your repositories, stars,
and forks from the repository field. Under your GitHub handle, use **Choose
private repositories** to grant read access to selected repositories. Use
**Default branch** or **Compare…** to find branches and tags or search commit messages
on the default branch. Click the **Repo City** logo to reopen the picker.
The first city visit offers a controls tour. Open **H** to take it again.

## Controls

| Action | Control |
| --- | --- |
| Find a file by name or path | **⌘P** on Mac or **Ctrl+P** opens and focuses search. **/** also opens it when you are away from a readable wall or already in VibePad. |
| Find text across a repository on desktop | Type in **Find**. Each matching file appears once, with a count when the text matches its contents. **Enter** starts the contents search immediately. Select a file to fly to its first text match or to the start of the file. |
| Preview a document, image or video | Aim at its building and press **P**. VibePad renders documents and images. Videos open in the browser player or the desktop system player. |
| Fly | **WASD**, **Space** and **Ctrl** for altitude, **Shift** to boost |
| Walk | Over a street, press **O** to descend and walk with **WASD**. Press **O** or **Space** to fly again. |
| Capture or release the cursor | Click the scene to capture. **Esc** releases. |
| Use the actions menu | Right-click to open or close it. Scroll or use the arrow keys to highlight an action. Click or press **Enter** to select it. |
| See the city from above | Press **M** for the district, then the whole project. On the project map, click a district first, then a building. The cursor stays free in map views. **M** returns to your original view after a district jump. Fly freely after each move. |
| Return to a building | **Ctrl+O** goes back in jump history and **Ctrl+I** goes forward. |
| Browse changes | **Tab** opens and puts away VibePad. **Viewed** limits the list to changes you visited. Select a file to fly there. **Ctrl+Tab** and **Ctrl+Shift+Tab** cycle VibePad tabs. |
| Approach a wall | Far away, left-click a building to fly to its nearest covered lines or the top of its source wall. Press **E** to fly to the aimed face. Scroll to move along the wall. |
| Thaw or paint lines | **0** equips the heat tool. Click close to a source wall to start or stop heating. Blurred code becomes clear while you aim at the block. In VibePad **Settings**, choose **Immediate** to save the reveal right away or **Delayed** to wait for the reading estimate. **1–9** equip paints; drag from one readable line to another on the same side of the file. |
| Edit paints and notes | **U** opens paints; **⌘ + scroll** cycles tools on Mac. **J** opens the note you are aiming at or the review list. |
| Find text on the current wall | Aim at the wall and press **/**, or choose **Find in file** in the actions menu. **Enter** opens the matching chunk for editing. **N** and **Shift+N** visit matches. |
| Visit changes | **N** and **Shift+N** move forward and backward by folder and filename. The route prioritizes unvisited files and cycles through all changes once you finish your first pass. Source stays on source, and diff stays on diff. The route remembers its last stop and briefly shows your position. |
| Turn to the diff or blame wall | **G** for diff, **B** for blame. Up close, **Left/Right** cycles source, diff and blame. Sign in with GitHub for line attribution in the browser. |
| Review changed roofs on desktop | **C** visits changed files from the lowest building to the highest. **W / ↑ / scroll up** visits the next building; **S / ↓ / scroll down** returns. Choose hunks with their labeled buttons or **[ / ]**. **Previous hunks / Next hunks** exposes further groups of eight buttons. **Q** leaves the tour at the current diff. |
| Fold a code block | **Z** collapses the aimed function; **X** expands it. Fixed-line blocks are used when syntax boundaries are unavailable. |
| Open controls | **H** opens and puts away VibePad Help. Choose **Start tour** to practice flying and thawing source. |

Source, diff and blame walls wrap long code to their available text width for
every language. Blame reserves space for attribution while history loads.
Continuation rows keep the original line number for notes, search and links.

Source starts clear, and reading progress is recorded for focused, readable
lines. Choose **Settings → Reading → Frost unread code** or press **F4** on
desktop to put unread source behind frosted glass.
**F10** mutes Repo City audio, including room audio and Codex voice.
Press it again to restore sound. Use Antigravity's terminal controls for its audio.

**Reading block** chooses whole functions where syntax boundaries are available,
or fixed-line blocks. **Lines per reading block** sets the fallback/fixed block size
(default: 6). Set it to 1 to clear individual rows. **Auto-advance** smoothly
scrolls downward to the next unread block while the heat tool stays on. This setting is independent of the
delay bounds. Wrapped continuations count as displayed rows; the original
source line is saved as read only after all its continuations are cleared.
**City fly-to font size (px)** sets the approximate on-screen size of code at
the end of an automatic flight. It defaults to 14 logical pixels and accepts
8–32. The city adjusts the approach distance with the viewport height and
switches from the distant facade texture to detailed code as you approach.
Added and modified files stay tinted as the facade switches to readable text.
The tallest buildings grow logarithmically. A scroll step advances the same
number of lines while the camera travels less along these walls. The detailed
tiles retain their normal raster resolution as the camera moves closer.
An automatic flight to a text wall finishes once the aimed lines are drawn.
Press **Esc** to cancel while source loads or the wall is being prepared.
Reading a close diff or blame wall uses the same timer and reveals only its visible source lines on the correct comparison side. Flying past or looking away does not complete a block.
Function blocks do not nest: an outer function owns its entire source interval,
including callbacks inside it. Moving between those lines keeps the same block
and reading estimate. Fixed fallback blocks stop at function boundaries.
With frost on, unread source shows its indentation and syntax colors through blurred
glass. The heat tool clears the current reading block; leaving an unfinished
block frosts it again. The countdown around the cursor shows the remaining reading
time. Completed reading persists; unfinished time pauses and resumes within the session.
The compact heater and its short warm pulse leave the code clear of a water stream.

Accepted agent navigation and comment **Fly to line** actions open the target range
immediately. A warm highlight fades after arrival; showing code does not mark it read.
Native **Follow agent** opts into navigation from explicit file activity.

Delayed mode estimates seconds as `effective non-whitespace characters × 60 / (238 × 4.6)`
for the selected block. Consecutive copies of one character count once, so a
decorative separator does not create a long delay. This repetition discount is
an interface heuristic, separate from the cited prose reading rate. A minimum or maximum delay clamps that result; clear
either field to remove that bound. The initial bounds remain 3 and 6 seconds.
The length-adjusted [Brysbaert English nonfiction rate](https://doi.org/10.1016/j.jml.2019.104047)
is an approximation, not a measured code-comprehension speed. Six rows is a
configurable preset, not a research-backed optimum. The Mac stores `mode`,
`block_lines`, `block_kind`, `auto_advance`, `min_seconds`, and `max_seconds` in
`~/Library/Application Support/Repo City/reading.json`. A `null` bound has no limit.

Reach the end of a Markdown or text preview to reveal the file's source wall.
When a repository link opens another preview, **Back** returns to the previous
file at the same page and scroll position.
**P** also opens extensionless documents such as `UPSTREAM-LICENSE` and files
with unknown extensions as plain text. Binary and non-UTF-8 data show an error
inside VibePad. The image viewer supports PNG, JPEG, WebP, GIF, BMP, ICO,
TIFF (`.tif` / `.tiff`), TGA, PNM (`.pnm`, `.pbm`, `.pgm`, `.ppm`, `.pam`), QOI,
DDS, Radiance HDR (`.hdr` / `.rgbe`) and SVG. GIF previews show the first frame.
HDR and 16-bit images use an 8-bit display preview. DDS support covers DXT1,
DXT3 and DXT5 textures; unsupported layouts show a decoding error. SVG fits in a
2048-pixel preview and uses the bundled font for generic text. The renderer
loads vector shapes and labels from the SVG document itself. Raster formats
use the same bounded Rust decoder on desktop
and in the browser: 16 MiB input, 8192 pixels per side and 16 megapixels total.

Video previews read MP4, M4V, WebM, MOV and OGV files up to 16 MiB from the
selected snapshot. Playback depends on the codecs available in the browser or
the desktop system player.

Repo City saves revealed lines and reviewed files in IndexedDB in your browser or
SQLite on your Mac. Reading ranges carry their source content identity. After edits,
only uniquely matched unchanged lines retain prior read credit; new or ambiguous
lines remain frosted. The same repository and comparison restore those marks. Press **V** to
toggle the selected file’s review mark. To start over on the open comparison,
choose **Reset progress** in the browser’s repository dialog or the Mac
**Files** menu.

Reopening the same comparison returns to the last file you viewed, with the camera near
the same place and facing the same wall.

**Files visited** counts files you visited. The diff route remembers which
changes you opened. In the browser, a pull request or branch update keeps visits to
unchanged file contents and diffs.

## Compare files on a canvas

Press **Tab** and choose **Files → Open canvas**, or use **G** or the **Diff**
action on a file to open the same canvas at that file. The tablet screen expands
to fill the window. Changed files show additions and deletions with up to two lines of
nearby context. Click a collapsed range to read the surrounding source.
Unchanged files show their source.
Drag a file header or empty space to pan. **WASD** and the arrow keys also pan.
Drag the divider between files to trade space between adjacent panes. Drag an
outer right or bottom edge to resize a single pane. The saved layout stays in
place when the window resizes.
Use **+ / −** to scale the canvas and its code together. **Show all** arranges file
previews across the window. **Reading view** restores the saved board. Click a file
header to glide toward it at the current scale. Long lines wrap within the pane,
and vertical scrolling continues through each wrapped row. Binary assets use
compact metadata cards. On desktop, import links connect the focused file to its
dependencies on the canvas.

In a live desktop worktree, the watcher updates diffs and adds new changed files
while the canvas is open and preserves the positions of the files already there.
Drag across code lines to select a range. **Comment**
saves a review note on that side of the diff. Web comments use the signed-in
pull request review. **Edit lines** opens the same private draft editor as the
tablet's file preview. In a desktop worktree, **Apply to file** writes the selected
current-side range after checking the original file.

Choose **Add to canvas…** from a file's actions menu to place it on a saved
canvas or create a named one. You can include unchanged files to read their
source alongside a change. **Esc** exits the canvas from its regular layout.
Your layouts are stored on this device.

## Follow file connections

Open **Tab → Connections** while focused on a file. VibePad lists its imports
and resolved local targets; select a target to fly to its definition line.
When only the module is known, the target says **module start**. Roads connect
resolved files in the visible city. Following a link restores hidden buildings
if **Only changes** would hide the destination.
On desktop, discovered roads remain visible as you explore other files. Changing
the repository snapshot or switching between before and after clears these roads.

The native resolver supports static JavaScript/TypeScript imports and Rust
modules and qualified imports. External packages and ambiguous targets remain
listed with an explanation. This is syntax-based navigation, not a compiler
call graph. Parsing runs in a background worker and its in-memory cache uses
language and content identity.

## Follow a pasted trace

Open **Tab → Trace** in either application. Paste a stack trace or JSON export, choose
**Build route**, inspect the resolved frames and any unresolved locations, then
choose **Follow trace**. This works for local worktrees, commit snapshots and
GitHub pull requests without requiring write access. **W/S** visits the next or
previous frame; **Esc** leaves the route. **T** starts the imported trace again.

The importer accepts `path:line` and `path:line:column`, including common Ruby,
Python, JavaScript, Rust and Elixir stack formats. It preserves frame order and
repeated calls. Absolute paths can match by repository path suffix; the preview
labels those matches. A bare filename must identify exactly one file. Missing
or ambiguous paths remain listed and do not become route steps. Source line
availability is checked when each frame opens. Traces are limited to 64 KiB
and 128 frames or spans and stay in the current application session. Switching the
repository or comparison clears them; a worktree update stops an active route
so it can be rebuilt against the updated files.

The same field detects these JSON formats:

- **OpenTelemetry OTLP:** `resourceSpans[].scopeSpans[].spans[]`, older
  `instrumentationLibrarySpans`, or a top-level `spans` array. Source attributes
  are `code.file.path` and `code.line.number`; the older `code.filepath` and
  `code.lineno` names also work. Parents precede children, with start times
  ordering independent spans. Nanosecond timestamps produce millisecond durations;
  names, parent IDs and error status remain visible. See the
  [OTLP example](https://github.com/open-telemetry/opentelemetry-proto/blob/main/examples/trace.json)
  and [source attributes](https://opentelemetry.io/docs/specs/semconv/registry/attributes/code/).
- **Chrome Trace:** a `traceEvents` object or event array, using complete `X`,
  synchronous `B`/`E`, or nestable async `b`/`e` duration events. Source coordinates
  can use the same code attributes, `args.file` / `args.line`, or Blink
  `args.data.url` / `lineNumber` (one-based). Explicit Runtime `callFrame`
  locations are converted from zero-based lines. Microsecond timestamps and
  durations are converted to milliseconds. Metadata, counters and other phases
  do not become steps. See the [Chrome JSON format](https://perfetto.dev/docs/getting-started/other-formats#chrome-json-format).

Choose a trace ID, thread or async scope when an export contains several.
Routes follow only the selected group. Chrome steps use timestamp order within
that group; they do not imply a call graph. Spans without source coordinates or
matching files remain listed as unresolved. Malformed JSON, duplicate OTel span
IDs within one trace and parent cycles stop route creation. Exported names alone
are not used to guess source locations.

## Edit a private source draft

Aim at a text or code file, press **P**, then choose **Edit**. VibePad edits only
the current reading chunk, selected by the same function or fixed-line settings
as washing. The full document remains available in preview. VibePad uses the
same editor on desktop and in the browser. Syntax colors and mathematical glyph
fallbacks are shared with source walls. Both builds use the same TextMate
catalog, including CSS, C/C++, Java, Kotlin, Ruby, Swift and Roc. The desktop
includes the compressed catalog for offline use. The browser loads grammar
files as needed.

Typing autosaves a private draft on the current device, scoped to the repository,
revision, comparison side, file, original blob and source chunk. Closing VibePad or reopening
the same snapshot restores it. **Cmd/Ctrl+S** flushes the same draft; it does not
create a commit or publish to GitHub. **Copy**, **Paste**, **Undo**, **Redo** and
**Discard draft** are available in the editor. **Ctrl+]** inserts four spaces;
**Tab** still puts VibePad away. **F6** switches between the editor and controls.
Arrow keys, selection, Home/End and Page Up/Down stay inside the focused editor.
**Cmd/Ctrl+F** focuses Find in file. Enter, Previous match and Next match open
the matching source chunk immediately and preserve the query. **/** remains literal
text inside the editor. On a wall, **/** searches and **Enter** opens its matching
chunk for editing without waiting for a flight.

On a live desktop worktree, **Apply to file** explicitly replaces only the original
source interval with the edited chunk and preserves the rest of the file.
It refuses paths through symbolic links and refuses to overwrite a file changed
outside VibePad. Commit snapshots, pull requests and browser drafts keep their
original source unchanged; use **Copy** to take edits elsewhere. Commit and push
are separate Git operations and are not performed by this editor.

In the City, right-click and choose **Create path…** to create a file or folder in
the current live worktree. Enter a path relative to the worktree and choose
**Create file** or **Create folder**. Create parent folders first. The City opens
VibePad when Git indexes the new empty file. Type your code, then choose
**Apply to file**. Empty folders and ignored files can exist on disk without
appearing as buildings.

Editing is limited to 256 KiB per chunk. Undo history is bounded and is not saved
across reopening; source drafts are. Caret movement uses Unicode scalar values,
so complex grapheme clusters and bidirectional editing are not fully supported.
If local storage fails, the editor shows an error and retains the current chunk
when navigation would abandon it. Unsaved text also survives putting away and
reopening VibePad in the same app session. Copy changes before reloading or exiting
when storage remains unavailable.
Desktop drafts live beside preferences in `source-drafts`; browser drafts use
local storage. Clearing application or site data removes them.

The browser build needs a C compiler supporting WebAssembly for the small
`stb_textedit` adapter. On macOS, install LLVM with Homebrew; the build selects
`/opt/homebrew/opt/llvm/bin/clang` when no C compiler override is set. Other
platforms can set `CC_wasm32_unknown_unknown` to a compatible Clang.

## Talk to a coding agent

On desktop, choose **Settings → Agent provider** in VibePad, then open **Agent**
to connect to the locally installed Codex, Agy (Antigravity), Grok, or Muse Code CLI.
On macOS, Repo City prefers Codex bundled with Codex.app or ChatGPT.app, then
looks on `PATH`. The `ECKY_CODEX_BIN` environment variable can select a specific
CLI, as in Ecky. Sign in with the selected CLI first. City keeps a separate
conversation for each checkout and provider. Agy requires a CLI with `agy acp`; Grok uses
`grok agent stdio`; Muse uses `muse acp`. Sign in to Muse with `muse login`
before connecting. Agy, Grok and Muse stream text and ask before tool calls that
require permission. Muse receives the current checkout's Repo City MCP server
when a session is created or loaded; no global Muse configuration is changed.
Voice and steering are available with Codex and Antigravity.

To register another ACP agent, create `agent-providers.json` in the desktop
preferences directory and restart Repo City. On macOS that directory is
`~/Library/Application Support/Repo City`. Each entry supplies a unique ID,
a label, an absolute executable path, and the argument list for ACP over
stdio. Use a Windows `.exe` for Windows text chat. Repo City passes arguments
directly to the executable and shows the label in **Settings → Agent provider**.

```json
[
  {
    "id": "local-acp",
    "label": "Local ACP",
    "executable": "/absolute/path/to/agent",
    "args": ["acp"],
    "construction": false
  }
]
```

Sign in to the CLI before connecting. Configured agents receive the current
checkout's Repo City MCP tools in **Agent**. Keep IDs stable for saved selections,
model preferences, and local conversation history.

**Settings → Agent provider → Model → Refresh models** connects the selected CLI and
loads its available models. Codex uses its paginated `model/list`; Agy, Grok and
Muse use the model choices advertised by their ACP session. Open **Model** and
pick a choice for the next turn. When the selected model or provider exposes
reasoning effort levels (Codex `supportedReasoningEfforts` or an ACP
`thought_level` option), an **Effort** row appears below the model list. Selection
is disabled while work or voice is active. Explicit choices are saved per
provider in `agent-models.json` and `agent-efforts.json` beside desktop
preferences. **Use provider settings** removes both overrides and reconnects. A
missing saved model or unsupported effort blocks new turns until you choose an
available option or remove the override; catalog and login errors remain visible
in the model panel.
Enter a message and choose **Send**, or press **Enter**. **Shift+Enter** inserts a
new line. Settings can restore **Cmd/Ctrl+Enter** for sending. During an active
Codex or Antigravity turn, **Steer** sends new instructions into that same work.
City saves the message locally and shows **Sending** until the agent confirms delivery.
If another client owns the saved conversation, City forks its history and delivers
the queued message in the independent conversation. **Restore message** copies the
most recent rejected or unconfirmed message into an empty composer for manual review.
Requested command and file permissions appear in the same tablet with
**Approve once** and **Reject**, plus a city overlay with **Y/N** shortcuts.
Long requests scroll inside the overlay. Commands appear in a separate code block,
and both actions stay visible below it.
Y/N remain text while an editor, message field, search, or terminal has focus.
Agent requests take priority over flight proposals. **Settings → Agent provider →
Permissions** selects **Ask me**, **Automatic review**, or **No confirmations**
for every provider. The default uses automatic review for Codex and shows any
requests a provider sends to the user. **No confirmations** answers tool requests
without a Y/N prompt for Codex, Agy, Grok and Muse. Codex uses a workspace
sandbox. With **No confirmations**, it cannot request broader access. Select
**Ask me**, then disconnect and reconnect Codex to approve individual requests.
**Enable full access** is available for Codex and removes its command sandbox
after reconnecting. **Use workspace access** returns Codex to **Ask me** on the
next connection.
These preferences are stored
in `agent-interaction.json` beside desktop preferences. **Stop work** shows
**Stopping…** until the provider reports the outcome. If only voice is active,
it requests that the voice session close.

**F7** toggles Follow agent, including while VibePad is put away. Settings can
assign **F8** instead; native party push-to-talk then uses **F7**.

Choose **Start voice** in VibePad or press **F5** while flying (some Macs use
**Fn+F5**). **Connect chat** starts the text connection separately. The app
requests microphone access only when you start voice. The HUD shows the voice status
while VibePad is put away. **F5** stops voice, and **Disconnect** closes the agent
connection. City audio pauses for the voice conversation.

**Antigravity voice** uses [the built-in CLI voice mode](https://antigravity.google/docs/cli/commands/voice/).
Sign in through `agy` 1.5.0 or later with a Google account that has access to voice.
Repo City waits for any current ACP turn, then opens the same conversation and
model in **Agent** using Antigravity's terminal. Complete sign-in or workspace
trust prompts there. Repo City runs `/voice live` once the prompt is ready.
**Agent** and the HUD show when the call connects. Hide VibePad with **Esc**
and reopen it with **Tab** during the call. While the terminal
has focus, **Shift+Esc** sends Escape to Antigravity.
**F5** hangs up while any CLI work continues. Exit the CLI to return to **Agent**'s
text controls. Spoken turns stay in Antigravity's conversation history.

**Codex voice** requires app-server realtime support. If work is running, Codex waits
for it to finish before opening voice. The microphone pauses while Codex speaks.
Codex uses Opus and a short playback buffer. It retries transient connection loss up
to three times, and **F5** cancels a pending start or reconnect.

The agent receives the selected repository context and can read camera focus and
local notes through Repo City’s MCP tools. Focus reports whether the window is
active; it is not eye tracking. Public tool events with explicit file paths
draw blue beacons at those buildings, including activity from identified child
agents. Unresolved activity is not assigned to a guessed building.
Expand **Agent activity** in **Agent** to inspect commands, edits, and tool calls as
they run. Expand a step and select an available file link to fly to the reported
line or the start of the file. In **Files**, changed file rows include the
latest agent action when available. Select **Agent files** to see the files the
agent touched, including files it read without editing. Select a row with a
reported line to fly there. Switch to **Live worktree** for files created or
edited in the current checkout.
The action history stays in the local agent session while you use **Rooms**.
Agent replies display Markdown when the message finishes streaming.
Paths such as `crates/explorer/build.rs:12` are highlighted inside chat; click
to fly to that file and source line. Click a local file link to reveal the file
in your file manager. Select **Copy code** to copy a whole block, or drag across
text and press **Cmd/Ctrl+C** to copy a selection. The MCP tool `propose_navigation`
shows a notification with **Y · Fly** and **N · Dismiss**. Proposals expire after a minute
and never move the camera without acceptance. Y/N remain text while an editor,
message field or terminal has focus.

Agent sessions use a shared engine contract for commands, normalized conversation
state, capabilities and lifecycle events. The Codex adapter owns its authentication,
app-server messages and native media. The Agy, Grok and Muse adapters use ACP over stdio.

The local dialogue view and conversation ID persist beside preferences in
`agent-conversations`. Codex manages the underlying agent conversation. This
integration is native-only; the deployed browser does not start local agents.

### Plan and build a feature

Open a solo live worktree and choose **Features** in VibePad. Expand **Role
models** to assign a provider, model, and reasoning effort separately for
**Architect**, **Foreman**, and **Worker** (saved in `feature-roles.json`), or
leave any role on **Settings default**. Enter a goal and
select **Send goal**. The tab saves the feature immediately and shows the
Architect's progress through its assigned provider.
VibePad and the local MCP `plan_feature` tool both open a dedicated planning
session. ACP review uses a checkout copy and requires macOS process isolation,
which blocks filesystem writes by the agent and its child processes. Choose a CLI
that can inspect files and answer with its existing sign-in under that restriction.
If isolation cannot start, the feature draft stays available for retry.
Review the checklist and acceptance checks, then approve the current plan.
**Start construction** runs one Foreman and schedules Workers as their approved
tasks become ready. Set `"construction": true` to let a configured agent write
to the checkout as a Worker, or select a construction-enabled agent after
approving the plan. Reopen **Features** to see the goal, task status, and agents.
Each task and its worker share a bright color across Features, harness activity,
and the board. A changed building uses that color while the file still matches
the content recorded after the provider reported a completed edit. Changes
without a matching content identity use green.

The document board shows the goal, checklist and blockers. Choose
**Show repository documents** on the Features tab to return to the README or
staged document. Chat and Documents appear as live writing in the sky and
above the full project map. Aim at either display or hover over it to scroll.
The Foreman reviews the checklist at the reported facade.
Workers scan files during reads and open a terminal during commands. During
edits, one model hammers a crutch and the other welds a bicycle frame mounted
on the facade. When an agent reports a different file, its robot teleports
to that location. **Harness activity** shows the provider events behind these
actions. Select a recorded source link to fly to it. Repo City saves the plan
and Foreman reports locally for the active worktree.

## Sound and preferences

The gear at the right of VibePad's navigation opens **Settings**. Valid changes save automatically; invalid fields show a reason and keep the last valid settings. Set the
reading delay there, mute the city, adjust volume, or turn robot speech off.
Sound and narration start disabled. Wind, spray, construction, and occasional sirens are synthesized locally when enabled.
Choose **Radio** in Sound settings for **Space trance** or **Techno**. Each station
synthesizes a continuous mix locally and evolves its bass, arpeggios, and drums
every two bars. Both stations build toward a drop and ease into a breakdown as
their harmonies and lead motifs change. Radio starts off and works independently
of city ambience. Both become quieter during narration.
The browser starts its AudioWorklet after the first click or keypress. Preferences
persist on the device; opening the repository picker or hiding the page silences it.
The robot reads the current readable block from start to end, in source order.
Choose an installed local voice in Settings; the default prefers Daniel.
City sounds are quieter during speech. Leaving the
block lets the current utterance finish; mute, opening a menu, or hiding the
application stops speech. macOS uses system voices; desktop speech is currently
unavailable on Linux and Windows. Browser voice availability depends on installed
local voices.

On desktop, **File changes** plays a short chime for coalesced local source saves,
additions and deletions. It starts disabled, shares Volume/Mute, and waits for
narration or an agent voice conversation to finish. Refreshing identical content
or committing already-saved bytes does not replay the chime.

## Git history and terminal

Open **Tab → Git** to browse commits and inspect their patches. Pick **Before**
and **After**, then **Compare selected commits** to open those exact snapshots
without checking out either commit. The browser uses GitHub history; it does not
expose a local terminal.

On desktop, **Tab → Terminal** opens a persistent shell in the current checkout.
For a GitHub repository or pull request, it opens a local worktree created from
the inspected commit. Reopening that terminal reuses its worktree and edits.
It uses Alacritty's terminal emulator and a real PTY, including cursor movement,
alternate screens, UTF-8, resizing, clipboard paste and Ctrl+C. **Esc** puts away
the tablet while the shell keeps running. **Tab** and
**Shift+Esc** send Tab and Escape to the shell.
**F6** switches keyboard focus between the shell and tablet controls.
Exiting the shell starts a new session in the same checkout. Five consecutive
exits within two seconds of startup pause automatic restarts, including failed
launches. Close and reopen VibePad, or choose **Restart shell**, to retry.
Shell commands can change the current checkout. Git history and comparison
controls only read it. If Git is missing, install it and restart
the app; the tablet shows installation guidance rather than closing the app.

Without a mouse, **arrows** turn the camera in flight. Near a wall, **Up/Down**
scrolls and **Left/Right** changes its face; hold **Shift** for free look. **K**
uses the selected tool: tap to toggle heating or hold to paint.

**Alt+0** opens repository selection. **Shift+F10** opens the actions menu.

In VibePad, **Ctrl+Tab** and **Ctrl+Shift+Tab** cycle tabs. On macOS desktop,
**Cmd+Option+Left/Right** also cycles tabs. **Cmd+1…8** selects a tab by position
and **Cmd+9** selects the last tab. On other desktop platforms, use **Ctrl**
with the numbers. In the browser, use **Alt+Shift+Left/Right**, **Alt+1…8**
and **Alt+9**. Arrow keys move focus, **Enter/Space** activates a control,
and **Esc** goes back or closes the panel. **Tab** puts VibePad away and
**Shift+Tab** moves focus. Text fields and the terminal keep their editing keys.
**Cmd/Ctrl+P** opens Find in VibePad.

## Touch controls

The browser shows separate movement and look sticks and icon buttons on devices with a coarse
pointer. Drag the city to look around. Near a readable wall, swipe vertically to
scroll and sideways to cycle source, diff, and blame. Moving the joystick
leaves the wall.
Use Up, Down and Fast to fly; altitude buttons hide while reading. **Pad** opens
VibePad, and the top-right cross puts it away. Controls reset when a menu opens,
the page loses focus, or a touch is cancelled. A WebGPU-capable browser and GPU
remain required. On touch-first browsers, the 3D scene skips dynamic shadows
and multisample anti-aliasing to reduce GPU load. Landscape provides more
reading space.

## Leave review notes

Aim at readable source or a diff wall. Pick a paint with **U** and
drag over lines to color them and save a draft with that paint's reusable
prompt. Each draft keeps its original file, revision, and line range.
Change a paint's name, color, spray text, or reusable prompt in **Paints**.

The Mac app saves notes and palettes in SQLite. Press **J** while aiming at a
marked line to open its comment in VibePad. Away from a mark, **J** opens all
comments on the current comparison. **All comments** returns to that list.
Use **Edit** on a note to add details, then **Save**. Worktree notes are
saved locally and available through MCP immediately; **Publish** applies only
to GitHub pull requests. **Copy** copies a note without exporting a file.
An empty paint slot equips a plain note without a required prompt.
Comment previews render Markdown in VibePad.
When you open a GitHub pull request, **J** also lists its review comments.
Choose **Fly to lines** to see an anchored comment on its building, or
**Open on GitHub** to read the full thread. In the **M** overview, gold pins
mark buildings with comments on the current comparison.
In a pull request, **Publish all** sends the current drafts to GitHub
with write access. Turn on **Auto-publish** to send new marks as you make them.
This setting turns off when you open another comparison. GitHub sign-in uses
the macOS Keychain to restore the session.

In the browser, sign in with GitHub to save drafts for a pull request in
IndexedDB. Press **J** while aiming at a note to open it. Existing public
review threads are readable without signing in.
Choose a local paint for a GitHub thread from its detail panel. GitHub still
shows the original comment. Signed-in reviewers can show resolved threads from
the review list.

The draft starts with the paint's reusable prompt. **Publish to GitHub**
sends that comment in one action. Use **Edit comment** to adapt it or
**Write a comment** to start blank. Publication requires repository access
and **Pull requests: write** for the Repo City GitHub App. Select **Suggest
replacement** on the current side of a pull request to preview and publish
replacement code. GitHub accepts suggestions within one diff hunk. If the
PR moves or GitHub rejects the range, the draft stays local. Resetting
reading progress leaves notes and paints in place.

On a signed-in review, unresolved inline comments that mention your GitHub
handle are marked in gold until you view them. Open **Review notes** and
choose **Fly to next mention**. Click the city to capture the cursor and
press **J** once the camera reaches the marked lines.
**Mark as viewed** adds an eyes reaction from your GitHub account, without changing
the comment text, and restores
the thread's usual color when you have marked its mentions viewed. Local checkout
notes use the same button to save their viewed status for MCP without a GitHub reaction.

For local stack traces, draft editing, builds, and deployment, see
[Development](docs/development.md).

### Share local review notes with an MCP client

Run the native binary with `--notes-mcp --repo /absolute/path/to/checkout`
as a stdio MCP server. `list_notes` reads private local notes from both commits and live worktrees in that
checkout. Newest notes appear first, followed by legacy notes without a creation
record. Each note includes its revision and comparison base. Use the returned
`next_offset` in the same MCP session with the same `path` and `state` filters.
The first page fixes the order for those filters. Later pages skip notes that
were deleted or no longer match. Start again at offset zero to see new notes.
`mark_note` sets a note to `unread`, `read`, or `addressed`.
`get_focus` returns the current file, wall side, camera, and the source lines
that are visible and readable. `list_notes` includes the same focus context.
Context expires after six seconds. Source, diff and blame report visible lines on
their actual comparison sides. Focus includes the source blob for stale-content checks.
`create_note` writes a private local note with `id`, `revision`, `path`, `line`,
optional `end_line`, `before`, `text` and optional `expected_blob`. New notes appear
in the running native city. Identical retries preserve their local status; conflicting
reuse of an id fails. `propose_navigation` accepts `line` and optional `end_line`;
the city flies and reveals the range only after **Y** or **Fly**. **N** dismisses it.
Creating a note never moves the camera. Replace the MCP executable and restart the
server after updating the app to expose new tools.
For a solo live worktree, a connected voice or text agent can call
`plan_feature` with a `goal` while VibePad is closed. `get_feature_status` reads
the saved goal and its phase from the same checkout. Open **Features** in
VibePad to review and approve the plan or start construction.
To discard an inactive plan, read `get_feature_status`, then call `clear_feature`
with its exact `expected_goal` and integer `expected_revision`. The running City
consumes this request even when VibePad is closed, deletes the checkout's saved
plan, and clears its board and activity. A queued response does not confirm
removal: read `get_feature_status` again until `feature` is `null`. Stop active
planning or construction first. Stale identities and requests for another City
window or checkout revision are rejected. Clearing does not edit source or notes.

An addressed note stays in the review list and its paint disappears from
the city. Local note tools do not publish to GitHub.

## Cooperative review rooms

Open a city and use **Rooms** in VibePad to start a room. On desktop, **F3**
opens the room controls directly. The host can copy an invitation link or show
its QR code. Opening the link in a browser fills **Invitation link** in VibePad
after a repository opens. On desktop, paste it into the room controls.
Anyone with a valid unused invitation can join once. The host can revoke
unused invitations.

The host's client keeps the room open. MetaMesh carries admission, chat, shared
positions and voice signaling, and can route traffic through its relay. Position
sharing leaves the microphone off.

Choose **Create room for this comparison** to pin a repository review. Each
participant loads source using their own repository access. Use live reading
focus or share a line cue to let other reviewers jump to a code location.
Joining suspends automatic comment publication for the session.

**Rooms** in VibePad shows messages from the current room. Use **Agent** on
desktop to talk to the local agent. The chat board shows
messages in chronological order and follows the latest message while at the bottom.
Scroll over either board with the wheel or start a swipe on it on touch screens.
The document board previews the root `README.md` from the
current revision and displays a staged or shared sketch when available. It
supports Markdown with repository images and Mermaid flowcharts or sequence
diagrams. Open a README's building and press **P** for the full document.
On desktop, `show_sketch` stages Markdown or Mermaid through the local MCP server.
A desktop room host can choose **Share staged sketch** in **Rooms**. On the web,
open **Room controls**, enter the source and choose **Share sketch**.

Voice requires a separate microphone action. Hold **F8** to speak and release to
stop transmitting. On desktop, **F9** toggles the room microphone and **F5**
stops local agent voice. You can mute individual peers. WebRTC transports audio
and can use TURN when peers cannot connect directly.

A supported desktop agent plays privately by default. In the room controls,
choose **Agent voice: only you** to share it with everyone as a separate audio
track. The control displays the current audience. Sharing room conversation with
your agent is a separate action that requires each speaker's consent. The native
Codex adapter supports these routes. Other providers can keep their local voice
sessions when room routing is unavailable.

For Git collaboration on desktop, the host supplies a local clone, a dedicated
shared branch, and a verification command in **Collaboration settings**. Each
editing participant joins with a clone of the same GitHub repository. Repo City
creates an assigned branch and worktree for their agent. Use **Publish committed
changes** or `publish_room_change` to share a committed tip. The host checks a
combined candidate and advances the shared branch automatically when it passes.
Verification runs for up to ten minutes with a private home and no network.
macOS uses its system sandbox. On Linux the host needs Bubblewrap.
The host can use installed toolchains and cached dependencies.
Participants can **Accept**, **Defer**, or **Always accept** from the update
notification. The same preference is in collaboration settings. Local edits or
conflicts keep an update pending, and browser participants can inspect changes.

See [Development](docs/development.md#metamesh-rooms) for hosting settings.

## License

Choose the [MIT license](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE).
See [third-party notices](THIRD_PARTY.md) for separately licensed material.
