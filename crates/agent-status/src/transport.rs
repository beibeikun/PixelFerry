use crate::{windows, Message};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Instant,
};
pub const MAX_MESSAGE: usize = 262144;
pub fn pipe_name(root: &Path) -> String {
    let hash = Sha256::digest(root.to_string_lossy().to_lowercase().as_bytes());
    format!(
        r"\\.\pipe\PixelFerry-AgentStatus-{}",
        hash[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}
pub fn send(name: &str, message: &Message) -> Result<()> {
    let bytes = serde_json::to_vec(message)?;
    anyhow::ensure!(bytes.len() <= MAX_MESSAGE, "状态快照过大");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(name)?;
    file.write_all(&(bytes.len() as u32).to_le_bytes())?;
    file.write_all(&bytes)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let deadline = Instant::now() + std::time::Duration::from_millis(200);
        while Instant::now() < deadline {
            let mut available = 0;
            let ok = unsafe {
                windows_sys::Win32::System::Pipes::PeekNamedPipe(
                    file.as_raw_handle(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut available,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                break;
            }
            if available > 0 {
                let mut ack = [0];
                file.read_exact(&mut ack)?;
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        anyhow::bail!("状态桥接未确认接收");
    }
    #[cfg(not(windows))]
    Ok(())
}
struct Connection {
    file: File,
    buffer: Vec<u8>,
    connected: bool,
    replied: bool,
    started: Instant,
}
pub struct Server {
    clients: Vec<Connection>,
}
impl Server {
    pub fn new(name: &str) -> Result<Self> {
        let mut clients = vec![];
        for index in 0..8 {
            clients.push(Connection {
                file: windows::pipe(name, index == 0)?,
                buffer: vec![],
                connected: false,
                replied: false,
                started: Instant::now(),
            });
        }
        Ok(Self { clients })
    }
    pub fn poll(&mut self) -> Vec<Message> {
        let mut messages = vec![];
        #[cfg(windows)]
        for client in &mut self.clients {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{
                Foundation::{GetLastError, ERROR_PIPE_CONNECTED},
                System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe},
            };
            let handle = client.file.as_raw_handle();
            if client.replied {
                if client.started.elapsed().as_millis() >= 25 {
                    unsafe {
                        DisconnectNamedPipe(handle);
                    }
                    client.connected = false;
                    client.replied = false;
                    client.buffer.clear();
                }
                continue;
            }
            if !client.connected {
                if unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } == 0 {
                    let error = unsafe { GetLastError() };
                    if error != ERROR_PIPE_CONNECTED {
                        if [232, 109].contains(&error) {
                            unsafe {
                                DisconnectNamedPipe(handle);
                            }
                        }
                        continue;
                    }
                }
                client.connected = true;
                client.started = Instant::now();
            }
            let mut close = client.started.elapsed().as_millis() > 500;
            let mut chunk = [0u8; 4096];
            while !close {
                match client.file.read(&mut chunk) {
                    Ok(0) => {
                        close = true;
                    }
                    Ok(n) => {
                        client.buffer.extend_from_slice(&chunk[..n]);
                        if client.buffer.len() > MAX_MESSAGE + 4 {
                            close = true;
                            break;
                        }
                        if client.buffer.len() >= 4 {
                            let length =
                                u32::from_le_bytes(client.buffer[..4].try_into().unwrap()) as usize;
                            if length > MAX_MESSAGE {
                                close = true;
                                break;
                            }
                            if client.buffer.len() >= length + 4 {
                                if let Ok(message) =
                                    serde_json::from_slice::<Message>(&client.buffer[4..length + 4])
                                {
                                    messages.push(message);
                                    let _ = client.file.write_all(&[1]);
                                    client.replied = true;
                                    client.started = Instant::now();
                                }
                                close = !client.replied;
                                break;
                            }
                        }
                    }
                    Err(e)
                        if [Some(232), Some(536)].contains(&e.raw_os_error())
                            || e.kind() == std::io::ErrorKind::WouldBlock =>
                    {
                        break
                    }
                    Err(_) => {
                        close = true;
                        break;
                    }
                }
            }
            if close {
                unsafe {
                    DisconnectNamedPipe(handle);
                }
                client.connected = false;
                client.buffer.clear();
            }
        }
        messages
    }
}
