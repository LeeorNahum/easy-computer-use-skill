//! easy-computer-use: one program that is the MCP server each harness registers, the server they share, the helpers that work in
//! the apps, and the command line that installs, checks, updates and removes it all.
mod adapter;
mod call;
mod common;
mod harness;
mod helper;
mod helper_client;
mod install;
mod ipc;
mod render;
mod server;
mod sys;
mod text;
mod update;
#[cfg(windows)]
mod win;

use common::*;
use install::Report;

const HELP: &str = "Usage: easy-computer-use <command>

  install         Install or update easy-computer-use for this user from this file. Puts the program and its data in one
                  folder, and registers the tools in Claude Code, Codex and OpenCode when they are on PATH.
  check           Change nothing, and name what is missing, one line each.
  uninstall       Remove the program, every registration and the folder.
  call            Make one tool call and print its result, for a session that cannot load the tools yet, such as one that
                  began before the install. With no tool, it lists the tools and their arguments. Give each argument as
                  name=value, for example
                  easy-computer-use call list_windows
                  Switches take true or false, and a list repeats its name.
                  For arguments that hold more, put all of them in one JSON object in a file and pass --json and its path.
                  In Claude Code and Codex the calls of one session belong together. Elsewhere each is a session of its
                  own. Exit code 0 means the tool succeeded, 1 that it reported a problem, and 2 that the arguments
                  were wrong.
  mcp             Serve one agent session over standard input and output. This is what a harness registers.

Install and uninstall first let running calls finish. When they keep running, nothing changes and the command says to run
it again. An installed copy updates itself from new releases on GitHub.

Exit codes: 0 done, 1 failed (the report says what to do), 2 a wrong argument, and 75 nothing changed because calls or
another install or uninstall were still running, so run it again shortly.";

fn main() {
    // The main thread's stack is small on Windows, and one call's steps nest deep
    let run = std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(run).expect("a thread");
    std::process::exit(run.join().unwrap_or(1));
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    if args.first().is_some_and(|a| a == "helper")
        && let Some(folder) = args.iter().position(|a| a == "--state").and_then(|at| args.get(at + 1))
    {
        // Before anything asks for the folder, and while this is the only thread at work
        unsafe { std::env::set_var("ECU_STATE_DIR", folder) };
    }
    sys::keep_own_handles();
    match args.first().map_or("--help", String::as_str) {
        "mcp" => serve(adapter::run()),
        "server" => serve(server::run()),
        "helper" => helper::run(rest),
        "-h" | "--help" | "help" => print(HELP, 0),
        "-V" | "--version" | "version" => print(&format!("{NAME} {}", *VERSION), 0),
        "call" => run_call(rest),
        "install" if rest.is_empty() || rest == ["--update"] => report(block_on(install::install(!rest.is_empty())), !rest.is_empty()),
        "check" if rest.is_empty() => report(block_on(install::check()), false),
        "uninstall" if rest.is_empty() => report(block_on(install::uninstall()), false),
        command => {
            let unknown = if ["install", "check", "uninstall"].contains(&command) { rest } else { &args[..] };
            print(&format!("Unknown {}: {}. Run easy-computer-use --help for the commands.", if unknown.len() == 1 { "argument" } else { "arguments" }, unknown.join(" ")), 2)
        }
    }
}

/// Everything asynchronous runs on this one thread
fn block_on<T>(run: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    tokio::task::LocalSet::new().block_on(&runtime, run)
}
/// A part that runs until what it serves goes away. Whichever part starts first after a crash puts back what a helper had
/// changed on the desktop.
fn serve(run: impl Future<Output = ()>) -> i32 {
    // A fault goes to the log, where the next look at it starts
    std::panic::set_hook(Box::new(|fault| log!("fault: {fault}")));
    // A harness starts it in a folder of its choice, which could then not be removed for as long as it runs
    let _ = std::env::set_current_dir(home());
    #[cfg(windows)]
    win::see_real_pixels(); // before a window or the pointer goes back to a place
    helper::put_back();
    block_on(run);
    0
}

fn print(text: &str, code: i32) -> i32 {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{text}");
    code
}

fn report(report: Report, update: bool) -> i32 {
    // An automatic update writes to update.log, where each run is dated
    let stamp = if update { format!("{} ", iso(now_ms())) } else { String::new() };
    let lines: Vec<String> = report.lines.iter().map(|line| format!("{stamp}{line}")).collect();
    print(&lines.join("\n"), if report.ok { 0 } else if report.deferred { update::DEFERRED } else { 1 })
}

fn run_call(args: &[String]) -> i32 {
    let Some((tool, pairs)) = args.split_first() else { return print(&call::catalog(), 0) };
    match call::arguments(tool, pairs) {
        Err(problem) => print(&format!("{problem} Run easy-computer-use --help for how call takes arguments."), 2),
        Ok(args) => {
            let (ok, text) = block_on(call::call(tool, &args));
            print(&text, i32::from(!ok))
        }
    }
}
