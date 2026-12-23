//! Downloads the models that let the microphone understand accents and ignore sounds that are not
//! speech. Every file is checked, so a broken download is never used.

use crate::VoiceError;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

struct Download {
    url: &'static str,
    file: &'static str,
    sha256: &'static str,
    bytes: u64,
}

const RUNTIME: Download = Download {
    url: "https://api.nuget.org/v3-flatcontainer/org.k2fsa.sherpa.onnx.runtime.win-x64/2.0.4/org.k2fsa.sherpa.onnx.runtime.win-x64.2.0.4.nupkg",
    file: "runtime.zip",
    sha256: "0be6ec94ff038281433a58a7f88d28f44efd33f6b2e7d72d2200e02df3f7d40d",
    bytes: 9050858,
};
const LIBRARIES: [&str; 2] = ["onnxruntime.dll", "sherpa-onnx-c-api.dll"];
/// The tokens come last: the microphone uses the models as soon as that file exists.
const MODELS: [Download; 4] = [
    Download {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
        file: "silero_vad.onnx",
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
        bytes: 643854,
    },
    Download {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base.en/resolve/59eea950fc76df2453efb57e6c0fd334548e8ffe/base.en-encoder.int8.onnx",
        file: "whisper-encoder.onnx",
        sha256: "ef6b936f4c9b1d90a3b68634b60c4ed8576b26172b33c2535ec0e933c9edb823",
        bytes: 29120534,
    },
    Download {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base.en/resolve/59eea950fc76df2453efb57e6c0fd334548e8ffe/base.en-decoder.int8.onnx",
        file: "whisper-decoder.onnx",
        sha256: "f7162ad6db2dbef16cfaeaa7f945b9d7dd9c1b8d472f6aca82f2273d185e4d41",
        bytes: 130669978,
    },
    Download {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base.en/resolve/59eea950fc76df2453efb57e6c0fd334548e8ffe/base.en-tokens.txt",
        file: "whisper-tokens.txt",
        sha256: "306cd27f03c1a714eca7108e03d66b7dc042abe8c258b44c199a7ed9838dd930",
        bytes: 835554,
    },
];

pub fn is_installed(dir: &Path) -> bool {
    LIBRARIES.iter().copied().chain(MODELS.iter().map(|m| m.file)).all(|f| dir.join(f).is_file())
}

/// Download what is missing. `progress` gets the percentage.
pub async fn install(dir: &Path, progress: impl Fn(u8)) -> Result<(), VoiceError> {
    tokio::fs::create_dir_all(dir).await.map_err(failed)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(failed)?;
    let total = RUNTIME.bytes + MODELS.iter().map(|m| m.bytes).sum::<u64>();
    let mut done = 0;
    let percent = |bytes: u64| progress((bytes * 100 / total).min(99) as u8);
    if !LIBRARIES.iter().all(|f| dir.join(f).is_file()) {
        fetch(&client, &RUNTIME, dir, |n| percent(n)).await?;
        unpack_runtime(dir).await?;
    }
    done += RUNTIME.bytes;
    for model in &MODELS {
        // Files get their final name only after the check.
        if !dir.join(model.file).is_file() {
            fetch(&client, model, dir, |n| percent(done + n)).await?;
        }
        done += model.bytes;
    }
    Ok(())
}

async fn fetch(client: &reqwest::Client, d: &Download, dir: &Path, progress: impl Fn(u64)) -> Result<(), VoiceError> {
    let offline = |e: reqwest::Error| {
        VoiceError::Failed(format!("The download stopped. Check your internet connection and try again. ({})", e.without_url()))
    };
    let mut response = client.get(d.url).send().await.and_then(|r| r.error_for_status()).map_err(offline)?;
    let part = dir.join(format!("{}.part", d.file));
    let mut file = tokio::fs::File::create(&part).await.map_err(failed)?;
    let (mut hash, mut bytes) = (Sha256::new(), 0);
    while let Some(chunk) = response.chunk().await.map_err(offline)? {
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(failed)?;
        bytes += chunk.len() as u64;
        progress(bytes);
    }
    file.flush().await.map_err(failed)?;
    drop(file);
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != d.sha256 {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(VoiceError::Failed(format!("The downloaded file {} is damaged. Try again.", d.file)));
    }
    tokio::fs::rename(&part, dir.join(d.file)).await.map_err(failed)
}

/// Windows has its own tar, which also opens zip files.
async fn unpack_runtime(dir: &Path) -> Result<(), VoiceError> {
    let tar = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32\\tar.exe");
    let mut command = tokio::process::Command::new(tar);
    command.current_dir(dir).args(["-xf", RUNTIME.file, "--strip-components", "2", "runtimes/win-x64/native"]);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let output = command.output().await.map_err(failed)?;
    if !output.status.success() {
        return Err(VoiceError::Failed(format!("Could not unpack the voice files: {}", String::from_utf8_lossy(&output.stderr).trim())));
    }
    for library in LIBRARIES {
        tokio::fs::rename(dir.join("native").join(library), dir.join(library)).await.map_err(failed)?;
    }
    let _ = tokio::fs::remove_dir_all(dir.join("native")).await;
    let _ = tokio::fs::remove_file(dir.join(RUNTIME.file)).await;
    Ok(())
}

fn failed(e: impl std::fmt::Display) -> VoiceError {
    VoiceError::Failed(format!("Could not save the voice files: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[tokio::test]
    async fn only_a_correct_download_is_kept() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url: &'static str = format!("http://{}/model", server.local_addr().unwrap()).leak();
        std::thread::spawn(move || {
            for stream in server.incoming().take(2) {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
            }
        });
        let dir = std::env::temp_dir().join(format!("nexus-voice-setup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let wrong = Download { url, file: "wrong", sha256: "00", bytes: 5 };
        assert!(fetch(&client, &wrong, &dir, |_| ()).await.unwrap_err().to_string().contains("damaged"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing of it stays");
        let right = Download { sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", file: "right", ..wrong };
        fetch(&client, &right, &dir, |_| ()).await.unwrap();
        assert_eq!(std::fs::read(dir.join("right")).unwrap(), b"hello");
        assert!(!is_installed(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
