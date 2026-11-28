use anyhow::{ensure, Result};
#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}
#[cfg(windows)]
pub fn processes() -> Vec<Process> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return vec![];
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut list = vec![];
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            list.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..end]),
            });
            ok = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        list
    }
}
#[cfg(not(windows))]
pub fn processes() -> Vec<Process> {
    vec![]
}
#[cfg(windows)]
pub fn birth(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::Threading::*,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut created: FILETIME = std::mem::zeroed();
        let mut exited = created;
        let mut kernel = created;
        let mut user = created;
        let mut code = 0;
        let ok = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0
            && GetExitCodeProcess(handle, &mut code) != 0
            && code == 259;
        CloseHandle(handle);
        ok.then(|| {
            (((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64) / 10000
                - 11644473600000
        })
    }
}
#[cfg(not(windows))]
pub fn birth(_pid: u32) -> Option<u64> {
    None
}
pub fn alive(pid: u32, started: u64) -> bool {
    birth(pid).is_some_and(|b| b.abs_diff(started) <= 2000)
}
pub fn owner() -> Option<(u32, u64)> {
    let processes = processes();
    let mut pid = std::process::id();
    for _ in 0..32 {
        let p = processes.iter().find(|p| p.pid == pid)?;
        if p.name.eq_ignore_ascii_case("codex.exe") {
            return birth(pid).map(|birth| (pid, birth));
        }
        if p.parent == pid {
            break;
        }
        pid = p.parent;
    }
    None
}
pub fn applications_running() -> [bool; 2] {
    let list = processes();
    [
        list.iter().any(|p| {
            p.name.eq_ignore_ascii_case("DeepSeek Harness.exe")
                || p.name.eq_ignore_ascii_case("dsh.exe")
        }),
        list.iter()
            .any(|p| p.name.eq_ignore_ascii_case("codex.exe")),
    ]
}
#[cfg(windows)]
pub fn pipe(name: &str, first: bool) -> Result<std::fs::File> {
    use std::{os::windows::io::FromRawHandle, ptr};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            },
            GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        System::{
            Pipes::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };
    unsafe {
        let mut token = ptr::null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "无法读取状态管道用户身份"
        );
        let mut needed = 0;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
        let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        ensure!(ok != 0, "无法读取用户 SID");
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        let mut sid = ptr::null_mut();
        ensure!(
            ConvertSidToStringSidW(user.User.Sid, &mut sid) != 0,
            "用户 SID 转换失败"
        );
        let mut len = 0;
        while *sid.add(len) != 0 {
            len += 1;
        }
        let sid_text = String::from_utf16_lossy(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid_text})")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut descriptor = ptr::null_mut();
        ensure!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                ptr::null_mut()
            ) != 0,
            "无法设置状态管道 ACL"
        );
        let security = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = CreateNamedPipeW(
            wide.as_ptr(),
            3 | if first { 0x00080000 } else { 0 },
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
            8,
            262148,
            262148,
            50,
            &security,
        );
        LocalFree(descriptor);
        ensure!(handle as isize != -1, "状态桥接管道已占用或无法创建");
        Ok(std::fs::File::from_raw_handle(handle))
    }
}
#[cfg(not(windows))]
pub fn pipe(_name: &str, _first: bool) -> Result<std::fs::File> {
    anyhow::bail!("AI 状态桥接仅支持 Windows")
}
