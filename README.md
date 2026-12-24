# 9Agent

A free, open-source AI browser for macOS and Windows, written in Rust and built for the community. Describe a goal in plain language; 9Agent plans the steps, works across websites and apps, and returns the result.

> **Status:** just started. This repository has no source code or installable build yet. The features below are design goals and do not work today.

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

9Agent uses [Rust](https://www.rust-lang.org/tools/install) and Cargo. Build instructions will be added with the first source code.

## License

Released under the [MIT License](LICENSE).
