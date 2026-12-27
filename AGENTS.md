# Maintaining easy-computer-use

Two parts work together: the program behind the tools, and the words agents read. The program began as a copy of Easy Browser Use's, and the two share nothing at run time except one named lock.

## Where things live

- `SKILL.md` holds what an agent needs across calls. `references/setup.md` covers install, updates, repair and uninstall for an agent that has only the instructions. `README.md` is for a person. Keep setup detail out of the skill body.
- `program/text/tools.json` is the tool catalog, and `program/text/messages.json` every error and phrase. `program/src/render.rs` turns results into text with those phrases. An agent may see just one tool, so the rule that changes its use stands in its own description too.
- `program/src/server/` is the one server per user: window ids, references, turns, what an agent hears. It never calls into another program itself.
- `program/src/helper/` does what can hang in somebody else's program, one process for each app, and one that owns the front window and the real mouse and keyboard. The server can end any of them.
- Every source file starts with what it is for. `main.rs` lists the commands.

## The user's decisions

- The skill teaches the tool and routes no task away from it. It carries no approval step, allow-list or limit on what the user may ask for, and no line that hands work back while a way is left. Name the next way instead.
- It comes before a harness's own desktop control, as Easy Browser Use does for the browser.
- It tells agents to do a step on the PC themselves.
- Working without the front window, the mouse or the keyboard is a means. It lets agents work side by side, and it is quicker. It is never a reason to leave something undone.

## What must hold

### Results are true

- Say what was seen, never what was asked for. Where nobody looked, say that it could not be seen.
- No action is ever repeated by the tool. Another way follows only when nothing was sent, or when the action sets something that can be read back. After any other click or key it stops and says "unsure".
- "Done" needs a sign from the very thing that was acted on: the control or whatever took the keys changed, the focus moved, a window opened or closed, or what was typed stands somewhere it did not before. A change elsewhere can have come by itself, as a clock does. It is told as seen elsewhere and proves nothing. A click that is known to have reached its control is done once, whatever came of it. `judge` in `server/acting.rs` is the one place that decides this, and the helpers only report what they saw.
- Where a window is only a picture, a click, a key or a scroll is judged by whether that picture changed. Text stays unsure there.
- An app can show the result of an action a moment later. A box that does not show its tick yet is not pressed again.
- An error names the reason and what to try next, on one line. An old reference that now fits something else names the new one.
- What a password field holds stays out of results, errors and logs, also where the app shows it elsewhere.

### Nothing acts on the wrong thing

- Every act goes through one gate, `helper/gate.rs`: by UI Automation, by message and with the real mouse and keyboard, both ends of a drag, and each step of `run_steps`. Whatever sends something demands a `Pass`, which only the gate makes, so a way that leaves it out does not compile. Put a new question there and nowhere else.
- A reference stays with its control only while everything that can be read in its row stays the same, its own row included. A control that is there more than once outside of any row is known by what stands around it. When in doubt it is refused, which costs a read. The wrong row can cost somebody's data. Another control takes its place only when everything about both matches and each was the only one.
- A number that was given for a reference, a window, the rest of a read or a wait is never given again, also not after the server started anew.
- A point belongs to the last screenshot of a window, and is refused once the window moved.
- A line break in text is never sent as Enter, since Enter sends a message in many apps. It goes out as Shift+Enter. A page's field for one line would send its form on that too, so such text is refused there. A terminal runs each line, and the tool's text says so.

### Nobody is disturbed

- Take the front, the mouse and the keyboard only where nothing else reaches, for a moment, and give them back. Wait until a person has paused, and stop when they start.
- An app that comes forward by itself loses the front again at once.
- Everything changed about a window is on record on disk first, so that a crash can be undone.
- Never overwrite the clipboard to type.
- Leave the windows alone that Easy Browser Use holds for agents. They are Chrome's, and hidden or fully transparent.

## How each kind of window is reached

| Kind | Ways |
| --- | --- |
| Classic, Windows Forms | UI Automation, then messages. Buttons, boxes and lists take their own messages, so that the app hears of the change and no dialog holds the call |
| WPF, Terminal, Store apps | UI Automation. They take no mouse or key messages, so the rest needs the real mouse and keyboard |
| Chromium and apps built on it | UI Automation and messages while the window is out of sight on top, since a covered page is not drawn and takes nothing. A wheel message never arrives |
| Chrome's own windows | Never put out of sight, since Easy Browser Use may hold them. A covered one comes to the front for a moment, and the action is done there. A covered page takes an action seconds late and shows it even later |
| Minimized windows | Out of sight like covered ones. WPF is worked while it stays minimized. For the real mouse a window is restored first and minimized again afterward |
| Menus | A classic menu bar takes the command itself. Others are opened step by step |

`helper/way.rs` holds the choice. Test a change to it on every kind, covered and minimized, with the watcher running.

## Traps

- UI Automation can report success for a press that did nothing, and a control can show a change its app never heard of. Only the app's own log proves an action.
- A press through UI Automation can hold the app until the dialog it opened is closed, and then nothing can read that dialog.
- A covered classic button ignores mouse messages, since it looks up which window is under the pointer.
- A Chromium page drops keys while its window counts as inactive after it was active, and always when it was minimized. It is told that it is active before a key. Told otherwise right after, it closes the menu the key opened, so a covered page is told 15 seconds later, and a minimized one at the end of the step. During that time a page can act as if somebody were there, such as marking a message as read. So only a key or text that an agent sends may start it, never a read, a wait, a picture, a click or a scroll.
- Giving a control of a page the focus can bring its window to the front for a moment, and what is sent meanwhile is lost. So the page is told first that it is active, and the text waits. A field is clicked only when it never takes the focus, and never when something lies on top of it.
- A WPF field can hand its text to the app only when it loses the focus. So the field gets the focus before it is filled, and a button before it is pressed. WPF can also go on answering for a control that was taken out of its window.
- An app acts on the row that is chosen, not on the one that has the focus. A row is chosen before a key goes to it.
- What an app shows under the pointer goes when the pointer does, and a page drops a pretended pointer at once. So pointing takes the real one, and leaves it there with the window in front until the next action in that window. That ends after some seconds, when somebody else needs the front, and at once when a person uses the mouse or keyboard. The front and the pointer from before stay on record on disk all the while.
- Windows names no part under a point of a window that lets the pointer through, so the part is looked up by its place.
- The content of a Store app is a window of its own that comes after the frame and leaves it when the frame is minimized. It counts as a part of the frame's window, while a dialog, which hangs under its owner in the same way, does not.
- A click by a point, a key or a scroll that changes nothing readable takes two seconds more outside of Chromium, since the window's picture is watched that long. That is no hang.
- Two single clicks at one place within the double-click time are a double click, so the second one waits.
- Apps ask Windows whether Control or Shift is down, not the message. For a posted shortcut the helper shares the app's keyboard state for a moment.
- Chromium gives a whole page in one call, many times quicker than piece by piece. Elsewhere that is no quicker, and an app whose list of children never ends would hang in it.
- An app can go on answering for a control it took out, as one that is disabled and says nothing else about itself. That counts as gone.
- After real input the program sends a key that no keyboard has, and sees by it whether the app has worked off what came before. A window that waits for any key hears it.
- Rows of a classic list have no id of their own, so theirs is made from the list's id and their place.
- Keep the process ids of what a test starts. A window title is not enough to end something by.

## Tests

They need Node.js, and Windows for those on the desktop. Build the program first, with `cargo build` in `program/`.

| Command | What it covers |
| --- | --- |
| `cargo test`, in `program/` | The program's own parts, and that every tool and phrase has its words |
| `node --test tests/program/` | The program with stand-ins for its helpers |
| `node --test --test-concurrency=1 tests/desktop/` | Test windows of each kind that log what truly reached them, covered by another window. `gate.test.mjs` holds the table of what must not happen against every way to do it. A new way gets a column there, and a new fault a row. `front.test.mjs` holds who has the front after every way, and that whatever a step changed goes back however it ends |
| `node tests/desktop/app.mjs <app> <file of calls>` | Tool calls to a real app in a window of its own, with a watcher |

Those on the desktop share one screen, one mouse and one front window, so run them one at a time. The other `.mjs` files there are run one by one with `node`, and the first lines of each say what it shows. Only `desk.mjs` and `apps.mjs` are parts the others share.

The tests need the debug build, since what they look at windows with and the older versions they play exist only there. `ECU_PROGRAM` names another debug build than the one in `program/target`.

Give each test its own state folder and pipe name, so none meets the installed copy. Leave no process, window or folder behind. A copy of T3 Code writes its command into the user's real PATH, so its test takes that out again.

A test proves nothing about a covered window unless another one really has the front, and a cover that always stays on top keeps a page from being drawn even in front.

## Writing

- State facts and the order to do things in. Avoid em dashes, en dashes and semicolons that join sentences.
- Keep dates, measurements, machine paths, real window titles and test stories out of what agents read.
- Compare tool text with the schemas and with real answers, failures included.

## Releases

- `metadata.version` in `SKILL.md` and `version` in `program/Cargo.toml` are the same number.
- Both programs are built on one Windows computer, in Git Bash. It needs:
  - [rustup](https://rustup.rs) with the stable toolchain `stable-x86_64-pc-windows-gnullvm` as the default, and `rustup target add aarch64-pc-windows-gnullvm`.
  - [llvm-mingw](https://github.com/mstorsjo/llvm-mingw/releases) (ucrt, x86_64), with its `bin` on PATH, which links both.
- `CARGO_TARGET_DIR=<a folder outside the repository> program/release.sh <folder for the files>` builds both and writes `SHA256SUMS`. With a target name after the folder it builds only that one.
- Publish the release `v<version>` with its two programs and `SHA256SUMS`, download them again and compare, and only then move `main`. Installed copies take the latest release, and `install.ps1` takes it too. RemoteSkill serves the instructions from `main`.
- `THIRD_PARTY_NOTICES.md` names every library in the program with its license, and has to name anything taken from another project. Bring it up to date when `program/Cargo.lock` or the Rust toolchain changes.
- Run the skill-forge validator on a copy of the repository named `easy-computer-use`.
