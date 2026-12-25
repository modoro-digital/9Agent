# 9Flow

**Teach your browser once, run it every day.**

9Flow is a free, open-source browser for automating work on websites, written in Rust and built for the community. Show it a task once, save the steps as a flow, and run that flow again whenever you need it. Its mission is to turn manual steps into automatic, accurate ones, and to use fewer AI tokens on later runs.

9Flow was previously named 9Agent.

> **Status:** early prototype, macOS only so far, built from source. Windows is planned. [Try the prototype](#try-the-prototype) says what works today.

## How it works

1. **Teach:** open a website and tell the agent what to do in your own words. It performs each step on the page, and you correct any step that is wrong. You can also build a flow by hand.
2. **Save:** the steps, your instructions, and your corrections become a flow.
3. **Run:** start the flow yourself, put it on a schedule, or let another agent call it. Agents can work on several tabs at once, following the steps you defined.
4. **Share:** package a flow so that other people can use it and adapt it.

## Design goals

- **Accurate repeat runs:** replay remembered steps and call the AI model only when it is needed, so later runs use fewer tokens.
- **Visible work:** show every action in the browser, with a separate cursor for each agent.
- **Your choice of permissions:** you decide for each flow which actions need your approval. A flow you receive from someone else does not bring its own permissions.
- **An independent browser:** build on the [Servo](https://servo.org) web engine, not Chromium.
- **Local data:** keep flows and reports on your device. Pages that an agent reads are sent to the AI model you choose.

## Try the prototype

9Flow is its own browser on [Servo](https://servo.org), a web engine written mainly in Rust. It does not use Chromium. Servo is still young, so some websites look wrong or do not work.

You need [Rust](https://www.rust-lang.org/tools/install), Xcode and CMake. The first build compiles the whole engine and takes a while.

```bash
cargo run -- --run flows/demo.toml   # three scripted agents, no API key needed
cargo run                            # the browser; your flows are on every new tab
cargo run -- --home .                # the same, with the flows of this repository
```

To get an app for the Dock, run `scripts/bundle-mac.sh` and drag the `9Flow.app` it makes into Applications. It is signed for your own Mac only, so do not pass it on yet.

Your flows, reports and settings are in `~/Library/Application Support/9Flow`. `--home` uses another folder.

- **The window** is that of a normal browser: tabs at the top, the address below, and light or dark as your system is. A new tab has a search field and the flows of your bot. Buttons beside the address open the list of flows, show all tabs at once, and lead to Settings. The robot at the top right is your bot; click it to change to another one. A small cursor on a tab says that an agent works there. Websites are always shown in their light version for now, because the engine makes plain pages unreadable in dark.
- **Teach by chat:** open a website and click the round robot bubble. Say what to do in your own words and language; the agent shows each step on the page. Press Fix on a step that is wrong and say what to change, then save it all as a flow. A saved step keeps what you asked, your corrections, what was clicked and what that led to. Drag the bubble to the left or right edge, or open the chat in full size.
- **Three places for the chat:** choose at its top. "Float" is a window over the page, "Right side" splits the window with a line you can drag, and "Own window" gives the chat a window like that of another app, beside the browser or on a second screen. It shows the same conversation, and closing it lets the chat float again. 9Flow remembers your choice. Closed, the chat is the bubble.
- **Build it as a tree:** press "Edit the steps" under a flow, or "Build by hand", and drag steps into place. Each step has its own instructions and notes. A flow can split by condition: the AI decides, or certain words on the page do, which needs no AI. It can also work in up to five tabs at once and carry on when all are done. A step can wait, ask you first, or be passed over if it does not work. "Save and run" runs it in real tabs, and the steps that are the same every day are learned on the way. Undo takes back every change.
- **Showing is doing:** while you teach, the agent acts on the real site. It still asks before clicks such as buy or send.
- **Flows** are files in the `flows` folder there: a start page and steps in plain words for each agent. Agents in one flow work at the same time, each in its own tab with its own cursor.
- **See every step:** tick "Keep a picture of every step" under a flow to get a page with each step, whether it worked, how long it took and what the website looked like then, also for a run that failed. It suits testing a website. The pictures stay in the `proofs` folder and are never sent.
- **History:** choose History in the menu beside the address, or "See every run" under a flow. It lists every run, also those on a schedule, with what it cost, each step, why it failed, its report and, if you keep them, the pictures. You can show only one bot, one flow or only problems, and run a flow again from there. Runs and their pictures are deleted after 30 days, which you can change under Settings. Reports stay, and so does the last run of each flow that worked.
- **Bots:** 9Flow starts with one bot, the Main bot. Click the robot at the top right, then New bot, to add another, for example one for each account or each job. Every bot has its own cookies, sign-ins and site data, so two bots can be signed in to the same website as different people, at the same time. A flow belongs to one bot and runs with its sign-ins: choose it next to "Bot" under the flow. As soon as there are two, a dot on each tab has the color of its bot, and pointing at the tab shows the bot's name.
  - Removing a bot deletes its sign-ins for good. Give its flows to another bot first.
  - "Save to a file" under Manage in the same menu makes a `.9bot` file for a backup or another computer, encrypted with a password you choose: the flows of this bot, your answers in them and their schedules. Sign-ins, approvals and places to send to are left out. "Add a bot from a file" shows what is in it before it is added; its schedules stay paused until you turn them on, and you sign in again. Nobody can open the file without the password.
  - Which flow belongs to which bot is in `bots.toml`, never in the flow file, so a flow you share carries neither bot nor sign-ins.
- **Ads and trackers:** "Block ads and trackers" under Settings keeps pages from loading about 100,000 known hosts. It is off at first, since 9Flow gets the lists from easylist.to when you turn it on, and then every four days.
- **Another source when one fails:** mark a step as one that may fail, then split on what the page shows, and let the other path open a second site.
- **Kind to websites:** tabs open pages of one site a second apart (Settings changes that), and when a site says there were too many requests, every tab stays away for 30 seconds, then 60, then 120, before the step fails. At a CAPTCHA the flow stops and a notice says which one waits for you; 9Flow never solves or avoids one.
- **Learned once, repeated without AI:** a step that is the same every day is repeated from memory and uses no tokens. "Open the cheapest item" becomes a rule, and a step that reads a list keeps the places of its fields, such as name and price, if they give back exactly what the AI saw. The AI is asked only where no rule fits, and to write the report from those few values. Tick "Report as plain tables" under a flow to leave the AI out of that too. With "Only what changed since the last run", such a report holds only new and lost rows, and a run that finds none sends nothing. If a button is gone, or a click does not lead where it used to, the AI redoes that one step and the flow remembers the new way. After each run you see how long it took, how often the AI was called and how many tokens it used. This works for flows made of steps (`[[step]]`), which is what teaching saves; flows written as `[[agent]]` always use the AI.
- **Schedules:** open Schedule under a flow and choose times, such as `09:00, 17:30`, or every so many minutes, and the days. There you also choose what happens before steps such as buy or send: wait for you, go ahead, or refuse. Flows run while 9Flow is open, with or without a window, and the computer is awake. A time missed by up to 12 hours is made up for once. A flow never starts while its last run is still going, and never starts over after a crash.
- **In the background (Mac):** close the window and 9Flow goes on in the menu bar if a flow is scheduled. Scheduled flows run there silently. The window opens by itself, on the right tab and without taking the keyboard, only when a flow fails or needs you, for example to allow a purchase. To watch a flow instead, tick "Show the window while it runs". The menu bar icon says what is running, and can stop them or quit.
- **Start at login (Mac):** turn it on under Settings, and 9Flow starts in the menu bar when you sign in to your computer. It is off until you do. Settings also has "Keep the computer awake while a flow runs". It cannot wake a computer that sleeps, or one with its lid closed.
- **Slow or no network:** a first page that does not open is tried again for up to about a minute, then the run stops and says why, without using the AI.
- **Send the report:** under a flow made of steps, add one or more places: a folder, a webhook (Slack, Discord, n8n, Zapier, Make or your own), or an app such as Slack, Gmail or Google Sheets through [Composio](https://composio.dev). You choose the place, the channel and the recipient in 9Flow; a website or the AI cannot change them. Saving a place is your approval, so later runs send without asking. "Send a test" tries it first. If it is unclear whether a report arrived, the run says so and does not send it twice.
  - Composio is optional and a service of another company: it holds your sign-ins to those apps and sees the reports you send through it. It needs your own API key, kept in the macOS Keychain, and you connect the apps on its website.
  - Places are kept in `sends.toml`, which only your user account can read, and never in the flow file.
- **Share a flow:** open Share under a flow and save it as a `.9flow` file. Replace what differs from person to person, such as a city, with an input; the other person fills it in. The panel shows which sites the flow opens, what it types and which buttons with consequences it presses. Your sign-ins, answers, approvals, schedule and places to send to are never in the file. Read it before you give it away: it does contain your steps in your own words.
- **Add somebody else's flow:** press "Add a flow from a file", or drag the file onto the window. You see what it does before it is added. It always starts with "Ask me first".
- **Earlier runs:** each flow shows when it last ran, whether it worked, what it cost, and how many of its last ten runs worked. The full list is in `runs.jsonl`.
- **Sign-ins** are kept between starts in the `profile` folder for the main bot and in `bots/` for the others, which only your user account can open. On a Mac, 9Flow encrypts them with a key it keeps in your Keychain. macOS may ask whether 9Flow may use that key, for example after an update: choose Always Allow. If you say no, 9Flow opens without your sign-ins and leaves them untouched. Without the key, for example on another computer, they cannot be read. Reports and flows are not encrypted. Sign-ins from a session that crashed are lost, because they are saved when 9Flow quits.
- **Never twice:** if a page does not show whether a step such as buy or send worked, the run stops and tells you. It does not try again.
- **Reports** are saved as Markdown in `reports/`.
- **Languages:** English and Vietnamese, under Settings, General. You can also have it follow your computer. The AI answers in the language you write in, whatever is chosen there. To add a language, copy `lang/vi.toml`, translate the right side and add a line to `ALL` in `src/lang.rs`; `cargo test` says what is missing. Flow files, logs and what outside agents get stay English, and so may error messages of AI companies.
- **AI models:** Settings has a screen of its own, in the menu beside the address. Under AI models you choose who works for you when a flow needs a model: GPT, Claude, Gemini, Grok, DeepSeek, OpenRouter or Ollama, and which of their models. The lists come from the providers themselves. Pages an agent reads are sent to the provider you choose; with Ollama they stay on your computer.
  - **GPT** uses your ChatGPT plan, with no API key. Install the [Codex CLI](https://developers.openai.com/codex/cli), then press "Continue with ChatGPT": OpenAI's own page opens in your browser, and Codex keeps the sign-in. 9Flow shows the account and how much of the plan is used.
  - **The others** take an API key, which you can save in the macOS Keychain or set in the environment (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `XAI_API_KEY`, `DEEPSEEK_API_KEY`, `OPENROUTER_API_KEY`). Each run is billed to your account there.
  - **Ollama** needs no key. Give its models a context of 32k or more. `OLLAMA_HOST` is respected.
  - **When a limit is reached**, another provider that you choose can go on, but only before anything was done in that step. Off until you choose one.
- **Motion:** each flow is either Natural (smooth, with pauses, easy to follow) or Fast, with a speed from 0.5 to 3. Set it in the panel, or in the flow file: `motion = { style = "fast", speed = 1.5 }`. It is there for you to watch; it is not a way past bot checks.
- **You decide what needs a yes:** by default an agent asks before clicks such as buy, send or delete. Under Permissions, choose for each flow: Ask me first, Never ask (it buys and sends by itself), or Read only (it refuses those steps). When it asks, "Always in this Flow" allows that one button on that site from then on. Your choices are kept in `approvals.toml`, never in the flow file, so a flow you give away or receive does not carry them.
- **Sites:** list the sites a flow may open, or leave it empty for any public site. This decides which pages open, not where a page loads its pictures and scripts from.
- **Always the same:** agents cannot fill in passwords or card details, cannot reach your computer or local network, and stop at a CAPTCHA for you to complete.

## Use it from another agent

Agents on your computer, such as Claude Code or Codex, can use your 9Flow: list and run your flows, study a website, make a flow, test it, repair a step and schedule it. They work in the 9Flow that is running, or start one, so they share its window, your sign-ins and your decisions. Build it first with `cargo build`, then choose one way or both:

```bash
# as an MCP server
claude mcp add 9flow -- "$PWD/target/debug/9flow" mcp
codex mcp add 9flow -- "$PWD/target/debug/9flow" mcp

# from a terminal
target/debug/9flow help
```

[`skills/9flow`](skills/9flow/SKILL.md) teaches an agent how to work with it. For Claude Code, copy that folder to `~/.claude/skills/`.

- **You let them in.** The first time an agent comes, 9Flow asks you in its window. Under Settings you can let them in without asking, or let them schedule flows without asking. Agents name themselves, so a name is no proof.
- **Flows cost them nothing later:** an agent shows each step once, and 9Flow repeats it from memory. The agent's own model does the thinking, so making such a flow needs no other AI account.
- **What stays with you:** what a flow may do without asking, and where it sends its report. A flow an agent starts always asks before steps such as buy or send, even if you told 9Flow not to ask for that flow. It does use the places to send to that you chose.
- An agent needs your yes to change a flow you made. Any change takes the flow off its schedule, and an agent can only schedule a flow that has worked in a test since then. The panel shows who made a flow and who scheduled it.
- Questions such as "Click Buy now?" appear in the 9Flow window, and only you can answer them there. Some clients give up on a step after a minute. In Codex, raise `tool_timeout_sec` for this server. A step the client gave up on is dropped, even if you allow it later.
- Local addresses are blocked. To let an agent test your own site, add `--allow http://localhost:3000`. `--site example.com` limits it to that site, and `--read-only` makes it refuse steps such as buy or send. `--home FOLDER` uses other flows.
- Only programs of your own user account can come in, through a file in the `profile` folder. There is no network port.

### Planned

- **Running other agents inside 9Flow:** you connect the agents you already use and run them in the browser.
- **Windows,** and an app to download instead of building it.

## Use cases

- **Shopping:** compare products, prices, and reviews across stores, then prepare or place an order within the permissions you set
- **Lead generation:** find potential customers that match a target profile and organize them into a list
- **Market research:** collect and summarize market data, trends, and customer feedback
- **Competitor analysis:** track and compare competitors' products, pricing, and messaging
- **Software and website testing:** run through user flows, check forms and links, and report problems with the steps to reproduce them
- **Repetitive multi-tab work:** submit forms across sites, plan trips, and prepare job applications

## Known limits

Browser agents can misread complex layouts, repeat steps, or stop at a CAPTCHA. Malicious web pages can also try to take control of an agent (prompt injection). Servo is still young, so some websites may look wrong or not work. Test a new flow while you watch before you let it run by itself, especially if it sends, posts, or pays for anything.

When collecting data about people or companies, follow each site's terms and the privacy laws that apply. Test only websites and software you own or have permission to test.

## Community

9Flow is a community project, not a commercial product. Ideas, bug reports, and contributions are welcome through [GitHub Issues](https://github.com/modoro-digital/9Flow/issues) and pull requests.

## Development

9Flow uses [Rust](https://www.rust-lang.org/tools/install) and Cargo. See [Try the prototype](#try-the-prototype) to build it. Run `cargo test` and `cargo clippy` before sending a change. What was decided, tested and left open is in [docs/uss/servo-prototype.md](docs/uss/servo-prototype.md).

## License

Released under the [MIT License](LICENSE). Servo is a separate project under the [MPL 2.0](vendor/LICENSE-MPL-2.0). The four parts of it that 9Flow changes, with those changes, are in [vendor](vendor) under that license, not MIT.
