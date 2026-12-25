# teri user guide

`teri` is a local session manager for Claude Code, Codex and OpenCode on **Linux** and **macOS**. The interface is in Simplified Chinese. You can do everything with the arrow keys, Enter and Esc.

## Adding a project

Type `teri` in a project directory. teri adds the directory to its list and opens on that project's sessions.

- **Subdirectories:** running `teri` inside a listed directory does not add the subdirectory. It opens the listed project instead.
- **Which project a session belongs to:** the deepest listed directory that contains the session's working directory (`cwd`). A session started in `~/projects/web-app/server` belongs to `web-app`.
- **Opening without adding:** use `teri open`.
- **Removing a project:** press Enter on it and choose 移出管理名单 (remove from list), or run `teri rm [dir]`. The project just stops being shown; session files and archives stay as they are.

## Browsing

The screen has four panels:

1. **Projects:** name, session count and archive state. ● means everything is archived; ◐ means some sessions have new content.
2. **Activity:** messages per day for the selected project.
3. **Sessions:** newest first. `CL` is Claude Code, `CX` is Codex, `OC` is OpenCode. The rightmost column is the archive state:
   - ● archived
   - ◐ new content not yet archived
   - ○ never archived
   - ◌ the original file is gone; only the archive is left
4. **Preview:** model, branch, tool-call count and the last few turns of the selected session.

Press → on a project to open its sessions, and → on a session to open the reader. ← goes back.

Sessions without a single prompt are not listed.

### Inspect storage and clean up by hand

The storage column (占用) adds the native data and the current compressed archive. The bottom of the preview shows both sizes. A dash means the copy is absent. OpenCode stores messages in a shared database, so ≈ marks an estimate based on message and part bytes.

1. Press `b` in the list for largest first, then press it again for newest first. You can also open the sorted list from Storage usage in the project menu.
2. Review the preview and press `d`. The confirmation defaults to Cancel. Confirming updates and verifies the archive before removing the native session. The archive stays, so the disk space freed can be smaller than the total shown.
3. Press `r` to refresh. Each child session has a separate size in its parent's menu. Run `teri sessions --sort size` for a flat ranking that includes children.

Sizes use file lengths and exclude historical archive copies, indexes, handoff packs and exports.

## Reading

- ↑ ↓ scroll one line; PgUp / PgDn scroll a page; Home / End jump to the start or end.
- ← → jump to the previous or next prompt. The bottom-right corner shows which turn you are on.
- `n` / `N` jump to the next / previous message; the current one is marked ▸. Press `p` to pin it: pinned messages are kept verbatim in every pack, and the compaction hooks put them back after compaction.
- A native compaction shows as a magenta divider (trigger and tokens before) followed by "⟳ compaction summary".
- `t` or Tab shows or hides tool calls, tool output and reasoning summaries, and keeps your place.
- Enter opens the session's action menu; Esc goes back to the list.

## Resuming a session

Press Enter on a session and choose 继续这个会话 (resume), or press `c`. teri pauses its UI and runs `claude --resume <id>`, `codex resume <id>` or `opencode --session <id>` in the session's original working directory. When you leave Claude or Codex, teri comes back and refreshes the list.

A session whose original file is gone (◌) has to be restored from the archive before you can resume it.

## Compressing and handing off

### From Claude Code to Codex (GPT)

1. Check that `codex` works locally. Run `teri` in the project and select the `CL` session in the list. Press Esc first if you are in the full reader.
2. Press `t` or choose “Compress and continue in Codex” from the Enter menu. Check the target in the preview title.
3. Press `2` for L2. Wait for the preview, scroll with ↑ ↓ and check the goal, progress and next steps. Press `e` to edit or Esc to cancel.
4. Press Enter. teri opens a new Codex session in the project directory and asks it to recap the task, constraints and progress and wait for confirmation. Review its recap before continuing.

For the reverse direction, press `t` on a `CX` session. Use `z` to generate the file alone.

### History, titles and coverage

- Handoff leaves the original conversation intact. The sessions have independent histories and share changes in the project directory.
- For a single cross-client handoff to Codex, teri uses the local `codex app-server` to create a thread, inject the pack as user-level history, try to reuse the original title and launch `codex resume` with that ID. After confirmed injection, a naming timeout still opens the same thread. If direct injection is unavailable, teri falls back to asking Codex to read the file. Older clients may choose their own title.
- Claude loads the file via `--append-system-prompt-file`. A native title is passed via `--name`, which requires a compatible Claude Code version. In both directions, teri forwards only native titles. If the list displays a first message or summary as a fallback, the receiving client chooses the title. Titles are shortened, flattened and checked for recognizable secrets. To repair an existing title, press Enter and choose Rename, or use `/rename` in the client.
- The preview and `teri pack` report included, total and shortened user and assistant text segments. Summary, state and pins are separate. Handoffs omit live tool state, attachments, hidden reasoning and client permissions.
- L1 and L2 label selected user corrections, constraints, assistant decisions and evaluation metrics by source, including those before a compaction. A prior pack injected by teri in Codex is marked as historical material. Shortened dialogue excerpts keep both ends. Up to four short result lines from recognized test or evaluation commands may be included. These extra excerpts use up to 10% of the remaining conversation budget, capped at about 1,200 tokens. Wording and output formats vary, so check the preview.
- For research, use L1 and press `p` in the reader to pin short messages about dataset splits, metrics and negative results. Each pin holds up to 8,000 bytes. Press `e` to add longer results or a path to the artifacts.

### Handoff options

When a session has grown too long, or you want to continue in the other product:

| Menu item | Result |
| --- | --- |
| Compress and continue in Claude / Codex / OpenCode | A new session in another product, which starts from the handoff pack; one entry per other product |
| Compress and start a new session in the same product | Same product; the new session carries only the compressed context |
| Pack only | Writes the file without starting a session. You can open it in your pager |

Each of these opens a preview first. ← → switch between three levels and show tokens before and after; ↑ ↓ scroll; Enter uses it.

| Level | Content | Good for |
| --- | --- | --- |
| L1 Trimmed conversation | The native compaction summary (if any) plus the conversation since. One line per tool call, with error excerpts. About 30k tokens | Letting the new session see the conversation as it was |
| L2 Structured | Goal, last request, todos, files changed, commands run and their results, recent errors, Git state, and the last few turns. No model call. About 12k tokens | The default: fast and cheap |
| L3 Model summary | `claude -p` or `codex exec` writes a hand-off from the shared compaction prompt. Includes recent turns. The preview only reads the cache. Press Enter on L3 to generate a missing summary | Very long or messy sessions |

Every level puts pinned content first, includes the path of the original session file (the new session can read it for detail) and masks secrets. The new session first sums up the goal, progress and next step, then waits for you to confirm before it changes anything.

Packs are saved in `~/.local/share/teri/packs/`. Each file name has the time, the client, the first eight characters of the session id and the level.

## Context analysis

Press `i` on a session (or pick "Context analysis" in the menu):

- Current context use and window. For sessions already compacted, only content after the last compaction counts.
- Make-up: tool output, tool calls, thinking, replies, your prompts, injected instructions, compaction summaries.
- Tool output split by tool, and the largest items.
- Possible savings: files read several times, huge tool outputs.

`teri ctx <session-id>` prints the same, plus the compaction history.

## Slim and continue

For when the context is mostly old tool output: teri copies the session into a new one in which every tool output over 1.5k tokens becomes a one-line note (keeping a short head), leaves everything else as it was, and resumes it natively. The original is untouched. Claude and Codex only, for now.

## Compaction policy and hooks

Project menu → "Compaction policy…". The first row picks the scope: this project or global.

| Row | Written to |
| --- | --- |
| Claude auto-compaction / trigger | `autoCompactEnabled`, `env.CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` |
| Claude compaction hooks | `PreCompact`, `SessionStart(compact)` |
| Codex trigger | `model_auto_compact_token_limit` |
| Codex shared prompt | `experimental_compact_prompt_file`, pointing at teri's prompt file |
| Codex compaction hooks | `PreCompact`, `SessionStart(compact)` in `hooks.json`; approve them once with `/hooks` in Codex |
| OpenCode auto-compaction / trigger | `compaction.auto`, `compaction.buffer` |
| OpenCode compaction plugin | `.opencode/plugins/teri.js`: archives and checkpoints in the native `compaction` hook, and hands the shared prompt, pins and working state to the summarizer |
| Claude status line | `statusLine` runs `teri statusline` |
| Claude transcript retention | `cleanupPeriodDays` |

Project scope writes `.claude/settings.local.json`, `.codex/config.toml`, `.codex/hooks.json` and `opencode.json`; global scope writes each client's user config. Before each write teri copies the file to `<name>.teri-bak-<time>`. It changes only the keys it manages and keeps your other settings and your own hooks. teri leaves OpenCode `.jsonc` files alone.

What the hooks do:

1. Before compaction: archive the session in full and write an L2 checkpoint to the packs folder. Claude also receives the shared compaction prompt and the pinned content as instructions for its summary.
2. After compaction: put pins, goal, todos and changed files back into context.

Each run is logged in `~/.local/share/teri/events.jsonl`. A failing hook never blocks compaction.

The last row, "Edit the shared compaction prompt", opens `~/.local/share/teri/compact-prompt.md` in `$EDITOR`.

## Fork, merge, edit before hand-off

- **Fork**: move to a turn in the reader and press `f`. The new session keeps everything up to that turn; the original is untouched. OpenCode uses its own `session.fork`; at the last turn Claude uses `claude --resume <id> --fork-session` and Codex `codex fork <id>`; mid-way, teri writes a truncated copy with a new id and resumes it natively. CLI: `teri fork <id> --turn N`.
- **Merge**: mark two or more sessions with Space and press Enter; "Merge the n marked sessions…" is at the top of the menu. Each session's goal, changes, command results and last turns go into one pack, which you can just save or start a new session with. CLI: `teri pack <id> <id>...`.
- **Edit before hand-off** Press `e` in the pack preview to open the current level in `$VISUAL` or `$EDITOR`. When you save and quit, teri masks recognizable secrets in the pack file and refreshes the preview. Check it and press Enter to send. Removing the original title also disables automatic naming. For empty, missing or subsequently changed files, press `e` to review again.
- L3 uses a separate cache for each source session, size, modification time, summarizer client, compaction prompt and set of pins. Older cache files remain on disk and will no longer be reused.
- L1 and L2 use 15% of the target window as a planning limit (`TERI_PACK_PCT`). Pins, state and summaries can exceed this estimate.
- The pack body stays out of the command line. Titles and paths may appear in the process list. OpenCode receives a path to read.

## Subagent sessions

Claude subagents (`<session>/subagents/`), Codex sub-threads and auto-review (guardian) sessions, and OpenCode child sessions hang under their parent: ⑂n after the title counts them, and "Subagent sessions" in the menu opens each one read-only. `teri sessions` lists them indented under the parent.

Codex compresses older sessions to `.jsonl.zst` and keeps sessions archived with `codex archive` in `~/.codex/archived_sessions/`; teri reads both. Resuming a session Codex archived runs `codex unarchive` first.

## Search, rename, stars and notes

- `S`: search the conversation, tool calls and output of every session in the project; Enter jumps to the message. CLI: `teri grep <words>` (`--all` for every project).
- Rename: "Rename…" in the menu writes each client's own title (Claude's `custom-title` record, as `/rename` does; Codex's `session_index.jsonl`; OpenCode's `session.update`), so the client's own list shows it too. CLI: `teri rename <id> <title>`.
- Star: `s`. Filter the list with `/` and `★` to see starred sessions.
- Note: "Note…" in the menu; shown above the preview. Stars and notes live only in teri's `marks.json`.

## Status line

Set "Claude status line" to teri in the compaction policy panel and Claude Code shows `▰▰▰▱▱▱▱▱ 42% 84k/200k ⟳2` at the bottom: the share is measured against Claude's own auto-compaction point, ⟳ counts compactions so far, and past 80% (`TERI_STATUSLINE_WARN`) it suggests handing off or pinning what must survive. An existing status line is replaced, with a backup.

## Project memory

Project menu → "Project memory…":

- Shows `AGENTS.md` (read natively by Codex and OpenCode) and `CLAUDE.md` (read natively by Claude Code), and whether Claude can see AGENTS.md.
- "Generate a project brief": your own claude / codex distills what the project is, conventions, common commands, key decisions and pitfalls from the last 10 sessions. You see a preview first; on confirmation it goes into a `<!-- teri:brief -->` block in `AGENTS.md`. Nothing outside the block changes, and the file is backed up first.
- "Make CLAUDE.md import AGENTS.md": adds `@AGENTS.md` (Claude's native import) to `CLAUDE.md`, so all three read the same file.

CLI: `teri memory [--link]`, `teri brief [--write]`.

## Usage and cleanup

- `teri stats [dir] [--all] [--days N]`: per client, sessions (subagents included), messages, input / cached / output tokens, the cost OpenCode records, the last 14 days and the most expensive sessions. Tokens come from each client's own records; Claude and Codex don't record cost and teri doesn't estimate it.
- `teri prune --days N [--all]`: lists sessions untouched for N days; with `--yes` each is archived in full, checked, then deleted from its original place. You can still restore it from teri.
- Open Storage usage in the project menu to see native usage per client, the total and the size of current archives. Counts include child sessions regardless of list filters.
- `teri prune --max-size 2G` previews the oldest sessions needed to bring the project's native usage down to 2 GB. With `--all`, all managed projects share one budget. Sizes use positive integers and powers of 1024, such as `512M` or `2G`.
- `teri prune --max-size 2G --days 30` protects the last 30 days. Undated sessions are also protected, so the target may be unreachable. Review the list and add `--yes` for a single cleanup run.
- Archives use additional disk space. OpenCode usage estimates message and part data in bytes. The SQLite file may retain its size. Removal is skipped if verification fails, the source changes or an OpenCode session still has children.
- Claude deletes old transcripts after 30 days by default. "Claude transcript retention" in the policy panel sets `cleanupPeriodDays`.

## Export

Session menu → 导出… (export):

- **Markdown, conversation only:** for reading and sharing.
- **Markdown with tool calls and output:** tool output is folded into `<details>` blocks.
- **Raw JSONL:** the original format with secrets masked line by line. You can still restore it natively.
- **Handoff pack:** the same pack as above, for another model or a colleague.

Exports go to `~/teri-exports/<project>/` (change it with `TERI_EXPORT_DIR`). When an export finishes, teri shows its path, its size and how many likely secrets it masked.

## Copying and moving to another project

For when a directory is renamed, a project is split, or you want to continue a conversation from a different directory:

- **Copy to another project:** rewrites the paths that belong to the original project so they point at the target project, and gives the copy a new session id. The original stays as it is, and both can be resumed.
- **Move to another project:** copies, then archives and deletes the original.

Only whole path segments are rewritten, so `/a/p` never touches `/a/p2`. If the session's working directory is a subdirectory of the original project, it maps to the same subdirectory in the target project.

## Archive, restore and delete

- **Automatic archiving:** each time teri starts, a background thread archives the sessions with new content in listed projects. You can turn this off in the project menu.
- **Manual archiving:** 立即归档 (archive now) in the session menu, or press `a`; or 归档全部会话 (archive all) in the project menu.
- **Scheduled archiving:** put `teri archive --all --quiet` in cron.
- **Restore:** for a session whose file is gone (◌), choose 从归档恢复 (restore). teri writes it back to its original path after checking its SHA-256, and never overwrites an existing file.
- **Delete:** 删除 in the session menu, or press `d`. teri archives the session first and deletes it only after checking that the archive matches the file. It will not delete a session that is still being written. The confirm dialog selects Cancel by default.

Archives live in `~/.local/share/teri/archive/{claude,codex,opencode}/`. Each session has a `.jsonl.gz` file and a matching `.json` file with its original path, byte count, SHA-256, archive time and stats. If an original file gets shorter or is rewritten, teri renames the older archive with a timestamp and keeps it.

## New sessions

Press Enter on a project and choose 新建 Claude 会话, 新建 Codex 会话 or 新建 OpenCode 会话 to start that program in the project directory.

## Search

Press `/` in the session list and type. teri searches titles, session ids, client names (`claude` / `codex` / `opencode`) and model names. Separate words with spaces; all of them must match. Press Enter or ↓ to finish typing, or Esc to clear the search.

## Command line

```
teri                    add the current directory and open the UI
teri open               open the UI only
teri add [dir]          add a directory to the list
teri rm [dir]           remove a directory from the list
teri ls                 projects, session counts, sessions to archive, last activity
teri sessions [dir]     list sessions
teri archive [--all]    archive sessions with new content (--quiet prints nothing)
teri ctx <session-id>   context analysis and compaction history (an id prefix is enough)
teri pack <session-id> [--level 1|2|3]   build a pack and print its path
teri slim <session-id>  make a slimmed copy and print the new session file
teri fork <session-id> [--turn N]   fork
teri rename <session-id> <title>    rename
teri grep <words>       full-text search
teri stats              usage stats
teri prune --days N     clean up old sessions (--yes to act)
teri prune --max-size 2G  preview cleanup by total native size
teri memory / brief     project memory
teri statusline         Claude status line
teri --version
```

## FAQ

**The session list is empty.** Make sure the sessions' working directories are inside a listed directory. Check from the command line with `teri sessions <dir>`.

**teri starts the wrong `claude`.** Set the program path with `TERI_CLAUDE_BIN` / `TERI_CODEX_BIN`.

**My Claude Code, Codex or OpenCode data is not in the default place.** teri reads `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `XDG_DATA_HOME`, the same as those tools. You can also point at the OpenCode database directly with `TERI_OPENCODE_DB`.

**I want teri's data somewhere else.** Set `TERI_HOME`.

**The gauge uses the wrong window.** Claude and OpenCode do not record the window size, so teri infers it from usage (over 200k means 1M). Set it with e.g. `TERI_CLAUDE_WINDOW=200k`.

**Which model writes L3?** The session's own client by default (Claude or Codex for OpenCode sessions). Choose with `TERI_SUMMARIZER=claude|codex`. It runs on your own account and quota.

**Why is the Codex compaction summary empty?** Recent Codex versions compact on the server and store the summary encrypted, so it cannot be read locally. L1 then falls back to the whole conversation; L2 is unaffected.
