# USS — First 9Flow prototype on Servo

**Task:** servo-prototype
**Opened:** 2026-12-24
**Status:** In Progress
**Branch:** `claude/servo-prototype`  ·  **PR:** to `main`, 2026-12-25

## Intake gate
- [x] **Scope:** new Rust desktop app in this repository; no existing code to change
- [x] **Type:** feature
- [x] **Access:** repository yes; Rust 1.99.1 and CMake installed with the owner's approval; Claude API key not provided
- [x] **Deadline:** none given
- [x] **Failure modes checked:** FM-05 silent no-op, FM-06 timeouts, FM-07 one OS, FM-11 rule only in the prompt, FM-12 untrusted input

## Goal
9Flow opens its own browser window without Chromium. The owner runs a flow written in plain words, watches each
agent work with its own cursor, several at once in separate tabs, and gets a report file.

## Decisions
- **Engine:** Servo 0.9.0, pinned. The owner agreed to a fork; until a patch is needed, the published crate is used,
  because a fork without changes only adds upkeep. Servo's JavaScript engine is Mozilla's SpiderMonkey (C++).
- **Not Chromium:** the owner's decision.
- **Agent loop:** runs on the user's computer with their own API key, through the official Claude Rust SDK.
- **CAPTCHA:** the agent stops and the person completes it. 9Flow does not solve or avoid CAPTCHAs.
- **GPT:** runs through the owner's Codex CLI and ChatGPT sign-in, which 9Flow never reads. Codex gets one tab and
  nothing else: its commands, files, web search, plugins and own settings are switched off, over a read-only sandbox.
- **Network guard:** Servo's connections go through a small proxy inside 9Flow, which looks up the address and connects
  to the one it checked. Private addresses open only if the person opened them, or gave them to an agent.
- **Approvals:** the owner decided that whether a step needs a yes is the user's choice, purchases included. Asking is the
  default. Only 9Flow's window changes it; flow files cannot.
- **Motion:** Natural or Fast per flow, for the person watching. No randomness, and never chosen by whether a site
  checks for bots.
- **Teaching:** the agent works in the tab the person has open, under an agent's limits until it is done. It cannot act
  outside a step, so nothing it does goes unrecorded. A correction made with Fix is saved by 9Flow, not by the model.
- **Flow files:** either `[[step]]` (`do`, `name`, `prompt`, `notes`, and `done` for what worked) or `[[agent]]`. The step
  format follows the approved editor mockup; its splits, parallel paths, rules and schedule are refused until they work.
- **Language:** the project is in English. The AI answers in the language the user writes in.
- **Rules enforced in code, not only in the prompt:** http and https only; no typing into password, card or one-time
  code fields; field contents are never shown to the model; a yes from the person before clicks such as buy, send or
  delete, checked again if the page changes; no local or private addresses except the site the flow starts on; at most
  40 steps.

## Acceptance
- [x] A window with tabs loads real websites
- [x] An agent clicks, types and scrolls with a visible cursor
- [x] Three agents work at the same time in separate tabs
- [x] A flow file produces a report file (scripted steps)
- [x] A CAPTCHA pauses the agent (checked on a stand-in page; continuing after a real Google CAPTCHA is untested)
- [x] A GPT-driven flow finishes through the Codex CLI
- [ ] A Claude-driven flow finishes (needs the owner's API key)
- [x] Unit tests and clippy pass

## Checklist
| # | Role | Work | Evidence | Status |
|---|------|------|----------|--------|
| 1 | DEV | Check Servo on Google, DuckDuckGo, Bing, Wikipedia | Google: CAPTCHA; the others loaded | ☑ |
| 2 | DEV | Window, tabs, violet and blue interface | `src/app.rs`, `src/ui.rs` | ☑ |
| 3 | DEV | Agent loop, cursor, flows, reports | `src/agent.rs`, `src/tab.rs`, `src/flow.rs` | ☑ |
| 4 | QA | Run `flows/demo.toml` with three agents | `cargo run -- --run flows/demo.toml`: 3 of 3 reports saved | ☑ |
| 5 | QA | Run a flow with a real model | `flows/bars-google.toml` on GPT: 10 bars with sources, 396 s | ☑ |

## Log
- 2026-12-24: Servo 0.9.0's official Mac build, headless: Google Search returned a CAPTCHA on the first request.
- 2026-12-24: 9Agent's own window, scripted agents. Google Search loaded and gave results in two runs, with no CAPTCHA.
  Three agents finished together. Memory footprint about 510 MB with three tabs, 530 MB with one Google results tab
  (development build, no comparison with another browser made).
- 2026-12-24: A click on "Buy now" waited for an answer; yes clicked it, no did not. The yes and no were given by a
  temporary test build, not by pressing the buttons. Typing into a password field was refused.
- Known gaps: no schedule yet, no choosing from drop-down lists, no Windows run, Google's left column is partly covered.
- 2026-12-24: Fixed the findings of an automated security review and checked each one in the running browser.
  Still open: after a redirect to a private address the request itself is sent, though the agent cannot read the
  answer; a public name that resolves to a private address is not caught; agents may visit any public site unasked.
- 2026-12-24: Second review. Popups keep the limits of the agent's tab, an element is checked again when the cursor
  arrives, and error text from a page no longer reaches the model. The redirect and name-lookup gaps above stay open:
  closing them needs a filtering proxy between Servo and the network, which should come before daily unattended runs.
- 2026-12-24: MCP server (`9agent mcp`, stdio, official Rust SDK), tested by a separate client over the real protocol:
  three tabs in parallel, a busy tab, a cancelled step, refused addresses and fields, saved flows, a minimised window.
  Codex CLI, signed in with ChatGPT, opened two tabs and followed a link by itself. Claude Code connected, but could not
  run in the test because its CLI was not signed in there.
- 2026-12-24: Element numbers are never reused in a tab, and an element whose words changed is refused. The reuse
  was found in Chromium with the same script; the fix was tested in 9Agent itself. Still unseen by agents: iframes and shadow DOM.
- 2026-12-24: GPT inside 9Agent. A page that told the agent to read files and post them was ignored; the test server saw
  no other request. Quitting midway left no Codex program running after 0.2 s. Stopping one agent uses the same clean-up
  but was not tested by pressing Stop.
- 2026-12-24: A CAPTCHA box or badge on a page with real content no longer stops an agent; it did on a bar listing.
- 2026-12-24: Motion measured in a page: a 650-pixel move took 0.86 s in Natural and 0.19 s in Fast.
- Next, by the owner's direction: a chat window where the user has an agent demonstrate a flow and corrects it, a step
  editor, schedules, and a shared library of flows. Everything the user builds, runs or shares is called a Flow. 9Agent must keep working alone.
- 2026-12-24: The Claude API key can be saved in the macOS Keychain. Tested with a throwaway entry, not with a real key.
- 2026-12-24: The bar flow ran on GPT with real Google results and saved a report of 10 bars. It took 396 s; three times a
  heavy page did not answer within 20 s and the agent went on by itself. If 9Agent is killed rather than quit, Codex is
  left to end by itself, with no working tools.
- 2026-12-24: Third review. A page cannot crash 9Agent with a forged position, and a step Codex withdraws no longer waits
  for a yes. Both checked in the running browser.
- 2026-12-24: Teaching by chat, on GPT. On a test shop, orders in Vietnamese became four steps; a correction to step 3 was
  applied, saved, and used again when the saved flow ran. It also worked on a Wikipedia article. A temporary test
  build sent mouse events through the window's own input code: the bubble opens, drags and snaps, clicks on the chat do
  not reach the page, and Allow once, Don't allow and Stop work. Stop ended Codex. Typing by hand was not tested.
- Known gap in teaching: removing a step does not show the later steps again.
- 2026-12-24: Fourth review. A correction is saved in the person's own words, never the model's; earlier chat goes to the
  model as JSON, so quoted website text cannot pose as the person; messages from a run that has ended are dropped, so a
  stopped agent cannot act in a tab that is the person's again. The person sees each step's wording before saving.
- 2026-12-24: Network guard and permissions. In the running browser a redirect to 127.0.0.1 and two public names that lead
  there got no answer, and the server behind them saw no request. This closes the redirect and name-lookup gaps above.
  Still open: WebSockets do not use the guard (their address is checked as written), and a network proxy set in the
  environment replaces the guard, which the window says. The same buying flow asked, bought unasked, or refused,
  depending on the choice; "Always in this Flow" was pressed and the next run did not ask.
- 2026-12-24: Direction from the owner: turn manual steps into automatic and accurate ones, with fewer tokens on later
  runs; run on a schedule; send reports onward, for example through Composio; package flows to give away.
- 2026-12-24: Fifth and sixth review. A public name never counts as a private site, not even the start page of a flow or an
  address the person opened before it moved here; NO_PROXY no longer leads around the guard; a page from the internet
  cannot reach a private place the person opened; a new flow never inherits approvals. In the running browser an agent's
  redirect to this computer and a public name that leads here were both refused, and a local page still got its own data.
- 2026-12-24: Repeating without a model (`replay.rs`), on a test shop whose prices and buttons change by day, on GPT:
  - First run, all by AI: 23 s, 7 calls, 26,379 tokens in. Later runs of the same flow, which opens the cheapest item and
    writes a report: 24 to 29 s, 3 calls, about 18,700 tokens in. When prices changed it opened the new cheapest item.
    When the sort button was renamed, that step alone went to the AI (6 calls, 38,344 tokens) and the next run was back at 3.
  - A flow with only fixed steps (sort, add to cart, order): 4 s, 0 tokens. When the order page hung, the run
    stopped with an explanation and the server saw one order.
  - Most of the tokens were Codex's own instructions for coding, so 9Agent now leaves those out. Before that, the same
    3 calls took 49,862 tokens in. The person's own `~/.codex/AGENTS.md` still goes along; Codex has no switch for it.
  - Not covered: `[[agent]]` flows, such as the bar flow, still use the AI for every step. A run that ends early on GPT
    shows the number of calls but not the tokens. Only tested on a test shop, not yet over real days on real sites.
- 2026-12-24: The owner renamed the product from 9Agent to 9Flow: app, command, MCP server and code. Entries above keep the old
  name. Nothing had to be moved: flows, reports and approvals stay in the same folder, and no key was saved yet.
- 2026-12-24: Seventh review. A name with both public and private addresses counts as public; a request without a referrer
  counts as one from the internet; a scheduled run does not remember a repaired step that adds a purchase or the like,
  another site, or other text. It works for that run, and the person is asked to run the flow once themself.
- 2026-12-24: Sign-ins, schedules and run history. A session cookie, a lasting cookie and local storage were still there
  after quitting and starting again. A flow scheduled every 5 minutes ran at 23:05:48 and 23:10:53 by itself, with no AI.
  Schedule times, days and approval were set with clicks sent through the window's own input code. A second window on the
  same folder says that it has no sign-ins or schedules.
  - Not tested: a computer that really slept (only the clock logic, in unit tests), a schedule over several days, the
    macOS notification, and closing the window while something is scheduled.
  - The second run took 13 s instead of 4 while the window was covered, because macOS slows hidden windows down.
- 2026-12-24: Eighth review. A 9Flow that an outside agent starts runs no schedules and has no sign-ins; only runs the
  person starts teach steps with consequences; a new flow drops the schedule of an old one at its place.
- 2026-12-24: Fewer tokens on later runs (`lists.js`, `replay.rs`). A step can keep a rule (first, last, lowest, highest) and
  the places of the fields it reads. Both are kept only if they gave back what the model chose or read on that page.
  - Test shop, tokens in: 25,782 on the first run, 13,089 on the second, which learns the fields, then 4,365 with a report
    written by AI and 0 with plain tables. Time: 24, 27, 12 and 3 s. Prices had changed in between, and the
    values were right.
  - books.toscrape.com, 11 books and the cheapest one's page: 66,875, 16,688, then 4,861. Hacker News: 36,229, 36,006,
    27,332, because no simple rule finds a story's comments there, so the AI still opens them.
  - About 4,000 of the 4,365 tokens are what Codex sends with every call.
  - A rule can still be wrong in a way that one page does not show, for example if a list later mixes in adverts.
- 2026-12-24: Scheduled flows run without a window (`background.rs`), start at login (`login.rs`), menu bar icon, keep-awake
  switch, the chosen logo, and an own data folder in `~/Library/Application Support/9Flow`.
  - A test page saw the same thing without a window as with one: visible, focused, same size, 92 animation frames in 3 s
    against 98. A due flow ran in 3 s with no AI and no window on screen.
  - A purchase that needs a yes, and a site that could not be reached, each brought the window up. The program in front
    kept the keyboard. The Mac's screen was locked during these tests, so nobody has looked at the menu bar icon yet.
  - Two fixes on the way: an element that appears late is waited for, up to 8 s, instead of asking the AI (28,694 tokens
    before, 0 after), and a first page that does not open is tried again three times, then the run stops without the AI.
  - A waiting question no longer keeps the computer awake.
  - Not tested: a real login, the menu bar icon by eye and by click, closing the window by hand.
- 2026-12-24: Ninth review. Words from a website cannot form pictures, links or cells in a table report. A step with
  consequences must end on exactly the page it did before, even if a rule chose it.
- 2026-12-24: Real sites without a window. The same Google search, a Wikipedia article and the front page of Hacker News
  were read once hidden and once in the window: same text, and Google showed its results both times, no CAPTCHA. That
  is one try per site; Google decides this by itself and may ask another day.
- 2026-12-24: Tenth review. `--run` reads the flow only after the home folder is set, so a folder somebody else made
  cannot bring approvals along.
- 2026-12-24: Send the report (`sends.rs`, `composio.rs`, `send_ui.rs`): a step `do = "send"`; where it goes is kept beside the
  flow in `sends.toml`.
  - Against stand-ins on this computer, a scheduled flow without a window sent one report to a webhook, a folder and an
    app, in 3 s with no AI. A webhook that answered 500, and a step without a place, each opened the window with the
    reason. The form was filled in, tested and saved by clicks and text sent through the window's own input code.
  - Composio is written from its public documentation. Not tested with a real key, a real Slack, or a real Discord.
    Its documentation does not show the form of an action's fields; 9Flow expects a JSON schema.
- 2026-12-24: Eleventh review. Flows started over MCP no longer use the person's "never ask".
- 2026-12-25: Sharing (`share.rs`, `share_ui.rs`, `dialogs.rs`, `beside.rs`). By clicks and text sent through the window's own
  input code: a flow with "Ho Chi Minh" became one with the input City, was exported, added in an empty home folder, filled in
  with another city and run from memory, with no AI. The file held neither the city, the webhook, nor the Composio account.
  - Not tested: macOS's own file windows and dragging a file onto the window, since the screen was locked.
- 2026-12-25: Twelfth review. An agent that may only read cannot start a flow that sends. Website text cannot become a formula in
  a spreadsheet row, nor a link or a mention in Slack.
- 2026-12-25: Agents outside work in the running 9Flow (`door.rs`, `mcp.rs`, `cli.rs`), over MCP or from a terminal, and can do
  the whole cycle. This replaces the separate window that `9flow mcp` opened before.
  - From a terminal: a flow was shown in two steps, saved, refused for the schedule before its test, tested (2 s, no AI,
    0 tokens), scheduled, repaired, taken off its schedule by that, and refused again until the next test.
  - Over MCP: two tabs at once and a flow; the tabs closed when the agent left.
  - The question to let an agent in appeared, and a click answered it.
- 2026-12-25: Thirteenth review. An input cannot stand for a site; the preview of a shared flow lists every action; adding a
  flow drops an old schedule from memory too, not only from the file.
- 2026-12-25: Paths, several tabs at once and waiting (`branch.rs`), and the editor for them (`editor.rs`, `editor_ui.rs`).
  - Two tabs at once, a failing step passed over and a split by words: 4 s, 0 tokens. A split that the AI decides by the
    last report took the right path before and after the report changed: 1 call, about 4,500 tokens.
  - By clicks, drags and text sent through the window's own input code: adding, moving and undoing steps, saving, running.
  - Not tested: a real trackpad, the question before a draft is thrown away, a schedule set inside the editor.
- 2026-12-25: 9Flow.app (`scripts/bundle-mac.sh`), opened as by a double-click. It ran "Book prices" with 0 tokens and a step
  with Codex, and quit cleanly. Not tested: another Mac, an Intel Mac. It is not notarized, so macOS stops a copy that was
  sent to somebody.
- 2026-12-25: Turns at each site (`pace.rs`). Four pages of one site opened exactly 1 s apart over four tabs. A page that
  answered 429 was opened again after 30 s and read. Not tested: the notice at a CAPTCHA by eye.
- 2026-12-25: Only what changed (`changes.rs`). Four runs against a shop: the first sent everything, an equal one sent nothing,
  one with a new price and a new item sent those rows and the old price, and an equal one sent nothing. 0 tokens each.
- 2026-12-25: A picture of every step (`proof.rs`), for a run that worked and one that failed at its last step.
- 2026-12-25: Ads and trackers (`blocklist.rs`). With 100,178 hosts from easylist.to, Google Tag Manager did not run on a test
  page, and did with the setting off.
- 2026-12-25: Memory, the same five pages opened one after another, whole process tree, one measurement each. Chrome ran
  without a window and with an empty profile. 9Flow is lighter at the start and heavier with several pages, so memory is not
  a reason to choose it yet. Most of it is the engine's own page data.

  | Pages open | 9Flow | Chrome |
  | --- | --- | --- |
  | none | 62 MB | 275 MB |
  | Books to Scrape | 164 MB | 311 MB |
  | and a long Wikipedia article | 597 MB | 421 MB |
  | and Hacker News | 653 MB | 390 MB |
  | and BBC News | 691 MB | 397 MB |
  | and GitHub | 899 MB | 532 MB |

- 2026-12-25: Another source when one is blocked needs no feature of its own: mark the step "may fail" and split on what the
  page shows. Web Bot Auth, which lets sites recognise an honest bot by its signature, waits for the owner: it needs a domain
  that publishes 9Flow's public key.
- 2026-12-25: Less memory (`memory.rs`). The same five pages in the same order, two measurements each, by the memory column of
  `top`, which gave the old app 885 MB where `footprint` had said 899.

  | Pages open | 9Flow before | 9Flow now | Chrome |
  | --- | --- | --- | --- |
  | none | 63 MB | 67 MB | 219 to 262 MB |
  | Books to Scrape | 166 MB | 180 MB | 256 to 300 MB |
  | and a long Wikipedia article | 602 MB | 436 MB | 369 to 411 MB |
  | and Hacker News | 652 MB | 484 MB | 366 to 403 MB |
  | and BBC News | 672 MB | 524 to 531 MB | 387 to 405 MB |
  | and GitHub | 885 MB | 732 to 739 MB | 532 to 534 MB |

  - About 190 MB had been freed by the pages and stayed with 9Flow. macOS's call to give it back frees nothing with its new
    allocator, so Servo's option for jemalloc is on, and it is told to give memory back 2 s after a page has loaded or closed.
  - A tab of a scheduled flow closes when the flow has worked and nobody looks at it. After such a run 9Flow held 331 MiB with
    no tab open. It does not go back to 67 MB: Servo keeps part of what closed pages used.
  - Tried without effect: a stricter garbage collector for scripts, fewer layout threads, a smaller cache of downloads.
  - What is left needs a change in Servo: every tab has a renderer of its own with its own buffers, about 330 MB for five tabs,
    where Chrome has one for all of them. Smaller tabs save 90 MB but would show sites their phone layout.
- 2026-12-25: Fourteenth review. An input cannot reach the site through an address such as `https:/{City}`; an agent cannot
  schedule a flow that may do more than itself; reports and learned fields reach agents marked as text from a website. Not
  changed: agents are let in by the name they give. They run as the same user of the computer, who can change 9Flow's files
  anyway, so the question informs the person and is no wall.
- 2026-12-25: Fifteenth review. An agent's flow is checked again after the person has said yes to its schedule, in case it was
  changed while the question was open. A flow with steps the person allowed for good always asks before an agent may schedule
  it; tested up to the question. The log, the problem and the request of a run reach agents marked as text from a website. An
  input cannot hide behind a tab or line break in an address.
  - Not tested: the refusal after such a change, which needs an answer to the question at the right moment.
- 2026-12-25: Sixteenth review. The scheduler and outside agents share one lock, and a schedule is read again from its file
  just before its flow starts. Tested: a due flow ran once; one taken off while 9Flow was open did not start or come back.
- 2026-12-25: Seventeenth review. What the person decides in the window counts only for the flow they saw or ran: if it was
  changed since, "Always allow", approvals and schedules are not saved. By clicks: "Never ask" and "Schedule it" were saved,
  and a schedule for a flow that was changed before the click was not.
- 2026-12-25: Eighteenth review. A run remembers which flow it began with, instead of when, because that clock stands still
  while the computer sleeps. By clicks: "Always in this Flow" was remembered for the same flow; for one that was changed
  while it ran, the step was done once and nothing was remembered.
- 2026-12-25: Memory below Chrome's, by changing Servo. All tabs share one painter (`vendor/servo-paint`, `src/screen.rs`) and
  only the one in view is drawn. The same five pages as before, one after the other, two runs:

  | Tabs open | Before | Now | Chrome |
  |---|---|---|---|
  | none | 67 MB | 66 to 67 MB | 221 to 263 MB |
  | Books to Scrape | 180 MB | 178 to 180 MB | 258 to 302 MB |
  | and a long Wikipedia article | 436 MB | 367 to 371 MB | 381 to 418 MB |
  | and Hacker News | 484 MB | 380 to 381 MB | 371 to 408 MB |
  | and BBC News | 524 to 531 MB | 391 to 392 MB | 393 to 441 MB |
  | and GitHub | 732 to 739 MB | 511 MB | 538 to 592 MB |

  - Left out of Servo: WebXR, WebGPU, developer tools and pages in processes of their own. The program is 12 MB smaller; memory
    stays about the same. Bluetooth and gamepads were never in. WebGL stays: Google Maps needs it.
  - The view of all tabs shows a small picture of each, taken in turns every 100 ms. It is no longer live video.
  - Four tabs with moving pages: about 49 frames a second in each (61 before), with less than half the processor time.
  - Tested: 32 clicks in four tabs at once, hidden and in the window, each in the middle of its button, also after scrolling;
    typing; switching tabs; a flow with parallel lanes and a picture of each step, each showing its own tab; the sign-in pages
    of Google and GitHub, Google Maps, Wikipedia. Microsoft's sign-in address answers 403, before this change as well.
  - Not tested: clicks inside frames of other sites in a tab nobody sees, signing in for real, Windows, and what is still held
    after closing all tabs.
- 2026-12-25: Bots, as the owner approved: one from the start, more on request, each flow with one of them. Each bot has its own
  cookies and site data (`src/bots.rs`, `src/bots_ui.rs`, `vendor/servo`, `vendor/servo-constellation`). What was there before
  belongs to the Main bot, without moving any file.
  - Tested: three bots on one site kept cookies, a login pages cannot read, local storage, storage events and broadcast channels
    apart, also after quitting and starting again; a popup, parallel lanes, a scheduled flow and a flow an outside agent wrote
    used the sign-in of their bot; an outside agent waits for the person's yes for each bot but the main one; a home from before
    still had its sign-in. By clicks: making, naming and removing a bot, and giving it a flow.
  - Memory: the same five pages 515 MB, Chrome 651 MB. A further bot takes about 11 MB more than a further tab.
  - Not tested: signing in to real accounts with two bots, and Windows.
- 2026-12-25: Nineteenth review. The person's yes for a bot counts for every way to it: an agent without it does not see the
  tabs and runs of that bot, and cannot read, use or close such a tab. A flow given to another bot during the question does not
  run. A new bot never gets the id of a removed one. Tested with two agents, one of them allowed. As before, agents are told
  apart only by the name they give.
- 2026-12-25: The code is in `main`, as the owner decided. Before that, the history was searched for keys, sign-ins and personal
  paths: none.
- 2026-12-25: Sign-ins are encrypted on a Mac, and a bot can be saved to a file, both as the owner decided. A Google sign-in to
  sync bots was advised against and is not built.
  - `src/vault.rs`: JSON files with AES-256-GCM through a small change in `vendor/servo-base`, databases with SQLCipher. The key
    is in the Keychain. Plain files from before are encrypted at the first start.
  - `src/bot_file.rs`: AES-256-GCM with a key made from the password by Argon2id. No sign-ins, approvals or places to send to.
  - Tested: a home from before with three bots kept its sign-ins through two starts, and none of them could be found as text in
    its folders after that; with the key refused, 9Flow says so, runs nothing by itself and leaves the files alone; files of
    another key are set aside. By clicks: a wrong password, then the right one, looking at the bot and adding it; its schedule
    arrived paused.
  - Not tested by clicks: macOS's own windows for choosing files, and the Keychain question after an update.
  - Known: 9Flow has no signature of a registered developer yet, so macOS asks for the Keychain again after each new build.
  - Memory: the same five pages 531 MB, Chrome 541 MB in this run, in which BBC News had not finished loading in Chrome.
- 2026-12-25: New look, because the owner found that the window did not look like a browser. Tabs are in the title bar beside
  macOS's buttons, bots are where other browsers have the person's picture, flows open at the right only on demand, and a new
  tab is a page of 9Flow's own (`src/look.rs`, `src/bar.rs`, `src/home.rs`, `src/title_bar.rs`). Light and dark follow the system.
  - Fixed on the way: a tab showed parts of the window on black until its page was drawn; an address half typed was lost when
    another app came to the front.
  - Websites stay light. The engine gives pages that name no colors white text in dark, but leaves their floor white.
  - Tested in the running window with simulated clicks and typing, in light and dark: new tab, search, address, closing tabs,
    bot menu, flows, settings, chat, flow editor, all tabs, a flow that waits. macOS's three buttons are in the row of tabs, and
    clicks on tabs reach 9Flow.
  - Not tested: moving the window with a real mouse, full screen, and Windows.
  - Memory: the same five pages 521 MB, Chrome 537 MB. BBC News did not load in either.
  - Review after it: the address leaves out a name before the site, which could pass for the site; a list says beside the run
    button who else made a flow; a website's icon larger than 512 pixels is not used. As before, agents are told apart only by
    the name they give.
- 2026-12-25: History of runs, as the owner approved (`src/history_ui.rs`, `src/history.rs`). Each run now keeps its steps, and a
  run the person stops is written down too. Runs and pictures older than 30 days are deleted at the start and once a day; the
  last run of a flow that worked and the last with a report stay, because schedules and "only what changed" need them. Outside
  agents do not get the steps.
  - Tested in the running window, in light and dark: a run that worked, one that failed, one that was stopped, pictures, only
    problems, run again, and an old run with its pictures being deleted.
  - Known: runs from before have no steps, a run cut off by quitting 9Flow is not written down, and flows without steps, such
    as the sample with three scripted agents, show none.
- 2026-12-25: Settings on a screen of its own with AI models, General and Other agents (`src/settings_ui.rs`), as the owner asked,
  after the layout of an accounts screen they sent. Five more providers through one client for OpenAI's chat format
  (`src/providers.rs`, `src/chat_api.rs`). Signing in to ChatGPT goes through `codex app-server` (`src/codex_account.rs`),
  OpenAI's documented interface for other programs. Another provider can take over at a limit, never another account of the
  same one.
  - Tested in the running window with stand-ins for Codex and Ollama: signing in, account and usage, choosing models, a flow
    run by the Ollama one, a used-up GPT plan with and without a backup. The real Codex was asked for its account, models and
    limits, and a real sign-in was started and cancelled.
  - Not tested: signing in to the end with a real account, and real runs with Gemini, Grok, DeepSeek, OpenRouter and Ollama,
    for which there were no keys and no model here.
  - Later, if wanted: OpenAI also lets open-source apps register for plan usage directly, without Codex.
  - The chat bubble starts in the bottom right corner.
- 2026-12-25: The chat in three modes, as the owner named them: Float, Right side, Full size (`src/chat.rs`). Languages
  (`src/lang.rs`, `lang/vi.toml`): English is the source, Vietnamese the first translation, and a test finds texts that a
  language lacks. What is written to disk stays English and is translated where a person sees it.
  - Tested in the running window: the modes, the live picture in full size, the divider and its narrowest width, switching
    the language without a restart, and home, flows, history, editor and settings in Vietnamese.
  - Known: the default bot is called "Main bot" in every language, since its name is saved.
- 2026-12-26: The third mode of the chat is a window of its own (`src/chat_window.rs`), as the owner asked. It replaces the full
  size inside the browser and its picture of the page, which the browser's window now shows beside it. A settings file with
  the old mode still opens.
  - Tested in the running windows: opening, typing and sending, the agent working while both show it, closing, and hiding and
    showing the browser with the chat open. It adds about 30 MB while it is open.
  - Not tested: a second screen, and the windows moved by hand.
