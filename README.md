# Righty

**Get the right agent for the job.**

**English** · [简体中文](README.zh-CN.md) · [Righty Mobile](#righty-mobile) · [Downloads](https://github.com/HeyXinbo/Righty/releases/latest)

Pick a bot with `@` in the Codex desktop app to delegate a task to a local CLI. The answer comes back to the same conversation. Pick a squad when you want Codex to coordinate several bots.

| Mention | Local CLI | Default role and model |
| --- | --- | --- |
| `@Creator` | Antigravity (`agy`) | Create, adapt and edit content with Gemini 4 Neon Medium |
| `@Tasker` | Grok (`grok`) | Handle lightweight tasks and fact checks with Grok 4.7 and high reasoning effort |
| `@Researcher` | Antigravity (`agy`) | Research and check sources with Gemini 4 Hydrogen High |
| `@Architect` | Codex (`codex exec`) | Design technical solutions and system architecture with `gpt-6.3-astra` and max reasoning effort |
| `@Coder` | Codex (`codex exec`) | Implement or review code with `gpt-6.3-astra` and high reasoning effort |
| `@Reviewer` | Antigravity (`agy`) | Assess quality and risks independently with Gemini 4 Carbon Medium |

## Righty Mobile

Follow a Codex reply from your phone, send a correction while it runs or review a command before it executes on your Mac. Use a mobile browser or the [Android app](src/mobile/android/README.md). Your Mac runs Codex and the local CLIs.

| Projects by recent activity | Steer a running reply | Add an attachment |
| :---: | :---: | :---: |
| ![Search chats grouped by project](src/mobile/docs/projects-en.png) | ![Withdraw, edit or steer a queued message](src/mobile/docs/chat-en.png) | ![Take a photo, open the photo library or browse files in dark mode](src/mobile/docs/attachments-en.png) |

*Screenshots use sample projects and messages.*

### Connect your phone

1. [Install Righty on your Mac](#macos-installer). On an Apple Silicon Mac running macOS 13 or later, the installer starts Righty Mobile for you. Keep the Mac awake and connected. Click **R → 配对手机** (Pair Phone) in the Mac menu bar to show a single-use QR code valid for five minutes.
2. **On the same Wi-Fi**, scan the code with the phone’s camera, open the link in a browser and tap **Pair and continue**. If prompted about a local certificate, verify its SHA-256 fingerprint against the Mac first.
3. **For access away from home**, configure a [dedicated HTTPS hostname with Cloudflare Tunnel](src/mobile/README.md#使用-cloudflare-tunnel-在外访问) on the Mac. Use the public QR code in a browser or install the signed `Righty-<version>-android.apk` from [GitHub Releases](https://github.com/HeyXinbo/Righty/releases/latest) on Android 8 or later. Tap **Scan to connect to Mac** in the app and confirm the hostname. The app and browser pair separately.

The APK defaults to `righty.redig.ai`. For your own Mac, scan its public code or tap the hostname to change it. The app requires a trusted HTTPS domain on port 443. For local IP addresses, use the browser. The tunnel connects to the Righty bridge. Keep the raw Codex App Server private. Use **R** on the Mac to pause access or revoke a device.

### Work in a chat

- **Find or start a chat.** Search projects, titles and previews. Projects and chats are ordered by recent activity. Tap **+** beside a project and send the first message to create a chat. Other chats can keep running independently.
- **Mention bots and choose a model.** Type `@` and pick a bot to insert its name at the cursor. Repeat anywhere in the same message, for example “Ask @Coder to implement the change and @Reviewer to check it.” Tap the model name to choose the model, reasoning effort and speed. You can choose settings before continuing an older chat. Sending resumes it if it is idle.
- **Guide work in progress.** Watch replies and tool activity, review approvals or stop a reply. New messages queue automatically during a reply. Withdraw or edit a queued message, or tap **Steer** to add it to the current turn.
- **Preview a web app on your Mac.** Tap a localhost link or choose **Righty → Web preview** in a project chat. With [dedicated preview hosts](src/mobile/README.md#配置网页预览), the phone renders the app directly, including touch, text input and WebSocket live reload. Open the page in the system browser or switch to the isolated Mac browser for compatibility.
- **Share files and read results.** Tap **+** in the composer to take a photo, choose images or attach files. Preview photos before sending. Open a chat image or image attachment and tap **Download image** to save the original. Tap an attachment or a linked project file to read it in the conversation. Open the Righty menu and choose **Chat files** to browse files in loaded messages. Read Markdown and static HTML, jump to code lines, zoom PDFs, switch worksheets and preview text from Word or PowerPoint.
- **Change language and appearance.** Tap the Righty icon in the chat list to switch between English and Simplified Chinese, or choose Light, Dark or System.

Live steering and approvals require both clients to use the same Codex App Server. If Desktop still owns the chat exclusively, Righty queues your message with the existing model settings. It may stay queued until Desktop resumes the chat. Desktop browser tools can also be unavailable from a shared session.

**Updates.** Android reads the mobile entry in [version.json](version.json) automatically. For a manual check, tap the Righty icon in the chat list and choose **Check for updates**. Tap **Update now** to download and verify the APK, then confirm installation in Android. The browser uses the interface served by your Mac. Keep the Mac bridge up to date for new chat features. See the [mobile guide](src/mobile/README.md) for pairing, access controls and troubleshooting.

## Install and try a bot

Righty ships as one Rust executable for Apple Silicon Macs. Install and sign in to a Codex CLI with `codex plugin` support. Install and sign in to `agy` or `grok` only for bots using those providers. The binary needs no Python, uv or Rust toolchain.

### macOS installer

1. Download the stable disk image from [GitHub Releases](https://github.com/HeyXinbo/Righty/releases/latest). Choose `Righty-<version>-macos-aarch64.dmg` for Apple Silicon.
2. Open the DMG, double-click **Install Righty.pkg** and follow the steps to install for your account.
3. Restart Codex to refresh the desktop plugins. To use your phone, follow the [pairing guide](#connect-your-phone).

The DMG includes the complete installer. The current package lacks Apple Developer ID signing and notarization. If macOS blocks the package, use the terminal installer below.

### One-command install on Apple Silicon Macs

Once a stable release is available, run this command in a terminal with curl and OpenSSL.

```sh
curl -fsSL https://github.com/HeyXinbo/Righty/releases/latest/download/install.sh | sh
```

Starting with 0.2.9, build from source on Linux. Mac release builds require Xcode Command Line Tools. The mobile integration tests use uv. To install from a source checkout with stable Rust, run `cargo build --release --locked && ./target/release/righty install`.

### Verify the installation

The PKG and terminal installers both verify the Righty manifest signature and the executable's SHA-256 digest, install to `~/.local/bin/righty` and register the plugins with Codex. Both use the same automatic updater. Reinstallation and migration preserve your configuration, instructions and task history.

Run `~/.local/bin/righty doctor` to check CLI and plugin availability. If your shell cannot find `righty`, run `export PATH="$HOME/.local/bin:$PATH"`. If you keep the Codex CLI in a custom directory, use the one-command installer from a shell where `codex` works.

If the Mac installer reports a script failure, check `~/Library/Logs/Righty/install.log` for the Codex executable, version and error. Finder can use a different CLI than your terminal. Righty 0.2.1 also handles older text-only plugin lists. If 0.2.0 failed with `unexpected argument '--json'`, run the updated installer again. You can keep your existing configuration.

Open a local project in the Codex desktop app. Type `@Coder`, select the plugin from the menu, and ask “Review the current diff. Could a retry publish the same item twice?” If the menu hasn't refreshed, restart the app. Use this command to check which plugins are installed.

```sh
codex plugin list --marketplace righty
```

See the [configuration example](#configuration-example) for a complete `bots.toml` and five instruction files.

### Enable automatic approval for Righty tools

If you trust all bots and squads in this configuration, opt in once with `righty install --auto-approve` during installation. For an existing installation, run the following commands.

```sh
righty sync --auto-approve
righty doctor
```

Open a new Codex session. After adding or renaming roles, run `righty sync` as usual. Righty uses each role ID to set the plugin's [MCP server approval default](https://developers.openai.com/plugins/build/plugins#configure-installed-server-policy) for current and future tools, including squad assignments. Existing server defaults and per-tool rules take precedence. Check each default and the number of tool overrides with `righty doctor`.

Righty remembers your choice for the current `CODEX_HOME` (default `~/.codex`) and the path to `bots.toml`. Opt in again when switching configuration files. Run `righty sync --reset-approvals` to stop automatic approval and remove defaults Righty set that still say `approve`. For a custom configuration, pass the same `--config /absolute/path/bots.toml` to each command.

If you see `MCP tool call requires approval, but approval policy is never`, check for `MCP default approve` and any per-tool rules requiring confirmation. This setting applies only to Righty MCP calls. Other plugins, global approvals, sandbox settings and publication reviews stay unchanged. A `requires_host_execution` response means the tool returned successfully. The host still controls whether the next command can run.

## Updates and removal

With the default configuration, plugin startup and tool calls trigger a background check when due, once every 24 hours by default. No daemon is required. Download or verification failures leave the current version in place. Updates wait for active work to finish, replace the binary atomically and sync plugins. Righty attempts to restore the previous release if self-testing or sync fails. Reconnect plugins or restart Codex to reload already open sessions.

Edit the optional `[righty]` table in `~/.config/righty/bots.toml`. Set `auto_update = false` to disable automatic updates. Intervals accept positive integers with `m`, `h` or `d`. Use `channel = "beta"` to follow prereleases.

```toml
[righty]
auto_update = true
update_interval = "24h"
channel = "stable"
```

```sh
righty version
righty list
righty doctor
righty update --check
righty update
righty rollback
righty uninstall
```

Rollback restores the previous binary and skips the reverted release in automatic checks. A manual update can reinstall it. Background checks log to `~/.local/share/righty/updates/update.log`. Homebrew manages upgrades for Homebrew installations. For a custom configuration pass the same `--config` path to update and rollback. Uninstall retains settings, instructions and history. See the [release guide](RELEASING.md).

## Configure a bot

Use `[bots.<id>].instructions` for general responsibilities, methods and output standards. The CLI receives these instructions on direct mentions and squad assignments. Put workflow steps, handoffs and acceptance criteria in `[squads.<id>].instructions`. Codex reads them as the leader and includes relevant requirements and materials in each assignment. For example, Reviewer checks evidence independently. WeChat-Article tells Codex to provide the draft and sources and request an explicit review decision before formatting.

The first sync creates `~/.config/righty/bots.toml` from the [bundled defaults](righty/defaults.toml). Each bot has a stable ID, a display name, a provider and instructions. Edit an existing bot table to customize its role. To add a bot, use a new ID and display name, then run sync.

```toml
[bots.reviewer]
name = "Reviewer"
provider = "agy"
model = "gemini-4-carbon-medium"
instructions = "Review the work against its goals. Verify evidence, rank findings by impact and state what remains uncertain. Leave the work unchanged unless asked to edit it."
timeout = 1800
idle_timeout = 600
```

Use `provider` to select `agy`, `grok` or `codex`. All three accept optional `model` and `effort` fields. Omit either field to leave that choice to the CLI. Righty passes model IDs unchanged, including Antigravity IDs such as `gemini-4-neon-high`. It maps `effort` to `--effort` for Antigravity, `--reasoning-effort` for Grok and `model_reasoning_effort` for Codex.

Architect and Coder both use `model = "gpt-6.3-astra"` by default. Architect uses `effort = "max"` and Coder uses `effort = "high"`. Model availability depends on your CLI version and account. If you have multiple installations, set `executable` to the absolute path of the CLI binary in that bot's table. Otherwise Righty looks up the provider on `PATH`.

Changes to the provider, model, effort, instructions or timeout take effect on the next call. After adding, renaming or removing a bot, run `righty sync` from any directory. To use a different configuration file, run `righty --config /absolute/path/bots.toml sync`. The generated marketplace lives in `~/.local/share/righty` by default.

By default, the host shell launches each worker with tool confirmations skipped and no CLI sandbox. Workers can modify files accessible to the host process. This applies to direct mentions and squad assignments. Omit `sandbox` to use this default. Explicit sandbox settings still apply to individual bots. Codex supports `read-only` and `workspace-write`. For Antigravity and Grok, `read-only` selects their sandboxed plan mode.

Antigravity receives one user message over standard input using its stream-json protocol. When a tool needs confirmation in a non-interactive run and the CLI returns no answer, Righty reports `permission_denied` and the action type. Include the relevant diff or source excerpts in the assignment when available.

## Use a squad

Select `@Studio` and ask “Have Researcher compare these two proposals, then have Creator write a recommendation.” The current Codex session leads every squad. It chooses a member, passes the assignment and relevant context, then uses the member's result to decide the next step or deliver the answer.

Studio and WeChat-Article are included on a fresh install. To create a second squad, copy this structure and choose a new ID, display name and roster. A bot can belong to several squads.

```toml
[squads.studio]
name = "Studio"
members = ["creator", "researcher", "coder", "tasker"]
instructions = "Choose members as needed. Give each one a concrete task, relevant materials and acceptance criteria. Verify each result before the next handoff or final delivery."
max_handoffs = 3
```

Run `righty sync` after adding, renaming or removing a squad. Changes to an existing squad's instructions and roster apply on the next run. Older configuration files can keep their `leader` field during migration. Codex ignores it and dispatches only bots listed in `members`.

Codex coordinates the squad. Each member reports only to Codex, which passes relevant outputs to the next member. Codex uses the squad instructions and actual results to choose each step. It handles actions explicitly assigned to the leader and delegates member work, including revisions. The plugin provides this policy through MCP server instructions and repeats it in the `system_prompt` field on start and resume. The host controls its own system messages.

After an execution error, Codex checks for partial effects before retrying the same member and task with the latest revision. It can add corrective context. Two consecutive errors for the same member and identical task in one run set `fallback_allowed` to true. Cancellation, interruption and delivery replays cannot grant this permission. A successful response requesting changes counts as completed work.

Codex may then cover that assignment alone and must record the output with `record_fallback_<squad>` before continuing. Righty checks eligibility, records the leader separately and clears the permission. It rejects finishing an empty run or an unresolved assignment. It cannot inspect work the host does outside the plugin.

### Parallel assignments

Try “@Studio, have Researcher compare two storage options while Tasker lists the current requirements. Have Coder propose an implementation after both report back.”

Codex groups independent work in one `assign_parallel_<squad>` call. Each item in `assignments` has a distinct `member`, a `task` and optional `context`. Use `assign_<squad>` for one member. Members share the working directory. Keep tasks that depend on earlier output or change the same files in separate steps. Righty does not isolate writes.

One batch uses one run ID and one starting revision. If any member is write-capable, Codex executes a single host command for the batch. Each member uses its own CLI, model and timeout. Righty saves each result as it arrives and returns the results in assignment order. Check `status_<squad>` with `details=true` after a disconnect. Replay a lost request with the original revision and identical assignments. Use the returned revision for new work.

The entire batch must fit the remaining budget (three successful assignments by default). Each success costs one handoff. Errors, interruptions and leader substitutions cost none. A partial failure blocks further steps. Retry only the outstanding members in `failed_assignments`, keeping their task text unchanged. Check substitution eligibility separately for each member.

## Configuration example

The first `righty sync` creates this layout when the default configuration is missing. The example defines six bots and one squad. For the full defaults, including Studio, see [defaults.toml](righty/defaults.toml) and [instructions/](righty/instructions).

```text
~/.config/righty/
├── bots.toml
└── instructions/
    ├── wechat-article.md
    ├── wechat-cover.md
    ├── wechat-redig.md
    ├── wechat-publish.md
    └── wechat-style.md
```

### `bots.toml`

Save this TOML together with the five Markdown files below for a standalone configuration. In an existing file, edit the matching tables to avoid duplicate IDs. Each `members` entry refers to a bot ID such as `coder`. The display name `Coder` is what you see in Codex.

```toml
[righty]
auto_update = true
update_interval = "24h"
channel = "stable"

[bots.researcher]
name = "Researcher"
provider = "agy"
model = "gemini-4-hydrogen-high"
instructions = "Find primary sources and report dates, evidence and gaps."

[bots.tasker]
name = "Tasker"
provider = "grok"
model = "grok-4.7"
effort = "high"
instructions = "Handle small tasks and return findings and unresolved questions."

[bots.creator]
name = "Creator"
provider = "agy"
model = "gemini-4-neon-medium"
instructions = "Write and revise for the intended reader. Preserve verified facts."

[bots.reviewer]
name = "Reviewer"
provider = "agy"
model = "gemini-4-carbon-medium"
instructions = "Check the work against its goals. Cite evidence for each finding."

[bots.architect]
name = "Architect"
provider = "codex"
model = "gpt-6.3-astra"
effort = "max"
instructions = "Design a solution within the project constraints. Explain trade-offs, rollout and acceptance criteria. Provide a design only unless asked to implement it."

[bots.coder]
name = "Coder"
provider = "codex"
model = "gpt-6.3-astra"
effort = "high"
instructions = "Implement the requested changes and report what you verified."

[squads.wechat-article]
name = "WeChat-Article"
members = ["researcher", "tasker", "creator", "reviewer", "coder"]
max_handoffs = 11
instructions = """
@include instructions/wechat-article.md
@include instructions/wechat-cover.md
@include instructions/wechat-redig.md
@include instructions/wechat-publish.md
@include instructions/wechat-style.md
"""

[drafts.wechat-article]
wechat = ["article.html", "cover.png"]

[squads.wechat-article.required_files]
redig = ["articles/*/index.html", "redig-entry.html"]

[publishing.wechat-article]
redig = "https://redig.ai/articles/"
```

### Files in `instructions/`

Each block below is a short example. Follow its filename to see the full bundled file. Both bots and squads can mix inline instructions with local `.md` or `.txt` files. Put each `@include` on its own line. Files load in order. Relative paths start in the directory containing `bots.toml`. Absolute paths and `~/` also work.

Codex reads the full squad brief. A heading such as `## @coder` also sends that section directly to Coder on assignments from this squad. The section ends at the next level-two heading or the end of the combined instructions.

#### [`instructions/wechat-article.md`](righty/instructions/wechat-article.md)

```markdown
## Editorial workflow
Run research and independent fact checks in parallel when both have the necessary material.
Creator drafts the article. Reviewer flags required changes or approves the draft.
After review, ask Coder for article.html first, then the Redig page and index entry.
Give Reviewer both HTML files and full-page screenshots at 1280, 390 and 320 px.
Send issues back to Coder and repeat the review on the latest rendering before human review.
Submit the draft, the WeChat cover, both previews, the entry and any assets for human review. Stop here.
```

#### [`instructions/wechat-cover.md`](righty/instructions/wechat-cover.md)

```markdown
## WeChat cover
For WeChat, the Codex leader uses built-in image generation to create one cover
depicting a specific scene that conveys the article’s central idea. Use no text,
letters, numbers, logos or watermarks, even on screens or in the background.
Check the full image and both landscape and square crops before use or reuse.
Regenerate if text appears, the scene is generic or the subject is cut off.
Save cover.png beside article.html and submit both for review. Review replacements
as a new version. Skip the cover for website-only requests.
```

#### [`instructions/wechat-redig.md`](righty/instructions/wechat-redig.md)

```markdown
## @coder
For Redig, read two other published articles in my-website/articles/.
Reuse their layout and shared styles. Preserve the meaning and visual hierarchy of the full article.
Build my-website/articles/<slug>/index.html using /brand.css and /articles/article.css.
Save one list item in redig-entry.html beside the draft. Leave the site index untouched.
Omit WeChat controls and inline styles. Do not commit or push.

## @reviewer
For Redig conversion reviews, compare the entire original article.html with the latest
Redig HTML and paired desktop and mobile screenshots. Allow site styling and navigation.
Check content, order, emphasis, media, links and readability. Report the affected passage
and width. Return pass, changes needed or insufficient evidence. Only a pass goes to human review.
```

#### [`instructions/wechat-publish.md`](righty/instructions/wechat-publish.md)

```markdown
## Publication by the Codex leader
For WeChat, call check_draft_wechat_article first. Use Computer Use to verify the account,
set the requested author and paste the rendered rich text copied from article.html.
Upload cover.png and check the crops. Save the draft and stop. Never click Publish,
Send or Schedule, even to inspect the next screen. Stop if a control is unclear.
For an approved Redig release, reserve only redig. Merge the entry into articles/index.html,
update sitemap.xml and commit only this article's changes. Push main to trigger Vercel.
Verify the live article and record its URL. Check uncertain outcomes before retrying.
```

#### [`instructions/wechat-style.md`](righty/instructions/wechat-style.md)

```markdown
## @coder
For WeChat HTML only, use 16px body text, line height 1.88 and color #273439.
Use 20px section headings with a #13776e left border. Apply styles inline.
Provide separate copy buttons for the title, summary and body.
Copy the body from the summary onward. Exclude the title and toolbar.
```

### Apply changes

Edit trusted instruction files locally. Changes take effect on the next call without syncing. Missing files, empty files and nested includes cause a configuration error. After adding, renaming or removing a bot or squad, run `righty sync` from any directory.

Sync preserves existing configurations. To upgrade, copy any missing files from [instructions/](righty/instructions) beside your TOML and merge the relevant tables. Check the website path, channel URLs and publication steps before using them.

## Review and publication

Start from a workspace containing the drafts and `my-website`, or open `my-website` directly and keep drafts under `drafts/`. Coder creates the WeChat preview in `article.html`, then builds `my-website/articles/<slug>/index.html` and a separate `redig-entry.html` in the draft folder. The Codex leader uses built-in image generation to create one WeChat cover, `cover.png`. Review it alongside both previews. Replacing only the cover reuses the article. Website-only releases do not require a WeChat cover. The optional `required_files` table lists relative path patterns per channel. Each pattern must match at least one reviewed project file at authorization and again before publication. For older WeChat-only drafts, add the site preview and submit a new version before publishing to Redig.

**WeChat is draft-only.** Specify the author in your local `instructions/wechat-publish.md` or your request. The `[drafts.wechat-article]` table requires reviewed HTML and a cover. The leader checks these files before opening the editor, saves the draft and stops. Righty rejects WeChat publication requests and revokes outstanding publication permissions on resume. Computer Use follows the host instructions. Righty cannot disable controls in the browser.

For a WeChat draft plus an authorized redig.ai release, only `redig` receives publication authorization. Codex updates the article index and sitemap, commits only the article's changes and pushes the website's `main` branch. Vercel deploys automatically. Codex checks the live article and reports both outcomes separately.

1. Ask `@WeChat-Article` for a draft. After editorial review and formatting, Codex calls `submit_review_wechat_article` with project files. This saves versioned snapshots and SHA-256 checksums and stops at `awaiting_review`. The default preview is local.
2. Give feedback in the same conversation, or mention the squad with the article title and version in the same project. Codex uses `recent_wechat_article` and `status_wechat_article` to resume. Each revision reopens the handoff budget. Layout changes go to Coder. Content changes go through writing, review and formatting. Reviewer checks the full Redig page after each conversion or layout fix. A new version needs new approval.
3. Human approval alone authorizes no channels. Example request: “@WeChat-Article I approve v2 of the Multica article. Publish it to redig.ai only.” A later request can save the same version as a WeChat draft.

The host records the human message, version, digest and selected channels. Righty trusts the host to identify an authentic user instruction. It checks the files and channel before issuing an exclusive reservation. Codex performs the external steps using Computer Use for WeChat or the site's repository and deployment workflow. The tools themselves store state locally and do not send posts or push commits.

Record verified public URLs individually. `failed` permits a retry only after confirming nothing went live. `unknown` locks that channel until reconciliation. After a lost response, inspect status before continuing. Use the latest revision for each change. Repeating a successful channel in the same version is blocked. A newer version points to the existing publication for an update. Retain the same run ID for these protections.

Runs and version files are under `~/.local/state/righty/runs` or the corresponding `$XDG_STATE_HOME` path. Old article runs remain accessible by ID. Review and publication tools are generic. Configure `[publishing.<squad-id>]` with channel IDs and HTTPS URL prefixes ending in a slash to enable the review gate for new runs.

## How it works

Each bot gets a Codex plugin backed by a local Rust MCP server. Codex passes the task, working directory and relevant conversation context to the plugin. The runner checks the directory against the project's MCP roots, using its startup directory when the client doesn't advertise roots. It reads the bot configuration, launches the CLI and returns the run ID, status, model information and final answer.

Each call starts a fresh task. The default total timeout is 1800 seconds and the default stdout inactivity timeout is 600 seconds. Set `timeout` and `idle_timeout` per bot, each from 1 to 3600 seconds. Existing explicit `timeout` values retain their total-limit meaning. Active output resets the inactivity timer. stderr alone does not reset it. Grok JSON output may stay silent until the final reply, so its inactivity budget must cover that wait. The runner reports CLI errors, timeouts and missing answers. Cancellation stops the CLI process group. Child Codex processes run with plugin loading disabled to prevent recursive delegation.

The [Rust plugin](src/plugin/) runs on the Mac. The [mobile web client](src/mobile/web/) uses HTML, CSS and JavaScript. The [Android app](src/mobile/android/) embeds the same UI in a Java WebView and adds native camera, file picker and update support. The [Swift menu bar app](src/mobile/macos/) manages a [Rust bridge](src/mobile/bridge-rs/) built with Tokio and Axum. The bridge streams events to the phone over HTTPS and connects to the shared Codex service through a local Unix socket.

## Run the tests

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The suite runs locally with test doubles and covers routing, model arguments, project roots, configuration changes, plugin sync, squads, CLI failures, timeouts and cancellation.

Worker diagnostics are saved under `~/.local/state/righty/workers/<run_id>/` (or `$XDG_STATE_HOME/righty/workers/`). Run `righty status` to inspect the 20 most recently updated workers, or `righty status <run_id>` for one worker. Status snapshots contain timings, event counts, tool step identifiers and the agy conversation ID. Antigravity also writes its own `agy.log` there. Returned results include `progress_path`, `log_path` for agy, and `timeout_kind` (`total` or `idle`) on timeout. Squad checkpoints retain the diagnostic links. Snapshots exclude response deltas and tool arguments. CLI logs may contain task details. These local files persist until removed. Reconnect plugins after upgrading to load the updated runner.
