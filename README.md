# Easy Computer Use

An Agent Skill and tool that lets any AI agent work the apps on your Windows PC, the way you would.

Ask your agent to change a setting, fill in a form in a desktop app, answer a dialog, export a file from a program that has no command line, or tell you what a window says. It reads the window's text and controls, acts on them, and tells you what changed.

- **Your real apps.** Any window that is open, and any app you can start.
- **Out of your way.** Most work happens in windows that stay behind the others or minimized, without your mouse or keyboard. Some apps need the real ones, and a covered Chrome window has to be in front. Then the window comes forward for a moment and goes back.
- **Many agents at once.** Each can work in its own window at the same time.
- **Any agent.** Claude Code, Codex and OpenCode are set up for you. Everything else that speaks MCP can use it too.

For web pages in Chrome, see its sibling, [Easy Browser Use](https://github.com/LeeorNahum/easy-browser-use-skill).

Know this before you install it: agents can do in your apps what you can do there, typing passwords included. Install it for agents you trust.

## Install

Give your agent the skill and ask it to set up Easy Computer Use, or run one line yourself in PowerShell:

```powershell
irm https://raw.githubusercontent.com/LeeorNahum/easy-computer-use-skill/main/install.ps1 | iex
```

Then ask your agent which windows are open.

It is one small program for Windows 10 and 11, tested on Windows 11, and needs no administrator rights.

## Good to know

- The install registers the tools in Codex so that Codex runs them without asking for approval each time. In Claude Code and OpenCode it changes nothing about approval.
- The program runs on your computer and makes one kind of request of its own: it checks this repository for a new release every few hours and installs it by itself. What an agent reads or pictures in a window goes to that agent, and so to the company that runs its model.
- When an app needs the real mouse and keyboard, the program first waits until you have paused, and stops when you start again.
- While an agent works in a covered Chrome window, or in an app that needs the real mouse and keyboard, that window can be in front for about half a second with each step, and sometimes longer. A click or key of yours in that moment can go into it, and a menu or drop-down list you have open can close.
- After some clicks in a covered window, that window can stay over others of yours.
- The program keeps what a password field holds out of its answers and logs.
- Some windows run as administrator, such as many installers. When an agent works in one, Windows may ask you for permission first, depending on your settings.
- Agents can work only while you are signed in and the screen is unlocked.
- To remove it, ask your agent, or follow [Setup](references/setup.md#uninstall).

## What is in here

| Part | What it is |
| --- | --- |
| [SKILL.md](SKILL.md) | What an agent reads to work well on the desktop |
| [references/setup.md](references/setup.md) | Install, updates, repair and uninstall, for agents and people |
| [program/](program) | The program behind the tools |
| [tests/](tests) | Tests on test windows and real apps |
| [AGENTS.md](AGENTS.md) | Notes for whoever changes it |
| [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) | The libraries the program is built with |
