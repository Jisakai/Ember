<img src="docs/icon.png" alt="" width="52" align="left">

# Ember

A lightweight Windows x64 desktop player for YouTube. Search and watch videos in tabs, keep a local library and resume where you left off. No account or browser engine is required.

**Preview software** · Built with Rust, egui, Fastframe, FFmpeg and WASAPI. Ember is an independent project and has no affiliation with YouTube. Playback uses unofficial interfaces that can change without warning.

## Install on Windows

Run **Ember-Setup-x64.exe** to install for your Windows account. The suggested folder is `%LOCALAPPDATA%\Programs\Ember`. Setup creates a Start menu shortcut and offers a desktop shortcut. Close Ember before upgrading and run the new installer. Remove it through Windows Settings under Apps → Installed apps. Uninstalling leaves your library and preferences in place.

Preview builds are unsigned. Check the source of the download and compare the SHA-256 checksum with `Get-FileHash .\Ember-Setup-x64.exe`.

## Running the portable build

Extract the entire portable ZIP to a fresh folder, then open **ember.exe** inside it. If a SHA-256 file accompanies your download, compare it with the output of Get-FileHash in PowerShell. Keep the FFmpeg DLLs and the resolver folder beside the executable. No installer is required. To start with a specific video, run the following command from the extracted folder.

```powershell
.\ember.exe --watch 'https://www.youtube.com/watch?v=aqz-KE-bpKQ'
```

## Using Ember

- Search for a video or channel, or use the clipboard button to open a YouTube link in the current tab.
- Click the channel picture or name beneath a video to browse its **Videos** (sorted by Latest, Popular, or Oldest) and **Playlists**, or scroll to the bottom of Home, Channels, Search, and Playlists to load more results automatically. Right-click the address for clipboard options, a tab to duplicate or close it, or a video, channel, or playlist to open it in a new tab, download a playlist offline, or copy its link.
- Leaving or closing a playing video tab can pop it into a movable, resizable, theme-synced in-app miniplayer, and background tabs can keep playing **Audio only** or **Always play (video & audio)** (configurable in **Settings → Playback**). Use the circular arrows to skip ten seconds.
- Hover or drag on the timeline for a timestamp and, when YouTube provides a storyboard, a scene preview. Seeking keeps the last frame visible with a loading spinner.
- Click the resolution beside fullscreen to select a quality for this video. Auto uses your Settings limit. Switching resolution retains the current position and pause state while the new stream loads.
- A thin full-width strip at the bottom of fullscreen fades during playback and returns when the pointer moves.

| Shortcut | Action |
| --- | --- |
| Ctrl+K or Ctrl+F | Focus search |
| Ctrl+V | Open a YouTube link in a new tab |
| Ctrl+Shift+V | Paste text in the focused field |
| Ctrl+T / Ctrl+W | Open / close a tab |
| Ctrl+B | Show or hide the sidebar |
| Alt+Left / Alt+Right | Back / forward |
| Space | Play or pause |
| M | Mute or restore volume |
| Left / Right | Seek by five seconds |
| F / Esc | Toggle / leave fullscreen |

## Settings

Choose **Dark** or **Light**, reduce motion or switch to a solid background. Dark glass is the default. Windows may substitute Mica or a solid background when acrylic is unavailable.

The automatic quality limit ranges from 360p to Best. Start with 720p if playback struggles. Settings apply to newly opened videos. A manual selection in the player changes only that video.

Use **Save watch history and resume positions** to control future recording and automatic resume. Turning it off keeps existing entries. **Clear watch history** asks for confirmation and removes stored positions while preserving subscriptions and playlists. Reopen Home to refresh suggestions. Watching again with history enabled creates new entries.

## Local library and recommendations

Subscriptions, playlist membership, ordering and watch positions live in `%LOCALAPPDATA%\Ember\library.sqlite3`. Upgrades from ReTube continue using the existing `%LOCALAPPDATA%\ReTube` folder to preserve the library. Preferences live in `settings.json` alongside it. Subscribing affects this PC only. Comments are read-only.

In **Settings → Lab → Suggestion keywords**, type a phrase and press comma or Enter, or paste a comma-separated list. For example, `watercolor, rock climbing, live jazz,` adds three interests. Click a chip to remove it. Changes save automatically. Home rotates through up to ten of your keywords on each refresh. Ember sends each selected keyword to YouTube as a search query.

Home can also request related suggestions for up to three recent videos from distinct channels. The mix limits repeated channels and filters previously watched videos from the last 500 history entries. Turn off **Use my watch history for Home recommendations** to use only your keywords. With neither history nor keywords, Ember requests an anonymous Home feed and falls back to popular videos from the past week. No topics are preselected. YouTube receives individual video IDs, search queries and network requests. Your database stays on your PC.
InnerTube is unofficial. Results, formats and availability can change. Age-restricted or sign-in-only videos may fail. Live streams are excluded. Shorts are hidden by default. Disable **Hide Shorts** to allow supported Shorts cards and links. If a stream expires, refresh the tab.

The optional yt-dlp resolver is off by default. If playback fails, use **Use yt-dlp for this video** to resolve that video once. Enable **Recover failed streams automatically** in Settings to allow recovery when a stream is unavailable or a media request fails. For videos longer than a minute, Ember checks a small range later in the stream. If YouTube rejects it, Ember prepares a replacement locally while playback continues. A seek can still take longer if a replacement is not ready. Some videos may require a JavaScript runtime such as Node on PATH. The 1080p default limits resolution, and the format may be lower depending on availability.

### Faster resume

If a saved link is missing, Ember can prepare the most recent unfinished video in the background on Home. This requires automatic recovery, watch history and personalized Home. When the saved position is at least a minute in, Ember may request video details and run yt-dlp for that one video. Playback starts only when you open it. Turn off **Prepare the latest unfinished video on Home** under Playback to disable these requests.

For videos that previously needed recovery, Ember remembers the working resolution with the history entry. A direct open can start finding replacement links while it loads the video details.

With automatic recovery enabled, Ember can reuse replacement streams for recent videos. When saving history is also enabled, Ember stores Windows-protected playback links for up to eight unfinished videos in the local library. The links are usable for up to two hours per save or until shortly before their server expiration, whichever comes first. The resume cache stores no video files. Clearing history or disabling either option removes the stored links. Expired links are ignored and purged when the app starts.

## Downloads

Select **Download** under a video or in a video card’s right-click menu. Ember queues one video at a time and requests an MP4 up to the selected quality. Only download videos you have permission to save. Some videos may be unavailable. The download action runs the bundled yt-dlp and FFmpeg tools independently of automatic playback recovery.

Open **Library → Downloads** to switch between the stacked **Lists** overview and **All Downloads**, see progress, cancel a transfer, retry a failure, or play a saved MP4 directly in Ember. Downloads, local thumbnails, and offline English/Turkish subtitles are stored inside Ember’s own `Downloads` folder (removed automatically if you uninstall Ember, and preserved on upgrades). Create custom lists to organize offline videos via drag-and-drop or the right-click menu without duplicating MP4 files on disk, queue an entire YouTube playlist offline in one click, and play any list with an Up Next playlist sidebar and auto-advance. **Open folder** opens Ember’s `Downloads` folder. Keep Ember open until downloads finish. Unfinished transfers can leave data in the `.partial` subfolder. Use **Refresh** after moving files.

## Desktop and player controls

- Right-click a video for queue, background tab, history and recommendation actions. Undo a removal within five seconds. Marking a video unwatched removes its history entry and resume position.
- Drag tabs to reorder them. Ctrl+Shift+T reopens a closed page. Mouse back and forward buttons follow the current tab’s history.
- T toggles theater mode. P opens the current video in a separate, resizable always-on-top window. Changing tabs ends picture-in-picture. Press P or Escape to return. Double-click video for fullscreen. Scroll over video to change volume.
- Playback options include remembered speed from 0.5× to 2×. Speed changes also change pitch. Chapters are read from timestamped description lines. Windows media controls can display the active title and send play and pause commands. Ember keeps your display awake during active playback and switches automatically when your default Windows audio output changes (such as connecting Bluetooth earbuds).
- In **Settings → Appearance**, choose between an always-on blurred **Wallpaper** glass backdrop (stays visible when switching windows), **Window behind (Acrylic)**, or **Solid**, and toggle whether sidebar navigation opens in a new tab while watching a video.
- In Settings, star a keyword to give it twice as many slots per round when results are available. Hide watched videos, reset hidden recommendations or switch to a compact grid. Clearing the cache removes cached images and protected links without deleting your library.
- In **Settings → Playback → Audio language**, Ember prefers the original audio by default. Choose another language to prefer a dub when available.
- Use the **CC** menu in the player (or press **C**) to switch between Off, English, and Turkish subtitles for both online videos and offline downloads (preferring manual captions with auto-generated fallback). Set a default in **Settings → Playback → Default subtitles**.
- Optional session restore saves up to 32 pages including searches on this PC independently of history. Background pages load when selected.
- In **Settings → System**, select **Check for updates** and then **Install** to approve an available update. Startup checks are optional. Users upgrading from v1.5 should run the new installer or extract the portable ZIP to a fresh folder.

## Building from source

Use PowerShell 7. The tested setup uses Rust stable for `x86_64-pc-windows-gnu`, MSYS2 MinGW64 GCC and binutils (windres), UCRT64 libclang, PowerShell, curl and tar. The paths in `build.ps1` and `.cargo/config.toml` assume MSYS2 under `C:\msys64`. The build script downloads pinned FFmpeg and yt-dlp artifacts, verifies SHA-256 hashes, and packages the Windows release under `target`.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component rustfmt
rustup override set stable-x86_64-pc-windows-gnu
.\build.ps1 -Test
```

Install mingw-w64-x86_64-gcc, mingw-w64-x86_64-binutils and mingw-w64-ucrt-x86_64-clang using MSYS2 pacman. Run the commands above from the repository root. The portable ZIP and SHA-256 checksum appear under target. If the previous executable is running, pass a different output folder name with -Package Ember-Next.

For a distributable build, use `./build.ps1 -Public -Test` in a fresh PowerShell 7 session. This recompiles with Rust source path remapping and checks the executable for the current Windows profile path. See [the checklist](docs/RELEASING.md) before publishing.

Use `-Live` instead of `-Test` to include network integration tests and muted playback on the default audio device. For a longer headless playback check, set the RETUBE_SOAK_SECONDS environment variable to 120 before running the live suite. It reports frame gaps and exercises recovery, texture updates and history using a temporary library. The live checks depend on YouTube availability and public test videos.

## Building the installer

After the default portable build, run `./installer.ps1`. It verifies the archive, downloads the pinned Inno Setup compiler into target and writes the installer and checksum there. Run `./test-installer.ps1` to verify a separate test build with redirected shortcuts and no uninstall registry entry. The test installs and removes files only under target.

## Project

See [Contributing](CONTRIBUTING.md), [security reporting](SECURITY.md) and the [release checklist](docs/RELEASING.md). The Ember code is licensed under [Apache-2.0](LICENSE). Third-party components retain their own terms.

## Credits

Window setup and theme helpers are adapted from [UnityManual](https://github.com/Jisakai/UnityManual) with changes for Ember. See LICENSE-UnityManual.txt. The One Dark palette has a crimson accent and neutral glass highlights. Interaction design references [Apple Design](https://github.com/emilkowalski/skills/tree/main/skills/apple-design).

The portable build uses [FFmpeg shared libraries](https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/tag/autobuild-2026-12-16-13-58) from [FFmpeg source](https://github.com/FFmpeg/FFmpeg/tree/c00b149001) and the separate [yt-dlp executable](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12). See the corresponding upstream projects for build details, source and licenses.

The portable package includes the Rust dependency inventory and available license files in THIRD-PARTY.txt. LICENSE-yt-dlp-source.txt covers the upstream source. The bundled resolver includes additional dependency notices in resolver/_internal/THIRD_PARTY_LICENSES.txt. See [yt-dlp licensing](https://github.com/yt-dlp/yt-dlp#licensing) and the [FFmpeg build scripts](https://github.com/FFmpeg-Builds/FFmpeg-Builds).
