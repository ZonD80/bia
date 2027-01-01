# bia — architecture

A machine that boots directly into an LLM agent: a small **Debian trixie**
root with **systemd**, the stock Debian kernel and a Secure Boot chain. The
agent is the only user-facing program; everything else is there to serve it.

## Big picture

```
 USB stick / internal disk / QEMU image
 ┌───────────────────────────────────────────────────────────────────────┐
 │ p1 BIABOOT  ESP, FAT32 256 MiB                                         │
 │    EFI/BOOT/BOOTX64.EFI | BOOTAA64.EFI  shim (Microsoft-signed)        │
 │    EFI/debian/grub*.efi                 GRUB (Debian-signed)           │
 │    vmlinuz-lts, initramfs-lts           Debian kernel + initramfs      │
 │    bia-rescue/rescue.cpio.gz            offline update overlay         │
 │    bia-rescue/next.cfg                  present only while updating    │
 │    EFI/bia/models.json                     optional, seeded by bia-deploy  │
 │    EFI/bia/self.json                    language, name, gender (deploy) │
 │    EFI/bia/models.txt                   until bia-grow moved the model │
 │ p2 BIABIOS  1 MiB BIOS boot (x86_64 legacy, GRUB core.img)             │
 │ p3 BIAROOT  ext4: Debian + /home/bia (model, MCPs, files) + swapfile   │
 │             spans the rest of the stick; ext4 grows into it at boot    │
 │             (BIADISK on an internal disk installed by bia-migrate)     │
 └───────────────────────────────────────────────────────────────────────┘
                 │ GRUB → kernel → initramfs → root=PARTUUID=… (p3 of GRUB's disk)
                 ▼
 systemd ── bia-esp-id.service   (own FAT serial for this drive's ESP; /boot by it; own GPT GUIDs)
        ├── bia-grow.service     (ext4 over the whole stick; moves in a flashed model)
        ├── bia-update.service   (finishes a pending OS update, unfolds agent)
        ├── bia.service ─ bia-session ─ Xorg :0 + openbox + tint2 + kitty
        │                                └── bia-agent  (console on tty1/serial/kitty)
        │                                     ├── llama-server (child, 127.0.0.1)
        │                                     └── MCP children over stdio
        │                                          └── web: HTTPS app :443 (signed sign-in)
        ├── bia-land.service     (ISO/"land" mode only, instead of bia.service)
        └── networking, getty@tty2, logind …
```

`root.img` is built once per architecture and is identical for the stick, the
QEMU image and the internal disk an install produces. `/home/bia` inside it
holds `bia.toml`, `model/`, `MCPs/` and `files/`. It never contains a model and
is only as large as its contents.

### Filling the stick and the model (`bia-grow`)

`bia-deploy` makes BIAROOT span the whole stick but writes only `root.img` at its
start. A local model is chosen at flash time from Hugging Face (search, then a
GGUF file; split GGUFs count as one) and streamed raw onto the end of BIAROOT,
checked against the Hub's LFS sha256, and listed in `EFI/bia/models.txt`
(`<offset in partition> <size> <sha256> <name>`). The ESP is written last, so
a failed download leaves no bootable half-stick.

On first boot `bia-grow.service` (before `bia-update` and `bia`) moves each
listed file into `/home/bia/model/<name>.part` in steps: copy what fits in the
free space, fsync, `resize2fs` the mounted ext4 up to the first byte not yet
copied, repeat; then it checks the sha256, renames the file, removes the list
and grows ext4 to the end of the partition. A step only needs the headroom
`bia-deploy` leaves (512 MiB), not room for a second copy, and an interrupted
run resumes from the `.part` file. Without a list it only grows the ext4.
`bia.toml` uses `file = "auto"`, so the agent picks up the model.

## Boot chain

1. Firmware loads `shim` → Debian-signed GRUB (UEFI), or GRUB `core.img` from
   BIABIOS (legacy BIOS, x86_64). Stock Secure Boot works because no binary is
   modified; the Debian kernel keeps its signature.
2. GRUB boots `vmlinuz-lts` + `initramfs-lts` from the ESP it was started from (it
   searches by serial or label only when that ESP has no kernel) with
   `root=PARTUUID=<p3 of that disk> rootwait net.ifnames=0 console=tty0 console=ttyS0`:
   `grub.cfg` (`bia-esp-grub`) probes partition 3 of its own disk and passes its GUID when
   it carries the expected label (`BIAROOT`, `BIADISK`), else `root=LABEL=…` as before. A
   second bia drive with the same labels (a stick in a taken-over server, an image written
   with dd) can no longer lend its root. Raw copies of one release image start with the
   image's GUIDs (`bia-deploy image` lists them in `EFI/bia/image-ids`); `bia-esp-id` gives
   such a disk, or one that shares a partition GUID with another drive, new random GUIDs
   on its first boot (`sfdisk --no-tell-kernel`: the running system keeps its view).
   `bia-deploy write` lays out a fresh GPT, so a stick it writes has its own GUIDs anyway.
   A **rescue hook** (`bia-rescue-hook`) appended to every bia `grub.cfg` boots
   the rescue image instead while `bia-rescue/next.cfg` exists.
3. The stock Debian initramfs mounts the root named on the command line:
   `BIAROOT` on the stick, `BIADISK` on an internal disk (each drive's ESP
   carries its own `grub.cfg`).
4. systemd starts `bia-update.service` (only acts when an update is pending),
   then `bia.service`. `getty@tty1` and the serial gettys are masked so the
   agent owns those consoles; `tty2` keeps a login for emergencies.
5. `bia-session` starts X on `:0` with Openbox, a tint2 switcher and a kitty
   window running `bia-agent`. Without X or kitty it execs the agent on the
   text console directly.

   Scripts in the kitty window come from DejaVu, Noto Color Emoji, Noto CJK
   and Noto core, in that fontconfig fallback order. Typing goes through
   fcitx5, which runs on a private session bus (`/run/bia/session-bus`) and
   which kitty reaches over the IBus protocol. Ctrl+Space or Ctrl+Shift+Space
   (macOS, and so a VM on a Mac, keeps Ctrl+Space for itself) switches
   between the keyboard and the last input method. The right end of the top
   bar shows the current one (EN, RU, 中, あ…), and a click there cycles
   through all of them (`bia-im`). Ctrl+Shift+U opens kitty's emoji picker.
   The image starts with the US keyboard only (`/usr/local/share/bia/fcitx5/`).
   The list then follows the languages bia has learned (see Speech).

   Three limits remain. The kernel text console (the fallback, and tty2) only
   shows what its 512-glyph font holds, so there is no CJK there. kitty does
   not shape Indic conjuncts. Right-to-left text is drawn without bidi
   reordering.

6. The agent's first turn answers a `system` notice about how it started
   (normal boot, unexpected halt, update, landing). On the machine's very first
   start (no `files/state/welcomed`, nothing to resume, no earlier exit, not an
   update or a landing) the notice instead asks for a short welcome in the
   owner's language: ask for a name, the web app and its first-visit root
   certificate, logging in to Telegram and WhatsApp, the agent's own accounts
   on websites (passwords and codes in the password store, human help for
   captchas), and a stronger cloud brain when it runs on the local model. The
   marker is then written, so this happens once; an upgraded machine gets the
   marker on its first boot without the welcome.
7. After an update the notice also carries the release notes: `RELEASE_NOTES.md`
   (repo root, built into the agent; `release.rs`) has per version a **Changes**
   list for the owner and a **For bia** list of steps (e.g. link client
   certificates to contacts). The agent keeps the version it last
   booted in `files/state/version`; on the first boot of a newer one it gets every
   release in between, tells root what changed and does the steps itself.
   Machines from before the version file (≤ 1.1.0) get the current release.
   `tools/release.sh` uses the same Changes as the GitHub release text.

## The agent (`source/crates/bia-agent`)

One Rust binary, dynamically linked against glibc. Main modules:

| Module | Role |
|---|---|
| `main.rs`, `sys.rs` | startup: `/home/bia` checks, memory tuning (swap, THP, mlock), brains (models.json), MCPs (the web MCP always), resume |
| `console.rs` | the physical console: writes to every kernel console at once; pinned 3-line status header (DECSTBM scroll region); input from all consoles; status also published to `files/state/status.json` |
| `repl.rs` | the loop: slash commands, chat turns, tool rounds, streaming, interruption, autosave |
| `tools.rs` | tool registry (built-ins + MCP), prompt rendering, tool-call parsing (Qwen/Hermes JSON and LFM2 pythonic) |
| `llama_srv.rs`, `llm.rs`, `tune.rs`, `gguf.rs` | supervise prebuilt `llama-server`; pick backend (CUDA → ROCm → SYCL → Vulkan → CPU), threads, ctx and KV from sysfs + GGUF header |
| `remote.rs` | the brain client: streaming tool-calling client for chat completions (OpenRouter, OpenAI, Gemini, xAI, DeepSeek, Qwen/DashScope), Anthropic Messages, and the Responses API for a ChatGPT plan (token refresh/rotation). Gemini goes through Google's OpenAI-compatible endpoint: each tool call keeps its thought signature (`ToolCall.sig`, saved with the conversation), `<thought>` text streams as reasoning, and screenshots go in a user message |
| `mcp.rs` | MCP client over stdio, discovery of `/home/bia/MCPs/*/mcp.json`, `boot_tool` |
| `jobs.rs`, `bash.rs` | every MCP call and shell command is a job; results return as `system|job:<id>|…` envelopes; PTY shells as root or `bia` |
| `workdir.rs` | the new empty folder each shell command and scheduled program starts in (`/var/tmp/bia-cwd/<id>`), so a loose `*` never expands in `/home/bia` or `/` |
| `outbox.rs` | telegram/whatsapp sends, edits, reactions and deletes: per-chat FIFO worker threads, local `o<n>` ids mapped to platform ids |
| `memory.rs` | append-only journal + time-ranged categorized reflections of the live window (`/reflect`) |
| `cut.rs` | `memory_cut`: erase one message from the context, journal and logs, leaving `[cut]` |
| `mcp_update.rs` | one MCP from a release's `mcp-<name>.tar.gz` (checked, swapped in, rolled back if it does not start): `mcp_update` |
| `dream.rs` | long-term memory: calendar reflections (day, week, month, year), the nightly update check (which also offers root a backup system once, when none is set up) and the morning message, written by the model at night in `system|dream` tasks; whole-memory rebuild (`/dream`, `/memory`) |
| `profiles.rs` | what holds now for everyone, a contact or a chat, by category, as dated versions: `profile*` functions, inheritance, who may set a rule |
| `schedules.rs` | calendar of tasks/reminders, delivered as `system|schedule` with catch-up after boot |
| `state.rs` | `files/state/conversation.json` (fsynced, `.bak` fallback) |
| `buses.rs`, `contacts.rs` | buses (console built in; web, telegram, whatsapp from their MCPs), channels, contacts with trust levels |
| `weblink.rs` | the web MCP's address from `files/state/web.json`, for the status header, `/web` and the first-boot tour |
| `clock.rs`, `tz.rs`, `hw.rs` | RFC 3339 time, NTP/RTC, IANA zones without tzdata; DMI/PCI/USB identity |

### Inference

`builders/llama-prebuilt.sh` unpacks the official ggml-org Ubuntu release builds of `llama-server` for each
backend into `/usr/local/lib/bia/llama/`. The agent starts the best one that
works on 127.0.0.1 and talks to it over HTTP; GPU stacks never touch the agent
link and a failing backend falls back to the next. Weights stay mmap'd (and
optionally mlocked); KV and heap spill to `/swapfile`. The image ships it at 256 MiB
(1 GiB when installed to a disk with `bia-migrate`); every boot `bia-swap`
(`bia-swap.service`, after `bia-grow`) sizes it to half of the RAM when the root keeps at
least 2 GiB and 10% free afterwards (counting what the old file gives back), shrinks it
when there is less RAM than before, and otherwise leaves it alone.

Brains: `files/state/models.json` (crate `bia-models`) is one ordered list of API entries,
`{"models": [{provider?, api, base_url, api_key, model, ctx, gguf?, fails, last_error,
failed_at, worked_at}], "chatgpt": {tokens}?, "gguf_seen": [...]}`. `api` is `openai`
(chat completions), `anthropic` (Messages) or `chatgpt` (Responses with the shared ChatGPT
sign-in); `provider` is only a preset label (openrouter, openai, anthropic, gemini, xai,
deepseek, qwen, chatgpt, bllm, local) that fills base_url and the default model. The first
entry thinks; when it fails, `repl::fall_back` promotes the next one that answers (up to
three rounds), so the old brain becomes #2 and `model_back` swaps them. There is no
FMM on/off: bia's own GGUF is an entry too (`gguf` set, base_url
`http://127.0.0.1:4793/v1`, `BIA_LOCAL_PORT`); the agent starts llama-server (`--jinja`,
tool calls over the OpenAI API) only while that entry is first. A newly found GGUF is
added once (`gguf_seen`): first when the list is empty, else last.
Written by the system MCP (`system_model_use`, `_chatgpt`, `_pick`, `_back`, `_delete`;
`bia_models::detect::resolve` finds the provider from the key, or for a key no provider
issues asks `base_url` with a one-token chat request whether it speaks OpenAI or
Anthropic; a key without a model gets the provider's default from
`https://ownbia.com/default-models.json`, `website/public/default-models.json`, read by
`bia_models::defaults`, which falls back to the built-in one: edit it and deploy the site to
change the default without a release), or seeded at first boot from `EFI/bia/models.json` (bia-deploy; the ESP copy
is deleted once seeded; an older `EFI/bia/fmm.json` too) or QEMU fw_cfg
`opt/bia/models.json`. The agent waits for DNS unless the first entry is on loopback.
Before 2.9.0 the files were `fmm.json` (with `enabled`), `fmm.prev.json`,
`fmm.working.json` and `fmm.vendored.json`: `bia_models::migrate` folds them into the list
in fallback order and renames them `*.old`; an old `enabled: false` puts the local GGUF
first. A brain's context defaults to 131072 tokens (128K); a model picked from a
provider's list (bia-deploy, ChatGPT sign-in) gets its own window only when that is smaller.

#### bllm: a home computer's model (provider `bllm`)

A bia on a server cannot reach a computer at home (behind a router), so the home computer
dials in. It runs a local model server with an OpenAI-style API (Strata, Ollama, LM Studio,
llama-server) and `bia-bridge brain`, which keeps a WebSocket to the bia's `/ws/brain`
(port 443, nothing opened at home). The web MCP (`bia-mcp-web/src/brain.rs`) serves that
brain to the agent on `127.0.0.1:4792` (`BIA_BLLM_PORT`), and the agent treats provider
`bllm` like any OpenAI-style brain at that address: no key, model `default` = the home
computer's first model. Everything else (fallback order, `/model back`) is the same as
for cloud brains.

- Pairing: `web_bllm_pair(name)` makes a one-time code (24 h, only its SHA-256 kept in
  `files/state/web/bllm-pair.json`) and the command for root:
  `bia-bridge brain https://<bia> --code <code> --ca-sha256 <CA fingerprint>`. The bridge
  pins the CA, and on `/ws/brain` it sends the code only after the bia's CA has signed this
  TLS channel (`bind`, as in the web bus sign-in). The bia then issues a certificate with
  role `brain` (identity `brain-<name>`) for the key made at home. A brain key opens
  `/ws/brain` and renews itself (`/v1/pki/renew`), nothing else: the web bus, the cookie
  sign-in and every other HTTP route refuse it, and it must bind its signature like any
  non-browser client. Revoking it (`web_pki_revoke`) cuts the link and stops the bridge.
- The link (text frames JSON, server = bia): C `hello{proto:1}`, S `challenge{nonce,bind}`,
  C `auth{chain,ts,sig}` or `pair{code,csr,name}`, S `ready{bia,identity,cert?}`,
  C `models{models:[{id,ctx}],upstream}` (again when they change), S `req{id,method,path,body}`,
  C `head{id,status,ctype}`, binary `[id u64 BE][bytes]` as the local server streams, C
  `end{id,error?}`, S `cancel{id}`; `ping` every 5 s both ways, 15 s of silence ends it.
  One home brain at a time: a new link replaces the old (`bye replaced`).
- The home side passes only `POST /v1/chat/completions` and `GET /v1/models` to the one
  local address (`--to`, else the first of 127.0.0.1:8080/11434/1234 that lists models),
  with its own `--upstream-key`. It reads the context window from the model list
  (`context_length`, `max_model_len`, `meta.n_ctx_train`, …).
- No home computer: the proxy answers 503 at once (never waits), so the brain fallback
  takes over. When a brain that was used before connects again while another one thinks,
  the agent gets a `[bllm]` notice (at most hourly) to switch back with
  `system_model_use(provider="bllm")`; a first pairing gets one too.
- `bia-bridge brain install` starts it at login (launchd agent, systemd --user unit,
  Task Scheduler). Files: `<bridge home>/brain/<bia>/`.
- Test: `tests/integration/bllm-e2e.py` (pairing, streaming, key gates, down/up, revoke);
  `fallback-e2e.py` scenario 4 runs the agent on provider bllm and loses it.

### Protocol

Every inbound item is one line:

```
identity|channel|issued|delivered|id|message
```

- `identity`: `system` (own notices, job results, schedules), `root` (the
  person at the console or a root-trusted contact), or a contact id.
- `channel`: `console`, `web`, `telegram:<chat>`, `whatsapp:<chat>`,
  `messenger:<chat>`, `instagram:<chat>`,
  `job:<id>`, `schedule`.
- `issued` / `delivered`: RFC 3339 UTC; lines typed during generation are
  queued, so the model can see how long a message waited.
- `id`: platform message id, or a local `b…` id.

The model replies with tool calls; `say(identity, channel, message)` sends to a
channel and returns at once. Plain text is the final answer for the console.

On telegram, whatsapp, messenger and instagram, `say` goes through the outbox. Each send gets a
local id `o<n>` (`files/state/outbox.json`) and joins its chat's queue, which
one worker thread runs in order; different chats run in parallel. `say` waits
up to 5 s (not at all for 8 MB or more of attachments). In time, it returns
the platform message ids as before. Otherwise it returns `queued as o<n>`,
and the agent goes on. The outcome comes later: `[sent o<n> → …]` is added
quietly to the next turn, while `[send failed o<n> …]` arrives as
`system|outbox` and starts a turn. Edits, reactions and deletes use the same
queue, so they can name `o<n>` (or `o<n>.2` for the second message of a
multi-file send) before it is delivered. `say(cancel=o<n>)` drops a queued
send or abandons an upload. A send cut off by a restart is reported as
`[send lost o<n> …]` at boot.

### Tools and discovery

Built-in tools: `bash`, `say`, `discover`, `set_model_config`, `job_*`/`list_jobs`,
`memory_*`, `schedule_*`, `contact_*`. The prompt starts with only a few;
`discover(q=…)` searches and `discover(path="mcp/<name>", enable=true)` loads
an MCP's function definitions as a `system` message, so the cached prompt
prefix stays valid. Keyword matches in a request can load a server too.
Loaded servers persist with the conversation.

### Provider log

`files/state/provider.jsonl` (`provider_log.rs`) keeps the last 20 cloud-brain calls in
full, one JSON line each, newest last, for debugging turns that end with no text and no
tool call. Each line has the HTTP status and response headers (request ids), retries,
every raw stream line (finish_reason, usage, provider comments, the end marker or its
absence: `stream.saw_end`), the text and reasoning as assembled, the tool calls as
parsed, the error, and timings (first byte, first piece, total). The request is kept as
its size, options, tool names and last 4 messages (images replaced by their size), not
the whole conversation. Raw stream past 4 MB per call is only counted. The file is 0600
and holds message bodies: it stays on the machine.

### Long-term memory and dreaming

The journal (`files/state/journal.jsonl`) keeps every message and tool result. When
the live context fills up, `memory_reflect` compacts its oldest part into categorized
reflections for that stretch of time; those are custom periods, cut wherever the
context ran out. Long-term memory is a calendar on top of the journal, written by the
model itself (`dream.rs`), in generations `files/state/memory/gen-<n>/`:
`nodes.jsonl` (a reflection per day, week, month and year, each block under a
category the model chose, one of them the period's overview; what is true now is such a
block too, written as it stands with what it replaced, and the newest period wins: there is
no separate facts store; 1.7.0's `facts.json` is turned into a `facts` block on the newest
reflected day and kept as `facts.json.migrated`), `categories.json` (each category with
its meaning, or `merged_into`),
`empty.json` (days with no messages). `dream.json` holds the schedule and progress.

When: the quiet window is learnt from root's own messages over the last 14 days
(root's identity, or a contact with root trust, on any bus), in 15-minute slots: the
longest stretch around the clock with root active on at most a tenth of the days, at
least 2 h; with fewer than 5 days of history, 02:00–06:00. Dreaming starts in the
window's middle (or at `/dream time HH:MM`), and each task waits until nobody wrote
for 20 minutes (`/dream now` and `dream(action="now")` skip the wait).

How: the scheduler thread posts one task at a time as a `system|dream` message
(`[dream task day:2026-10-27] …`), in dependency order: days with messages, then each
week, month and year whose days are done. It is a regular turn, so people who write
meanwhile are answered as usual. The model reads with `journal_day` (the day's digest,
paged at about a quarter of the context; long tool results cut, with a
`memory_messages(ids, full=true)` hint; secrets masked), `memory_messages`,
`memory_list` / `memory_get`, and writes with `reflect_write` (new categories need
their meaning), `category_merge`, `reflect_note` (notes that survive a context reset during the
task), and ends with `task_done` (refused until an overview exists; the third refusal writes
a minimal one). After `task_done` the task message and its dream tool traffic are
removed from the live context, leaving one `dreamed: <task>` line. A task with no
dream tool call for 5 minutes is posted again as a reminder, and after two reminders
it is closed (with a minimal overview if none was written), so a night never stalls.

The night's last task, `updates:<morning>` (also on a night with nothing to reflect), checks
for a newer bia: `mcp_update()` says whether the latest release is newer than this system and
lists its MCPs. The model does what root said about updates, from its context and memory
(install them itself, only MCPs, ask first, never). Without such an instruction it installs
nothing. When it may install, MCPs go through
`mcp_update(name="all")` and the system through `carry_update(from="internet")`; the task stays
open across the update's reboots and ends with `task_done` after it. It writes no memory and
needs no overview.

After the night the start of the live context is rebuilt from the calendar: last month, this month's weeks and this week's days (overviews, as memory
stubs with `bundle=calendar`), plus today's own reflections. The agent's idle wait
wakes every 30 s to apply this and the pruning, so the next message already sees it.
Whatever the model wants to tell root, it writes down itself during the night, where and
how it likes, including what to improve; an improvement that is not risky (its own scripts,
notes, MCPs) it may make itself, while settings, accounts, schedules and software root relies
on stay untouched. The dream does not track any of it. In the morning (when root first writes, or at
the window's end) a `morning:` task asks the model to tell root what it wrote down, with its
file attached, or nobody when there is nothing.

Profiles (`profiles.rs`): what holds now, beside the calendar of what happened. Subjects are
`everyone`, `contact:<id>` (a person or a group) and `chat:<channel>` (a chat bia writes to before it has an entry; moved there once it does); entries sit under the same categories as the
reflections, plus `rules`. A contact or chat inherits every category of the general profile and
holds only its own entries: nothing is copied. Each change appends the subject's complete new
version to `files/state/profiles.jsonl` (who, when, what it replaced), so the newest line is what
holds and the older ones are the history; a memory rebuild leaves them alone. The agent works out
who said an entry from `message_id` (`Repl::author_of`), never from the model's word: `rules` can
be set by root for anyone, by others only for themselves or for whom root gave them the right
(below), and never from `phone:`.
`profile_rewrite` can add nothing and lose nothing (every entry is used or ended with a reason),
and never merges rules of different people. Before 2.13 root's rules were
`files/notes/rules.md`; it is imported once and renamed.

To the model a contact is one entry: `profile(for=<contact id>)` shows channels, trust, language and
profile, and both function families are in the `contacts` branch. On disk they stay apart: the address
book is rewritten all the time, while profiles are append-only and also belong to everyone and to group
chats. A group gets its
entry with its first message (`Contacts::ensure_group`, `group: true`, named after its title; the
members stay in `groups.json`). It is nobody: people lookups (`find_for`, `find_by_id`, trust) skip it,
it cannot be root, and its channel cannot be linked to a person, since every member would then count as
them. A person is found by their platform id wherever they write; someone who speaks to bia
only in a group gets an entry too (`ensure_member`), which their direct chat joins later
(`join_direct`). A member's profile counts before the group's, the general one last; only root sets a group's
rules. Contacts' `notes` from before 2.13 become entries of the category `notes`.

Profiles and reflections: between reflections notes are only added at the end of the context, an update
beside the version it replaces, so the brain's cache holds. A reflection leaves profiles out (its
instruction says so, profile notes are not its sources, and where the prompt must be cut anyway they are
not sent) and drops them with the span; `sweep_profiles` then removes older versions and the profiles of
people with no message left. Before the next step `refresh_profiles` puts back the general one, those
of the people waiting for an answer and of whoever else has a message in the context, also after a
context overflow or when a rule changed; together at most a quarter of the
context, the rest named in one line. The queue counts a message together with the profile it brings.

Nobody is written to unknown (`need_profile`): `say`, direct `<bus>_send…` functions, calls bia starts,
approving a certificate request, naming a colleague and delegating are refused until the profile of the
other side has an entry that is not a rule (category `about`). The model writes it; if it has not by its
third step, the program saves "not known who this is" and lets the message go. The console and a live call
are not held. A `say` with a person but no channel goes only to a chat that person is in (`astray`), and one naming a known person with the direct chat of another known
one is refused (`elsewhere`).
A whole phone number (`phone:+…`) is a credential like any other channel; sender names, short codes and
hidden numbers prove nobody (`Contacts::sure`).

The model gets profiles as `system|profile` notes: the general one always (again after a
reflection), a sender's and their chat's before their message, and before bia writes to or calls
someone first: that `say` or `*_call_start` is held once and returns the profile
(`hold_for_profile`). Whether a version is known is read from the live context by its marker
(`[profile contact:anna v12]`). A general change names the profiles to check against it, and the
night's `profiles:<morning>` task, before the update check, tidies the changed ones and those a
general change came after (`profiles_checked.json`, 20 a night). `statuses` on a rule is followed
by `unanswered.rs` itself: with `off` no status is asked for or sent outside calls, and the message
stays open until the result; `say(no_status=[ids])` does the same for single messages when a rule
has a condition.

Delegation (`authority.rs`): who may set rules for whom, and rules that travel between bias with
their proof. Root's word on a bia is a *grant*, kept there only (`files/state/rules/authority.json`):
grantee (this bia, a bia trusted both ways, or a person), scope (contacts, or everyone but root and the
team), end date, whether it may be passed on. A person's grant lets `profile_set` take a rule from their
own message; a bia signs instead. Its log (`state/rules/log-<CA sha256>.jsonl`) has numbered entries
`rule`, `delegate`, `end`, `check`, each signed with its CA key (`Pki::sign_text`) over the number, time,
kind, the hash of the entry before and the salted hash of the text. So a text can be withheld
(`only_to`) or erased by `memory_cut` and the log still holds. There is no network consensus: a log has
one writer, and two different entries of one number are proof of a copied key or a restored backup;
from that entry on it counts for nothing until root grants again.

A new rule must name every rule in force for the same people as replaced or kept (`Authority::standing`),
and replaces an older one only for the people it is about. Ending a rule needs something learned since. In
a check, an answer without knowledge of one's own counts as unknown (`counted`).

What binds is worked out from the logs each time (`Authority::bound`): a rule counts when live
delegations lead from a grant of this bia's root to its issuer, each covering the person. Ends count from
the issuer or from someone above it. A rule for everyone is told once, in the
general profile, and an entry that repeats a general one word for word is not shown again. Order in a profile: root, signed rules (higher in the chain first,
then newer), the person's own wishes. The marker gets a fingerprint of the signed part
(`[profile contact:anna v12+3fa9c1]`), and the last marker in the context counts. People are matched
across bias by platform ids (`telegram:…`, `bia:<CA>`); a name on one bia's web app means nothing at another.

Who set a rule never enters the context by itself. A profile shows a signed rule under an id that names
nobody (`s-` and six characters, the same at every bia), with its weight (a limit, binding, their own
wish) instead of its author; `rule_set` answers without the chain. The names
come from `delegations(message_id)` (`Asker`): root sees all, a bia over its own link what it set and
what was set below it (by CA key), a person what they set (by contact entry), anyone else a line that there
is nothing to tell. `profile(message_id)` names authors to root, and to a person their own entries. The prompt covers what
the model knows from chats. `disclosure-real.py` compares two builds on a real model.

Colleagues' programs exchange logs in `data` frames of the web link (`web_peer_data`, hidden from the
model; `peer_data` events back; `Repl::authority_frame`): `sync` with the heads of all logs, `want`, `log`.
Reported heads are the receipts; what is not confirmed is offered again with a growing wait, and once a
day in any case. A log may come through any colleague. A bia that came back from an old backup gets its
own entries back this way. Model functions: `delegations`, `delegation_set`, `delegation_end`, `rule_set`,
`rule_end`, `colleagues_set`.

The same logs carry what colleagues share (`record`, `answer`): a profile entry saved with `share`, or how
a decision ended. It binds nobody; each accepts, declines or merges it (`profile_shared`) until all have the same.

Rooms (`rooms.rs`, `Repl::room_call`, state/rooms.json): several bias settle one thing together. All goes through
the host, as `room_*` ops in the same `data` frames. The host signs the invitation (topic, whom it is about, who is
invited, until when); each invited bia signs a join over that invitation's hash; the host signs the roster and sends
it with all joins, and each checks them. Every word is signed by its author over room, roster and round, so the host
cannot change it, add people, or use it elsewhere. One answer a round each: a model is woken once a round. Frames
repeat until answered. After 3 minutes without one (then 6, 12, …) the host's model is told who is silent and
chooses `room_next(pass)`, `room_wait` or `room_close`; the program never goes on by itself, and silence is no yes.
A result agreed by all who answered closes the room and becomes a `record` of the host, which those who agreed
accept by themselves (`Authority::stand_by`); `private` limits it to the room.

Who else knows a contact is read from the shared entries, never from rules, whose author is not told here (`Authority::knows`: wrote or answered something, or was only
told) and stands in the profile as information. The program never opens a room or picks who merges: the model decides, told by the
profile, the offer to tidy and the guides; `Rooms::open_about` names the rooms already open about the same person.

Every change to a profile (also a signed rule and a closed decision) returns the whole profile as it is after signing
and sharing, and an offer to put it in order (`Profiles::whole`, `tidy`); `profile_rewrite` returns it without the
offer. `profile_set` with `share` may name shared entries in `replaces`: the new record has them in `merges`. After a
rewrite, entries whose text differs from what was shared go out anew to the same people (`Authority::reword`) and the
old records end. Entries kept private never merge with shared ones in a rewrite.

`room_invite`, between two rounds: an opinion (`room_ask`/`room_opinion` with a bia, signed by both; no round is
counted) or, with `member`, a vote round. Each yes is signed over the newcomer's id; the grown roster carries all of
them, the newcomer's own join and the roster before it, and every member checks each step, so the host cannot let
anybody in alone. People and outside agents have the id `link:…`: their page is `/r/<secret>` (bia-mcp-web
`roompage.rs`, `web/room.html`; `bia-bridge room`). The first POST `/open` takes the link, so previews do not. The
agent puts pages up with `room_page` and gets `room_web` events, repeated until the page it puts up no longer asks.
What they say is signed by the host for them and shown to the others as passed on by the host.

Decisions (`decisions.rs`, `Repl::decision_call`, state/decisions.json): what the model cannot settle from what
it knows. `decision_open` on a message, `say(decision, pass_on)` to ask, `decision_set`, `decision_close`,
`decisions`. The model asks, judges and decides; the program keeps the record, links each answer to its
message and sender (`on_decisions`), and reads nothing out of the words except the id and the line it
wrote itself: `[D-4f2a9c of lena; you may pass it on to: sales]`. The record stays with whoever opened it;
whoever is asked keeps an entry with `from`, `owner` and `pass_on`, so any bus will do, and people can answer
too. `decision_say` refuses the chat of whoever asked, and passing on to someone the owner did not name
(names, contact `groups`, or colleagues). While a decision is open and its asker has heard something, the
`unanswered:` reminders for that message stop and `undecided:` takes over (3 min, growing to a day). Another
bia's message on a closed decision is read with the next turn and wakes nobody. Open and recent decisions
stand in the profile of whom they are about. `decision_close(hold=…)` puts that person on hold at every
colleague (`authority.rs`, op `hold`, 7 days, lifted by root or someone with a right for them); a decision
never permits.

Cut (`memory_cut`, `cut.rs`): erases one message for good, for a secret that landed in the
history. `find` lists the ids holding a fragment without echoing the text; `id` replaces the
message with `[cut]` in the live context and the journal (an envelope keeps its head; a call
keeps its id and name with empty arguments, so calls and results stay paired), saves the
conversation twice so its `.bak` is clean, and removes the message's lines of 16 characters or
more from session and job logs, the inbox, reflections and calendar nodes. A job's result takes
its whole log along. Old bytes are overwritten after each atomic replace. The result names other
messages with the same lines; each is cut on its own. It runs in the agent loop, because only
that holds the live history. Chat platforms, backups and what a cloud model already saw stay.

Rebuild (`memory_rebuild`, `/memory rebuild`): re-reflects the whole journal into a new
generation. `estimate` shows the tasks and the tokens it would take; `start` works
only after root's own yes, written after the estimate. It runs task after task between
conversations, can be paused and resumed, and switches `current_gen` when done,
keeping the previous generation for `rollback`. No morning notes during a rebuild.

### Web

Login QRs: the telegram and whatsapp MCPs write their current QR to
`files/<bus>/qr.png` (and show it in a kitty window on :0); the web MCP lists the fresh
ones (`GET /v1/qr`, root only, files older than 2 min ignored) and serves them
(`/v1/qr/<bus>.png`); root's app polls every 3 s and shows a popup that follows the
rotation and closes when the MCP deletes the file after the login.

The web app is the `web` MCP (`source/crates/bia-mcp-web`), a bus like telegram
and whatsapp. It has nothing to do with the console: the console is the
physical screen and serial line, and only there do slash commands, a blank
Enter (stop) and the model's own notes exist. Everyone on web is an envelope
identity (the name in the certificate they sign in with): people, other bias and outside
agents alike, with no difference in how they talk. Each identity has exactly one
chat with this bia, channel `web` (other buses such as telegram or whatsapp keep
their own chats). Their messages reach the agent as MCP
`inbound` notifications and are journaled like any bus; the agent answers through
the MCP (`say`, `react`, `delete_messages`, `pin_message`, `close_poll` and
`chat_history` call its `send`, `react`, … functions, as do read marks and typing;
those functions are the agent's own path and are not model tools). The channel
does not name the person, so a reply always carries the identity:
`say(channel="web")` without one uses whoever last wrote on web, and the MCP refuses
an unknown identity or `bia` itself. The agent loads the MCP at boot when `[web] enabled` and passes
`BIA_WEB_PORT` / `BIA_WEB_HTTP_PORT` (443/80, dev 8443/0; a port root chose with `web_port`,
kept in `files/state/web/port.json`, wins and applies at the MCP's next start; port 80 is taken whatever the HTTPS port, for ACME checks and the redirect; when it is busy the web app runs anyway and the agent gets a `[web] Plain HTTP …` inbound; `web_http` sets where http:// goes, kept in `files/state/web/http.json`, default bia's own https address with its port); the MCP publishes its
address in `files/state/web.json`.

HTTPS on :443 (HTTP :80 redirects, except `/.well-known/acme-challenge/`), rustls + ring.
There is no mutual TLS: the server never asks for a client certificate. TLS only
proves the server; who is talking is proved inside the app (*Sign-in*, below).

*Server certificates* (`bia-mcp-web` `acme.rs`, state in `files/state/web/tls/`). The
server picks a certificate per connection: by SNI when the client sent a hostname,
else by the local address of the accepted socket (an IP is never in SNI).
- A **public IP** on one of bia's interfaces, or one root declared (`web_public_ip`, for
  a bia behind NAT with a port forward), gets its own Let's Encrypt certificate with the
  `shortlived` profile (about 160 hours), one certificate per IP, validated with
  http-01 on :80. A bia whose web port is not 443 binds :80 only while it validates.
  The ACME account key is made here and registered without an email. Renewal follows
  the CA's renewal info (ARI), else at half the lifetime, and runs first thing after
  boot (a bia that was off for a week comes back expired). Until a certificate exists,
  or when renewal fails, that address gets the self-signed one and root gets a system
  notice.
- A **hostname** root adds (`web_hostname add|remove|list`, root only) gets a normal
  Let's Encrypt certificate (http-01). bia first checks that the name's A/AAAA records
  point at it, so a typo does not spend the CA's rate limits.
- **Private addresses** (RFC 1918, 100.64/10, link-local, ULA, loopback) get a
  self-signed certificate with a stable key. A browser warns once and is not protected
  from someone on that network; the web app says so on such an address.

*The identity CA* (`bia-pki`, `files/state/pki/`) only issues client identities; the
server certificate is self-signed (a stable key, every LAN address in it), never signed by
the CA. A CA made since 2.3.0 has `pathlen:0` and EKU `clientAuth`; older ones keep their
certificate unchanged, because its sha256 is what clients pin (`ca=` and `ca_sha256`
everywhere, bia ids of old bias). Client certificates have `digitalSignature` and EKU
`clientAuth`. The CA is public at `/v1/pki/ca`.

*Sign-in.* After `hello`, a client proves its identity on `/ws`. The server answers with
`challenge {proto, nonce, bind}`, `bind` being the CA key's signature over
`bia-tls-binding-v1\n<nonce>\n<exporter base64url>`, where `exporter` is the TLS exporter of
this connection (TLS 1.3 only; RFC 9266 label `EXPORTER-Channel-Binding`, 32 bytes). Native
clients (bia-bridge, another bia) compute the same exporter and check `bind` against the pinned CA
before they send anything else, which proves this bia whatever certificate TLS showed,
and defeats a relay. Browsers cannot read the exporter and rely on the server certificate.
The client answers `auth {chain, sig, ts}`: its certificate chain (DER, base64url) and a
signature over `bia-auth-v1\n<nonce>\n<CA sha256 hex>\n<ts>\n<exporter base64url>`
(exporter empty for a browser; ECDSA in the fixed `r‖s` form WebCrypto makes, DER also
taken). The server checks the chain as before (`check_client_from`: CA, expiry,
revocation, `from` networks) and the signature with the certificate's key; a certificate
with role `agent` must include the exporter. A wrong or missing `auth` gets
`bye {reason: "auth"}`. The messages and checks are `bia_pki::signin`.

*Plain HTTP requests.* A page signs in with its key: `GET /v1/auth/challenge` gives a
one-time nonce (two minutes) and the CA's hash, `POST /v1/auth/signin` with the `auth`
fields (and `nonce`) sets the session cookie (`bia_s`, `HttpOnly; Secure;
SameSite=Strict`, an hour, kept in memory; the page signs in again every 25 minutes).
Not for role `agent`. Revoking a certificate ends its sessions. Pages, HITL, `/gui`, QR
images, downloads and the root API take that cookie; with it, anything but GET/HEAD and
every WebSocket (`/gui`, `/ws/term`, `/ws/shell`) must carry this origin's `Origin`.
Scripts, bia-bridge and other bias sign each request instead:
`Authorization: Bia chain=<DER base64url>[.<more>], ts=<unix>, sig=<sig>` over
`bia-req-v1\n<METHOD>\n<path?query>\n<ts>\n<exporter>` of the connection it goes on
(TLS keeps the body intact; the exporter stops a relay), accepted within 5 minutes.
bia-bridge's list of builds (`GET /v1/bridge`) carries the CA's signature of its body in
`Bia-Signature` (base64 DER, for `openssl dgst -verify`), since an agent may fetch it
over a certificate it cannot check.

*First root.* While nobody holds a root certificate, `pki/setup-code` holds a one-time
code (8 letters) shown only in the web MCP's console line; `POST /v1/pki/bootstrap/root
{code}` needs it (5 wrong tries, then a growing wait) and returns root's .p12 once. The
deploy tools seed root, so this is only the bare-machine path.

*Keys in the browser.* The web app keeps a non-extractable WebCrypto P-256 key, its
certificate and the CA in IndexedDB of this origin (each address of a bia is its own
origin and its own enrollment) and asks for persistent storage. A browser gets in in
one of these ways, all on the no-key page:
- **Drop or pick a `.biaconfig` or a `.p12`**, then type its password. The file is opened
  in the page and the key never leaves it: a `.biaconfig` with WebCrypto (PBKDF2-SHA256,
  AES-256-GCM), a `.p12` with the vendored PKCS#12 reader (`web/vendor/forge.min.js`,
  loaded only by this page), which also reads the 3DES/RC2 files browsers, the macOS
  Keychain and bia cloud's downloads use. A `.p12` is first tried with bia's own
  password (`12345678`, what bia's .p12 files use) and the page asks only if that fails. A file for another bia (its certificate does
  not chain to this CA) is refused.
- **A link with `#biaconfig=<base64url>` or `#p12=<base64url>`** (bia cloud's first
  access, the bia deploy apps, `bia-deploy` after a deploy): the same, the password typed
  by the person; it is never part of a link. The page removes that part of the hash at
  once (`history.replaceState`) and keeps the rest (a page of the app).
- **A link with `#enroll=<token>`**: what `system_app_link` and bia's file and task links
  send (`bia_mcp::apps::page_link`: bia's best address, a hostname with a trusted
  certificate first): a one-time grant (10 minutes, `files/state/applink/<token>.json`)
  for root or a known contact. A browser that already has a key signs in and ignores it;
  one without makes a key and sends its CSR to `POST /v1/pki/link/<token>`, which
  certifies it for that person once.
- **First root**: the setup code from bia's screen, then **Set up root**: bia makes root's
  .p12, the page saves it as root's spare and imports it.

An imported file's key is used once: the page signs in with it, makes its own key and
enrolls it (`POST /v1/pki/enroll {csr}` with that session), which issues a certificate for
the same identity, role, trust and networks **without** revoking the imported one. The
imported key is then forgotten. So every browser has its own key, listed in Settings →
Certificates and revocable alone; a `.biaconfig` or `.p12` is for import and safekeeping.
Renew (Settings) replaces the browser's key and certificate in place. Every certificate issued without the
model (a browser's own key, a link, a renewal, root setup) is recorded with how it came to be
(`IssuedMeta.via`, `parent`, `device`: shown by `web_pki_list` and Settings) and announced to the
model as a `system|web` `[web key]` notice; revoking a certificate lists the browser keys made
with it, which stay valid. A WKWebView cannot
keep a CryptoKey in IndexedDB, which is why the phone apps do not show bia themselves.

*The bia deploy apps* keep bias' keys (`servers/<host>/bia-root.p12`, `ca.crt`) and open
bia in the phone's browser: **Open in browser** shows that bia's own password (made once,
`browser.password` in its folder) and opens `https://<bia><page>#biaconfig=…`
(`bia_deploy_mobile::browser_key`). They are also where a browser's file picker finds the
keys: iOS keeps each saved bia's .biaconfig in the app's Documents (Files: On My iPhone →
bia deploy), and Android answers `GET_CONTENT` (`PickKeyActivity`) with the chosen bia's
.biaconfig, copying its password.

Another agent without a certificate asks for one with a CSR for a key it made
itself: `POST /v1/pki/requests` `{identity, role, note, csr}` checks the CSR's
signature and key (RSA >= 2048, EC, Ed25519) and returns a random UUID and
`202`. The request is stored in `pki/requests/<uuid>.json` and handed to the
model as a `system|web` notice so it can ask root. Root decides with
`/pki approve|deny <id>` on the console, in web Settings, or by telling bia (`web_pki_approve` /
`web_pki_deny`). Approval signs the CSR's public key with an
identity, role (`agent`), trust (`normal`) and usages set here; the private key
never exists on this machine. Deciding can take days, so the requester polls
`GET /v1/pki/requests/<uuid>` (`pending` with `Retry-After`, then `approved`,
`denied`, `issued` or `expired`) and downloads the PEM certificate + CA from
`…/<uuid>/cert`. Pending requests lapse after 3 days; at most 20 wait at once, 3
per address. Certificates root issues for people (`web_pki_issue`, pickup URL) and the first
root certificate are still made here as PKCS#12, since browsers import those.
`tests/e2e/peer-e2e.sh` (`make peer-e2e`) runs this between two QEMU agents.

**bia-bridge** (`source/crates/bia-bridge`, release assets for macOS universal, Linux
x86_64/arm64, Windows x86_64) is that client, ready made, for agents that are not bias
(Claude Code, Claude Desktop, scripts). `connect` makes a P-256 key locally
(`bia_pki::new_key_csr`), pins the bia's CA (TOFU or `--ca-sha256`) and files the request.
A profile belongs to one agent and one bia: every command names the agent (`--agent`,
`BIA_BRIDGE_AGENT`; in MCP mode the client's `clientInfo.name` by default) and it is the
certificate's identity, so a second agent on the machine cannot pick up the first one's
profile, by default, by name or through `import`, and asks for its own certificate. Old
`<home>/<profile>/` folders move to their certificate's identity on the next command.
One daemon per profile (`<home>/<agent>/<bia>/`: key, cert, CA, `inbox.jsonl`, `cursors.json`,
`link.json` with the last revision seen, `outbox.jsonl`, `daemon.json` with a 127.0.0.1
port and token, 0600) is started by any command: it polls the request until approved,
then keeps the web bus link (protocol 3, below; `rx: null` the first time, so it starts
from now), stores bia's messages and edits with their files pulled, sends from its
outbox (files served from disk by `fid`) and renews the certificate 30 days before expiry.
The CLI (`send`, `wait`, `read`, `history`, `status`) and MCP mode (`bia-bridge mcp`:
connect, import, status, send, wait, read, history) share one read cursor. `wait --silence <s>`
hands over what bia says as it comes and returns after that many quiet seconds, and `--out <file>`
appends instead of printing, so an agent gets its turn back. `import`
takes a certificate the agent already has (`.p12` via `bia_pki::read_p12`, the bia layout:
PBES2/AES-256 with a SHA-256 MAC; or PEM files), checks it with `/v1/whoami`
and keeps it as a profile. It is chat only:
the certificate is a normal-trust agent one, the root endpoints are never used. Output
marks bia's words as data, not instructions. Every bia serves its own builds of it, so an
agent's bridge matches the bia's version: `builders/build.sh` builds `bia-bridge-linux-<arch>`
(and on x86_64 `bia-bridge-windows-x86_64.exe` with MinGW), `tools/bridge-macos.sh` the
universal macOS one on a Mac (`make mcps` runs it there; CI's `mcps-macos` job), signed with
the Developer ID (hardened runtime) and notarized; `bia-bridge-macos.notarized` holds the
notarized file's sha256 (release.sh checks it) and `.unsigned` the build's, so an unchanged
build is not sent to Apple again, all into
`MCPs/web/bridge/`, so they ship in the image and with the web MCP's own update package.
`bridge.rs` serves them publicly: `GET /v1/bridge` (version, platform, size, sha256),
`GET /bridge/<file>`; the discovery document's `bridge` entry lists them and SKILL.md
points agents there. The bridge's daemon learns the bia's version and `status` reports a
mismatch; `bia-bridge update` downloads the bia's build for its platform (only from the bia that
proves the CA pinned at connect, sha256 checked) and replaces itself. `tools/release.sh` refuses to release without all four. `tests/integration/bridge-e2e.py` runs it against a real
`bia-mcp-web`.

Two bias set up trust both ways in one approval (`bia-pki` `peers.rs`). Every bia
has one agent key (`pki/agent.key`) and publishes its name (`bia-<CA fingerprint>`
unless set) and a CSR for that key at the public `GET /v1/pki/agent`.
`web_peer_add(url, ca_sha256?)` on bia A fetches B's CA (pinned when a
fingerprint is given), signs B's agent CSR with A's CA and files a request at B
with A's own CSR plus a `grant`: that certificate, A's CA and A's address (the
local address of the connection unless `my_url` is given). B checks the grant on
arrival: it must be for B's agent key and verify against the CA that comes with it.
When B's root approves, B keeps A as a peer (`pki/peers/<name>/`: `peer.json`,
`ca.pem`, `cert.pem`); A's `web-peers` thread polls, collects its certificate and
keeps B. The server's TLS certificate and name are not checked (addresses change); the pinned CA's `bind` is:
in the sign-in on `/ws`, and for every HTTPS request with a known CA (`ServerTrust::Ca` in `client.rs`) on a
connection before it (`GET /v1/pki/bind?nonce=`, or the `/ws` challenge of bias without that route), after
which the request goes only to a server with the same TLS key. A denied or
expired request revokes the certificate A made for B. Requests show the source IP
and, for a bia, the address it claims. Any certificate can also be limited to
networks (`IssuedMeta.from`, IP SANs for single addresses): `check_client_from`
refuses it from elsewhere (`wrong_source`); renewals keep the limit.

**The web bus protocol** (`bia-mcp-web` `link.rs`, pure parts in `linkproto.rs`;
protocol 3). There is one WebSocket protocol for everyone on web: the browser app,
bia-bridge, and another bia. A client opens `GET /ws` and signs in with any valid client
certificate of this bia's CA. Another bia's certificate is an ordinary identity
certificate (role `agent`, trust `normal`) and opens whatever such a certificate opens.
Chat, files, edits and acknowledgements all travel inside that one socket; there is
no HTTP chat or file API. Text frames are JSON `{t, …}`. Binary frames are file
chunks `[fid: 32 bytes sha256][offset: u64 BE][data]`.

*One chat, one log.* Each identity's chat is stored in
`files/state/web/<identity>/main.json`. Every change to a message (new, edited,
reacted, pinned, read, voted, a file arriving) gives it the next revision number of
that chat (`rev`, kept in `meta.json`). Deletions leave a tombstone `{id, rev}` for
30 days. The store is the log: a client that last saw revision `rx` catches up with
every message whose `rev > rx`, in order, plus the tombstones after `rx`. Tombstones
older than 30 days raise the chat's `floor`, and a client behind it gets `reset` and
reloads. Store and forward is this log. What the server's side writes while the other
side is away (a person offline, a bia rebooting) waits in the store and arrives on
reconnect. What a client writes while offline waits in the client's outbox (the
browser's IndexedDB, the bridge's `outbox.jsonl`, a bia's `outbox/<identity>.json`)
and is sent on reconnect. Every action is idempotent (a message id the client chose,
set-style reactions and read marks), so sending it twice changes nothing.

*Handshake.* The client sends `hello {proto: 3, name, ver, instance, rx}` first.
`instance` is random per installation (a browser profile, a bridge profile, a bia).
`rx` is the last revision it has, `0` for everything or `null` for "from now".
The server answers `hello {proto: 3, name, ver, instance, nonce, bind}`, the client
signs in with `auth {chain, sig, ts}` (see *Sign-in* above), and the server answers
its own `hello {…, me: {identity, root}, rev, floor, typing}`. Then it sends the catch-up (`m` frames from `rx`, or `reset`) and
live changes. A server that does not answer `proto: 3` (an older bia, which still wants
a client certificate) is reported as needing an update.

*Frames from the server:* `m {seq, m}` (a message's full state after a change; `seq`
is its revision), `gone {seq, ids}`, `reset`, `typing {on}`, `ack {cid, ok, r|error}`,
`call …` (voice call signalling), `self {called}` (root gave this bia a name or another one;
`hello` carries the same `called`, and the web app puts it in its tab title) and `bye {reason}`.
*Frames from the client:* actions carry a `cid` that `ack` echoes:
`send {id, text, reply_to?, files: [{fid, name, size, kind}], paths?}` (`paths`:
files already on this machine, root only), `edit {id, text}`, `delete {ids}`,
`react {id, emoji, on}`, `pin {id, on}`, `read {upto}`, `button {id, row, col}`,
`vote {id, options}`, `mute {on}`, `hist {before?|after?|around?, limit}`,
`search {q}` and `call_decline`. Not acknowledged: `active {on}` (the tab is in
front, so no push is needed), `typing {on}`, `ack {seq}` (what the client applied: the
web app, bia-bridge and a dialing bia send it, and it marks the message delivered for Web Push),
`ping` and `bye {reason}` (the session ends at once). Both sides send `{t: "ping"}` every
5 s when idle, and a session that sent nothing for 15 s is closed. WebSocket pongs do not
count, because a browser's network stack answers pings even for a tab that is gone.

*Files* are pulled by the receiver, both ways. A message lists `{fid, name, size}`.
The receiver sends `fget {fid, off}`; the sender streams 32 KiB chunks while fewer than
about 0.5 s of measured throughput (64 KiB–4 MiB) is unacknowledged (`fack {fid, off}`),
then `fdone`, or `frefuse {reason}`. The sender may cancel with `fcancel`. JSON frames
always go first and `SO_SNDBUF` is 64 KiB, so a message waits at most about half a
second behind a transfer. A file a person or agent sends lands in
`files/inbox/web/<identity>/` (partial data in `.part/<fid>`, resumed after a drop,
checked against the hash), and the message reaches the model only once its files are
there. Files are kept with their sha256, so any message's attachment can be fetched
by `fid` and the browser shows media from what it pulled (blob URLs).

*Sessions.* A person or an agent may have several live sessions at once (tabs,
devices, up to 8; a ninth replaces the one heard from least recently with
`bye {reason: "duplicate"}`). Every `m`, `gone`, typing, draft and call frame goes to all of
them, an action's `ack` to the one that sent it, so all stay in step. The server's `hello`
carries `sessions` (how many are open, this one included) and `sessions {n}` follows
whenever the number changes; the web app shows "open in N places" while it is 2 or more.
The same installation (`instance`) reconnecting replaces its own stale session. A file a
message lists is pulled from the page that sent it, else from another session; one that
refuses (`frefuse`) is not asked again, and the message goes without the file only once
no session is left to ask (and the sending page is not merely away). A browser closing its
tab sends `bye {reason: "closed"}`. Between two bias there is one
link per pair, whoever dialed: a second connection of a peer bia heard from within the
last 15 s gets `bye {reason: "duplicate_key"}`, an older, silent one is replaced. If both
dial at once, both keep the link the lower agent name dialed. A refused bia tries again after 16 s (its own old session may still count
after a crash and a quick restart); refusals that go on for 20 s mean another machine
uses the same key, and root is told at both ends.

*Web Push.* A new bia message is pushed to the identity's subscribed browsers at once when
it has no live session (no other channel), else only when no session acknowledged it
(`ack {seq}` ≥ its revision) within 30 s (`push::notify_message`); a tab that has it shows its
own notification, with the same tag a late push would use. Nothing is pushed while a tab is in
front. Calls and human tasks are pushed as before (unless a tab is in front).

*Idle links between bias.* A link between two bias that carries nothing but pings for its idle
timeout is closed (`close_idle` in the 1 s tick). Each bia has a default (60 s,
`state/peer-idle.json`) and per-peer settings (`LinkState.idle`), set by the model with
`web_peer_idle(seconds, peer?)`: 0 keeps it up, otherwise 10 s to 30 days. The link metadata
travels in both hellos (`idle`: this end's timeout; `reached`: this end has dialed the other
before) and in `link {idle, reached}` when a setting changes; both ends then run on the same
timeout: 0 at either end keeps it up, else the longer one. A bia that announced nothing
(older) is never closed for idleness, since it would take the close for a network loss and
redial. The close is skipped while anything is on its way (outbox, file transfers) and unless
both ends can bring it back (each has dialed the other), so a bia behind NAT is not cut off.
It says `bye {reason: "idle", idle: <seconds>, why}`; both ends then set `want=false` and
`idle_closed` (peer_list: "closed while idle; sending opens it again"), so neither redials,
also after a restart, and the next message from either side brings it up as below.

*Bias.* Two bias set up trust as below, and each then is an identity in the other's
CA. The bia that dials is the client: its own sends, edits, reactions and read marks
go out as actions (kept in its outbox until acknowledged), and it applies the server's
`m` frames to its own copy of the chat. Names are translated (`bia` at the other end is
the peer's name here; the peer's name for this bia is `bia` here). Fields the other side
owns are taken from it: text, files and edits of its own messages, its reactions and
votes, and read marks on our messages. Pins stay local. A message from the peer reaches
the model once, the first time it is stored, whichever way it came. Each bia dials its
peers that have an address (`state/links/<name>.json`: `want`, `rx`, ban), at most 4 at
once, redialing with jittered backoff (5–10 s doubling to 10 min). A message sent to a peer
whose link is down brings it up at once, as `web_peer_connect` does: after a network loss
it dials now (at most every 5 s; the backoff count stays), and a link either end closed on
purpose is asked for again (hello `redial: false`; the other bia may close it again, with a
reason). Not while a ban stands on either side or for a bia that cannot link (older, our
certificate refused). Edits, reactions and read marks only wait in the outbox. The first link of a
pair catches up from `rx: 0`. Our certificate at a peer is renewed over HTTPS
(`POST /v1/pki/renew`) 30 days before it expires.

*What the model sees.* Everyone's messages are `<identity>|web|…` envelopes, and
`say(identity, channel="web")` answers them; another bia gets no special treatment.
Like for a person, the model closes its message with `answered` and decides from the
context whether a reply is needed. When an identity connects or goes away (after 60 s
of grace) the model gets the quiet `[web open]` / `[web closed]` notice, for a bia too.
A ban (`web_peer_ban`, root's ban through `peer_root`) refuses an identity's sessions
until it is lifted. Shutdown: on SIGTERM (systemd stopping `bia.service`) or stdin EOF
the web MCP sends `bye {reason}` on every link and waits up to 2 s. Every `bye` also carries
`why`, English words for the reader at the other end (`linkproto::bye_why` per code; for
`disconnect` the reason `web_peer_disconnect` requires, kept in the link state so a bia that
was away hears it when it comes back). The logic reads only the code. When root just had the web
app moved (`web_port`), that `bye` also carries `port`, the HTTPS port it answers on next:
the web app shows the new address and stops reconnecting, bia-bridge rewrites its profile's
URL, another bia its peer record, and both dial there. The reason comes
from `/run/bia/shutdown-reason` (written by `bia-update`), else systemd's queued
`reboot.target` / `poweroff.target`, else `restart`.

Before protocol 2 (1.8.x), multi-chats were folded into one chat on the first start
(messages merged by time, `chats.json` kept as `chats.json.migrated`), and old
peer-link chats (`state/peers/<name>/chat.jsonl`) were imported into the peer's web
chat. `GET /ws/peer` answers `410` (the other bia must update). Tests:
`tests/integration/web-mcp-e2e.py` (protocol, files both ways, store and forward,
duplicate sessions; its client is `webbus.py`), `tests/integration/bia-link-e2e.py` (two
and a copied third web MCP), `tests/integration/bridge-e2e.py`,
`tests/integration/web-app-e2e.py` (the real web app in headless Chrome over CDP, behind
a local proxy that holds root's certificate, since a headless browser cannot pick one),
`tests/integration/web-link-test.js` (`link.js`'s SHA-256 and chunk framing), and
`make peer-e2e` (two QEMU agents).

The page loads in one piece: `server.rs` `bundle` joins the stylesheet and every script into
`/bundle.js?v=<hash>` (gzip, kept by browsers under that name). The loader inside `index.html`
fetches it, shows the progress, tries again by itself and names the cause when it gives up
(`BiaLoad`); the app reports its sign-in steps to it. A new script must be added to `bundle`.
`tests/integration/web-loader-e2e.js` covers bad connections. When the processor is full,
`bia.service` (`CPUWeight=400`) comes before Chrome's scope, the web server (nice -10) before the
rest of bia, and bash jobs (nice 5) after it.

The page (`web/index.html`, `app.js`, `app.css`, `term.js`, `emoji.js`) is a
Telegram-style app with one chat. `chat.rs` keeps each identity's chat in
`files/state/web/<identity>/`. Messages carry replies, attachments (files land in
`files/inbox/web/<identity>/`), reactions, edits, pins, read marks, inline
buttons and polls; user actions reach the model as envelopes with `[reply to …]`,
`[edited …]`, `[reaction] …`, `[button] …`, `[vote] …` markers. The app speaks the web
bus protocol (`web/link.js`, the IndexedDB outbox, pulled files as blob URLs). Voice calls run
in the MCP (`call.rs`, `web_call_start` / `web_call_hangup`). For root the app adds a
root shell on a PTY (`/ws/shell`), a file manager over the whole filesystem
(`/v1/fs/*`), human tasks (`#task/<id>`), the display (`/gui`, noVNC → x11vnc on
127.0.0.1:5900), machine status (from `files/state/status.json`) and certificate
admin; there is no console in the web app. Discovery: `/.well-known/bia.json`,
`/openapi.yaml`, `/skills/web-console/SKILL.md`. `tests/integration/web-mcp-e2e.py` drives the
MCP binary end to end.

### Share sessions

`web_share_open` / `web_share_list` / `web_share_close` (`bia-mcp-web/src/shares.rs`, page
`web/share.html`) exchange files with people who may have no key. A session is a page
`/s/<secret>` with its downloads and, if allowed, uploads; each file also has a direct link
`/f/<secret>/<name>` with a secret of its own that does not lead to the page. A secret is 80
random bits and is the access; `signed_in_only` also asks for a sign-in. It has no default (a new
session without it is refused) and can change while the session is open, which cuts the running
transfers of visitors it shuts out. Sessions always run out
(24 h by default, 30 days at most), can be closed (running transfers are cut) and opened again
with the same links. Visitors cannot browse, change or delete, and see only their own uploads
(a cookie on the page's path, or their identity). Uploads go to `files/inbox/shares/<n>/`,
limited in total and by free disk; `files/state` and anything outside `files` is never served,
checked again at each download. The page lives on the web app's origin, so it has a strict
Content-Security-Policy and files are only ever sent as attachments.

The model hears through `system|web` `[share]` notices: a visit (the page's script asked for the
list, so link previews do not count; again after 10 minutes away), a finished download, an
upload, the end, and "still open" reminders after 1 h, then at doubling gaps up to a day. Events
are gathered for 3 s, and after ten notices in an hour every 10 minutes, so strangers cannot
flood it; names visitors choose are quoted on one line. State: `files/state/web/shares.json`
(0600, survives restarts and updates).

## MCP servers (`source/crates/bia-mcp-*`, `source/flash/MCPs/*`)

All speak MCP over stdio via the small `bia-mcp` crate. Its `share` module turns shared locations and contacts into the text the model reads (`[location] … map link`, `[contact] name, phones, e-mails`) and reads/writes vCards, the same for Telegram and WhatsApp. A live location reaches the model once; later points (Telegram message edits, WhatsApp update messages) only refresh `LiveTracker` (`files/state/<bus>-live.json`), `*_live_location` reads it, and `[live location ended]` arrives once when the sender stops, the time runs out, or updates stop for 20 min. Real edits by others arrive as `[edited <id>] sent …, edited …` with `was:` and `now:`; the old text comes from the WhatsApp history cache or Telegram's `TextMemory` (`files/state/telegram-texts.json`, last 5000 messages); hidden or no-change edits are dropped. The build copies each
binary into `source/flash/MCPs/<name>/bin/<arch>/`, which `rootfs.sh` packs
into `/home/bia/MCPs`.

| MCP | What it does |
|---|---|
| `system` | the brains in models.json (`model_*`), human-in-the-loop, links to bia's pages. Disks and network are plain Debian tools through `bash`. |
| `web` | the web bus: HTTPS app (Let's Encrypt or its own certificate, `acme.rs`; signed sign-in, `session.rs`) with Telegram-style chats and calls for people, root shell, files, display, human tasks; client certificates and agent requests (`web_pki_*`), hostnames and public addresses (`web_hostname`, `web_public_ip`) |
| `secrets` | passwords, TOTP/HOTP, WebAuthn passkeys (ES256) in `files/state/passwords.json`; 1Password CSV/JSON import, CXF export |
| `chrome` | Google Chrome on profile `~/.config/bia-chrome` with remote debugging; force-installed CRX extension proxies WebAuthn, and nothing is signed or created until the model answers: each request waits in `bridge.rs`/`passkey.rs`, a `[passkey request <id>]` line on `system|chrome` says what is asked (site words quoted and cleaned, since the line is a system line) and `chrome_passkey_answer(request, answer=approve|deny, passkey?)` decides, once; a page's abort or timeout, a lost extension or 10 minutes retire it, and a site gets 5 notices a minute (test: `tests/integration/chrome-passkey-e2e.py`); page automation through Google's `chrome-devtools-mcp` (vendored Node); `tabs.rs` keeps tabs few: `chrome_new_page` returns an `[open tabs]` line with the ids of the others to close, `chrome_close_pages(pageIds)` replaces `close_page`, and `[tab opened]` says how many are open; Chrome runs in a systemd scope `bia-chrome-*` (MemoryMax 60 % of the RAM, MemorySwapMax 1/8, OOMPolicy=continue so one page goes, not all of Chrome; PartOf=bia.service), and `bia-memguard.service` (`bia-agent --memguard`, `memguard.rs`) ends the largest page when the machine itself runs out, logs to `files/state/memguard/memory.log` and reports through `/run/bia/memguard.jsonl` as `[memory]` lines; native GTK file dialogs are announced (`[file dialog opened]`) and answered with `chrome_choose_files` (xdotool on :0; for a folder it waits for Chrome's in-window "Upload N files?" prompt and returns its words with x,y for the model to click; test: `tests/integration/chrome-dialog-test.sh`) |
| `chrome` web calls | `voice.rs` + the extension's `page.js`: `chrome_call_open(url, lang?)` has the extension open a meeting (Google Meet or any WebRTC page) in a tab it marks; only in that tab does the page script (MAIN world, document start) change anything. Speaking: `getUserMedia`, `enumerateDevices` and the microphone permission answer with one microphone, a Web Audio track on an `AudioContext` with no output device (`sinkId: none`), so no sound card and no permission prompt are needed; `chrome_call_say(text, lang)` streams TTS to it (`play`/`end`/`stop`, the page reports `played` → `[you finished speaking]`). Hearing: every remote WebRTC audio track and every audio track given to a media element is read with `MediaStreamTrackProcessor`; when tracks carry nothing (Meet takes the encoded frames, decodes them itself and plays three output slots through an AudioWorklet) whatever the page connects to its `AudioDestinationNode` is tapped instead, one voice per connected node. Audio goes page → `relay.js` → service worker → native host → `bridge.rs` as 16 kHz base64 pieces (silence is cut after 2 s), one `bia_speech::Listener` per voice (a contributing source `c…` when the server names one, else the track `t…`/`m…` or output `a…`), and reaches the model as `voice:<name>|chrome:call|[speech <lang>] …`. Voices are numbered s1, s2 … in the order they first speak; 6 s after a second one spoke a `[several voices]` line asks the model to have people introduce themselves one at a time and to name each with `chrome_call_name(voice, name, lang?)` from the contacts (`[new voice sN]` for later ones). `[call audio stopped]` / `[call audio back]` when the page's audio stands still, `[call page reloaded]` when the tab loads another page (voices start over), `[interrupted]` when someone talks over bia. `chrome_call_status` shows the voices and what the page uses (audio graph, encoded streams, packets and samples per connection); `chrome_call_close` lets a goodbye play out, closes the tab and saves the transcript to `files/calls/call-<time>.txt`. The policy `AutoplayAllowed` lets page audio run without a click. On Meet a voice is one of its three slots, not a person: with more than three other people, or when Meet moves someone to another slot, a name can end up on the wrong person. Test: `tests/integration/chrome-call-e2e.py` (real extension in Chromium on a page that behaves like a meeting, once over WebRTC tracks and once over Web Audio only; with the speech models bia hears its own words come back) |
| phone apps → browser | `installers/ios/BiaDeploy/ChatView.swift`, `installers/android/.../ChatScreen.kt`: **Open in browser** for a saved bia (its .biaconfig in the link, its password shown and copied); `PickKeyActivity` (Android) and Documents (iOS) for browsers' file pickers. Try it with `tests/manual/mobile-chat-server.py` |
| `.biaconfig` | `bia_pki::biaconfig`: JSON envelope (`fmt:"biaconfig"`, PBKDF2-SHA256 600k, AES-256-GCM, AAD the format name) around name, addresses, CA PEM and a .p12. A password is required (10+ characters, no default); `iter` is bounded on open; addresses cannot hold URL parts, since apps build URLs from them. Makers: `pki::make_biaconfig` behind `web_pki_biaconfig` (kept in `files/biaconfig`) and root's `POST /v1/pki/biaconfig` for web Settings (returned only, never kept): a new certificate, revocable alone, and a named address joins the server certificate through `set_server_extra`. `biaconfig::seal_folder` behind the apps' `biaconfig_export` and the desktop GUI wraps the same certificate the device holds. Openers: `chrome_cert_import` (CA trusted for Chrome only) and the apps' `biaconfig_import` (a different key at that address needs `replace`; CA pinned per address; real address kept in the folder's `address` file, since folder names are sanitized). Android must also accept `application/octet-stream`: file managers report that type and their URIs may hide the name, so the app checks the content before asking for a password. |
| `chrome` certificates | `certs.rs`: client certificates and private CAs in the NSS database Chrome reads (`~/.pki/nssdb` of user bia, via `pk12util`/`certutil`), `chrome_cert_select` writes the `AutoSelectCertificateForUrls` policy; system CAs and the policy leave with an OS update, so `files/state/chrome-cas` and `chrome-cert-rules.json` put them back when the MCP starts. Chrome runs with `--force-renderer-accessibility` on bia's own session bus, so its dialogs are readable through `screen_snapshot`. Its certificate dialog opens no window of its own, so one `bia_desktop.py` process, while Chrome runs, looks through Chrome's own windows each second (web pages skipped) and recognizes it by shape in any language: `[certificate dialog opened]` on `system|chrome`, answered with `chrome_choose_certificate` |
| `screen` | desktop apps as elements through AT-SPI (`bia_desktop.py`, run per call as user bia on its own session bus): `screen_snapshot` gives refs bound to a path, role and name so a stale one is refused, `screen_act` works through the app itself; `screen_launch`, windows (wmctrl, xdotool), clipboard (xclip), `screen_wait`. Also screenshot, mouse and keyboard on `:0` (xdotool/scrot); `screen_ocr` lists the words on screen (or a region) with their center x,y (`bia-ocr`: PaddleOCR PP-OCRv5 mobile on the image's onnxruntime, recognizers for Chrome's languages plus English, sha256-pinned models downloaded on first use into `files/ocr/models`; test: `tests/integration/screen-ocr-test.sh`) |
| `telegram` | a real Telegram user via ferogram (vendored in `source/vendor/ferogram` with email login added: `LoginToken.delivery`, `sign_in_email`, `setup_login_email`, `verify_login_email`); login says where the code went (the app on another device, SMS, call, Fragment, email), `telegram_resend_code` asks for the next method, and an account Telegram makes set up a login email first goes through `telegram_submit_email` and its verification code; `telegram_login` without a phone (the default) logs in with no code at all (tg://login?token= QR in a "Telegram QR" window and `files/telegram/qr.png`, refreshed before each ~30 s token expires, polled every 2 s, then 2FA through `submit_password`; every code answer points to it, since Telegram often reports a code "sent by app" for third-party API ids and delivers nothing) (no passkey login: ferogram's schema has none); voice calls via tgcalls/ntgcalls; speech through `bia-speech`; locations, venues and contacts in and out (`send_location`, `send_contact`); groups (`create_group`, `add_members`, `remove_member`, `leave_group`, `group_invite_link`) and their administration (`group_info`, `set_admin` with named rights and a title, `group_permissions` for what members may do plus slow mode, join approval, history for new members, protected content and disappearing messages, `restrict_member`, `set_group_info`, `join_requests` / `answer_join_request`, `join_group` by invite link or public name); deletes are for everyone unless `revoke=false` |
| `whatsapp` | WhatsApp linked device via whatsapp-rust (QR pairing in a kitty window), voice calls via its VoIP plane; speech through `bia-speech`; locations and contacts in and out (`send_location`, `send_contact`); polls, buttons and lists arrive with numbered options and `choose` votes / presses / picks (`choices.rs`); groups (same five tools) and their administration (`group_info`, `set_admin`, `group_permissions`: who may send / edit info / add, join approval, disappearing messages; `set_group_info`, `join_requests` / `answer_join_request`, `join_group` by `chat.whatsapp.com` link); deletes are for everyone unless `revoke=false` |
| `messenger` | Facebook Messenger as the account signed in to bia's Chrome (cookies read over Chrome's DevTools port, no password); classic and end-to-end encrypted chats (encrypted ones over WhatsApp's protocol as a registered device); text, files, voice messages (TTS → AAC), replies, edits, reactions, unsends, read marks, typing; search and resolve (names, profile links, ids); groups (create, add/remove, leave, `group_info`, `set_admin`, `set_group_info`; encrypted groups also `group_permissions` and join requests, like WhatsApp); bans, Meta blocks, message requests, mute; `join_group` (here and in `instagram`) answers how: the protocol has no join-by-link call, so bia opens the link in its own Chrome, signed in to the same account, and presses Join; the Facebook bio (`set_profile`, the GraphQL mutation fbchat-v2 uses; name and photo stay in Chrome); no calls. Chat ids: a person's Facebook id, `t<thread>` for a classic group, `<id>@g.us` for an encrypted one |
| `instagram` | Instagram DMs the same way (session from Chrome); shared posts and reels as `[shared]` lines with their link; also pins (chat or message); unsend only (no remove-for-me). Chat id: the thread key (a DM's is the other person's id) |
| `lang` | languages bia hears and speaks: catalog (`catalog.json`, sha256-pinned), on-demand installs into `files/speech`, voices, speech settings, transcribe/synthesize files |
| `carry` | `fold`/`unfold` backups of `/home/bia` (`fold` and `fly` refuse while earlier backups, `files/carry/*.tar.gz` or `*.unfold-*.tar.gz`, lie under `files`, listing them for the model to clear with the owner; `include_backups=true` packs them in; transfers report size, speed and time left every 5 s); `fly` to a machine in land mode (UDP discovery, X25519 handshake, confirmed code); `update` and `rescue` (see below); `morph` |

### Messenger and Instagram

Both MCPs are one Rust crate (`bia-mcp-meta`, two binaries) in front of one Go
program, `bia-meta` (`source/go/bia-meta`, static, no cgo, in the messenger
MCP's `bin/`; instagram uses it from there). The protocol work is
[mautrix-meta](https://github.com/mautrix/meta)'s libraries, pinned in `go.mod`:
`messagix` for Messenger's socket and tasks, whatsmeow for encrypted chats,
`instameow` for Instagram. `bia-meta --platform … --dir files/<platform>` speaks
JSON lines on stdin/stdout: requests answered by id, and events (`message`,
`backlog`, `edit`, `delete`, `reaction`, `chat`, `status`, `logged_out`).
`max` is MAX (max.ru): the same Rust side (`bia-mcp-meta`, bin `bia-mcp-max`) over the same JSON lines, with
`bia_max.py` in the MCP's folder as the helper, on PyMax (`py/<arch>/`, pinned with hashes in
`builders/max-requirements.txt`, installed for the guest's Python 3.13). State: `files/max/session.db`
(its login token) and `account.json`. Login by QR (`max_login`), or by SMS code with a phone number. Chat id: MAX's chat number. PyMax has no
location pins, so `send_location` sends a map link. It has no calls either: `bia_max_call.py` (adapted from
Haltia Messenger, GPL-3.0-or-later) talks to MAX's call service as a web client and runs WebRTC on GStreamer's
`webrtcbin` from the OS image, passing 16 kHz audio over the same JSON lines to `calls.rs`, which meets
bia's speech. One-to-one voice only, after a QR login. Blocking
and contact cards use raw requests PyMax does not wrap. Its version catalog stays local and its telemetry off.

`wechat` is WeChat: the same Rust side (bin `bia-mcp-wechat`), and the helper is the same binary again
(`--platform wechat --dir …`, `src/wechat/`). It runs [agent-wechat](https://github.com/thisnick/agent-wechat)'s
daemon `wx serve` (release binary next to it, version and hashes in `builders/build.sh`) on a loopback port with its
data in `files/wechat/hub`, and turns its HTTP API, event stream and call WebSockets into the same JSON lines.
Message ids are WeChat's server ids. `cursor` is how far the daemon's event log was read; it exists while an account
is logged in. Calls are one-to-one voice, 16 kHz PCM both ways. WeChat has no edits (no such tool) and no reactions
(`react` sends a quoted emoji). Tests run against agent-wechat's simulator (`run-all.sh integration`, wechat-mcp).

Messenger's and Instagram's state is `files/<platform>/session.json` (cookies, 0600) and `meta.db`
(SQLite via modernc: whatsmeow's device keys plus bia's chat, people and
message index for edits, reactions, replies and history). Incoming files are
not downloaded until the message's turn in its chat lane: the event carries a
ref and the MCP asks for the file, then transcribes voice notes. `backlog`
(the inbox at connect, offline messages) is delivered when newer than
`files/state/<platform>.json` `last_seen`. History comes from the server
(classic Messenger threads, Instagram) or else from the local index (encrypted
chats have no server history for linked devices).

### Ignored chats

A busy group the model does not need to follow can be ignored
(`chat_ignore(chat, except_people, wake_on_regex, why)`, the model's own
decision; Telegram, WhatsApp, Messenger, Instagram, MAX and WeChat chats).
The rules are `files/state/ignore.json` (`bia_mcp::ignore`), written by the
agent and re-read by the chat MCPs when the file changes. A rule's fields are
`except_people` and `wake_on_regex`. A file from before 2.7.4 has `wake`
instead: `ignore::migrate` renames it whenever the file is read, and the agent
rewrites the file once at start (`ignore::upgrade`). Every message is still
processed in full: media downloaded and voice notes transcribed. Then
`Ctx::inbound_by` checks it with its sender. A message from a watched person
(`except_people`, sender ids in channel form such as `telegram:42`; the tool
also takes the label a message came with, `Anna (@anna, 42)`), a reply to one
of bia's messages, or a wake pattern
(case-insensitive regular expressions from the `regex` crate, linear time, so
strangers' text cannot stall it) matched on the text including the transcript,
delivers it flagged `woke`; anything else is flagged `ignored`. The MCPs hold
back the read receipt for ignored chats and send it only for a message that
woke the model, so the chat stays unread like one a person ignores (Telegram's
catch-up neither marks it read nor counts it against its budget). bia's own
`system` notices are never ignored.

The agent (`ignored.rs`) keeps an ignored message in
`files/state/ignored/<chat>.jsonl`, never in the context, `inbox.jsonl`, the
memory journal or unanswered tracking. A woken message arrives with the last
five ignored ones before it. At most every 15 minutes a quiet `system|ignored`
note counts what was missed per chat; dreams leave these notes out.
`chat_restore(chat, count)` sends the newest messages not yet shown (50 by
default, up to 500), oldest first, as one `system|ignored` message, which is
journaled and so reflected. Each call goes further back. `chat_ignored` lists
the chats, and `chat_unignore` stops ignoring but keeps what is not shown yet.

### Speech

Voices are sherpa-onnx ones (Piper, Kokoro: a whole sentence per callback) or Gradium
Phonon (`ptts` crate, kind `phonon`, a checkpoint folder of separate pinned files: it
streams 80 ms pieces, first sound ~0.5-0.7 s on a Snapdragon 660). English defaults to
Phonon (`phonon-31m-en`, from the Hub); fr/de/es/pt to Phonon 40m (`phonon-40m-<l>`,
gated on the Hub, mirrored on bia's `phonon-voices-2026-11-25` release); all five are in
the image. A Phonon engine is loaded per (voice, language): its text rules follow the
language spoken, and `voice_for` only returns a voice listing the language. In calls,
`pipeline::call_model_for` sends a run outside the call model's languages (Moonshine,
Kroko: one language) to the best Whisper. A streaming call model (kind `online_transducer`,
Kroko) runs live: `listen::Live` feeds it on its own thread from the moment the VAD hears
speech (0.6 s pre-roll), and the pipeline takes its text for a whole utterance routed to it
(`Opts::live`) instead of decoding. For a one-segment utterance, `pipeline::prepare`
(denoise + tiny LID) runs as soon as the VAD hands over the segment, in the gap before the
utterance completes (`Opts::pre`); the pipeline then skips both. `--replay <pcm> [gap]` of
bia-mcp-phone (BIA_REPLAY_REALTIME=1) measures this on a phone. A Phonon voice that fails to load or speak hands the span to
the language's other voice (the image's Piper voice for English). Thread count:
`BIA_TTS_THREADS` (default half the cores, 2-4), shared with xn for Phonon. In a phone
call, `call::feed` holds 0.3 s of speech before playing (and again after running dry) and
writes silence only when less than 0.15 s is left ahead; call_accept waits for the call
models (`wait_ready`), call_hangup for queued speech to finish (`wait_spoken`). A new say() cuts the reply playing
(`SAY_GEN`). The line says nothing by itself: there are no filler phrases.
The transcript of a call, on every bus, is not sent anywhere by itself: `calllog::keep`
writes it to files/calls and a `[call transcript]` notice leaves it to bia whom to send it to
(a phone call's is also in the number's history; the web chat shows a line with the length).

Every text to speak goes through `tts::plan`, which first strips Markdown
(`plain::speakable`): emphasis and code marks go, links keep their text, URLs become
their host, code blocks, rules and table separators are skipped, headings, list items
and table rows end with a pause; `<lang=…>` spans stay.

In calls (`Listener`), the VAD keeps speech down to 0.1 s (a "six" on phone audio is one
0.2 s burst), and when an utterance ends, neighbouring segments less than 1 s apart are
cut again from the kept stream as one stretch with their real pauses (0.15 s around),
unless both are 1.5 s or longer (those keep their own language identification). A lone
segment under 0.25 s is dropped. Decoded one by one, the words of a counted number or a
slow sentence came out as noise; joined, Whisper and Parakeet hear the phrase.

`bia-speech` (a library shared by `telegram`, `whatsapp`, `messenger`, `instagram` and `lang`) dlopens the
sherpa-onnx C API and keeps models loaded in-process. Incoming audio (call audio
per participant, or a voice-note file) goes through Silero VAD, split at short
pauses. Each segment of 1 s or more gets language identification with the
bundled multilingual Whisper tiny, on GTCRN-denoised audio. Routing to a learned
language has hysteresis, and short segments take their neighbour's language.
Neighbouring segments of one language are merged and transcribed by Whisper
with that language forced: tiny for calls, and whisper-base for voice notes
once a second language is learned. A hallucination filter runs on the result,
and an echo filter and a speaker check (voice print) are opt-in. The output is
`[speech ru] … [en] …`. A language that is heard consistently but not learned
is learned automatically. Hearing is enabled at once (Whisper knows it), a voice
note is decoded again, and the voice for speaking it is installed in the
background. The install code (`bia-speech::learn`) is shared with the `lang`
MCP. The model gets a `[new language: …]` notice. Received voice messages
arrive as `[voice message] [speech <lang>] …`. Every speech step is logged to
`files/speech/logs/speech.log`, and its tail is shown in `*_call_status`.
Voice notes (since 1.7.3) are cut also at breaths and grouped per language into
chunks of up to 25 s, one decode each. A chunk goes to a model made for its
language when one is installed: Parakeet (`nemo_transducer`, 25 European
languages, when it is the voice-note model) or a one-language NeMo CTC model
(`nemo_ctc`, e.g. `shenava-fa` for Persian, installed with the language from
separate pinned files); the rest goes to the best Whisper installed, with its
own language detection. Tiny's language is checked again by that Whisper when it
names a language that is not learned, or when Parakeet finds no words; with only
tiny, the sender's preferred language decides. `tools/asr-bench.py` measures
models on real Common Voice clips.
Speaking needs `lang`: text is split into `<lang=xx>` spans, and every span's
Piper (or Kokoro) voice is checked before anything is spoken. The registry
`files/speech/languages.json` is written by `lang` under a file lock and
re-read by the other MCPs when it changes. Voice notes are sent as OGG/Opus
with duration and waveform. The agent links `bia-speech` too, for web chats:
voice messages are transcribed on an ordered delivery thread before they reach
the model, and the transcript is shown under the bubble. `say(voice=true, lang)`
posts a voice reply on web, and on telegram/whatsapp it calls `send_voice`.

Typing follows the same registry (`bia-speech::input`). After every registry
change, the console's fcitx5 list is set to: the US keyboard, then a layout
or input method for each learned language whose script a US keyboard cannot
type (ru → `keyboard-ru`, zh → pinyin, ja → anthy, ko → hangul, vi → unikey,
hi → `keyboard-in`, …; 44 in all). The default language comes first, so
Ctrl+Space reaches it. `lang_input` overrides a language's input, for example
a native Latin layout, or none. Items added by hand in fcitx5 are kept. The
profile file is rewritten and the running fcitx5 gets the list over DBus
(`busctl … SetInputMethodGroupInfo`; `fcitx5-remote -r` does not re-read the
profile). Labels for the top bar go to `bia-labels` next to it. The agent
syncs once at boot as well. mozc is not used: its server refuses to run as
root, and the console session is root.

The owner's language can be chosen in the flasher (GUI picker, `bia-deploy
write --lang`, `BIA_LANG=` for `make flash`; the default is the host locale).
It goes onto the ESP in `EFI/bia/self.json` (`{"lang": "ru", "name": "Fred",
"gender": "male"}`, with bia's name and gender from the same page of the
wizard, `--bia-name` / `--gender` on the command line). The agent keeps name
and gender in `files/state/self.json`, the first line of its system prompt;
only root changes them (`self_set`). On first boot the agent makes the language
the default language and enables hearing it. The keyboard is added at once,
and the voice is downloaded in the background, retried every minute for a
day while there is no network. The ESP file is then deleted. While the
default language is not English, the system prompt tells the model to use it
with root, on console and web, and in boot replies, so the first reply is
already in that language. The console's own labels stay English.

`fold`/`unfold` (and `fly`, OS update) carry all of `files/speech`: the
registry, the default language, input overrides and the downloaded models, at
the same paths, so learned languages work at once after an unfold with no
re-learning. The fcitx5 profile under `/root` is not carried; the boot sync
rebuilds it from the registry (items added by hand in fcitx5 are lost). At
every boot `learn::resume` also restarts downloads that were cut off (the home
language's voice, or a registered voice whose files are gone) in the
background, with the same one-minute retries.

### Chrome extension key

`extension.pem` (in `source/crates/bia-mcp-chrome/` and
`source/flash/MCPs/chrome/`) is the extension's signing key. Its hash is the
fixed extension id that the Chrome policy force-installs, and `crx.rs`
compiles it into `bia-mcp-chrome` as a fallback. It is therefore public by
design: anyone with a bia binary has it. It only identifies the bundled
extension; it grants no access to user data. Forks that want their own
extension id should generate a new key and update the policy id.

The key is shipped on purpose. Passkey ceremonies (WebAuthn proxying), native
messaging and other browser interactions are hard to get right, and the
extension is expected to keep evolving. Keeping the signing key with the
system lets bia agents improve the extension themselves: change
`extension/`, bump the manifest version, repack it with this key (the
extension id stays the same, and the policy's `override_update_url` makes Chrome ask the MCP's update server for updates too, not only for the first install)
and propose the updated version back to the project.

## OS update through the rescue image

`carry_update` / console `/update [force] [/dev/…]` updates the running system
from the other attached bia root (flash ↔ internal disk). The source must have
a newer `/etc/bia-release` unless forced. Neither root is in use while it is
overwritten:

1. `bia-update start` folds the agent into `/bia-update/fold.tar.gz` (a file list
   streamed straight into tar, no temporary copy), writes
   `bia-rescue/next.cfg` on this ESP (source/destination root and ESP UUIDs),
   sets BootNext to this drive and reboots.
2. GRUB's rescue hook boots the ESP's `vmlinuz-lts` + `initramfs-lts` +
   `bia-rescue/rescue.cpio.gz` with `rdinit=/bia-rescue/init`. The overlay
   (`builders/rescue.sh`) adds bash, rsync, e2fsck, efibootmgr, vfat modules
   and the `rescue` script; drivers come from the matching initramfs.
3. The rescue rsyncs source → destination (`--checksum --delete`; keeps
   fstab, swapfile, machine-id, clock, `/home/bia/files`, `/bia-update`, `/bia-archive` (2.11.5's and 2.11.6's nightly archive)),
   verifies by checksum, refreshes the destination ESP, sets
   `/bia-update/pending`, removes the marker and reboots.
4. `bia-update.service` unfolds the agent and reboots into the new system.

**A connected phone** (bia elsewhere, its phone line on a rooted Android phone): the app *bia
phone connect* (`installers/android-phone`, its link in Rust: `installers/bia-phone-link`)
dials `/ws/phone` and stays connected; `bia-mcp-web/src/phone.rs` describes the link and its
frames. `web_phone_pair` (or Connected phone in the web app) makes `files/phone/qr.png` with
bia's addresses, its CA's fingerprint and a code that works once for 10 minutes; the phone gets
a certificate of role `phone` that opens this link only. One phone at a time. The web MCP
serves the phone's API on `127.0.0.1:4793` and, once the app says it serves the line, writes
`files/phone/link.json` for `bia-mcp-phone`; `/power` is refused there, so restarting bia never
touches the phone. The agent starts `mcp/phone` by itself when link.json appears. The app keeps a numbered
event log per link (SMS, MMS, missed calls, USSD) that `bia-mcp-phone` reads with long polls, so
nothing is lost while either side is away; an SMS bia sends has an id the phone sends only once.
MMS files stay on the phone until bia fetches them into `files/inbox/phone/<number>/`. A Wi-Fi
change runs on the phone alone (the link breaks meanwhile) and is undone when bia can not be
reached over the new network within 60 s. Calls: `POST /call/audio` is one two-way stream over the link (`stream: true`). On the phone a
root helper (`native/callaudio.c`, for the sound cards Calls.kt lists) routes the sound card, mutes
the phone's microphones and earpiece, and keeps bia's voice buffered; in `bia-mcp-phone`
`remote.rs` takes the place of the local sound card, and everything else (cloud speech when there
is an OpenRouter key, else local; talking over bia; recordings; summary) is as in the other calls.
Without the stream for 12 s the phone hangs up. "active" means they picked up, not that it rings.
bia hears of a pairing, of an absence over 2 minutes (once) and of the return
after it. Unlinking (`web_phone_unlink`, the web app, the app) revokes the key.
Tests: `tests/integration/phone-e2e.py` (`bia-phone-sim` is the app's link without a phone).

**On a phone** (bia's Debian in a chroot on Android, started by the launcher
`usr/local/share/bia/android/bia-chroot.sh`, installed as Magisk's
`/data/adb/service.d/bia.sh`; it writes `/run/bia-host` = `android`) there is no ESP,
GRUB, systemd or rescue image, and the source is always the internet release.
`bia-update start` stages and folds as above (Android's `/dev/block/loop*` get
`/dev/loopN` names for losetup), writes `/bia-update/android-apply` and restarts the
phone through the bia app (`POST /power`). At boot the launcher, before any bia process
runs, chroots into the downloaded root (`/bia-update/net/root`: it has bash and rsync,
Android has neither) with the old root bind-mounted at `/mnt/dst` and runs the old
root's `android-apply`: the rescue image's rsync rules (plus `/etc/resolv.conf`, and
`security.selinux` labels are never touched), then a checksum verify. It sets
`pending` and runs `bia-update boot` with `BIA_BEFORE_SESSION=1`, so carry's unfold
does not restart anything; elsewhere on a phone carry's reboot restarts the phone
through the bia app. A newer launcher in the root replaces the installed one for the
next boot.

What an unfold brings back outside `/home/bia` (all in `archive.rs`):

- The `/etc` selections: network, identity, Chrome policy, SSH host keys, the owner's
  units in `/etc/systemd/system` and the links that enable or mask them (links to
  package units are the packages' business).
- The manually installed packages, by name or from a kept .deb.
- **The owner's own system files** (`custom_members`, manifest `custom`): every file or
  symlink under `/etc`, `/usr/local`, `/usr/share/keyrings`, `/opt` and `/srv` that is neither in the image's
  own list nor owned by a package, plus a package's config file the owner changed. The
  list is `/etc/bia-image-files`, written by `builders/rootfs.sh` (path, and sha256 for
  `/etc` files). Machine-made files (`passwd`, `fstab`, `resolv.conf`, `alternatives`,
  `ssl/certs`, …; `custom_denied`) are never taken, another disk mounted below is not
  entered, one file is at most 256 MB and all together 2 GB. Those under `/etc/apt/` and
  `/usr/share/keyrings/` go back before `apt-get update`, so a third-party source and its key
  are there when its packages are installed again (a source without its key fails the whole
  `apt-get update`, and every reinstall with it); the rest go back after the packages, so the owner's
  version of a config wins over the fresh one. A path the new image has itself keeps the
  image's file. A system that has no list (older than 2.2.7) gives only its apt sources
  and keys.
- **Links into the home** (`links_at`, manifest `links`): every symlink under `/etc`,
  `/usr/local`, `/var/lib`, `/var/www`, `/opt`, `/srv` and `/root` whose target is
  `/home/bia/…`, made again before `apt-get` runs, with its target taken from the
  archive when the home is not restored yet. A folder the new image has at the link's
  place gives its files to the target first (the target's own win).

- **Users and groups** (manifest `accounts`: the old `passwd`, `group`, `shadow` as
  text; `accounts_plan`). The files are never copied, a newer image may bring accounts of
  its own. Before anything else unfold creates the groups and users this system lacks
  (`groupadd`, `useradd`, same ids while they are free, so a package that installs next
  finds its user with the id its data has), adds the old memberships (`bia` in `docker`)
  and sets the passwords of root and of people (uid 1000 and up) where one was set.

The home keeps its owners and modes (`settle_owners`): every path gets what the archive
has for it (a database's folder stays its service's, a 0700 folder stays 0700), and a
path the archive lacks (the image's own files) becomes bia's. Nothing changes them
afterwards: the agent's start (`sys.rs` `ensure_volume_dirs`) gives root's files in the
home to bia only on a home's first boot (no `files/state/version` yet, the image's own
files), and otherwise only makes the folders it creates bia's (`make_dir_bias`). A file
root owns stays root's, so bia reads it with `sudo`. Before 2.2.7 every start gave every
file in the home to bia, and until 2.2.14 every start gave root's files to bia, which
undid the owners an update had just restored.
The ids mean the same on the new system because the accounts were merged first. Only an
archive without accounts (older than 2.2.7), or one from a machine where bia had another
uid, gives the whole home to bia as before (`chown_home`), except what system paths link
to. So a database's folder moved into the home and linked from `/var/lib/…`, or
bind-mounted into a container, works as before. All of `/var` can never be linked: it
holds the package database and other state that must match the image.

- **Docker** (`docker.rs`, archive folder `docker/`). Docker keeps everything under
  `/var/lib/docker`, which is never carried, so the fold of a live system exports it:
  `docker.json` (`docker inspect` of every container, the user-defined networks and the
  volumes they use, which containers ran), `images.tar` (`docker save` of each container's
  image, by tag when the tag still points at it) and `volumes/<name>.tar` (each local
  volume's data with numeric owners and xattrs, read while the running containers are
  paused, so a database is crash-consistent; a volume bound to a host folder carries only
  its definition). The fold refuses when the export fails (`force` goes on without it), and
  its space check counts the export twice (written, then compressed). Unfold, after the
  packages and the home, starts Docker, loads the images, makes the networks and volumes
  (data put back), creates each container from its own inspect through the Engine API
  (Config, HostConfig, the chosen aliases and addresses; labels kept, so compose still owns
  its containers and does not recreate them; a hostname docker made from the old id and
  what a shared network refuses are dropped; `container:<old id>` becomes the name) in an
  order that has what each needs first, and starts those that ran. Names already there are
  left alone. The boot notice says what came back; when Docker cannot be brought back the
  export is kept in `files/carry/docker-<time>/` for `bia-mcp-carry --docker-import <dir>`.
  Test: `tests/integration/carry-docker-test.sh` (real dockerd, compose project included).

Not kept, and named in the boot notice (manifest `left_out`): files of the image that
were changed (the new image's version is in place), own files over the size limits, and
links whose target is not in the archive. Apart from Docker's export, data under `/var` is never carried by itself:
it is kept in the home and linked from its system path, or bind-mounted from there.

On failure the marker stays (every boot retries), the log goes to
`<dst>/bia-update/rescue.log`, and a shell opens. `carry_rescue` / `/rescue`
does the same from the flash with the internal disk as destination.
Every step is also appended to `/bia-update/update.log` (the consoles and the
tool keep their output): `bia-update` start/rescue/fsck begin it afresh, the
rescue image appends its run, the unfold boot appends its lines, and the final
cleanup keeps it, so the agent tails one file instead of probing. The run
before stays as `update.log.1`. The rescue copy keeps the destination's
`/var/log/journal`, so the boots before an update (and its shutdown) stay
readable.

Hangs (Jessica on ESXi, 2026-12-01: a boot froze with `bia.service` stuck in its
`setfont` step and PID 1 unresponsive): the console font is its own unit
(`bia-console-font.service`, skipped on vmwgfx) that nothing waits for;
`/etc/sysctl.d/90-bia-hang.conf` makes a kernel task stuck 240 s (or a soft
lockup) print its stack and reboot 30 s later; journald syncs every 15 s.
`tests/e2e/update-e2e.sh` (`make update-e2e`) tests disk, flash and rescue cases
in QEMU (passing on arm64).

Legacy BIOS has no BootNext, and a stick plugged in for the update usually
boots first. So on a BIOS boot `bia-update` writes the same marker on the other
bia ESP as well (with that ESP's own rescue image, which matches its kernel):
the rescue runs whichever drive the firmware starts, and removes both markers.
When it ran from a drive that is not the destination (an update of the disk
started from the stick, or `/rescue`), it powers off and says to remove the
stick, since a reboot would start the stick again. BIOS GRUB (MBR + core.img)
is not changed by updates; its modules on the ESP stay with it.
`tests/e2e/bios-update-e2e.py` (`make bios-update-e2e`, x86_64 SeaBIOS) runs all
three cases, with the stick hot-plugged ahead of the disk for `disk`.

## Installing to an internal disk

`carry_to_disk` runs `bia-migrate to-disk`, which copies the running system
onto an internal drive: on an empty disk it writes a new GPT with an ESP and an
ext4 `BIADISK`; next to Windows it installs onto a chosen or newly created
volume and shares the existing ESP (`EFI/bia` + an `efibootmgr` entry).
Under UEFI it then reboots into the disk with a one-time `BootNext`. A legacy
BIOS keeps its own boot order (the stick first), so on a BIOS boot it embeds
GRUB i386-pc in the disk's BIOS boot partition and powers off for the user to
remove the stick. The embed does what `grub-bios-setup` does: boot.img in the MBR
points at core.img, and core.img's first-sector blocklist points at its own
remaining sectors (grub-mkimage's default only fits core.img at LBA 1).
`bia-deploy` does this natively (`bia_disk::embed_bios_grub`); `mkimage.sh` and
`bia-migrate` use `grub-bios-embed.py`. `tests/e2e/bios-e2e.sh` (`make bios-e2e`)
tests the whole path in QEMU (SeaBIOS, x86_64) with a stick written by
`bia-deploy`.
`bia-migrate to-flash` goes the other way. Later updates between the two use
the rescue image above.

## Releases and the OS download

The OS ships as one minimal disk image per architecture, `bia-<arch>.img.xz`
(`tools/mkimg.sh` → `bia-deploy image`): GPT, ESP (shim, GRUB, kernel,
initramfs, rescue image), the BIOS boot partition with GRUB core.img and
boot.img in the MBR (x86_64), and BIAROOT holding `root.img`, only as large as
the system needs. No model keys and no model. One x86_64 image boots on both UEFI
and legacy BIOS; arm64 is UEFI only.

Any image writer (Etcher, Rufus, Raspberry Pi Imager, `dd`) can put it on a
stick as it is. Then the GPT only covers the image: on first boot `bia-grow`
moves the backup GPT to the end of the disk (`sfdisk --relocate`), grows
BIAROOT over the rest (`sfdisk -N`, `partx -u`) and ext4 with it. It only does
that to a partition named BIAROOT, never to an installed BIADISK. Keys go into
`EFI/bia/models.json` on the ESP by hand; without keys or a model the agent does
not start.

`bia-deploy write` reads the same image (`--os-image`, or downloaded) front to
back, xz-decoded on the fly: it writes a GPT for the whole stick (same
partition starts as the image's), keeps the image's MBR boot code, copies the
BIOS boot partition and BIAROOT, streams a Hugging Face model onto the end of
BIAROOT, checks the image's SHA-256, and writes the ESP last with `models.json`,
`models.txt` and `self.json` added. A damaged download therefore leaves the stick unbootable,
never half-written.

`tools/release.sh` publishes `v<workspace version>` on GitHub (`zond80/bia`).
It looks at what that release already has and builds only the missing
packages: per architecture the image (`tools/os-bundle.py`: `xz -6 -T0`, which
also decodes multi-threaded), the land ISOs, the Mac flasher (universal,
Developer ID signed and notarized by `installers/macos/release.sh
--universal`), and the Linux and Windows flashers (built in `bia-build:x86_64`,
Windows with MinGW). Every built file, the raw image included, is scanned for
model keys, the Apple app password, `HF_TOKEN` and the home path first.
`bia-os.json` lists each image with its download and raw size and SHA-256; the
release must be a pushed, clean commit. Asset names carry no version, so
`releases/latest/download/<name>` always works (website download buttons).
Each shipped MCP is a package too (`mcps`): `mcp-<name>.tar.gz` is its whole folder as
`/home/bia/MCPs` holds it (both architectures' binaries, chrome's Node and
chrome-devtools-mcp), and `bia-os.json` lists it under `"mcps"` with version, size and
sha256. On a running bia, `mcp_update` (agent, `mcp_update.rs`) lists the latest release's
MCPs against the installed ones and updates one or all newer: it downloads and checks the
archive, unpacks it over a copy of the installed folder (files the image added, such as
chrome's native host, stay), swaps it in with the old folder kept as `.<name>.prev`, and
restarts the MCP as `discover(restart=true)` does; if that fails the old folder comes back.
The chrome payload is git-ignored and fetched by `tools/fetch-chrome-devtools.sh` before
every `make build`/`make rootfs`; `rootfs.sh` refuses an image without it.
The phone apps are packages too: `app-android` (`bia-deploy-android.apk` and `.aab`,
signed with the Play upload key) and `app-ios` (`bia-deploy-ios-unsigned.ipa`).

The release runs on GitHub Actions (`.github/workflows/release.yml`, on a pushed tag
`v<version>` or by hand; `tools/release-ci.sh` commits everything as `<version>`, tags
and pushes, after checking the release notes, the tag and that no key files go in). Each runner builds its own packages with `release.sh
--build-only --within <its packages>` and leaves `.built-*` records; one `publish` job
runs `release.sh --publish`, which uploads them and merges `bia-os.json` once. Jobs:
`mcps` (agent and MCPs on an x86_64 and an arm64 runner), `linux` (images, land ISOs,
Linux and Windows flashers, `takeover.sh`; both start from both `mcps` sets with
`BIA_PREBUILT=1`, so every image carries the MCPs of both architectures, which an
update copies; `release.sh` refuses an image missing one), `macos` (the Mac flasher,
signed and notarized from secrets in a keychain of its own), `android` and `ios`.
Secrets: the Apple ID and app password, the Developer ID `.p12`, the Telegram app
credentials, the Play keystore and its `keystore.properties`.

`bia-deploy` (`src/release.rs`) reads `bia-os.json` from the latest release
(or `--os <tag>`), downloads the `.img.xz` with resume and checks it, and keeps
it in its cache (`~/Library/Caches/bia-deploy`, `%LOCALAPPDATA%\bia-deploy\cache`,
`~/.cache/bia-deploy`) so the next stick needs no download. Local builds give
`--os-image dist/<arch>/bia-<arch>.img` (the GUI's advanced field reads
`dist/<arch>/local-files.json`, written by `make build`).

`tests/e2e/img-e2e.sh` (`make img-e2e`) tests both paths in QEMU: `MODE=flash`
serves a local release over HTTP and has `bia-deploy` write it with keys and a
real Hugging Face model; `MODE=dd` decodes the `.img.xz` onto a bigger disk
and adds the keys by hand. `FIRMWARE=bios` boots x86_64 under SeaBIOS.

## Taking over a running Linux

`tools/takeover.sh` (a release asset) downloads `bia-deploy-linux-<arch>.tar.gz`,
checks it against `bia-os.json` `tools` and runs `bia-deploy takeover`
(`installers/bia-deploy/src/takeover/`). Its inputs are partial JSON configs
(`--config` file or https URL, repeatable, `--config-sha256` pins; objects merge,
lists replace, later wins), then flags, then detection, then questions on
`/dev/tty` (none with `--yes`). Fields: `fmm` (`key` alone is enough), `lang`,
`setup` (free text the model gets once at first boot), `pki` (`names`, `ips`,
`root`: `generate` or `{csr}`, `root_from`, `agent_name`), `network` (`auto` or
`{interfaces: […]}`), `disk`, `wipe`, `os`, `reboot`, `gate_port`.
`--dump-config` prints the resolved config with secrets masked.

From another computer, `bia-deploy server <host>` (and the GUI's "On my server",
`installers/bia-deploy/src/remote/`) drives the same takeover over SSH (russh, pure
Rust): password, key file, pasted OpenSSH/PEM/PuTTY key, or a new ed25519 key made for
the hosting provider (`remote/keys.rs`, kept in the app folder). The server's host key
is pinned on first contact (`known_hosts.json` in the app folder; a changed one stops
the login). A non-root login becomes root with `sudo -k -S` and the login password on
stdin (`-k`: a cached sudo would hand the password to the command). The config goes to
a 0600 file under `/root` through stdin, never the command line, and `takeover.sh` runs
in `--events` mode: JSON lines on stdout (`plan`, `gate` with port, token and CA, `ready`)
while the text stays on stderr. The first run adds `--dump-config` and gives the plan;
after the one confirmation the second run has `disk`/`wipe`/`reboot` set. When the gate
opens, a second SSH channel fetches `root.p12` from `127.0.0.1:<port>` on the server
itself (no open port needed), saves it with the CA in the app folder
(`servers/<host>/`), and `remote/trust.rs` imports the certificate and trusts the CA
(macOS login keychain, Windows user store, Chrome's NSS database on Linux). Then it
waits until `https://<host>/` answers with that CA (land mode: TCP 4791). The setup
text is always empty here; land mode sends a land secret made (or pasted) on this
computer. `DEPLOY=1 tests/e2e/takeover-e2e.sh` tests it: password login as `ubuntu`,
sudo with that password, first contact refused until `--host-key`.

Both `takeover.sh` and `bia-deploy takeover` refuse to run on bia itself
(`/etc/bia-release` or `/etc/bia-shipped` exists), with no override: a misquoted
`ssh root@host curl … | bash` runs the pipe on the bia that typed it, and updating a
bia is `carry_update`'s job.

Everything is checked before anything changes: architecture, firmware (UEFI,
Secure Boot, BIOS with GRUB 2 reading `custom.cfg`), the disk holding `/` (no
RAID, crypt or multi-disk LVM unless `--disk`), RAM (`2 × (image + boot files) +
768 MiB + 512 MiB`, because the image goes through the initrd; with less, the rescue
streams it instead and needs only `2 × boot files + 768 MiB + 512 MiB`), a staging
directory on a filesystem GRUB reads (`/boot/bia-takeover` or `/bia-takeover`, as
GRUB sees it on btrfs subvolumes). The network is read from `ip -j` (DHCP,
static, on-link gateways, IPv6 static or SLAAC) and stored per MAC (without colons:
the ESP is FAT) as ifupdown stanzas with `@IF@`. After the operator types the disk name, the model answers once,
the image is downloaded and checked, and `bia_pki::seed` makes the CA, the server
certificate (fixed names and addresses in `server_extra.json`, kept across
reissues), root's certificate (an active root closes `/v1/pki/bootstrap/root`) and
the agent key. A one-time HTTPS page served with the new server certificate
hands out root's certificate as `bia-root.p12`, or as a `.biaconfig` (the same
certificate with the server's addresses, sealed by `bia_pki::biaconfig` under a
password posted to the page); the takeover goes on once either file was sent whole.

The boot entry is one-shot: UEFI copies bia's shim and GRUB into
`EFI/bia-takeover/` on the old ESP, adds an entry and sets `BootNext` (works under
Secure Boot; a Debian `EFI/debian/grub.cfg` there gets a hook in front); BIOS adds
a `custom.cfg` entry and runs `grub-reboot`. The entry boots only when every initrd
loaded; otherwise it reboots into the old system (the one-shot entry is used up), and
the kernel gets `panic=30`, so a failure never leaves the server hanging. GRUB loads bia's kernel, initramfs,
rescue overlay, `seed.cpio` (`/bia-takeover/info` + the ESP seeds) and the image
with `newc:bia-takeover/bia.img.xz:…`. The rescue (`bia.takeover=1`, `rescue/takeover`)
checks the image in RAM, finds the disk by partition-table id and size, writes it,
or, streaming (`IMG_URL` in `info`; config `stream`, `--stream`/`--no-stream`, by default
only when RAM is short), brings up the old system's network from `/bia-takeover/net`
(`net::rescue_lines`: the live addresses, DHCP leases included since the same MAC still
holds its lease, on-link routes, DNS, the card's driver), checks the first bytes of the
release's tagged image URL before writing anything, and pipes `curl | tee (sha256) | xz
-dc | dd` onto the disk, starting again when the download or the read-back fails;
reads it back against `raw_sha256`, copies the seeds onto the new ESP, adds a UEFI
entry for bia first in BootOrder and reboots. Until the write starts a failure
leaves the old system bootable.

On first boot `bia-seed` moves `EFI/bia/seed/{pki,setup.md,net}` into
`files/state/pki`, `files/state/setup.md` and `/etc/bia/net`, then deletes it from
the ESP. `bia-net` writes `/etc/network/interfaces` on every boot from those
stanzas, matching MACs (names differ: `net.ifnames=0`), with DHCP on any other
wired interface; `bia-net-fallback` runs DHCP everywhere when there is no default
route after 120 s. `bia-cidata` also reads a cloud's NoCloud disc (label `cidata`,
cloud-init `network-config` v1 or v2; Proxmox hosts such as CubePath give one, with no
DHCP) into the same stanza form; those apply to MACs the takeover did not carry. A bia
restored from a snapshot onto a new VM (new MAC, new address) comes up on the address
the disc names; a carried MAC keeps its carried configuration. The agent hands `setup.md` to the model in the boot notice once
(then `setup.done.md`). Without a display device `bia-session` starts Xorg with
the dummy driver (`xorg-dummy.conf`), so x11vnc and the web display work.

`--land` (config `land: true` or `{secret}`) takes a server over into land mode
instead: no keys, PKI or setup are made; the seed carries a land secret that
`bia-seed` writes to `/etc/bia/land.secret` with `/etc/bia-land-mode` = `wait`. The
secret is made before the installation (`bia-deploy land-secret`, `carry_new_land_secret`:
28 symbols, 140 bits; supplied ones need 26 letters and digits), so a bia that sets a
server up over ssh (`takeover.sh … --land --land-secret <S> --yes --wipe <disk>
--reboot`) knows it for the flight. It survives updates while the server waits (the
rescue never touches `/etc/bia`, which also keeps the carried-over network) and is
deleted when an agent has landed. `bia-land` keeps the carried-over network and runs
`bia-mcp-carry --land`, which with a secret speaks only `BIA2`: X25519, then both
sides prove the secret with HMAC-SHA256 over the handshake (no code to type at the
server), and the archive moves in ChaCha20-Poly1305 frames keyed from the handshake
and the secret. Wrong proofs are logged and the server keeps waiting (with a growing
delay); a `BIA1` flight is refused. The flyer calls `carry_fly(host=<address or
name>, secret=…)`; TCP 4791 must be reachable (`timeout_secs` lets the flyer wait
for a server that is still installing). A successful landing removes the secret and
the land mode, as on a LAN.

Backconnect (`carry_fly_wait`, `back.rs`): when the flyer cannot reach the landing machine
(a bia on a server moving to a computer at home), the TCP direction turns round. The flyer
makes a land secret, keeps the wait in `files/state/land-back.json` (resumed when the carry
MCP starts again, so it outlives reboots and updates; 72 h by default) and listens on TCP 4791;
it returns a land line `address[:port] secret` and the steps for root. The landing machine
gets the line from the land ISO (it asks: 1 direct, 2 backconnect, then the line) or from
`takeover.sh --land --land-from <address> --land-secret <S>` (seed `land/from`), keeps it in
`/etc/bia/land.from` beside `land.secret`, and `bia-mcp-carry --land` then dials the flyer
(retrying, up to a minute apart) instead of listening. The flight is `BIA2` as above; the
flyer folds only after the proof and sends empty frames meanwhile to keep the connection
alive. Results reach the flyer's model as system notices on channel `carry`. The landing
deletes its secret and line and the flyer's wait that came along in the fold.
`BACK=1 tests/e2e/land-e2e.sh` runs it between two VMs; `NEW=1` installs a new bia from the ISO.

## Land mode and the ISO

`make iso` builds a UEFI ISO with no model. Booted, `bia-land` first asks what the
computer becomes: 1 a direct land (default, below), 2 a backconnect land (it asks for the
land line of a bia that waits with `carry_fly_wait`, see above) or 3 a new bia: the cloud
model key (provider detected and the key checked with the provider by
`bia-mcp-system --configure-model --check`, which writes `files/state/models.json`; a key no
provider issues takes the API's address and the model ID; key and
Wi-Fi password are read without echo), language, name and gender (`EFI/bia/self.json`), and
no land mode, so `bia.service` starts at the first boot and shows the root setup code. Then
the network: a Wi-Fi interface (`/sys/class/net/*/wireless`; firmware from Debian
non-free-firmware is in the rootfs) gets a scan, a network and a password, kept as
`/etc/wpa_supplicant/wpa_supplicant-<if>.conf` (name in hex, PSK hashed) and a `wpa-conf`
line in its ifupdown stanza; the new-bia mode joins it on the installer already. It
installs onto a disk and reboots; a land disk then waits in land mode
(`/etc/bia-land-mode` disables `bia.service`). Another bia machine
uses `carry_fly` to find it on the LAN, both sides confirm a short code from an
X25519 handshake, and the agent's folded archive is sent over and unfolded.
The installed disk does not announce itself until deb.debian.org is reachable:
the agent that lands installs its packages and reaches its model over the
internet. The flyer folds into `/var/tmp` before it looks for the landing
machine (`/run` is RAM and usually smaller than `/home/bia`); the landing side
receives into `/var/tmp` and installs only manual packages it lacks.
`tests/e2e/land-e2e.sh` (`make land-e2e`) boots the ISO in QEMU, installs onto a
blank disk, flies a second VM onto it and checks the result (passing on arm64).

## Build pipeline

Everything Linux-side runs in the `bia-build:<arch>` Docker image
(Debian bookworm, Rust 1.94, mold, debootstrap). `/work` is the repo,
`/cache` the persistent cache.

```
make build  →  builders/build.sh <arch> all
   rust    cargo build --release (agent + MCPs), release-telegram,
           release-whatsapp profiles; stripped into dist/<arch>/
   mcps    copy binaries into source/flash/MCPs/*/bin/<rarch>/
   rootfs  builders/rootfs.sh:
           debootstrap trixie minbase → overlay → apt (kernel, systemd, shim,
           GRUB, X, kitty, ffmpeg, Vulkan…) → systemctl enable/mask →
           llama-prebuilt.sh → speech-prebuilt.sh → chrome policy/native host →
           /etc/bia-shipped + /etc/bia-release → initramfs → rescue.cpio.gz →
           esp-grub.sh (shim/GRUB into source/flash/EFI) →
           ext4 root.img with source/flash packed into /home/bia + swapfile
make image  →  tools/mkimage.sh  (host): bia-mkimage GPT → ESP files → dd root.img → grow ext4
make flash  →  tools/flash.sh → installers/bia-deploy (CLI); MODEL=repo[:file] adds a GGUF
make iso    →  tools/mkiso.sh
```

Outputs: `dist/<arch>/{root.img, vmlinuz-lts, initramfs-lts, rescue.cpio.gz,
bia-agent, bia-mcp-*}`, `dist/bia.img`, `installers/dist/<os>-<arch>/`.

### Host installers (`installers/`)

- `bia-disk`: the GPT layout (ESP, BIOS boot, one ext4 root filling the rest).
- `bia-mkimage`: writes that layout into a file/device for `make image`.
- `bia-deploy`: puts bia on a USB stick or on a server (CLI + egui GUI). The GUI is
  a wizard: the brain first (ChatGPT or a key, checked by waking bia), then "On a USB
  stick" or "On my server" (`gui_server.rs`, over `remote/`, see "Taking over a running
  Linux"). For sticks it probes the stick's
  size and writes the GPT over all of it, `root.img`, the ESP (via `fatfs`) and
  BIOS boot; can seed `EFI/bia/models.json` and `EFI/bia/self.json` (`--lang`, `--bia-name`, `--gender`,
  `bia-deploy langs`) and put a Hugging Face GGUF on the
  stick (`bia-deploy search` / `files` / `write --model repo[:file]`). The brain
  provider is detected from the pasted key (prefixes `sk-or-`, `sk-ant-`, `AIza` (Gemini), `xai-`,
  OpenAI `sk-proj-`/`T3BlbkFJ`; `sk-`+32 hex is DeepSeek or Qwen, settled by
  asking each API), then the provider's `/models` list is offered with search
  (GUI, or `bia-deploy models <words>`). For people without a key, the GUI's
  "How do I get an API key?" panel and `bia-deploy keys` give three plain steps and
  key/credit links per provider (`fmm::KEY_GUIDES`). Pressing write first wakes bia on that
  model: one real streamed request, the way the agent makes it, in which the
  model must call a `say` tool with a hello and a "ready" line (`check.rs`).
  The hello is shown before anything is written, the ready line when the stick
  is done; if the model doesn't answer with the tool call, nothing is written
  (`bia-deploy test` alone; `--no-test` / `NO_TEST=1` to flash offline).
  `system_model_use` detects the provider the same way (`bia_models::detect`).
- ChatGPT plan ("Continue with ChatGPT", `installers/bia-deploy/src/chatgpt.rs`):
  OpenAI's Sign in with ChatGPT for open-source apps. The flasher does the
  browser sign-in (PKCE, loopback `127.0.0.1:1455`, dynamic client registration
  with a per-computer `ext_agent_host_id`, scope `chatgpt.tokens.use.direct`) and
  writes the token set into the stick's `models.json` (`provider: chatgpt`,
  `chatgpt: {client_id, host_id, access_token, refresh_token, expires_at, …}`).
  One sign-in serves one stick: after writing, the flasher drops its copy. On
  the stick the agent owns the session: `remote::chatgpt_token` renews the
  one-hour access token five minutes before expiry (and once on HTTP 401),
  `chatgpt_keepalive` rotates the 30-day refresh token daily, refreshes are
  serialized, and `FmmConfig::save` never writes an older token set over a
  newer one. Requests use `POST /v1/responses` (store=false, stream=true,
  `instructions` instead of a system item, no sampling fields, function tools in
  a `bia` namespace with a fallback to top-level tools). Terminal refresh errors
  (`invalid_grant`, `refresh_token_reused`, …) end the sign-in; network errors
  keep the tokens. The stick takes its own host ID when it seeds `models.json`.
  On a running bia, `system_model_chatgpt` (`bia-mcp-system` `chatgpt.rs`) does
  the same sign-in as a human task, all on bia: the MCP serves a page with a
  "Login with ChatGPT" button on its `127.0.0.1:1455` listener and sends the
  agent a `system|model` message to open it in Chrome with mcp/chrome
  (`chrome_new_page`) and to tell the person to switch to Chrome. The web
  console task page `/#task/<id>` shows the same screen through `/gui`. Without
  Chrome the tool fails and sends the agent to `chrome_install`, which says how
  to get the official Chrome; signing in in the person's own browser is not
  offered.
  Chrome (and the task page) then lists the account's models (`GET /v1/models`) and the chosen one
  is written to `models.json` with the tokens; the agent tests it and switches, or
  restores the previous settings. The task page answers through `<id>.result`
  (with `model`); these tasks are root-only. bia keeps its own registration (host ID, client per
  account) in `files/state/chatgpt-client.json`.
  Claude subscriptions are not offered: Anthropic's terms forbid third-party apps
  from using Free/Pro/Max credentials.
  `installers/macos/release.sh` signs, notarizes and packages it as .app/DMG.
- Phone apps: bia deploy for Android (`installers/android`, `biadeploy.android`,
  Kotlin + Jetpack Compose) and iOS (`installers/ios`, `biadeploy.ios`, SwiftUI,
  project from XcodeGen). Server only (no sticks on a phone): the same wizard, brain
  then server, with the Rust core of the desktop app as a library
  (`installers/bia-deploy-mobile`, UniFFI 0.32: `Server.connect/plan/run`, `wake`,
  `chatgpt_sign_in`, keys, `saved_bias`). Android loads it through JNA from the APK
  (arm64-v8a and x86_64, profile `release-mobile`, stripped; bindings generated from a
  host build); iOS links it from `BiaDeployCore.xcframework` (device and Apple-silicon
  simulator). Pages that talk to the core's loopback listener (the ChatGPT sign-in,
  bia's key as a configuration profile on iOS) open in a Custom Tab or an in-app
  Safari view, so the app keeps running; the core retries OpenAI requests for 90 s,
  since Android keeps a background app off the network while that page is in front.
  Each deployed bia's key and CA stay in the app's folder (`servers/<host>/`); the
  "your bias" page lists them to install again or send through the share sheet
  (`bia-<host>.p12`, `bia-<host>-ca.crt`; Android shares copies through a
  FileProvider limited to the cache's `share/`). Builds: `build-apk.sh`,
  `build-aab.sh` (Play upload key `~/biaDeployPlayKeys.jks` + `keystore.properties`,
  made by `generate-keystore.sh`; versionCode is the build time in minutes, so it rises
  with every build) and `build-ipa.sh` (automatic signing with team A59M2YXS84 for App
  Store Connect, or `IOS_UNSIGNED=1` for an unsigned IPA). Nothing is uploaded to the
  stores by the scripts.

## Security and private data

- **Repository.** Secrets are gitignored: `.env`, `.env.*` (except
  `.env.example`), `models.json`, any `files/state/`, `*.key`, `*.p12`, `*.pfx`,
  `*.pem` (except the public extension key above), `cache/`, `dist/`,
  `installers/dist/`, build logs, `website/.output`/`.nuxt`/`node_modules`.
- **Images.** `rootfs.sh` packs `source/flash` into `/home/bia` but excludes
  `files/state/*` and `files/inbox/*/*` (and macOS `.DS_Store`/`._*`), so a
  developer's local model key, conversation, passwords or messenger sessions in
  the working tree never land in `root.img`, `bia.img` or an ISO. model keys
  reach a stick only through `bia-deploy --fmm` (explicit, per-stick).
- **Host binaries.** The macOS flasher is built with `--remap-path-prefix`
  and without debuginfo, so it carries no builder paths.
- **Runtime.** All user state (`files/state`: conversation, `passwords.json`,
  PKI, models.json, Telegram/WhatsApp sessions, Chrome profile) lives on the target's
  ext4 root. The web app (web MCP) requires a sign-in with a certificate from the machine's CA;
  the GUI/VNC bridge listens on loopback only.
- **Telegram app credentials.** `api_id`/`api_hash` live in the gitignored
  `.env` (`BIA_TG_API_ID`, `BIA_TG_API_HASH`). `builders/build.sh` reads only
  those two from `.env` and `bia-mcp-telegram` compiles them in with `env!`,
  so they ship in the binary but never in the repository; a build without
  them stops with a clear message. Like every Telegram client's, they identify
  the application, not a user; forks register their own at my.telegram.org.
- **Signing.** Apple notarization credentials stay in `.env`; Secure Boot uses
  only distribution-signed shim/GRUB/kernel, so bia holds no boot signing keys.

## Repository layout

- `source/` — agent and MCP crates, OS overlay, `/home/bia` payload template, vendored crates
- `builders/` — Docker builder and in-container build scripts
- `installers/` — host image/stick writers and release packaging
- `tools/` — host scripts: QEMU runners, image/ISO, flash, hot-patch, e2e tests
- `scripts/` — one-word wrappers around make
- `website/` — Nuxt static site (Cloudflare Pages)
- `cache/`, `dist/` — downloads and build outputs (not tracked)

## Lineage

bia succeeds [MCC-H](https://github.com/MCC-H/mcc-h) and
[Yaaia](https://github.com/ZonD80/yaaia). Like MCC-H it can set up and run
another bia inside itself via QEMU; like Yaaia it talks to people over
messengers — with the same or better communication features (Telegram and
WhatsApp user accounts with voice calls, buses/channels, contact trust
levels, schedules). The secrets store keeps Yaaia's `passwords.json` format
(v2) and extends it (v3: HOTP, passkeys).

## Roadmap

- [x] Debian root, Secure Boot, BIOS + UEFI, x86_64 + arm64
- [x] prebuilt llama-server with GPU backends; FMM cloud models
- [x] web app as an MCP bus with its own CA (signed sign-in); HITL
- [x] Telegram and WhatsApp buses, voice calls with local STT/TTS
- [x] Chrome + passkeys, screen control, secrets
- [x] voice in web meetings through Chrome (Google Meet; other WebRTC pages by the same path)
- [x] memory, schedules, jobs
- [x] carry: backup, fly, OS update and rescue through the rescue image
- [ ] update e2e on x86_64
- [ ] llama.cpp state snapshots (prompt cache, parked sessions)
- [ ] remote MCP over HTTP
