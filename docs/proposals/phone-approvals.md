# Proposal: approve agent requests from a phone (#260)

This started as research. It is now being built on the `issue-260-phone-approvals-research` branch, and the sections below describe what was built. The repo had no proposals folder, so this file starts `docs/proposals/`. The docs site does not publish it, because `site/pages.toml` lists its pages by name.

**Status:** decided 2026-12-22 to use a Discord bot built with Components V2 (on twilight 0.18), with one channel per session. Setup happens in strata, not in Nix: the token goes in the login keyring. Settings for free text and for allowing oversized input are off by default. The design mock is `.strata/design/phone-approvals.html` (not committed). It has not yet run against a real Discord bot.

## Summary (for #260)

> **Decision: a private Discord bot, `strata-remote`.** It is a separate process that talks to strata-core over its socket. It is off by default and is switched on per session.
>
> **Size:** medium, about 3–3.5k lines over 4–5 PRs.
>
> - **Connection.** The bot only connects out, to Discord's gateway. strata opens no port. Clicks, menus, modals and slash commands come back over that same connection.
> - **One channel per session.** Each session with remote control on gets its own channel in a private `strata` category. The channel carries that session's permission prompts, its questions, and `/status` replies. It never carries the conversation.
> - **Rendering.** Messages use Components V2. Each one is a single card: the request, the command in a code block, and the buttons inside the card. Each option of a question gets its own Pick button. We accept that Discord decides what the push notification says.
> - **Shown whole.** By default, Allow is offered only when the whole input fits in the card, which is about 2,500 characters and 40 lines. Anything longer gets Deny and "Open at desk", with the full input attached as a file to read.
>   - **Opt-in override:** the setting `allow-oversized` also offers Allow when the input is too long for the card, but only once the full input is attached as a file.
>   - Hidden characters, and tools whose input the card doesn't spell out, never get Allow from the phone.
> - **Click checks.** strata applies a click only if all of these hold:
>   - it comes from the owner's user ID, in the configured server;
>   - it is on the message strata posted for that request, and that message still shows exactly what strata posted;
>   - the request is still waiting.
>
>   A late click is refused, and the message is edited to show who answered.
> - **Updates.** A fixed `/status` command reads strata's own state and sends nothing to the agent.
> - **Free text.** Typing text that goes to the agent is a setting, off by default. It covers "Other" answers to questions, reasons for Deny, and `/prompt`.
> - **Grace delay.** While the desktop is unlocked, posting waits 30 s. A prompt answered at the desk in that time never leaves the machine.
> - **Accepted costs.**
>   - Discord can read everything posted, and the push may show a command.
>   - The Discord account becomes a credential that can approve commands on this machine, so 2FA on it is a prerequisite.
>
> **Also considered:**
>
> - **ntfy:** can't show a long command, has no end-to-end encryption, and puts the reply credential inside the notification.
> - **A page on the tailnet with Web Push:** the best for privacy, but about twice the work.
> - **A companion app:** the most work, and it needs a paid Apple developer account.

## What a request carries today

A request lives in `agents/requests.rs` (`RequestInfo`, part of the `agentRequests` part) and carries:

- `id`, `agent`, `agent_name`, `project_name`, `tool`;
- `input`, with `truncated` set when the host cut it short;
- `target` (the command, path, URL or query), and `summary`;
- `title`, `description`, `blocked_path`, `decision_reason`;
- `questions` (each with header, options and `multiSelect`);
- `asked_at`, and `tool_use_id`. The full input of a truncated request can be read through `agent.messages.full`, from the transcript.

An answer is `agent.request.answer` with `AnswerParams { id, decision, reason, text, answers }`. `answer_request` gives each request to its first answer, and a later one returns `answered: false`. The request leaves the part at once. A request has no timeout, and it survives a restart.

`attention/requests.rs` already does what a phone needs, for toasts:

- `withheld()` decides whether Allow may be shown. Allow requires all of the following:
  - a tool in `shown_fields` (Bash, Read, WebFetch, WebSearch), with no other input fields;
  - `truncated` not set;
  - `clean_input(target) == target`, and no U+2028 or U+2029;
  - at most `FIT_CHARS` = 160 characters and `FIT_LINES` = 5 lines.
- The bridge remembers the one `allowable` id and refuses an `allow:` click for any other id.

The phone bridge reuses `withheld()` with its own limits, and keeps the allowable check.

Only hosted agents can be answered. Terminal agents are watched through hooks and read-only, so they get no remote prompts.

**A gap that exists today, worth a small fix of its own:** `clean_input` strips control and bidi characters, but not the other invisible format characters (Unicode category Cf: U+200B–U+200D, U+2060, U+FEFF, U+00AD). So a toast can offer Allow for a command that contains a zero-width space.

## The Discord bot

### Transport: outbound only

- If the app sets no Interactions Endpoint URL, every interaction arrives over the gateway as `INTERACTION_CREATE`. That covers button clicks, selects, modal submits and slash commands ([receiving and responding](https://docs.discord.com/developers/interactions/receiving-and-responding)).
- The gateway is an outbound WSS connection, and replies are outbound HTTPS. **No inbound port is needed (confirmed).**
- **Intents.** Interactions need no gateway intent. The bot never reads user messages, so it needs no privileged intent either (MESSAGE_CONTENT included).
- **Timing.** The first reply to an interaction is due within 3 s, and the interaction's token lasts 15 minutes.
- **Replies.** A click is answered with `UPDATE_MESSAGE` (7), which edits the card in place. A refusal gets an ephemeral reply instead (flag 64).

### Rendering with Components V2

Each message sets `IS_COMPONENTS_V2` (1<<15), and is one **Container** with an accent colour. Inside it go:

- **Text Displays:** markdown, code blocks included;
- **Sections:** text with one accessory beside it, either a button or a thumbnail;
- **Separators**, **Files**, and **action rows**.

**Limits:** 40 components and 4,000 characters of text per message. A V2 message can't carry `content` or `embeds`, and the flag can't be removed later (component docs; V2 was released in April 2025).

| State | Card | Features |
|---|---|---|
| **Permission that fits** | The heading section is "flaky-test wants to run Bash", with the project's thumbnail beside it. The command sits in a code block, then the description. The footer reads "request 1234 · 14:01". Below a separator: **Allow** and **Deny**. Accent: amber. | Container, Section with Thumbnail, Text Display, Separator, buttons |
| **Permission too long** | The first lines, then "Too long to show here". The full input goes in a File component (`request-1235.txt`). **Deny** and **Open at desk**, or **Allow (see file)** as well when `allow-oversized` is on. | Plus File |
| **Question** | The question as the heading. Each option is a Section with its description and a **Pick** button beside it. With several questions or more than 5 options, each question gets a select menu, plus **Submit**. **Decline** always shows, and **Other…** shows when free text is on. Accent: blurple. | Sections with button accessories, select, modal |
| **`/status`** | An ephemeral card: the state and for how long, the current tool *by name* (not its input), the turn's time and cost, the waiting requests, and the queued prompts. | Slash command, ephemeral |
| **Answered or ended** | Edited to one grey line, such as "Bash · allowed by you from the phone · 14:02", "answered at desk" or "session ended". Buttons removed. Command text removed. | Message edit |

**Older clients.** Discord documents no minimum client version or fallback for V2. We accept that: one owner and one phone, kept up to date.

**Long input.** Text across the card is limited to 4,000 characters in total. The card spends up to about 2,500 of those on the input, leaving room for the heading, the description, `blocked_path` and `decision_reason`. Discord's changelog lists a Collapsible component (December 2026) that might fold a long input inside the card. Its rendering isn't documented, so try it during the build. It doesn't change the rules below.

### When Allow is offered

**Default.** Every one of these must hold:

1. The tool is in `shown_fields` and has no other input fields.
2. Nothing was cut short.
3. There are no characters that draw differently from what runs. That excludes control, bidi and Cf characters (zero-width and the like), and U+2028/2029.
4. There is no run of three or more backticks, which could close the code block.
5. The input is at most about 2,500 characters and 40 lines, with no line over about 200 characters. Desktop wraps long lines, but a phone may scroll them out of view. That is unverified, so the limit stays conservative.

Otherwise the card offers **Deny** and **Open at desk**. It shows the first lines and attaches the whole input as a `.txt` to read.

**Opt-in: `allow-oversized`.** It is off by default and set in strata's settings, beside the Remote toggle. Turning it on relaxes rules 2, 4 and 5 only, and only for a card that carries the whole input as a file:

- **Truncated input.** The bridge reads the full input through `agent.messages.full` (from the transcript) and attaches that. If it can't get the full input, Allow stays off.
- **Button label.** The button reads **Allow (see file)**, so the card never claims to show what it doesn't. The card also says "Too long to show here: 4,210 characters, 63 lines. The whole input is in the file."
- **What it doesn't relax.** Rules 1 and 3 still apply. An unknown tool's input isn't spelled out anywhere, and an invisible character is invisible in the file too.
- **Integrity.** The card's fingerprint includes the attachment's id, which Discord assigns and never changes. A click is refused if the message no longer carries that attachment (see the checks below). When the card is settled, the message is deleted and its grey line posted again silently, so the file does not stay on Discord.
- **What it means.** This setting deliberately drops "the phone shows it before you allow it" down to "the phone carries it". With it on, you might Allow a command you never opened the file for. Mobile file previews only arrived in Discord in November 2026, and older clients have to download the file. Settings and `docs/agents.md` must say this plainly.

"Always allow" is never offered on the phone, with or without the setting.

### Interactions, stale buttons, races

- **Custom IDs.** `custom_id` is `a:<request id>`, `d:<request id>`, `pick:<request id>:<question>:<option>` and so on, within Discord's 100-character limit.
- **What strata stores per request:** the message id and the card's fingerprint. The fingerprint is a SHA-256 of what the card shows and offers: every text, every button (its id, label and state) and the accent, in order, plus its attachments' ids. Ids that Discord adds to components, and media URLs it rewrites, are left out.
- **What a click must pass.** strata applies a click only if every one of these holds:
  1. The interaction's `guild_id` is the configured guild, and `member.user.id` is the configured owner.
  2. `message.id` is the message strata posted for that request.
  3. The `message` delivered with the interaction has the fingerprint strata stored. This catches an edited or forged card (see Credentials).
  4. For Allow, the request is still allowable, checked again at the time of the click.
  5. `answer_request` returns `answered: true`.
- **Otherwise** the bot sends an ephemeral reply, such as "Already answered at desk at 14:02" or "Not yours", and changes nothing. When the request is gone, the card is also edited to its final state.
- **Answered at the desk.** The bridge sees the request leave `agentRequests`. It edits the card to "Answered at desk" and removes the buttons.
- **Both at once.** The first answer wins, through `answer_request`. The other side sees "Already answered".
- **Other server members.** Buttons can't be hidden from them, so check 1 is the guard. Slash commands are guild commands with `default_member_permissions: "0"`, and they get the same check.

### Status, and what reaches the agent

- **`/status`** (run in a session's channel) is read-only. It reads `AgentInfo` and `live`, and sends nothing to the agent.
- **Free text** is controlled by the setting `remote.discord.free-text`, off by default. When it is on, three things open up, each through a modal (text up to 4,000 characters):
  - **Other…** answers on questions;
  - **Deny with reason**;
  - **`/prompt`**, which queues a prompt in that session.
- **What free text means.** Text typed on the phone becomes agent input with your full authority. It comes from a channel that Discord can read, and that anyone holding your Discord account can write to.
  - Every such text is shown in the conversation marked "from phone".
  - `/prompt` queues the text like a prompt typed at the desk. That includes Claude Code's own rules on held messages.
- **When free text is off,** questions are answered by picking one of the agent's own options, and Deny carries no reason.

### What leaves the machine

- **Discord sees everything posted.** Text isn't end-to-end encrypted: DAVE covers voice and video only. Deleted messages stay in Discord's backups for 30–45 days.
  - That includes commands, paths, URLs, agent and project names, and question text.
  - Channel names are the session titles you chose, which often describe the work.
- **Push notifications.** A V2 message has no `content` line, so we can't choose what the push shows. Accepted: it may show the command.
  - Discord itself has no setting to hide previews. The phone's own lock-screen setting does, and the setup notes should suggest "When unlocked".
- **Grace delay (decided).** While the desktop is unlocked, the bridge waits 30 s before posting. A prompt answered at the desk in that time never leaves the machine.
  - When the session is locked, or the screen has been idle past the idle timeout, it posts at once.
  - The delay is configurable as `remote.discord.desk-delay`, in seconds.
- **Clean up what's done.** An answered card is edited to one grey line without the command. The channel is deleted when the session ends or remote control is turned off.

### A channel per session (decided)

| Item | Detail |
|---|---|
| Layout | A category named `strata`, made private: View Channel is denied to `@everyone` and allowed to the bot and the owner. It holds one channel per remote session, named from the session title (slugified, up to 90 characters), with the agent's id as its topic. |
| Permissions | **Manage Channels**, View Channel, Send Messages, Attach Files and Read Message History. The install link asks for exactly these. Manage Channels is a "*" permission: if the server requires 2FA for moderation, the owner must have 2FA for the bot to use it. That is a prerequisite anyway. |
| Caps | 50 channels per category (documented), so at most 50 remote sessions at once. A channel past that fails to be created, and the failure is logged. About 500 per guild (community-reported). |
| Rate limits | Per-route limits for creating channels are undocumented and arrive in response headers; twilight-http follows them. A handful a day is nowhere near them. Gateway IDENTIFY is limited to 1,000 a day, and going over resets the token. twilight-gateway reconnects with backoff and resumes. |
| After a restart | Whenever the bridge sets Discord up (at start, and on every configure), it adopts the channel of each session that is still on, found by its topic, so the channel and its history stay. In an adopted channel, it deletes its own cards that still have buttons (nobody tracks them any more) and posts what still waits. Channels of sessions that are gone or off are deleted. Nothing about Discord is stored. **Remote access: forget** deletes every channel. |
| Opt-in | The **Remote** chip in the agent window's status strip, or `strata agent remote <id> on\|off`, stored with the agent. Turning it off deletes the channel. |

### Credentials

- **Where the token lives.** In the login keyring, through the Secret Service (oo7 0.6, on the zbus 5 strata already uses). strata-core writes it when the setup dialog is saved (`agent.remote.configure`). strata-remote reads it whenever it sets Discord up. It is never in a file, a state part, the database or Nix.
- **A locked keyring.** The bridge does not raise an unlock prompt. It reports "the keyring is locked" and tries again every minute.
- **Revoking.** Developer Portal → Bot → Reset Token, then paste the new token with **Remote access: reconfigure**. **Remote access: forget** deletes the token and turns every session off.
- **A leaked token** gives control of the bot account:
  - **Possible:** reading every channel; posting; editing or deleting the bot's own messages; creating and deleting channels; running extra gateway sessions.
  - **Not possible:** answering a request. Only the owner's clicks, delivered by Discord, can do that.
  - **Mitigated:** an edited card that shows `cargo test` over an `rm -rf` request is refused by check 3. A look-alike message with an `a:1234` button is refused by check 2.
  - **Denial of service:** the holder can burn IDENTIFY calls until the token resets.
- **A compromised Discord account** can Allow whatever strata offers Allow for, and with free text on, it can prompt agents. In practice, the account is an approval credential for this machine.
  - **Mitigations:** 2FA as a prerequisite; both settings off by default; remote access turned on per session; every phone answer marked "from the phone" in the conversation; "always allow" refused from the phone by strata-core itself.
  - A PIN in a modal before Allow was considered and is not proposed. Discord sees the PIN, and every answer gets slower.
- **Trust root.** Discord itself, or someone inside it, can forge interactions. This option accepts that.
- **Who it answers, and where,** come from the token: the app's owner (the team's owner for a team app), and the one server the bot is in. Setup refuses a bot in no server (with the install link), in several, or in a server with anyone but the owner and the bot (`approximate_member_count`). That is checked whenever Discord is set up, not continuously; clicks from anyone else are refused regardless (check 1).

### Desktop off, Discord down, expiry

- **Desktop off.** Nothing is posted and nothing can be answered. Cards left from before are redrawn or cleaned up at start.
- **Desktop locked.** The bridge keeps working, and posting skips the desk delay.
- **Discord unreachable.** Requests wait at the desk exactly as they do today, and the bridge never blocks the request path. Posts retry with backoff. A request answered in the meantime is never posted.
- **Expiry.** Requests keep no timeout. A card changes to "Session ended" when its agent goes.

### Setup

The feature is off by default. `programs.strata.agents.remote.enable` installs the bridge (`strata-remote.service`) and nothing else. Then:

1. Create a Discord server.
2. Create an application in the Developer Portal. On the Bot tab, untick **Public Bot** and copy the token.
3. Click a session's **Remote off** chip, or pick **Remote access: set up** in the palette. Paste the token, choose the three settings, and save.
4. The dialog shows what the bridge found. While the bot is in no server, it offers the install link with the right scopes (`bot applications.commands`) and permissions; the bridge retries within a minute of the bot being added.

No IDs to copy: the owner and the server come from the token. strata creates the private category itself.

### Terms

- **No rule against it.** Search excerpts of Discord's Developer Policy showed no clause against a private bot for personal automation. What is banned is self-bots, which automate a user account.
- **No verification needed.** Verification only applies past about 76–100 servers.
- **Data use matches.** The bot uses data only for its stated function.
- **Not read in full yet.** The policy page returned 403 to our fetch, so read it once before building.

### Size

`strata-remote` is a separate binary crate, a client of the strata-core socket like the sidecar. That keeps the TLS, WebSocket and HTTP dependencies and the network code out of the daemon. A socket client can already Allow (the CLI does), so it adds no new authority.

- **Dependencies:** `twilight-gateway`, `twilight-http` and `twilight-model` 0.18 (bundled web roots, zlib), `oo7` 0.6 for the keyring (also in strata-core), and `sha2`.

**As built, in commits:**

1. `clean_input` gap: `hiddenChars` on requests and full inputs; no Allow anywhere for input with characters that don't show.
2. Per-session remote flag, `agent.remote`, the Remote chip, `strata agent remote`.
3. `via: "phone"` on answers; the session lock state in `agentRemote`.
4. The bridge's cards, Allow policy and click checks.
5. `agent.remote.configure` and `agent.remote.forget`, with the token in the keyring.
6. The bridge's runtime: core client, keyring, Discord, orchestration.
7. The setup dialog, palette actions, home-manager option and docs.

**Not in v1:** questions with several parts or several choices (answered at the desk), and a second category past 50 sessions.

## Alternatives considered

| | ntfy (self-hosted or ntfy.sh) | Page on the tailnet with Web Push | Companion app |
|---|---|---|---|
| **How the phone hears** | An ntfy push. On iOS it goes through ntfy.sh's upstream, which carries only "New message" | Web Push through Google or Apple; arrives even when the phone is off the tailnet | APNs and FCM |
| **How the answer returns** | An `http` action POSTs to a reply topic that strata subscribes to, outbound. At most 3 actions, and iOS support for them is reportedly unreliable | The page on `*.ts.net` through `tailscale serve`; needs the tailnet up | The app's own channel |
| **Auth and replay** | A `tk_` token grants the whole account and sits in the notification. Nonce and HMAC are ours to add | Tailscale's identity header (serve strips forged copies), plus a nonce per request | Ours to build |
| **What leaves the machine** | Plaintext to the ntfy server and the push path; no end-to-end encryption ([ntfy#69](https://github.com/binwiederhier/ntfy/issues/69)) | Push payloads encrypted to the browser (RFC 8291); the page stays on the tailnet. The least of all | Depends on its relay |
| **Shown whole** | 4 KB, and no markdown on iOS. Allow is off for nearly anything long | Anything, Edit diffs included | Anything |
| **Effort** | Small to medium, plus a server to run or trust in ntfy.sh | Large, about 6k lines: an HTTP listener (strata has none), VAPID and RFC 8291, a web UI outside QML, and a Home Screen install on iOS | The largest: two app stores, and $99 a year for Apple |
| **Feels like** | A notification with buttons | A small app of our own | An app |

**Existing tools:**

- **Claude Code's [Remote Control](https://code.claude.com/docs/en/remote-control)** sends permission prompts to the Claude mobile app. It drives a Claude Code CLI session, not strata's Agent SDK permission callback, so it would bypass strata's request store and the "shown whole" rule.
- **[Happy](https://github.com/slopus/happy)** and ntfy approvers such as `claude-remote-approver` show there is demand. None of them plugs into strata's requests.

## Later

- **Edit and Write from the phone:** offer Allow when the whole change fits on the card as a diff, under the same limits (about 2,500 characters and 40 lines, decided 2026-12-22). This comes after v1.
