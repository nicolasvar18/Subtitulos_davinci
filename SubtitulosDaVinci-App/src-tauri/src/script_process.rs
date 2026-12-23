//! Whether the Subtítulos DaVinci script is open in Resolve, also when it doesn't answer.
//!
//! Resolve runs each script of its menu in a process of its own, `fuscript`. While a
//! timeline plays, or a window waits for the user, it keeps the calls of its scripts
//! waiting until that ends, so the script can't tell us itself. "Start the script" would
//! be the wrong advice then.

/// The program that runs the scripts.
const HOST: &str = "fuscript";
/// Our script, and the one for development.
const SCRIPTS: [&str; 2] = ["SubtitulosDaVinci.lua", "SubtitulosDaVinci (Dev).lua"];

pub fn is_open() -> bool {
    processes_named(HOST).iter().any(|command| is_ours(command.as_deref()))
}

/// On Windows the name of the program is all we know. Other scripts seldom stay open.
fn is_ours(command: Option<&str>) -> bool {
    command.is_none_or(|text| SCRIPTS.iter().any(|script| text.contains(script)))
}

/// The command line of every process of that name. On Windows only that there is one.
#[cfg(target_os = "macos")]
fn processes_named(name: &str) -> Vec<Option<String>> {
    const PID_BYTES: usize = size_of::<libc::pid_t>();
    // SAFETY: without a buffer it only counts them.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Some more, for those that start between the two calls.
    let mut pids = vec![0 as libc::pid_t; usize::try_from(count).unwrap_or(0) + 64];
    // SAFETY: the buffer has the size that is given.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * PID_BYTES) as i32) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    pids.into_iter()
        .filter(|&pid| {
            let mut buffer = [0u8; 64];
            // SAFETY: the buffer has the size that is given, and the answer is its used length.
            let used = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
            usize::try_from(used).is_ok_and(|used| buffer.get(..used) == Some(name.as_bytes()))
        })
        // Those of other users can't be read, and they aren't ours.
        .filter_map(command_line)
        .map(Some)
        .collect()
}

/// `sysctl` gives the number of arguments, the path of the program, zeros, and then the
/// arguments and the environment, each ending in a zero.
#[cfg(target_os = "macos")]
fn command_line(pid: libc::pid_t) -> Option<String> {
    let mut query = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0usize;
    let mut read = |buffer: *mut libc::c_void, size: &mut usize| {
        // SAFETY: `size` is the room in the buffer, or there is no buffer and it only
        // becomes the size that is needed.
        let failed = unsafe {
            libc::sysctl(query.as_mut_ptr(), query.len() as u32, buffer, size, std::ptr::null_mut(), 0)
        };
        (failed == 0).then_some(())
    };
    read(std::ptr::null_mut(), &mut size)?;
    let mut bytes = vec![0u8; size];
    read(bytes.as_mut_ptr().cast(), &mut size)?;
    bytes.truncate(size);
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let arguments = rest.iter().skip_while(|&&byte| byte != 0).skip_while(|&&byte| byte == 0);
    let arguments: Vec<u8> = arguments.copied().collect();
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let texts: Vec<_> = arguments.split(|&byte| byte == 0).take(count).map(String::from_utf8_lossy).collect();
    Some(texts.join(" "))
}

#[cfg(target_os = "linux")]
fn processes_named(name: &str) -> Vec<Option<String>> {
    let folders = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    folders
        .filter_map(|folder| std::fs::read(folder.path().join("cmdline")).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).replace('\0', " "))
        .filter(|command| {
            let program = command.split(' ').next().unwrap_or_default();
            program.rsplit('/').next() == Some(name)
        })
        .map(Some)
        .collect()
}

#[cfg(target_os = "windows")]
fn processes_named(name: &str) -> Vec<Option<String>> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    let wanted = format!("{name}.exe");
    let mut found = Vec::new();
    // SAFETY: the entry says its own size, as both functions ask, and the handle is
    // closed once.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        while more != 0 {
            let used = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..used]).eq_ignore_ascii_case(&wanted) {
                found.push(None);
            }
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_found_by_its_name() {
        // This very test, with the arguments it was started with.
        let program = std::env::current_exe().unwrap();
        let name = program.file_stem().unwrap().to_str().unwrap();
        // macOS `proc_name` truncates names at 31 bytes; production only looks up "fuscript".
        let lookup = if cfg!(target_os = "macos") { &name[..name.len().min(31)] } else { name };
        let found = processes_named(lookup);
        assert!(!found.is_empty(), "{lookup}");
        if !cfg!(windows) {
            assert!(found.iter().flatten().any(|command| command.contains(name)), "{found:?}");
        }
        assert!(processes_named("sdv-nobody-has-this-name").is_empty());
    }

    #[test]
    fn other_scripts_are_not_ours() {
        let run = |script: &str| format!("fuscript -q -l Lua -a 49152 /Users/x/Fusion/Scripts/Utility/{script}");
        assert!(is_ours(Some(&run("SubtitulosDaVinci.lua"))));
        assert!(is_ours(Some(&run("SubtitulosDaVinci (Dev).lua"))));
        assert!(!is_ours(Some(&run("SubtitulosDaVinci Timeline Probe.lua"))));
        assert!(!is_ours(Some(&run("Comp/Text.lua"))));
        assert!(is_ours(None));
    }
}
