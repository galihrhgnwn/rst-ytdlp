# rst-ytdlp

A fast YouTube downloader written in Rust. YouTube-only command line tool, inspired by `yt-dlp`.

> **Note:** this project is a from-scratch Rust implementation that focuses on YouTube only. It is **not** a fork of yt-dlp (which is Python and supports dozens of sites). A big thank-you to the yt-dlp team for the reverse-engineering work and format semantics that made this kind of tool possible.

## Features

- Accepts one or more video URLs or IDs on the command line in a single invocation
- Fetches video information through YouTube's InnerTube API (Android client)
- Returns direct stream URLs, no JavaScript deciphering required for the supported clients
- List every available format for a video
- Downloads the best video + audio pair and merges them with ffmpeg
- Extracts audio and converts to mp3 / m4a / opus / flac / wav
- Chooses a maximum resolution with `-f 720` etc.
- Progress bars, quiet mode, verbose mode
- `--simulate` previews the download plan without writing any files
- `--dump-json` prints the raw InnerTube player response for scripting or debugging
- `--batch-file` downloads many videos from a list in one run
- `--ignore-errors` continues with the remaining inputs when one fails
- `--max-downloads <N>` stops after handling at most N inputs
- `--concurrent-downloads <N>` downloads up to N videos at the same time (default: 1)
- `--sleep-interval <SECONDS>` waits between inputs to stay under rate limits
- `--limit-rate <RATE>` throttles downloads to at most RATE bytes/second (K/M/G suffixes supported)
- `--min-filesize` / `--max-filesize` skip videos whose estimated download size lies outside a range
- `--cookies FILE` loads a Netscape-format cookie file for logged-in or region-gated downloads
- `--skip-download` fetches metadata and saves sidecars without downloading the media streams
- `--output` templates such as `%(title)s.%(ext)s`, also with `--batch-file` and `--no-merge` (each stream gets its own extension)
- `--write-thumbnail` saves the video thumbnail image next to the download
- `--write-subs` saves the video's caption track as a WebVTT file next to the download
- `--sub-lang <LANG>` selects the caption language to save (default: en; falls back to the first track)
- `--list-subs` lists the available caption tracks for the video and exits
- `--download-archive FILE` skips videos already recorded as downloaded in FILE
- `--write-info-json` saves the raw InnerTube player response as a `.info.json` file next to the download
- `--print` prints a metadata template such as `%(title)s` and exits without downloading
- Automatic retries with exponential backoff for transient API errors (429, 5xx)
- Downloads the best video and audio streams concurrently before merging
- Graceful Ctrl-C handling that removes partial temporary files
- Clearer errors when a video is a livestream or premiere and cannot be downloaded
- Shell completions for bash, zsh, fish, powershell, and elvish
- Playlist support: pass a playlist URL or id (PL..., UU..., OLAK5uy_...) to download every video in it
- `--playlist-items` selects a subset of a playlist by position (e.g. `1-3,5,8-`)
- `--playlist-start` / `--playlist-end` bound a playlist by position (e.g. `--playlist-start 2 --playlist-end 5`)
- `--search <QUERY>` searches YouTube and prints the top matching videos without downloading
- `--search-limit <N>` limits how many search results are printed (default: 10)
- YouTube-only by design: one site, done well

## Requirements

- Rust 1.75 or newer
- `ffmpeg` on `PATH` (only needed for merging or audio conversion; set `FFMPEG_PATH` to point at a specific binary)
- Network access to `youtube.com`

## Build

```sh
cargo build --release
```

The binary is written to `target/release/rst-ytdlp`. You can copy it anywhere:

```sh
install -m755 target/release/rst-ytdlp ~/.local/bin/
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup and contribution guidelines.

## Usage

```
Usage: rst-ytdlp [OPTIONS] [URLS]...

Arguments:
  [URLS]...  One or more video URLs or IDs (omit when using --batch-file)

Options:
  -o, --output <OUTPUT>            Output file path or template (default: "<title>.<ext>" in the current directory)
  -x, --extract-audio              Extract audio only
      --audio-format <AUDIO_FORMAT>  Target audio container: mp3, m4a, opus, flac, wav [default: mp3]
  -f, --format <FORMAT>            Preferred video height in pixels (e.g. 720, 1080). Default: highest available
      --list-formats                Only list the available formats and exit
      --no-merge                    Do not merge video and audio with ffmpeg; save the streams separately
      --simulate                    Print what would be downloaded without writing any files
      --dump-json                  Print the raw InnerTube player response as JSON and exit
      --batch-file <FILE>           Read video URLs or IDs from a file, one per line
      --completions <SHELL>         Generate shell completions and exit [possible values: bash, zsh, fish, powershell, elvish]
      --proxy <URL>                Route HTTP traffic through a proxy (e.g. http://proxy:8080)
      --write-subs                  Save the video's caption track as WebVTT
      --sub-lang <LANG>             Caption language code [default: en]
      --list-subs                   List the available caption tracks and exit
      --download-archive <FILE>     Skip videos already recorded in FILE
      --retries <RETRIES>           Number of attempts per request [default: 3]
      --ignore-errors               Continue with remaining inputs when one fails
      --max-downloads <N>           Stop after handling at most N inputs
      --concurrent-downloads <N>   Number of videos to download at once [default: 1]
      --sleep-interval <SECONDS>    Wait this many seconds between handled inputs
      --limit-rate <RATE>           Cap download speed (e.g. 500K, 2M)
      --cookies <FILE>              Load cookies from a Netscape-format cookie file
      --skip-download               Fetch metadata/sidecars without downloading the media streams
      --write-info-json             Write the raw player response to a .info.json file
      --print <TEMPLATE>            Print a template field after fetching info, then exit
  -q, --quiet                      Do not render a progress bar
  -v, --verbose                    Print extra diagnostics
  -h, --help                       Print help
  -V, --version                    Print version
```

### Examples

Download the best quality:

```sh
rst-ytdlp "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Download several videos in one run:

```sh
rst-ytdlp "https://www.youtube.com/watch?v=jNQXAC9IVRw" "https://youtu.be/dQw4w9WgXcQ"
```

All per-input options apply to every URL, and `--ignore-errors` keeps the run
going past a failure. For larger lists, `--batch-file` is more convenient.

List all available formats:

```sh
rst-ytdlp --list-formats jNQXAC9IVRw
```

Download at most 720p:

```sh
rst-ytdlp -f 720 "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Extract audio as MP3:

```sh
rst-ytdlp -x "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Extract audio as M4A:

```sh
rst-ytdlp -x --audio-format m4a "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Keep the video and audio streams separate (no merge):

```sh
rst-ytdlp --no-merge "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Preview a download without writing files:

```sh
rst-ytdlp --simulate "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Inspect the raw InnerTube response for a video:

```sh
rst-ytdlp --dump-json "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Download several videos from a file:

```sh
rst-ytdlp --batch-file urls.txt
```

Each line of the file is one URL or video id. Blank lines and lines starting with `#` are ignored.

Stop after the first three successful downloads, and keep going past failures:

```sh
rst-ytdlp --batch-file urls.txt --ignore-errors --max-downloads 3
```

Download up to four videos at once from a batch file:

```sh
rst-ytdlp --batch-file urls.txt --concurrent-downloads 4
```

With `--concurrent-downloads`, the `--max-downloads` limit counts how many
videos are started, like yt-dlp; a failed input still counts toward it.

Fetch metadata, thumbnail, and subtitles without downloading the media streams:

```sh
rst-ytdlp --skip-download --write-thumbnail --write-subs "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Limit the download speed so background downloads do not saturate the connection:

```sh
rst-ytdlp --limit-rate 1M "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Skip videos whose final download would be larger than 200 MB:

```sh
rst-ytdlp --max-filesize 200M "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

The size is estimated from the selected streams' advertised content lengths
before anything is written to disk; videos without a reported size are never
filtered out.

Download a video that needs a logged-in cookie. Export your browser cookies in
Netscape format (most cookie-export extensions support this) and pass the file:

```sh
rst-ytdlp --cookies cookies.txt "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Choose the output file name:

```sh
rst-ytdlp -o myvideo "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Use an output template to name files from video metadata:

```sh
rst-ytdlp -o "%(title)s.%(ext)s" "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Supported fields are `%(title)s`, `%(id)s`, `%(uploader)s`, `%(duration)s`
(seconds), `%(duration_string)s` (HH:MM:SS), `%(view_count)s`,
`%(webpage_url)s`, and `%(ext)s`.
When combining `--output` with `--batch-file`, use a template so every video
gets its own filename, for example `%(id)s.%(ext)s`.

Save the video thumbnail next to the download:

```sh
rst-ytdlp --write-thumbnail "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Save captions alongside the video (default language is English):

```sh
rst-ytdlp --write-subs "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Pick the caption language explicitly:

```sh
rst-ytdlp --write-subs --sub-lang id "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Download only videos not yet recorded in an archive, and skip them on future runs:

```sh
rst-ytdlp --download-archive archive.txt --batch-file urls.txt
```

Each successful download appends its video id to the archive file. Videos
whose id is already in the file are skipped without contacting YouTube.

Download a particular slice of a playlist (positions are 1-based; the spec
accepts single numbers, ranges, and open-ended ranges):

```sh
rst-ytdlp --playlist-items 1-3 "https://www.youtube.com/playlist?list=PL..."
rst-ytdlp --playlist-items 5,8- "https://www.youtube.com/playlist?list=PL..."
```

`1-3` downloads the first three videos, `5` only the fifth, `8-` everything
from the eighth onward, and `-3` the first three. Positions refer to the
order of the expanded playlist for the run.

Alternatively, use the familiar bound flags to download a window of items:

```sh
rst-ytdlp --playlist-start 2 --playlist-end 5 "https://www.youtube.com/playlist?list=PL..."
rst-ytdlp --playlist-start 3 "https://www.youtube.com/playlist?list=PL..."
```

The bound flags combine with `--playlist-items` when both are needed.

Save the raw player response alongside the video (useful for scripting or
debugging, similar to yt-dlp's `--write-info-json`):

```sh
rst-ytdlp --write-info-json "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

The metadata is written as `Title.info.json` next to the download, or
according to `--output` when a template is given.

Print a single metadata field for scripting and exit without downloading:

```sh
rst-ytdlp --print "%(title)s" "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

Templates accept the same fields as `--output`, for example:

```sh
rst-ytdlp --print "%(uploader)s - %(title)s" "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

For scripting, `--print` returns the raw metadata values, not the filename
sanitized text used by `--output`. For example, a video titled `a/b` prints
as `a/b` with `--print`, while the `--output` template writes `a_b`.

Generate shell completions for your shell:

```sh
rst-ytdlp --completions bash > /etc/bash_completion.d/rst-ytdlp
rst-ytdlp --completions fish > ~/.config/fish/completions/rst-ytdlp.fish
```

Route all downloads through a proxy:

```sh
rst-ytdlp --proxy http://127.0.0.1:8080 "https://www.youtube.com/watch?v=jNQXAC9IVRw"
```

## How it works

1. **Warm up the cookie jar.** The tool visits the watch page first (with browser-like headers) so the session is treated as a normal client.
2. **Ask InnerTube for the player response.** A POST to `youtubei/v1/player` with the Android client identifier and the public API key that ships with the YouTube app returns the video metadata and stream list.
3. **Pick streams.** Clean progressive formats (video + audio in one file) and adaptive formats (separate video / audio tracks) are ranked; the best match for the requested settings is selected.
4. **Download.** The selected stream(s) are streamed to disk with a progress bar.
5. **Merge / convert.** If a video and an audio track were downloaded separately, ffmpeg copies them into a single MP4. For audio-only mode, ffmpeg transcodes to the requested container.

### Pipeline overview

```mermaid
flowchart TD
    A[CLI arguments] --> B{Input source}
    B -->|URL or ID| C[resolve_inputs]
    B -->|--batch-file| C
    C --> D[expand_playlists]
    D --> E[apply_playlist_items]
    E --> F[process_each]
    F --> G[run_video]
    G --> H[api::fetch_player_response]
    H --> I{Mode}
    I -->|--simulate / --print / --dump-json / --list-formats / --list-subs| J[Print and exit]
    I -->|--write-thumbnail| K[Download thumbnail]
    I -->|--write-subs| L[Fetch caption track, convert to WebVTT]
    I -->|download| M[plan::build_plan]
    M --> N[dl::download video and audio]
    N -->|merge| O[merge::merge_video_audio]
    N -->|--extract-audio| P[merge::convert_audio]
    N -->|--no-merge| Q[Save streams separately]
    O --> R[Write .info.json, record archive]
    P --> R
    Q --> R
```

## References

- [yt-dlp](https://github.com/yt-dlp/yt-dlp) - inspiration and format semantics
- [rustube](https://github.com/DzenanJupic/rustube) and [rusty_ytdl](https://github.com/Mithronn/rusty-ytdl) - helpful prior art in Rust
- YouTube InnerTube API (undocumented, reverse-engineered by the community)

## License

MIT
