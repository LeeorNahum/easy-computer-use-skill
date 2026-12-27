//! What differs between Windows, macOS and Linux: processes, and replacing a running program.
use crate::common::*;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{Diagnostics::ToolHelp::*, LibraryLoader::*, Threading::*},
    },
    core::{PCWSTR, PWSTR, s, w},
};

#[cfg(windows)]
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain([0]).collect()
}
#[cfg(windows)]
fn win_error(error: windows::core::Error) -> io::Error {
    match WIN32_ERROR::from_error(&error) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => io::Error::other(error.message()),
    }
}

// ---------- processes ----------

/// The account's name from the system itself, so a harness that trims the environment still finds the same server
pub fn user_name() -> String {
    #[cfg(windows)]
    {
        let mut buffer = [0u16; 257];
        let mut length = buffer.len() as u32;
        if unsafe { windows::Win32::System::WindowsProgramming::GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &mut length) }.is_ok() && length > 1 {
            return String::from_utf16_lossy(&buffer[..length as usize - 1]);
        }
    }
    var("USERNAME").or_else(|| var("USER")).unwrap_or_else(|| "user".into())
}

/// Keeps this process's own input and output from being inherited by the programs it starts. A server that held a
/// harness's pipe open would keep the harness waiting for an end that never comes.
pub fn keep_own_handles() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::*;
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if let Ok(handle) = GetStdHandle(which)
                && !handle.is_invalid()
            {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
}

/// What the server keeps of the environment of whoever started it: what the system needs, the ECU_ settings tests
/// use, and where Claude Code and Codex keep their settings, which an update registers in. An agent's own
/// variables, tokens included, stay with that agent.
fn kept(name: &str) -> bool {
    const KEEP: &[&str] = &[
        "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATH", "PATHEXT", "TEMP", "TMP", "USERPROFILE", "USERNAME", "USERDOMAIN", "HOMEDRIVE", "HOMEPATH",
        "LOCALAPPDATA", "APPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "COMMONPROGRAMFILES", "COMMONPROGRAMFILES(X86)", "PUBLIC",
        "ALLUSERSPROFILE", "COMPUTERNAME", "OS", "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "HOME", "USER", "LOGNAME", "SHELL",
        "LANG", "TMPDIR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
    ];
    let name = name.to_uppercase();
    name.starts_with("ECU_") || KEEP.contains(&name.as_str())
}

/// Starts a program that outlives this one, with no window, no input or output, and the state folder to work in, so
/// it never holds an agent's folder open
pub fn spawn_detached(program: &Path, args: &[&str], output: Option<fs::File>) -> io::Result<std::process::Child> {
    ensure_state();
    let build = || -> io::Result<Command> {
        let mut command = Command::new(program);
        command.args(args).current_dir(&*STATE).stdin(Stdio::null()).env_clear().envs(std::env::vars().filter(|(k, _)| kept(k)));
        match &output {
            Some(file) => command.stdout(file.try_clone()?).stderr(file.try_clone()?),
            None => command.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        Ok(command)
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let flags = (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP).0;
        // Out of the harness's job too, when the job allows it, since a job can end everything in it with the harness
        match build()?.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB.0).spawn() {
            Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => build()?.creation_flags(flags).spawn(),
            result => result,
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut command = build()?;
        // A session of its own, so closing the terminal or the harness does not end it
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            })
        };
        command.spawn()
    }
}

/// Starts the server as spawn_detached does, and never with administrator rights
pub fn spawn_server(program: &Path) -> io::Result<u32> {
    ensure_state();
    #[cfg(windows)]
    if elevated()
        && let Some(pid) = spawn_as_the_desktop(program, &["server"])
    {
        return Ok(pid);
    }
    spawn_detached(program, &["server"], None).map(|child| child.id())
}

/// A command run to its end with no window: whether it succeeded, and what it wrote
pub struct Ran {
    pub ok: bool,
    pub out: String,
    pub err: String,
}
impl Ran {
    /// The last line it said, for a report
    pub fn said(&self) -> String {
        let text = if self.err.trim().is_empty() { &self.out } else { &self.err };
        text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("no output").to_string()
    }
}

pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub async fn run(mut command: Command, limit: std::time::Duration) -> Ran {
    hide_window(&mut command);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let failed = |err: String| Ran { ok: false, out: String::new(), err };
    match tokio::time::timeout(limit, command.output()).await {
        Err(_) => failed(format!("it did not finish within {} s", limit.as_secs())),
        Ok(Err(error)) => failed(error.to_string()),
        Ok(Ok(done)) => Ran { ok: done.status.success(), out: String::from_utf8_lossy(&done.stdout).into_owned(), err: String::from_utf8_lossy(&done.stderr).into_owned() },
    }
}

#[cfg(windows)]
struct Process(HANDLE);
#[cfg(windows)]
impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Process> {
        unsafe { OpenProcess(access, false, pid).ok().map(Process) }
    }
}
#[cfg(windows)]
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        let Some(process) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) else { return false };
        unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT }
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

pub fn end_process(pid: u32) {
    #[cfg(windows)]
    if let Some(process) = Process::open(pid, PROCESS_TERMINATE) {
        unsafe {
            let _ = TerminateProcess(process.0, 1);
        }
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

/// The file a process runs from, as the system names it now
pub fn program_of(pid: u32) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut buffer = vec![0u16; 2048];
        let mut length = buffer.len() as u32;
        unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length) }.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize])))
    }
    #[cfg(target_os = "linux")]
    {
        fs::read_link(format!("/proc/{pid}/exe")).ok()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let done = Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]).output().ok()?;
        Some(PathBuf::from(String::from_utf8_lossy(&done.stdout).trim())).filter(|p| !p.as_os_str().is_empty())
    }
}

/// When a process began, which tells it from a later one with the same id. 0 when it cannot be asked.
#[cfg(windows)]
pub fn began(pid: u32) -> u64 {
    let Some(process) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return 0 };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    if unsafe { GetProcessTimes(process.0, created, exited, kernel, user) }.is_err() {
        return 0;
    }
    (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime)
}
#[cfg(not(windows))]
pub fn began(_: u32) -> u64 {
    0
}

#[cfg(windows)]
fn token_says_elevated(process: HANDLE) -> Option<bool> {
    use windows::Win32::Security::*;
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let (mut is, mut size) = (TOKEN_ELEVATION::default(), 0);
        let read = GetTokenInformation(token, TokenElevation, Some((&raw mut is).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size);
        let _ = CloseHandle(token);
        read.ok().map(|()| is.TokenIsElevated != 0)
    }
}
/// Whether this process runs with administrator rights
#[cfg(windows)]
pub fn elevated() -> bool {
    static IS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| token_says_elevated(unsafe { GetCurrentProcess() }) == Some(true));
    *IS
}
/// Makes something that every program of this user may use. What a program with administrator rights makes shuts out those without.
#[cfg(windows)]
pub fn open_to_this_user<T>(make: impl FnOnce(*const windows::Win32::Security::SECURITY_ATTRIBUTES) -> windows::core::Result<T>) -> windows::core::Result<T> {
    use windows::Win32::Security::*;
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // Both start with something that has to lie on a multiple of eight
        let (mut user, mut list) = ([0u64; 32], [0u64; 32]);
        let mut size = 0;
        let read = GetTokenInformation(token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user) as u32, &mut size);
        let _ = CloseHandle(token);
        read?;
        let (who, list_size) = ((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, size_of_val(&list) as u32);
        let list = list.as_mut_ptr().cast::<ACL>();
        InitializeAcl(list, list_size, ACL_REVISION)?;
        AddAccessAllowedAce(list, ACL_REVISION, GENERIC_ALL.0, who)?;
        let mut about = SECURITY_DESCRIPTOR::default();
        let about = PSECURITY_DESCRIPTOR((&raw mut about).cast());
        InitializeSecurityDescriptor(about, 1)?;
        SetSecurityDescriptorDacl(about, true, Some(list), false)?;
        make(&SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: about.0, bInheritHandle: false.into() })
    }
}
/// Whether a process runs with administrator rights that this one does not have, so that Windows keeps this one's messages and
/// input from it. Windows does not even let this one look into some of those.
#[cfg(windows)]
pub fn is_above(pid: u32) -> bool {
    if elevated() || !alive_or_closed(pid) {
        return false;
    }
    let Some(process) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return true };
    token_says_elevated(process.0).unwrap_or(true)
}
/// Whether there is a process with this id, also one that lets nobody look at it
#[cfg(windows)]
fn alive_or_closed(pid: u32) -> bool {
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            true
        }
        Err(error) => error.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Starts a program that outlives this one without the administrator rights this process has, as the desktop itself would start it. One
/// server with those rights would shut out every agent without them. None when the desktop's own process cannot be used.
#[cfg(windows)]
fn spawn_as_the_desktop(program: &Path, args: &[&str]) -> Option<u32> {
    use windows::Win32::{Security::*, UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId}};
    let line = std::iter::once(format!("\"{}\"", program.display())).chain(args.iter().map(|a| a.to_string())).collect::<Vec<_>>().join(" ");
    // Its surroundings come with it, since the desktop's own have none of a test's settings
    let mut block: Vec<u16> = std::env::vars().filter(|(k, _)| kept(k)).flat_map(|(k, v)| wide(format!("{k}={v}"))).collect();
    block.push(0);
    let (mut line, folder) = (wide(line), wide(&*STATE));
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
        let desktop = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let (mut theirs, mut copy) = (HANDLE::default(), HANDLE::default());
        OpenProcessToken(desktop.0, TOKEN_DUPLICATE, &mut theirs).ok()?;
        let copied = DuplicateTokenEx(theirs, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut copy);
        let _ = CloseHandle(theirs);
        copied.ok()?;
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut made = PROCESS_INFORMATION::default();
        let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
        let started = CreateProcessWithTokenW(copy, CREATE_PROCESS_LOGON_FLAGS(0), None, Some(PWSTR(line.as_mut_ptr())), flags, Some(block.as_ptr().cast()), PCWSTR(folder.as_ptr()), &start, &mut made);
        let _ = CloseHandle(copy);
        started.ok()?;
        let _ = CloseHandle(made.hProcess);
        let _ = CloseHandle(made.hThread);
        Some(made.dwProcessId)
    }
}

/// Starts a program with administrator rights. Where Windows asks first, this waits for the answer, on a thread of its own.
#[cfg(windows)]
pub fn start_elevated(program: &Path, line: &str) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
    use windows::Win32::UI::{Shell::*, WindowsAndMessaging::SW_HIDE};
    let (send, answer) = tokio::sync::oneshot::channel();
    let (program, line) = (wide(program), wide(line));
    std::thread::spawn(move || {
        let verb = wide("runas");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(line.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        let _ = send.send(unsafe { ShellExecuteExW(&mut info) }.map_err(|error| error.message()));
    });
    answer
}

/// The process that started this one, when it still runs. Windows only. log names the file that says when the list had to be read.
#[cfg(windows)]
pub fn started_by(pid: u32, log: &str) -> Option<u32> {
    match parent_asked(pid) {
        Some(parent) => still_its_parent(parent, pid),
        None => {
            log_to(log, &format!("Windows did not say what started process {pid}, so the list of all processes was read"));
            still_its_parent(parent_listed(pid)?, pid)
        }
    }
}
/// Windows gives the number of a process that ended to a later one
#[cfg(windows)]
fn still_its_parent(parent: u32, pid: u32) -> Option<u32> {
    Some(parent).filter(|parent| (1..=began(pid)).contains(&began(*parent)))
}
/// The number of the process that started this one, asked of Windows for this process alone, which takes a small part of a millisecond. The
/// list of all processes can take seconds on a busy computer. Microsoft documents the call and says that it may change or go, so it is looked
/// up when it is needed, and None, for no answer or one that is not about this process, sends the caller to the list.
#[cfg(windows)]
pub fn parent_asked(pid: u32) -> Option<u32> {
    /// PROCESS_BASIC_INFORMATION
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        exit_status: usize,
        peb: usize,
        affinity: usize,
        priority: usize,
        pid: usize,
        parent: usize,
    }
    type Query = unsafe extern "system" fn(process: HANDLE, class: i32, out: *mut Basic, size: u32, got: *mut u32) -> i32;
    let query = unsafe { GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, s!("NtQueryInformationProcess")) }?;
    let query = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(query) };
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut basic, mut got) = (Basic::default(), 0);
    let status = unsafe { query(process.0, 0, &mut basic, size_of::<Basic>() as u32, &mut got) };
    (status == 0 && got as usize == size_of::<Basic>() && basic.pid == pid as usize).then_some(basic.parent as u32)
}
#[cfg(windows)]
pub fn parent_listed(pid: u32) -> Option<u32> {
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more && entry.th32ProcessID != pid {
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
        more.then_some(entry.th32ParentProcessID)
    }
}
#[cfg(not(windows))]
pub fn started_by(_: u32, _: &str) -> Option<u32> {
    None
}

/// Whether a process is an easy-computer-use program, since a process id in a file may by now belong to something else
pub fn is_ours(pid: u32) -> bool {
    alive(pid) && program_of(pid).and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).is_some_and(|n| n.starts_with(NAME))
}

/// Returns once the process with this id has ended
pub fn wait_for_end(pid: u32) {
    #[cfg(windows)]
    if let Some(process) = Process::open(pid, PROCESS_SYNCHRONIZE) {
        unsafe {
            WaitForSingleObject(process.0, INFINITE);
        }
        return;
    }
    while alive(pid) {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

// ---------- replacing a running program ----------

/// A name beside the installed program for a copy of it: .old- waits for a rollback or its last process, .new- has not
/// been put in place
pub fn beside(kind: &str) -> PathBuf {
    let name = format!("{NAME}.{kind}-{}{}", random_hex(4), if cfg!(windows) { ".exe" } else { "" });
    APP.join(name)
}

/// Puts the program `new` at `target` in one step, also while processes run from `target`. The previous program stays
/// under the name `old`. At every moment `target` holds one whole program. Windows keeps a running program's file from
/// being deleted or renamed over while that is its only name, so it gets the second one first.
pub fn put_program(new: &Path, target: &Path, old: &Path) -> io::Result<()> {
    if !target.exists() {
        return rename_over(new, target);
    }
    // A disk without hard links gets a copy, and there the step below fails while the program runs, with nothing changed
    fs::hard_link(target, old).or_else(|_| fs::copy(target, old).map(|_| ()))?;
    rename_over(new, target).inspect_err(|_| drop(fs::remove_file(old)))
}

/// Renames a file over another, replacing it in one step even while programs have it open for reading
pub fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        // Another program, such as a virus scanner, can hold a new file for a moment
        let end = std::time::Instant::now() + var_ms("ECU_RENAME_MS", 5000);
        loop {
            match posix_rename(from, to) {
                Err(error) if std::time::Instant::now() < end && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => std::thread::sleep(std::time::Duration::from_millis(100)),
                result => return result,
            }
        }
    }
    #[cfg(unix)]
    fs::rename(from, to)
}

#[cfg(windows)]
fn posix_rename(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const REPLACE_IF_EXISTS: u32 = 1;
    const POSIX_SEMANTICS: u32 = 2;
    const IGNORE_READONLY_ATTRIBUTE: u32 = 0x40;
    let path = wide(from);
    let name: Vec<u16> = std::path::absolute(to)?.as_os_str().encode_wide().collect();
    let offset = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let size = offset + name.len() * 2 + 2;
    let mut buffer = vec![0u64; size.div_ceil(8).max(size_of::<FILE_RENAME_INFO>().div_ceil(8))];
    unsafe {
        let handle = CreateFileW(PCWSTR(path.as_ptr()), (DELETE | SYNCHRONIZE).0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).map_err(win_error)?;
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        (*info).Anonymous.Flags = REPLACE_IF_EXISTS | POSIX_SEMANTICS | IGNORE_READONLY_ATTRIBUTE;
        (*info).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), buffer.as_mut_ptr().cast::<u8>().add(offset).cast::<u16>(), name.len());
        let done = SetFileInformationByHandle(handle, FileRenameInfoEx, buffer.as_ptr().cast(), size as u32);
        let _ = CloseHandle(handle);
        done.map_err(win_error)
    }
}

// ---------- files ----------

/// A command on PATH, as the system would find it
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let extensions: Vec<String> = if cfg!(windows) {
        var("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()).to_lowercase().split(';').filter(|e| [".com", ".exe", ".bat", ".cmd"].contains(e)).map(String::from).collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?).filter(|d| !d.as_os_str().is_empty()).flat_map(|dir| extensions.iter().map(move |e| dir.join(format!("{name}{e}"))).collect::<Vec<_>>()).find(|f| f.is_file())
}

#[cfg(windows)]
pub fn system32(name: &str) -> PathBuf {
    PathBuf::from(var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(name)
}

/// Whether a program by this name runs, such as consent.exe
#[cfg(windows)]
pub fn runs(name: &str) -> bool {
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        let mut found = false;
        while more && !found {
            let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            found = String::from_utf16_lossy(&entry.szExeFile[..length]).eq_ignore_ascii_case(name);
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}

/// Whether the screen is locked, or shows a prompt on Windows' own secure desktop
#[cfg(windows)]
pub fn screen_locked() -> bool {
    use windows::Win32::System::StationsAndDesktops::*;
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
        let mut name = [0u16; 64];
        let mut length = 0u32;
        let named = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), (name.len() * 2) as u32, Some(&mut length));
        let _ = CloseDesktop(desktop);
        named.is_ok() && !String::from_utf16_lossy(&name).trim_end_matches('\0').eq_ignore_ascii_case("Default")
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// What started a process has to be the same whichever way it is asked, or a window could be taken for one of another app's, and an agent for another agent
    #[test]
    fn windows_and_the_list_name_the_same_parent_for_every_process() {
        let mut compared = 0;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut all = vec![];
        unsafe {
            let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut more = Process32FirstW(list, &mut entry).is_ok();
            while more {
                all.push((entry.th32ProcessID, entry.th32ParentProcessID));
                more = Process32NextW(list, &mut entry).is_ok();
            }
            let _ = CloseHandle(list);
        }
        for (pid, listed) in all {
            let started = began(pid);
            // One that ended since, or that may not be asked, says nothing here
            let Some(asked) = parent_asked(pid) else { continue };
            if started == 0 || started != began(pid) {
                continue;
            }
            assert_eq!(asked, listed, "process {pid}");
            compared += 1;
        }
        assert!(compared > 20, "{compared} compared");
        let me = std::process::id();
        assert_eq!(parent_listed(me), parent_asked(me));
        assert!(started_by(me, "test.log").is_some());
    }

    #[test]
    fn a_parent_that_ended_or_whose_number_a_later_process_has_is_none() {
        // cmd starts ping and ends at once
        let shell = Command::new("cmd").args(["/c", "start", "/b", "ping", "-n", "90", "127.0.0.1"]).stdout(Stdio::null()).stdin(Stdio::null()).spawn();
        let mut shell = shell.unwrap();
        let ended = shell.id();
        shell.wait().unwrap();
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let left = unsafe {
            let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut more = Process32FirstW(list, &mut entry).is_ok();
            while more && entry.th32ParentProcessID != ended {
                more = Process32NextW(list, &mut entry).is_ok();
            }
            let _ = CloseHandle(list);
            more.then_some(entry.th32ProcessID)
        }
        .expect("what the shell left behind");
        assert_eq!((parent_asked(left), parent_listed(left)), (Some(ended), Some(ended)), "both still name the number");
        // Windows keeps an ended process for as long as anyone holds it, as this test did and a virus scanner may, on a busy computer for
        // many seconds
        drop(shell);
        for _ in 0..600 {
            if began(ended) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(started_by(left, "test.log"), None);
        // This process is older than the one it just started, so it can not be that one's child, whatever the number says
        assert_eq!(still_its_parent(left, std::process::id()), None);
        end_process(left);
        // Without an answer the list is read, and that is noted
        fs::create_dir_all(&*STATE).unwrap();
        let gone = 0x7fff_fff0;
        assert_eq!(parent_asked(gone), None);
        assert_eq!(started_by(gone, "test.log"), None);
        let noted = fs::read_to_string(STATE.join("test.log")).unwrap_or_default();
        assert!(noted.contains("the list of all processes was read"), "{noted}");
        let _ = fs::remove_file(STATE.join("test.log"));
        let _ = fs::remove_dir(&*STATE);
    }
}
