# 9Agent

A free, open-source AI browser for macOS and Windows, written in Rust and built for the community. Describe a goal in plain language; 9Agent plans the steps, works across websites and apps, and returns the result.

> **Status:** early prototype, macOS only so far, built from source. See [Try the prototype](#try-the-prototype) for what exists; the planned features below are design goals.

## Try the prototype

9Agent is its own browser on [Servo](https://servo.org), a web engine written mainly in Rust. It does not use Chromium. Servo is still young, so some websites look wrong or do not work.

You need [Rust](https://www.rust-lang.org/tools/install), Xcode and CMake. The first build compiles the whole engine and takes a while.

```bash
cargo run -- --run flows/demo.toml   # three scripted agents, no API key needed
cargo run                            # the browser; run flows from the panel on the right
```

- **Flows** are files in `flows/`: a start page and steps in plain words for each agent. Agents in one flow work at the same time, each in its own tab with its own cursor.
- **Reports** are saved as Markdown in `reports/`.
- **Model:** flows with steps use Claude. Enter your API key under Model in the panel, or set `ANTHROPIC_API_KEY`. Each run is billed to your account, and the pages an agent reads are sent to the model.
- **You stay in charge:** an agent asks before clicks such as buy, send or delete, cannot fill in passwords or card details, and stops at a CAPTCHA for you to complete. Google Search sometimes shows one.

## Planned features

- **Deep Action:** breaks a goal into steps and carries them out on websites and in apps, such as clicking, filling in forms, scheduling, and posting. Tasks can run in a separate window.
- **Deep Search:** gathers information from public pages and from accounts the user is signed in to (X, Reddit, email, CRM), then compiles it into a report.
- **Local memory:** stores data on the user's device by default and encrypts login credentials.

## Working with other agents (planned)

9Agent is meant to be an open tool in a wider agent ecosystem, not only a standalone browser. Two modes are planned:

- **Controlled by other agents:** an external agent uses 9Agent as its browser, sending it goals or individual actions and receiving the results.
- **Running other agents inside 9Agent:** users connect the agents they already use and run them directly in the browser.

The integration protocol has not been chosen yet. In both modes, the user should decide which agents get access, which sites and accounts they can use, and which actions need approval.

## Use cases

- **Shopping:** compare products, prices, and reviews across stores, then prepare an order for the user to approve
- **Lead generation:** find potential customers that match a target profile and organize them into a list
- **Market research:** collect and summarize market data, trends, and customer feedback
- **Competitor analysis:** track and compare competitors' products, pricing, and messaging
- **Software and website testing:** run through user flows, check forms and links, and report problems with the steps to reproduce them
- **Repetitive multi-tab work:** submit forms across sites, plan trips, and prepare job applications

## Known limits

Browser agents can misread complex layouts, repeat steps, or stop at a CAPTCHA. Malicious web pages can also try to take control of an agent (prompt injection). Supervise the agent while it runs, especially before it sends, posts, or pays for anything.

When collecting data about people or companies, follow each site's terms and the privacy laws that apply. Test only websites and software you own or have permission to test.

## Community

9Agent is a community project, not a commercial product. Ideas, bug reports, and contributions are welcome through [GitHub Issues](https://github.com/modoro-digital/9Agent/issues) and pull requests.

## Development

9Agent uses [Rust](https://www.rust-lang.org/tools/install) and Cargo. Run `cargo test` and `cargo clippy` before sending a change.

## License

Released under the [MIT License](LICENSE). Servo is a separate project under the [MPL 2.0](https://github.com/servo/servo/blob/main/LICENSE).
