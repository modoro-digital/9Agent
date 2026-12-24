# 9Flow

**Teach your browser once, run it every day.**

9Flow is a free, open-source browser for automating work on websites, written in Rust and built for the community. Show it a task once, save the steps as a flow, and run that flow again whenever you need it. Its mission is to turn manual steps into automatic, accurate ones, and to use fewer AI tokens on later runs.

9Flow was previously named 9Agent.

> **Status:** early development. There is no installable release, and this branch has no source code yet. An early macOS prototype is on the [`claude/servo-prototype`](https://github.com/modoro-digital/9Agent/tree/claude/servo-prototype) branch. The sections below describe the goals for macOS and Windows; not all of them work today.

## How it is meant to work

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

## Working with other agents

9Flow is meant to work on its own and as a tool for other agents:

- **Controlled by other agents:** an external agent uses 9Flow as its browser through [MCP](https://modelcontextprotocol.io) or a command line, to research a website or to create, test, run, and schedule flows.
- **Running other agents inside 9Flow:** you connect the agents you already use and run them in the browser.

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

9Flow is a community project, not a commercial product. Ideas, bug reports, and contributions are welcome through [GitHub Issues](https://github.com/modoro-digital/9Agent/issues) and pull requests.

## Development

9Flow uses [Rust](https://www.rust-lang.org/tools/install) and Cargo. Build instructions are in the prototype branch's README and will move here with the source code.

## License

Released under the [MIT License](LICENSE). Servo is a separate project under the [MPL 2.0](https://github.com/servo/servo/blob/main/LICENSE).
