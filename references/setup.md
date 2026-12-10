# Setup

Install the server once per machine with uv. It lives in its own environment under uv's tool directory and `windows-mcp` goes on the PATH, so no launch builds anything:

```text
uv tool install windows-mcp
```

Then register the installed command, once per machine, at user scope:

```text
claude mcp add --scope user windows-mcp -- windows-mcp serve
codex mcp add windows-mcp -- windows-mcp serve
```

Any other harness takes the same stdio command, `windows-mcp` with the argument `serve`.

`uv tool install` prints a warning when its executable directory is not on the PATH. Run `uv tool update-shell` and open a new terminal. A harness that does not inherit the PATH takes the full path to `windows-mcp.exe` as its command, which `uv tool dir --bin` locates.

## Updating

```text
uv tool upgrade windows-mcp
```

Restart the harness afterward so it launches the new version.
