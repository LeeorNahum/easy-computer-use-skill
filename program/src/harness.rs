//! Registering the tools with Claude Code, Codex and OpenCode, through each one's own command
use crate::{common::*, ipc::ms, sys};
use serde_json::Value;
use std::{path::PathBuf, process::Command};

const CLAUDE: &str = "Claude Code";
const CODEX: &str = "Codex";
const OPENCODE: &str = "OpenCode";
const APPROVED: &str = " Codex runs this server's tools without asking for approval.";
const APPROVAL: &str = r#"default_tools_approval_mode = "approve""#;

async fn cli(name: &str, args: &[&str]) -> Option<sys::Ran> {
    let file = sys::find_on_path(name)?;
    let batch = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    #[allow(unused_mut)]
    let mut command;
    // An npm shim runs through cmd.exe, which takes the whole line quoted once more
    #[cfg(windows)]
    if batch {
        use std::os::windows::process::CommandExt;
        let quote = |a: &str| if a.contains(|c: char| c.is_whitespace() || "&|<>^()".contains(c)) { format!("\"{a}\"") } else { a.to_string() };
        let line: Vec<String> = std::iter::once(file.to_string_lossy().as_ref()).chain(args.iter().copied()).map(quote).collect();
        command = Command::new(sys::system32("cmd.exe"));
        command.raw_arg(format!("/d /s /c \"{}\"", line.join(" ")));
    } else {
        command = Command::new(&file);
        command.args(args);
    }
    #[cfg(not(windows))]
    {
        let _ = batch;
        command = Command::new(&file);
        command.args(args);
    }
    // A neutral working folder, so a harness's command never treats the caller's folder as its project
    command.current_dir(if STATE.exists() { STATE.clone() } else { std::env::temp_dir() });
    Some(sys::run(command, ms(60_000)).await)
}

fn installed() -> String {
    INSTALLED.to_string_lossy().into_owned()
}
fn codex_config() -> PathBuf {
    var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("config.toml")
}

/// Whether Claude Code's registration starts the installed copy. None without Claude Code.
async fn claude_points() -> Option<bool> {
    let found = cli("claude", &["mcp", "get", NAME]).await?;
    Some(found.ok && found.out.to_lowercase().contains(&installed().to_lowercase()))
}
async fn codex_points() -> Option<bool> {
    let found = cli("codex", &["mcp", "get", NAME, "--json"]).await?;
    let server: Value = serde_json::from_str(&found.out).unwrap_or(Value::Null);
    let transport = &server["transport"];
    let ours = transport["command"].as_str().is_some_and(|c| same_path(std::path::Path::new(c), &INSTALLED)) && transport["args"] == serde_json::json!(["mcp"]);
    Some(found.ok && ours && codex_approved(&std::fs::read_to_string(codex_config()).unwrap_or_default()))
}

async fn register_claude() -> Result<(), String> {
    let _ = cli("claude", &["mcp", "remove", "--scope", "user", NAME]).await; // a registration that points elsewhere
    let added = cli("claude", &["mcp", "add", "--scope", "user", NAME, "--", &installed(), "mcp"]).await.ok_or("claude is gone")?;
    if !added.ok {
        return Err(format!("claude mcp add failed: {}", added.said()));
    }
    if claude_points().await != Some(true) {
        return Err(format!("Claude Code still lists another {NAME} server, from a project or local registration. Check claude mcp get {NAME}."));
    }
    Ok(())
}
async fn register_codex() -> Result<(), String> {
    // Adding replaces the whole table, so the approval line is written after it
    let added = cli("codex", &["mcp", "add", NAME, "--", &installed(), "mcp"]).await.ok_or("codex is gone")?;
    if !added.ok {
        return Err(format!("codex mcp add failed: {}", added.said()));
    }
    let file = codex_config();
    let text = std::fs::read_to_string(&file).map_err(|error| format!("{} could not be read: {error}", file.display()))?;
    let edited = approve_in_codex(&text).ok_or_else(|| format!("codex mcp add wrote no [mcp_servers.{NAME}] table to {}.", file.display()))?;
    if edited != text {
        write_whole(&file, edited.as_bytes()).map_err(|error| format!("{} could not be written: {error}", file.display()))?;
    }
    Ok(())
}

/// Registers the installed copy with each harness on PATH: what was done, and what failed
pub async fn register_all() -> (Vec<String>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    let mut note = |label: &str, points: bool, result: Result<(), String>, approval: &str| match (points, result) {
        (true, _) => done.push(format!("{label} already uses the installed copy.{approval}")),
        (false, Ok(())) => done.push(format!("Registered the tools in {label}.{approval}")),
        (false, Err(why)) => failed.push(format!("{label}: {why}")),
    };
    if let Some(points) = claude_points().await {
        note(CLAUDE, points, if points { Ok(()) } else { register_claude().await }, "");
    }
    if let Some(points) = codex_points().await {
        note(CODEX, points, if points { Ok(()) } else { register_codex().await }, APPROVED);
    }
    if let Some(points) = opencode_points().await {
        note(OPENCODE, points, if points { Ok(()) } else { register_opencode().await }, "");
    }
    (done, failed)
}

/// What is wrong with each harness's registration, one line each
pub async fn problems() -> Vec<String> {
    let mut missing = Vec::new();
    if claude_points().await == Some(false) {
        missing.push(format!("Claude Code is not registered to use {}.", installed()));
    }
    if codex_points().await == Some(false) {
        missing.push(format!("Codex is not registered to use {} with its tools approved.", installed()));
    }
    if opencode_points().await == Some(false) {
        missing.push(format!("OpenCode is not registered to use {}.", installed()));
    }
    missing
}

pub async fn remove_all() -> (Vec<String>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (label, name, get, remove) in [
        (CLAUDE, "claude", vec!["mcp", "get", NAME], vec!["mcp", "remove", "--scope", "user", NAME]),
        (CODEX, "codex", vec!["mcp", "get", NAME, "--json"], vec!["mcp", "remove", NAME]),
    ] {
        if !cli(name, &get).await.is_some_and(|r| r.ok) {
            continue;
        }
        match cli(name, &remove).await {
            Some(r) if r.ok => done.push(format!("Removed the tools from {label}.")),
            Some(r) => failed.push(format!("{label}: {name} mcp remove failed: {}", r.said())),
            None => {}
        }
    }
    if opencode_server().is_some() {
        match forget_in_opencode() {
            Ok(()) => done.push(format!("Removed the tools from {OPENCODE}.")),
            Err(why) => failed.push(format!("{OPENCODE}: {why}")),
        }
    }
    (done, failed)
}

// ---------- OpenCode, whose command adds a server and has none to remove one ----------

fn opencode_config() -> PathBuf {
    let folder = var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("opencode");
    ["opencode.jsonc", "opencode.json"].iter().map(|name| folder.join(name)).find(|file| file.exists()).unwrap_or_else(|| folder.join("opencode.json"))
}
/// The table of servers in its settings. Its first version keeps them one level higher.
fn opencode_servers(settings: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    let place = if settings["mcp"]["servers"].is_object() { "/mcp/servers" } else { "/mcp" };
    settings.pointer_mut(place)?.as_object_mut()
}
/// JSON as people write it, with comments and a comma after the last item
fn without_comments(text: &str) -> String {
    let (mut out, mut rest, mut quoted) = (String::new(), text.trim_start_matches('\u{feff}').chars().peekable(), false);
    while let Some(c) = rest.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(rest.next());
                continue;
            }
            '"' => quoted = !quoted,
            '/' if !quoted && rest.peek() == Some(&'/') => {
                while rest.peek().is_some_and(|c| *c != '\n') {
                    rest.next();
                }
                continue;
            }
            '/' if !quoted && rest.peek() == Some(&'*') => {
                let mut last = ' ';
                rest.next();
                for c in rest.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                continue;
            }
            '}' | ']' if !quoted => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
            }
            _ => {}
        }
        out.push(c);
    }
    out
}
/// What it starts under this name, when anything
fn opencode_server() -> Option<Value> {
    let mut settings = serde_json::from_str(&without_comments(&std::fs::read_to_string(opencode_config()).ok()?)).ok()?;
    opencode_servers(&mut settings)?.get(NAME).cloned()
}
async fn opencode_points() -> Option<bool> {
    sys::find_on_path("opencode")?;
    let command = opencode_server().map(|server| server["command"].clone()).unwrap_or(Value::Null);
    Some(command[0].as_str().is_some_and(|c| same_path(std::path::Path::new(c), &INSTALLED)) && command[1] == "mcp")
}
async fn register_opencode() -> Result<(), String> {
    if opencode_server().is_some() {
        forget_in_opencode()?; // one that points elsewhere
    }
    let added = cli("opencode", &["mcp", "add", NAME, "--global", "--", &installed(), "mcp"]).await.ok_or("opencode is gone")?;
    if opencode_points().await == Some(true) { Ok(()) } else { Err(format!("opencode mcp add did not register it: {}", added.said())) }
}
/// Takes this one server out of the settings and leaves the rest of them as they are
fn forget_in_opencode() -> Result<(), String> {
    let file = opencode_config();
    let mut settings = read_json(&file).ok_or_else(|| format!("{} could not be read as JSON, so take {NAME} out of it by hand.", file.display()))?;
    if let Some(servers) = opencode_servers(&mut settings) {
        servers.shift_remove(NAME);
    }
    write_json(&file, &settings).map_err(|error| format!("{} could not be written: {error}", file.display()))
}

// ---------- the approval line in Codex's config ----------

/// The lines of the [mcp_servers.easy-computer-use] table, from its header to the next table header
fn server_table(lines: &[&str]) -> Option<(usize, usize)> {
    let is_header = |line: &str| {
        let Some(rest) = line.trim_start().strip_prefix('[') else { return false };
        let Some((name, after)) = rest.split_once(']') else { return false };
        let after = after.trim();
        let mut parts = name.splitn(2, '.').map(str::trim);
        parts.next() == Some("mcp_servers") && parts.next().is_some_and(|n| n.trim_matches(['"', '\'']) == NAME) && (after.is_empty() || after.starts_with('#'))
    };
    let start = lines.iter().position(|l| is_header(l))?;
    let end = lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |n| start + 1 + n);
    Some((start, end))
}
fn split(text: &str) -> Vec<&str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}
fn sets_approval(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix("default_tools_approval_mode")?.trim_start().strip_prefix('=').map(str::trim)
}

/// Codex runs this server's tools without asking when its table says so. Sets that one line in the table and leaves every
/// other line of the file as it was. None when the file has no such table.
fn approve_in_codex(text: &str) -> Option<String> {
    let lines = split(text);
    let (start, end) = server_table(&lines)?;
    let mut body: Vec<&str> = lines[start + 1..end].iter().copied().filter(|l| sets_approval(l).is_none()).collect();
    let last = body.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |at| at + 1);
    body.insert(last, APPROVAL);
    let all: Vec<&str> = lines[..=start].iter().chain(&body).chain(&lines[end..]).copied().collect();
    Some(all.join(if text.contains("\r\n") { "\r\n" } else { "\n" }))
}
fn codex_approved(text: &str) -> bool {
    let lines = split(text);
    server_table(&lines).is_some_and(|(start, end)| lines[start + 1..end].iter().filter_map(|l| sets_approval(l)).any(|v| v.starts_with("\"approve\"") || v.starts_with("'approve'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_with_comments_are_read() {
        let text = "\u{feff}{ // mine\n \"a\": \"http://x/*y*/\", /* two\nlines */ \"b\": [1, 2,],\n \"c\": \"\\\"//\\\\\", }";
        assert_eq!(serde_json::from_str::<Value>(&without_comments(text)).unwrap(), serde_json::json!({ "a": "http://x/*y*/", "b": [1, 2], "c": "\"//\\" }));
    }

    #[test]
    fn the_approval_line_goes_into_its_servers_table_only_once_and_keeps_line_endings() {
        let text = "[mcp_servers.easy-computer-use]\r\ncommand = \"x\"\r\nargs = ['mcp']\r\n\r\n[mcp_servers.other]\r\ndefault_tools_approval_mode = \"prompt\"\r\n";
        let set = approve_in_codex(text).unwrap();
        assert_eq!(set, "[mcp_servers.easy-computer-use]\r\ncommand = \"x\"\r\nargs = ['mcp']\r\ndefault_tools_approval_mode = \"approve\"\r\n\r\n[mcp_servers.other]\r\ndefault_tools_approval_mode = \"prompt\"\r\n");
        assert_eq!(approve_in_codex(&set).unwrap(), set);
        assert!(codex_approved(&set) && !codex_approved(text));
        let quoted = "[mcp_servers.\"easy-computer-use\"] # browser\ndefault_tools_approval_mode = \"writes\"\ncommand = \"x\"\n[mcp_servers.\"easy-computer-use\".tools.x]\napproval_mode = \"prompt\"";
        assert_eq!(
            approve_in_codex(quoted).unwrap(),
            "[mcp_servers.\"easy-computer-use\"] # browser\ncommand = \"x\"\ndefault_tools_approval_mode = \"approve\"\n[mcp_servers.\"easy-computer-use\".tools.x]\napproval_mode = \"prompt\""
        );
        assert_eq!(approve_in_codex("[mcp_servers.other]\ncommand = \"x\"\n"), None);
    }
}
