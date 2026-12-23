//! Runs the small local Qwen model (llama.cpp server) while its preset is selected.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// Port of the "qwen" preset in nexus-ai.
const PORT: &str = "8391";

#[derive(Default)]
pub struct QwenServer(Mutex<Option<Server>>);

struct Server {
    child: Child,
    /// Windows ends the server when this handle closes, also when NEXUS crashes or is force-closed.
    #[cfg(windows)]
    _job: Option<std::os::windows::io::OwnedHandle>,
}

impl Server {
    fn new(child: Child) -> Self {
        Self {
            #[cfg(windows)]
            _job: end_with_nexus(&child).ok(),
            child,
        }
    }
}

#[cfg(windows)]
fn end_with_nexus(child: &Child) -> windows::core::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of_val(&info) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
        Ok(owned)
    }
}

impl QwenServer {
    /// Start the server when `preset` is "qwen", stop it for any other preset.
    pub fn sync(&self, preset: &str, data_dir: &Path) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|e| e.to_string())?;
        if preset == "qwen" {
            if slot.as_mut().is_some_and(|s| matches!(s.child.try_wait(), Ok(None))) {
                return Ok(());
            }
            *slot = Some(Server::new(start(&data_dir.join("qwen"))?));
        } else if let Some(mut server) = slot.take() {
            let _ = server.child.kill();
            let _ = server.child.wait();
        }
        Ok(())
    }
}

fn start(dir: &Path) -> Result<Child, String> {
    let exe = dir.join("llama").join(format!("llama-server{}", std::env::consts::EXE_SUFFIX));
    let model = dir.join("Qwen3-0.6B-Q8_0.gguf");
    if !exe.is_file() || !model.is_file() {
        return Err(format!(
            "Qwen is not installed in {}. Run scripts/setup-qwen.ps1 from the NEXUS project first.",
            dir.display()
        ));
    }
    let mut command = Command::new(exe);
    command
        .arg("-m")
        .arg(model)
        .args(["--host", "127.0.0.1", "--port", PORT, "--no-ui"])
        .args(["--ctx-size", "2048", "--parallel", "1", "--reasoning", "off"])
        // Gives the memory back after five idle minutes.
        .args(["--sleep-idle-seconds", "300"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command.spawn().map_err(|e| format!("Could not start Qwen: {e}"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn server_ends_when_nexus_ends() {
        let child = Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let Server { mut child, _job } = Server::new(child);
        assert!(child.try_wait().unwrap().is_none());
        // Windows closes this handle itself when the NEXUS process is gone.
        drop(_job.expect("job object"));
        let start = std::time::Instant::now();
        child.wait().unwrap();
        assert!(start.elapsed().as_secs() < 5);
    }
}
