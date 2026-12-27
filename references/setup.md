# Setup

Easy Computer Use is one program. It installs for the current user, without administrator rights, and needs nothing else.

| System | Processor | State |
| --- | --- | --- |
| Windows 10 and 11 | x64 | Tested on Windows 11 |
| Windows 11 | arm64 | Untested |

## Install

Know this before you run it: the install registers the tools in Codex so that Codex runs them without asking for approval each time. In Claude Code and OpenCode it changes nothing about approval.

In PowerShell:

```powershell
irm https://raw.githubusercontent.com/LeeorNahum/easy-computer-use-skill/main/install.ps1 | iex
```

This downloads the program from the latest release, checks it against the release's checksums, and registers the tools in Claude Code, Codex and OpenCode when their commands are on PATH. Running it again is safe. It ends with a short report that names what is left.

Versions of this skill before 3.0 used another server, `windows-mcp`, and the install leaves that registered. Once the new tools work, remove it in Claude Code with `claude mcp remove --scope user windows-mcp` and in Codex with `codex mcp remove windows-mcp`, unless something else still uses it.

### Use it right away

Reload the tools in the harness or start a new session. The session that ran the install can make its calls from the shell until then:

```powershell
$ecu = "$env:LOCALAPPDATA\easy-computer-use\app\easy-computer-use.exe"
& $ecu call list_windows
& $ecu call read_window window=w12
& $ecu call click ref=e14
```

`call` alone lists every tool and its arguments. Each argument is `name=value`, switches take `true` or `false`, and a list repeats its name. For more, such as `fill`'s fields, write all the arguments as one JSON object in a file and pass `--json` and its path: `& $ecu call fill --json fill.json`, where the file holds `{"fields": [{"ref": "e3", "value": "Ada"}]}`. A call exits with 0 when the tool ran, 1 when it refused or failed and 2 when an argument was wrong. Read the answer after a 0 as well, since it says what really changed. A reference from one call works in the next, within about ten minutes. In Claude Code and Codex, the calls of one session belong together, so `list_windows` knows which windows they opened.

When `list_windows` shows the open windows, the setup works.

Any other MCP client runs the same program with the argument `mcp`, over standard input and output.

## Updates

The installed copy checks this repository's releases every few hours and installs a new one once no call is running. Open sessions reconnect by themselves, and new tools show up in sessions started after it. When an update fails, the version that worked stays, and `check`, under [Check and repair](#check-and-repair), says why.

To update now, run the install line again.

## Check and repair

```powershell
& "$env:LOCALAPPDATA\easy-computer-use\app\easy-computer-use.exe" check
```

This changes nothing and names what is missing, one line each.

| What is wrong | What fixes it |
| --- | --- |
| The tools are missing in the harness | Run the install line, then reload the tools. Use `call` meanwhile |
| Nothing on the desktop can be seen or worked | See whether the screen is locked. Agents can work again once somebody unlocks it |
| The calls fail or time out | `status` gives the reason. `server.log` and `helper.log` in `%LOCALAPPDATA%\easy-computer-use` have the details |

## Uninstall

```powershell
& "$env:LOCALAPPDATA\easy-computer-use\app\easy-computer-use.exe" uninstall
```

It lets running calls finish, then removes the registrations, the program and its folder. The report names anything that is left.
