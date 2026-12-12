<h1 align="center">teri</h1>

<p align="center">
  <a href="README.md">简体中文</a> &nbsp; / &nbsp; <strong>English</strong>
</p>

<p align="center">
  <strong>A local session keeper for Claude Code, Codex and OpenCode</strong>
</p>

<p align="center">
  <code>teri</code> groups the native Claude Code, Codex and OpenCode sessions on your machine by project and shows them in a btop-style terminal UI. Browse with the arrow keys, and press Enter to resume, compress, hand off or export a session. Sessions whose files are gone stay recoverable from the archive.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20arm64-20252B?style=flat-square" alt="Linux x86_64 / arm64">
  &nbsp;
  <img src="https://img.shields.io/badge/macOS-supported-20252B?style=flat-square" alt="macOS">
  &nbsp;
  <img src="https://img.shields.io/badge/Rust-stable-20252B?style=flat-square" alt="Rust stable">
  &nbsp;
  <img src="https://img.shields.io/badge/TUI-Ratatui-FFA4A4?style=flat-square&amp;labelColor=20252B" alt="Ratatui TUI">
  &nbsp;
  <img src="https://img.shields.io/badge/Agents-Claude%20Code%20%7C%20Codex%20%7C%20OpenCode-BADFDB?style=flat-square&amp;labelColor=20252B" alt="Claude Code / Codex / OpenCode">
  &nbsp;
  <img src="https://img.shields.io/badge/License-MIT-20252B?style=flat-square" alt="MIT License">
</p>

<p align="center">
  <a href="#quick-start"><strong>Get started</strong></a> &nbsp; / &nbsp;
  <a href="docs/usage.en.md">User guide</a> &nbsp; / &nbsp;
  <a href="#what-it-shows">Features</a> &nbsp; / &nbsp;
  <a href="#keys">Keys</a>
</p>

<br>

<p align="center">
  <img src="assets/teri-hero.png" alt="teri: projects, sessions, activity chart and session preview" width="100%">
</p>

<p align="center">
  <sub>The screenshots show made-up demo sessions. The interface is in Simplified Chinese.</sub>
</p>

---

> [!IMPORTANT]
> **Your data stays on this machine.** teri makes no network calls and runs no background process. It only reads the session data that Claude Code, Codex and OpenCode write themselves (OpenCode's SQLite database is opened read-only). It writes to their directories only when you choose copy, move, restore or delete from a menu, and it always makes a full archive copy before it deletes anything.

## Quick start

**You need:** Linux (x86_64 / arm64) or macOS, stable Rust, and at least one of [Claude Code](https://docs.anthropic.com/en/docs/claude-code), the [Codex CLI](https://github.com/openai/codex) or [OpenCode](https://opencode.ai). For day-to-day use, see the [user guide](docs/usage.en.md).

```bash
git clone https://github.com/pentaoa/teri.git
cd teri
cargo install --path . --locked
```

Go to any project directory and type `teri`. teri adds the directory to its list, opens the UI and selects that project. A directory already on the list, or one inside a listed directory, is not added again. Each session goes to the deepest listed directory that contains its working directory.

On the first run, a background thread scans every session on the machine and archives the sessions of listed projects. Later runs only process files that have changed.

Run `teri --version` to see the installed version.

> [!NOTE]
> When you resume a session or start a new one, teri hands the terminal over to `claude`, `codex` or `opencode`. When that program exits, teri comes back to the same view and rescans. Press <kbd>q</kbd>, or <kbd>Esc</kbd> at the top level, to quit. Nothing keeps running afterwards.

## What it shows

| View | Content |
| --- | --- |
| **Projects** | Listed directories, how many sessions each has, and archive state (● all archived / ◐ has new content) |
| **Activity** | A btop-style bar chart of messages per day for the selected project. Its width follows the window |
| **Sessions** | `CL` / `CX` / `OC` badge, title, message count, last update, size and archive state. Claude titles come from the custom title, then the AI title, then the first prompt; Codex titles come from the thread name |
| **Preview** | Model, branch, tool-call count and the last few turns. teri reads only the end of the file, so even huge sessions show up at once |
| **Reader** | The whole conversation. Jump turn by turn and show or hide tool calls and their output. English wraps at word boundaries, Chinese per character |
| **Action menu** | Opens with Enter: resume, hand off to the other product, restart compressed, export, copy or move to another project, archive, restore, delete |

<p align="center">
  <img src="assets/teri-menu.png" alt="teri session action menu" width="100%">
</p>

<details>
<summary>Session actions in detail</summary>

| Action | What it does |
| --- | --- |
| **Resume this session** | Native resume with `claude --resume <id>`, `codex resume <id>` or `opencode --session <id>`, started in the session's original working directory |
| **Compress and continue in the other product** | Builds a handoff pack and opens a new session in another product (one entry per product) with the pack as its first message |
| **Compress and start a new session in the same product** | For when the context has grown too long: the new session carries only the compressed context |
| **Pack only** | Writes the pack to `~/.local/share/teri/packs/`. You can open it right away in your pager |
| **Export** | Markdown (conversation only), Markdown (with tool calls and output), raw JSONL (for OpenCode, JSON that `opencode session import` accepts), or the handoff pack. Secrets are masked first |
| **Copy / move to another project** | Rewrites the project paths inside the session and gives it a new session id, so you can resume it natively from the target directory. Move is copy, then archive and delete the original. Not available for OpenCode sessions yet |
| **Archive now / restore from archive** | gzip archive with a SHA-256 record. Restore checks the hash and never overwrites a file that is already there. OpenCode sessions are restored with `opencode session import` |
| **Delete** | Archives first and deletes only after checking the archive matches the file (OpenCode uses `opencode session delete`). You can still restore it later |

</details>

What goes into a **handoff pack**:

- The project directory, the Git state (branch, last commit, number of uncommitted changes) and the path of the original session file, so the new session can read details itself.
- The first two prompts always stay in, because they state the goal. After that, the pack fills from the newest messages backwards up to about 100 KB and notes how many messages it left out.
- Tool output is dropped. Each tool call becomes one line; for Codex calls wrapped in `exec_command`, only the command itself is kept.
- API keys, tokens, private key blocks and JWTs are replaced with `[REDACTED:kind]`.

A pack up to 96 KB is sent inline as the first message of the new session. A larger pack is passed by its file path.

<p align="center">
  <img src="assets/teri-reader.png" alt="teri reader view" width="100%">
</p>

The bottom line lists the keys for the current view. Results appear as floating notices that close after 4 seconds, or after 8 seconds for errors. Press `?` for help. The mouse wheel also scrolls.

## Keys

The arrow keys, <kbd>Enter</kbd> and <kbd>Esc</kbd> are enough for everything. Letter keys are shortcuts.

| Where | Key | Action |
| --- | --- | --- |
| Any list | ↑ ↓ or j k | Move the selection. PgUp / PgDn page through the list; Home / End jump to the first or last item |
| Projects | → or l | Open the project's sessions |
| Sessions | → or l | Open the reader |
| Sessions / reader | ← or h | Go back one level |
| Projects | Enter | Project menu: sessions, new Claude / Codex / OpenCode session, archive all, auto-archive on or off, remove from list |
| Sessions | Enter | Session action menu |
| Menu | ↑ ↓ / Enter or → / Esc or ← | Choose / run or open a submenu / go back. Keys 1–9 jump to that item |
| Confirm dialog | ← → / Enter / Esc | Switch between Cancel and the action / run it / cancel. Cancel is selected by default |
| Reader | ← → | Previous / next prompt |
| Reader | t or Tab | Show or hide tool calls and output without losing your place |
| Anywhere | Esc | Close a menu, leave the reader, clear the search; quits at the top level |

<details>
<summary>More shortcuts</summary>

| Where | Key | Action |
| --- | --- | --- |
| Sessions | `/` | Search titles, session ids, client and model; all words must match |
| Sessions | c | Resume the selected session |
| Sessions | t | Compress and continue in the other product |
| Sessions | e | Export |
| Sessions | a | Archive now |
| Sessions | d or Delete | Delete (archives first) |
| Anywhere | r or F5 | Rescan |
| Anywhere | Tab | Switch between the project and session panels |
| Anywhere | ? | Help |
| Anywhere | q or Ctrl+C | Quit |

</details>

## CLI (scripts / cron)

`teri` with no arguments adds the current directory and opens the UI. With a subcommand, teri prints the result and exits without opening the UI.

| Command | What it does |
| --- | --- |
| `teri` | Add the current directory to the list and open the UI |
| `teri open` | Open the UI without adding the current directory |
| `teri add [dir]` | Add a directory to the list |
| `teri rm [dir]` | Remove a directory from the list. No files are deleted |
| `teri ls` | Projects, session counts, sessions waiting to be archived, and last activity |
| `teri sessions [dir]` | List a project's sessions: archive state, client, id, messages, last update, size, title |
| `teri archive [--all] [--quiet]` | Archive sessions with new content in the current project, or in all projects |

```bash
teri ls
teri sessions ~/projects/web-app
# archive every hour
0 * * * * $HOME/.cargo/bin/teri archive --all --quiet
```

## Configuration

| Location | Content |
| --- | --- |
| `~/.local/share/teri/projects.json` | The project list and the auto-archive switch (follows `XDG_DATA_HOME`) |
| `~/.local/share/teri/index-cache.json` | Session metadata cache, invalidated by file size and modification time. Safe to delete |
| `~/.local/share/teri/archive/` | `{claude,codex,opencode}/<session-id>.jsonl.gz` with a matching `.json` (original path, byte count, SHA-256, stats) |
| `~/.local/share/teri/packs/` | Handoff packs |
| `~/teri-exports/<project>/` | Exports |

| Environment variable | Effect |
| --- | --- |
| `TERI_HOME` | Use a different data directory |
| `TERI_EXPORT_DIR` | Use a different export directory |
| `TERI_CLAUDE_BIN` / `TERI_CODEX_BIN` / `TERI_OPENCODE_BIN` | The `claude` / `codex` / `opencode` program to launch |
| `TERI_OPENCODE_DB` | The OpenCode database; defaults to `$XDG_DATA_HOME/opencode/opencode.db` |
| `CLAUDE_CONFIG_DIR` / `CODEX_HOME` | Same meaning as in Claude Code and Codex; teri reads sessions from there |

If an original file gets shorter or is rewritten, teri renames the older archive and keeps it. If an original file disappears, its session is still listed, marked ◌, and you can read, export or restore it.

## How it works

teri has no daemon and no async runtime. At startup, a background thread lists `~/.claude/projects/*/*.jsonl` and `~/.codex/sessions/**/rollout-*.jsonl`. Files missing from the cache, or whose size or modification time changed, are read line by line. teri first checks the line's `type` field, so it parses only message and tool-call lines and skips large items such as encrypted reasoning. Several files are processed in parallel. The results go into the cache and are merged with the archive index. OpenCode keeps sessions in SQLite: teri opens the database read-only and gets the stats with aggregate queries. To archive a session it exports it as JSONL whose content matches `opencode session export`, and restoring hands it to `opencode session import`. Ratatui draws the UI, and the preview reads only the last 256 KB of a file.

```mermaid
flowchart LR
    A[Claude Code<br/>~/.claude/projects] --> C[Parallel scan<br/>size + mtime cache]
    B[Codex<br/>~/.codex/sessions] --> C
    O[OpenCode<br/>opencode.db read-only] --> C
    C --> D[Group by cwd into projects]
    E[Archive index<br/>archive/*.json] --> D
    D --> F[Ratatui UI]
    F -->|resume / new session| G[claude / codex / opencode]
    F -->|compress| H[Handoff pack]
    F -->|archive / restore| E
```

<details>
<summary>Project layout</summary>

```text
assets/                        README screenshots (made-up demo sessions)
docs/usage.en.md               Day-to-day usage
src/main.rs                    Command-line entry and subcommands
src/tui.rs                     UI: panels, menus, reader, background jobs
src/model.rs                   Project list, session scan and cache, archive and restore
src/ops.rs                     Reading, export, handoff packs, copy and move, delete, launch commands
src/opencode.rs                OpenCode: read-only SQLite, JSONL export, import / delete
src/parse.rs                   Claude / Codex / OpenCode native records → role, kind, text
src/util.rs                    Time, atomic writes, secret masking, UUIDs
```

</details>

## Development

```bash
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

## License

[MIT](LICENSE)
