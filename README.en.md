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
> **Data and permissions** Archiving, searching and L1/L2 handoff preparation run locally. L3 summaries and project briefs use your configured model client. A handoff shares the selected context with the receiving client. teri archives and verifies a session before removing its native copy.

## Quick start

Use Linux or macOS on x86_64 or ARM64 with [Claude Code](https://docs.anthropic.com/en/docs/claude-code), the [Codex CLI](https://github.com/openai/codex) or [OpenCode](https://opencode.ai). See the [user guide](docs/usage.en.md) for daily use.

**Install a binary**  Download the appropriate `.tar.gz` and `SHA256SUMS` from [GitHub Releases](https://github.com/pentaoa/teri/releases/latest). Choose `unknown-linux-musl` for Linux or `apple-darwin` for macOS. Use `aarch64` for Apple silicon or other ARM64 systems and `x86_64` for Intel or AMD. Verify the SHA-256 checksum, extract the archive, place `teri` on your PATH and run `teri --version`.

**Build from source**  Install stable Rust and a C compiler.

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
| **Sessions** | `CL` / `CX` / `OC` badge, title, message count, context gauge (`▰▰▰▱▱ 72%`; ⟳n means the client compacted it n times), last update, storage (native data plus current archive) and archive state. Claude titles come from the custom title, then the AI title, then the first prompt; Codex titles come from the thread name |
| **Preview** | Model, branch, tool-call count, current context use, compaction count and the last few turns. The bottom border shows native size, archive size and total usage |
| **Reader** | The whole conversation. Jump turn by turn and show or hide tool calls and their output. Native compactions show as a divider plus the summary. Press <kbd>p</kbd> to pin a message |
| **Action menu** | Opens with Enter: resume, context analysis, hand off to another product, restart compressed, slim and continue, packs, export, copy or move, archive, restore, delete |

<p align="center">
  <img src="assets/teri-menu.png" alt="teri session action menu" width="100%">
</p>

## Context management

Since 0.3, teri treats context as a first-class thing: you can see it, compress it well, and manage all three clients' native compaction from one place. The rule is **native first**: settings go into each client's own config, hooks use each client's own hook system, and forking, renaming and hand-offs go through each client's own commands and APIs. teri only fills in what the clients don't offer.

| Feature | What it does |
| --- | --- |
| **Context gauge** | Reads the token usage each client records (Claude's `usage`, Codex's `token_count`, OpenCode's `tokens`) and shows it as a share of the window |
| **Context analysis** | Press <kbd>i</kbd>: what the live context is made of (tool output, tool calls, thinking, injected instructions…), split by tool, the largest items, and what could be saved (files read again and again, huge outputs) |
| **Compaction timeline** | Recognises each client's native compaction record (Claude `compact_boundary`, Codex `compacted`, OpenCode `compaction`) and shows the pre-compaction token count and the summary in the reader |
| **Tiered packs** | Press <kbd>z</kbd>, or pick a hand-off action, to open a preview. ← → choose a level and show tokens before and after:<br>**L1 Trimmed conversation**: starts from the native compaction summary and adds the conversation since then. Each tool call takes one line and errors are kept<br>**L2 Structured**: no model call. Goal, todos, files changed, commands and their results, recent errors and Git state, taken from the tool calls<br>**L3 Model summary**: your own `claude -p` or `codex exec` writes the hand-off (no tools, no saved session). The preview only reads cached summaries. Press Enter on L3 to generate a missing summary |
| **Pins** | Press <kbd>p</kbd> in the reader. Pinned messages are kept verbatim in every pack, and the compaction hooks put them back afterwards |
| **Slim and continue** | Copies the session into a new one in which every tool output over 1.5k tokens becomes a one-line note, then resumes it natively. The original is untouched (Claude, Codex) |
| **Compaction policy** | Project menu → "Compaction policy…": set auto-compaction on/off and its trigger point for all three clients, per project or globally. teri always backs a config file up before writing it |
| **One compaction prompt** | One prompt (`~/.local/share/teri/compact-prompt.md`) feeds L3 summaries, the Claude compaction hook, and Codex's `experimental_compact_prompt_file` |
| **Compaction hooks** | Installs `PreCompact` / `SessionStart(compact)` hooks. Before compaction teri archives the session in full and writes an L2 checkpoint; Claude writes its summary following the shared prompt; afterwards pins, todos and changed files are put back into context |
| **OpenCode compaction plugin** | Installs `.opencode/plugins/teri.js`, which uses OpenCode's native `compaction` hook: archive and checkpoint first, then hand the shared prompt, pins and working state to OpenCode's summarizer |
| **Claude status line** | `teri statusline` plugs into Claude's native `statusLine`: context gauge, compaction count, and a nudge near the compaction point (`TERI_STATUSLINE_WARN`, default 80%) |
| **Budget for the target window** | A pack is capped at a share of the receiving product's window (default 15%, `TERI_PACK_PCT`) |
| **Edit before hand-off** | Press <kbd>e</kbd> in the pack preview to open the current level in `$EDITOR`; Enter then uses your edited version |
| **Fork from any turn** | Press <kbd>f</kbd> in the reader to fork a new session that keeps everything up to that turn. OpenCode uses its own `session.fork`; at the last turn Claude uses `--fork-session` and Codex `codex fork`; mid-way, teri writes a truncated copy |
| **Merge sessions into one hand-off** | Press <kbd>Space</kbd> to mark sessions, then "Merge the marked sessions" in the menu: each session's structured state and last turns go into one pack |
| **Cross-client handoff** | Keep the original. Codex can receive the pack and title over local app-server stdio. Claude uses a file and `--name`. The pack body stays out of argv |

<details>
<summary>Compaction settings across clients</summary>

| Setting | Claude Code | Codex | OpenCode |
| --- | --- | --- | --- |
| This project | `.claude/settings.local.json` | `.codex/config.toml`, `.codex/hooks.json` (trusted projects only) | `opencode.json` |
| Global | `~/.claude/settings.json` | `~/.codex/config.toml`, `~/.codex/hooks.json` | `~/.config/opencode/opencode.json` |
| Auto-compaction switch | `autoCompactEnabled` | — | `compaction.auto` |
| Trigger point | `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` (under `env`) | `model_auto_compact_token_limit` | `compaction.buffer` |
| Compaction prompt | `PreCompact` hook output | `experimental_compact_prompt_file` | Added to the summarizer's system prompt by the plugin's `compaction` hook |
| Compaction hooks | `PreCompact`, `SessionStart` | `PreCompact`, `SessionStart` (approve once with `/hooks` in Codex) | `.opencode/plugins/teri.js` (global: `~/.config/opencode/plugins/`) |
| Transcript retention | `cleanupPeriodDays` (deleted after 30 days by default) | — | — |
| Status line | `statusLine` → `teri statusline` | Codex has its own | — |

</details>

## Sessions and projects

| Feature | What it does |
| --- | --- |
| **Subagent sessions** | Claude `subagents/`, Codex sub-threads and auto-review (guardian) sessions, and OpenCode child sessions hang under their parent (⑂n in the list, browsable from the menu) instead of cluttering the list |
| **Compressed and archived Codex sessions** | Reads the `.jsonl.zst` files Codex compresses and sessions archived with `codex archive`; resuming runs `codex unarchive` first |
| **Full-text search** | Press <kbd>S</kbd> to search the conversation, tool calls and output of every session in the project; Enter jumps to the message. CLI: `teri grep` |
| **Rename** | Writes each client's own title: Claude's `custom-title` record (what `/rename` writes), Codex's `session_index.jsonl`, OpenCode's `session.update` |
| **Stars and notes** | <kbd>s</kbd> stars a session; notes come from the menu. Both live in teri only. Filter the list by `★` to see starred sessions |
| **Usage stats** | `teri stats`: sessions, messages, input / cached / output tokens per client (subagents included), the cost OpenCode records, the last 14 days, and the most expensive sessions |
| **Cleanup** | `teri prune --days N`: sessions untouched for N days are archived in full, checked, then deleted from their original place. Preview by default |
| **Project memory** | Project menu → "Project memory…": your own claude / codex distills a project brief from recent sessions; after a preview it goes into a teri block in `AGENTS.md` (read natively by Codex and OpenCode). One more step adds `@AGENTS.md` to `CLAUDE.md`, so all three read the same file |

<details>
<summary>Session actions in detail</summary>

| Action | What it does |
| --- | --- |
| **Resume this session** | Native resume with `claude --resume <id>`, `codex resume <id>` or `opencode --session <id>`, started in the session's original working directory |
| **Compress and continue in the other product** | Builds a handoff pack and opens a new session in another product (one entry per product) which starts from the pack |
| **Compress and start a new session in the same product** | For when the context has grown too long: the new session carries only the compressed context |
| **Context analysis** | See "Context management" above |
| **Slim and continue** | Makes a slimmed copy and resumes it; the original is untouched |
| **Pack only** | L1, L2 or L3, written to `~/.local/share/teri/packs/`. You can open it right away in your pager |
| **Rename / star / note** | See "Sessions and projects" above |
| **Subagent sessions** | Shown when the session has any; read-only |
| **Merge the marked sessions** | Shown when two or more sessions are marked with Space |
| **Export** | Markdown (conversation only), Markdown (with tool calls and output), raw JSONL (for OpenCode, JSON that `opencode session import` accepts), or the handoff pack. Secrets are masked first |
| **Copy / move to another project** | Rewrites the project paths inside the session and gives it a new session id, so you can resume it natively from the target directory. Move is copy, then archive and delete the original. Not available for OpenCode sessions yet |
| **Archive now / restore from archive** | gzip archive with a SHA-256 record. Restore checks the hash and never overwrites a file that is already there. OpenCode sessions are restored with `opencode session import` |
| **Delete** | Archives first and deletes only after checking the archive matches the file (OpenCode uses `opencode session delete`). You can still restore it later |

</details>

**What goes into a handoff pack**

- Press `t` to preview the pack. Choose `1` for the native summary and subsequent conversation, `2` for structured state and recent turns or `3` for a model summary. The preview reports included and shortened segments.
- L1 and L2 supplement the conversation with selected user corrections, constraints, error excerpts and short test or evaluation results. Pin important conclusions with `p` in the reader or edit the pack with `e`. Generated packs mask recognizable secrets.
- The new session shares project files and keeps an independent history. teri carries the original title over when supported. Codex can fall back to reading a file. See the [handoff guide](docs/usage.en.md#compressing-and-handing-off).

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
| Projects | Enter | Project menu: sessions, new Claude / Codex / OpenCode session, archive all, auto-archive on or off, compaction policy, project memory, storage usage, remove from list |
| Sessions | Enter | Session action menu |
| Menu | ↑ ↓ / Enter or → / Esc or ← | Choose / run or open a submenu / go back. Keys 1–9 jump to that item |
| Confirm dialog | ← → / Enter / Esc | Switch between Cancel and the action / run it / cancel. Cancel is selected by default |
| Reader | ← → | Previous / next prompt |
| Reader | t or Tab | Show or hide tool calls and output without losing your place |
| Reader | p | Pin or unpin the message marked ▸; n / N jump to the next / previous message |
| Reader | f | Fork a new session from the turn marked ▸ |
| Pack preview | e | Edit the current level in `$EDITOR`; Enter uses the edited version |
| Pack preview | ← → / ↑ ↓ / Enter | Switch L1 / L2 / L3 / scroll / use it (L3 is generated first if needed) |
| Compaction policy | ↑ ↓ / ← → / Enter | Choose / change / save |
| Anywhere | Esc | Close a menu, leave the reader, clear the search; quits at the top level |

<details>
<summary>More shortcuts</summary>

| Where | Key | Action |
| --- | --- | --- |
| Sessions | `/` | Search titles, session ids, client and model; all words must match |
| Sessions | b | Sort largest first. Press again to return to newest first. |
| Sessions | c | Resume the selected session |
| Sessions | t | Compress and continue in another product |
| Sessions | z | Build a pack (L1 / L2 / L3) |
| Sessions | i | Context analysis |
| Sessions | Space | Mark (for a merged hand-off) |
| Sessions | s | Star / unstar |
| Anywhere | S | Full-text search across the project's sessions |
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
| `teri sessions [dir] --sort size` | List native, archived and total storage for each session, largest first, including separate rows for child sessions |
| `teri sessions [dir]` | List a project's sessions: archive state, client, id, messages, last update, size, title |
| `teri archive [--all] [--quiet]` | Archive sessions with new content in the current project, or in all projects. For append-only logs only the new part is compressed |
| `teri ctx <session-id>` | Context analysis: usage, make-up, largest items, possible savings, compaction history |
| `teri pack <session-id> [--level 1\|2\|3]` | Build a pack and print its path |
| `teri pack <id> <id>...` | Merge several sessions into one pack |
| `teri slim <session-id>` | Make a slimmed copy and print the new session file |
| `teri fork <session-id> [--turn N]` | Fork keeping the first N turns (default: all) and print the command that opens it |
| `teri rename <session-id> <title>` | Rename, written to the client's own title record |
| `teri grep <words> [--all]` | Full-text search |
| `teri stats [dir] [--all] [--days N]` | Usage stats |
| `teri prune --max-size 2G [--days N] [--all] [--yes]` | Preview oldest-first cleanup by total native session size. Archives are separate. See Storage usage in the project menu. |
| `teri prune --days N [--all] [--yes]` | Clean up sessions untouched for N days (archived first; preview without `--yes`) |
| `teri memory [--link]` | Project memory files; `--link` adds `@AGENTS.md` to CLAUDE.md |
| `teri brief [--write]` | Distill a project brief; `--write` puts it in AGENTS.md's teri block |
| `teri statusline` | Claude status line (reads Claude's JSON on stdin) |
| `teri hook <event> --client <c>` | Entry point for the compaction hooks (teri installs these; you rarely run it by hand) |

```bash
teri ls
teri sessions ~/projects/web-app
teri ctx 3f2a91c0
teri pack 3f2a91c0 --level 2
teri grep "connection refused"
teri stats --all --days 30
teri prune --days 90          # see what would go first
teri prune --max-size 2G --days 30  # target 2 GB and keep the last 30 days
# archive every hour
0 * * * * $HOME/.cargo/bin/teri archive --all --quiet
```

## Configuration

| Location | Content |
| --- | --- |
| `~/.local/share/teri/projects.json` | The project list and the auto-archive switch (follows `XDG_DATA_HOME`) |
| `~/.local/share/teri/index-cache.json` | Session metadata cache, invalidated by file size and modification time. Safe to delete |
| `~/.local/share/teri/archive/` | `{claude,codex,opencode}/<session-id>.jsonl.gz` with a matching `.json` (original path, byte count, SHA-256, stats) |
| `~/.local/share/teri/packs/` | Handoff packs (`*-l1.md` / `-l2.md` / `-l3.md`), including checkpoints left by the compaction hooks |
| `~/.local/share/teri/compact-prompt.md` | The shared compaction prompt. Written with defaults on first use; edit it freely |
| `~/.local/share/teri/pins.json` | Pinned messages |
| `~/.local/share/teri/marks.json` | Stars and notes |
| `~/.local/share/teri/summaries/` | L3 summary cache keyed by source client, session ID, size, modification time, summarizer client, compaction prompt and pins |
| `~/.local/share/teri/events.jsonl` | Compaction hook log (time, session, trigger, context before, checkpoint path, errors) |
| `~/teri-exports/<project>/` | Exports |

| Environment variable | Effect |
| --- | --- |
| `TERI_HOME` | Use a different data directory |
| `TERI_EXPORT_DIR` | Use a different export directory |
| `TERI_CLAUDE_BIN` / `TERI_CODEX_BIN` / `TERI_OPENCODE_BIN` | The `claude` / `codex` / `opencode` program to launch |
| `TERI_OPENCODE_DB` | The OpenCode database; defaults to `$XDG_DATA_HOME/opencode/opencode.db` |
| `CLAUDE_CONFIG_DIR` / `CODEX_HOME` | Same meaning as in Claude Code and Codex; teri reads sessions from there |
| `TERI_SUMMARIZER` | Which client writes L3 summaries: `claude` or `codex`. By default the session's own client is preferred |
| `TERI_CLAUDE_WINDOW` / `TERI_CODEX_WINDOW` / `TERI_OPENCODE_WINDOW` | Override the context window used by the gauge, e.g. `200k`, `1m`. By default Codex uses the value it records; for the others teri infers it from usage (over 200k means 1M) |
| `TERI_PACK_PCT` | Largest share of the receiving product's window a pack may take, default 15 |
| `TERI_STATUSLINE_WARN` | Status line warning threshold in percent, default 80 |

If an original file gets shorter or is rewritten, teri renames the older archive and keeps it. If an original file disappears, its session is still listed, marked ◌, and you can read, export or restore it.

## How it works

teri has no daemon and no async runtime. At startup, a background thread lists `~/.claude/projects/*/*.jsonl` (including `subagents/`) and `~/.codex/sessions/**/rollout-*.jsonl(.zst)` and `~/.codex/archived_sessions/`. Files missing from the cache, or whose size or modification time changed, are read line by line. teri first checks the line's `type` field, so it parses only message and tool-call lines and skips large items such as encrypted reasoning. Several files are processed in parallel. The results go into the cache and are merged with the archive index. OpenCode keeps sessions in SQLite: teri opens the database read-only and gets the stats with aggregate queries. To archive a session it exports it as JSONL whose content matches `opencode session export`, and restoring hands it to `opencode session import`. Ratatui draws the UI. The preview loads and wraps text in the background, skipping intermediate selections during fast scrolling. For plain logs it reads backwards in blocks until it finds 14 messages. It caches up to 16 previews until the next scan.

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

Context analysis and packs start from the same event stream: each client's native records become prompts, replies, thinking, tool calls, tool output, injected content and compactions, each with an estimated token count (one per CJK character, one per 4 bytes otherwise), scaled to the measured usage when there is one. When archiving append-only logs (Claude, Codex), teri checks the SHA-256 of the prefix the old archive covers; if it matches, only the new part is compressed and appended as another gzip member.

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
src/context.rs                 Unified event stream: context use, make-up, compactions, structured state
src/pack.rs                    L1 / L2 / L3 packs, the shared compaction prompt, model summaries
src/pins.rs                    Pinned messages
src/policy.rs                  Reading and writing each client's compaction settings and hooks (with backups)
src/hook.rs                    Compaction hooks: snapshot, checkpoint, re-inject; Claude status line
src/memory.rs                  Project memory: the AGENTS.md brief block, the CLAUDE.md import
src/marks.rs                   Stars and notes
src/parse.rs                   Claude / Codex / OpenCode native records → role, kind, text
src/util.rs                    Time, atomic writes, secret masking, UUIDs
```

</details>

## Roadmap

0.3.0 was the first "context management" release; 0.4.0 finishes most of the list. The list comes from a code review of 0.2 and a feature discussion; items are ticked as they land.

**Fixes**

- [x] Claude's compaction summary was counted and shown as one of your prompts
- [x] Packs ignored the summaries the clients wrote themselves
- [x] Packs dropped all tool output, errors included
- [x] Packs were budgeted in bytes, not tokens, so Chinese sessions were cut too hard
- [x] The UI froze while a pack was built (now built in the background)
- [x] Every archive run re-compressed the whole file (now incremental)
- [x] Pack text reached `claude` / `codex` / `opencode` as a command-line argument, so other users on the machine could see it with `ps` (0.4: native `--append-system-prompt-file`, or the model reads the file)
- [x] Claude subagent sessions, Codex `.zst` and archived sessions, and OpenCode child sessions were not read (0.4)

**See the context**

- [x] Context gauge: usage as a share of the window, in the list
- [x] Compaction timeline: each native compaction in the reader, the count in the list
- [x] Context make-up: by kind and by tool, plus the largest items
- [x] Waste hints: files read again and again, huge tool outputs
- [x] Per-project token and cost stats (`teri stats`; only OpenCode records cost)

**Compression engine**

- [x] Continue from the native compaction summary (L1)
- [x] Structured pack: goal, todos, changes, command results, errors, Git (L2)
- [x] Tiered preview: ← → to switch, with live before/after token counts
- [x] Model summaries from your own `claude -p` / `codex exec` (L3), cached
- [x] Pinned messages always survive
- [x] Tool outputs with errors are kept
- [x] Token-based budgets
- [x] Budget for the receiving product's window (default 15%, `TERI_PACK_PCT`)
- [x] Edit the pack in `$EDITOR` before handing off
- [ ] Pick which items to carry over

**Working with each client's compaction**

- [x] Compaction policy panel: auto-compaction for all three, per project or global
- [x] One compaction prompt shared by Claude (via the hook) and Codex (via config)
- [x] Compaction hooks: full archive plus an L2 checkpoint before compaction
- [x] Put pins and working state back after compaction
- [x] `teri statusline`: context gauge for the Claude status line, with a hand-off hint past a threshold
- [x] OpenCode compaction prompt and hooks (through the native plugin `compaction` hook)

**Session surgery**

- [x] Slim and continue (Claude, Codex)
- [ ] Slimming for OpenCode (for now, use its native `compaction.keep` and the plugin)
- [x] Fork a new session from turn N (native first)
- [x] Merge several sessions into one pack

**Project memory**

- [x] Project brief distilled from recent sessions (conventions, decisions, pitfalls), written into AGENTS.md
- [x] One memory file for all three: CLAUDE.md imports AGENTS.md with Claude's native `@AGENTS.md`
- [x] Full-text search across every session
- [x] Stars and notes; renames go to each client's own title
- [ ] Tags

**CLI and upkeep**

- [x] `teri ctx`, `teri pack`, `teri slim`
- [x] `teri stats`, `teri fork`, `teri grep`, `teri rename`, `teri prune`, `teri brief`, `teri memory`
- [x] Cleanup by age (`teri prune`); Claude's `cleanupPeriodDays` is in the policy panel
- [x] Cleanup by size cap (`teri prune --max-size 2G`)
- [x] Incremental archives

## Development

```bash
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

## License

[MIT](LICENSE)
