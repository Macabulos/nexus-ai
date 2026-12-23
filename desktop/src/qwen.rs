//! Runs the small local Qwen model (llama.cpp server) while its preset is selected.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// Port of the "qwen" preset in nexus-ai.
const PORT: &str = "8391";

// shortcut: if NEXUS crashes the server stays and is reused at the next start, add a Windows job object to end it.
#[derive(Default)]
pub struct QwenServer(Mutex<Option<Child>>);

impl QwenServer {
    /// Start the server when `preset` is "qwen", stop it for any other preset.
    pub fn sync(&self, preset: &str, data_dir: &Path) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|e| e.to_string())?;
        if preset == "qwen" {
            if slot.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
                return Ok(());
            }
            *slot = Some(start(&data_dir.join("qwen"))?);
        } else if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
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
