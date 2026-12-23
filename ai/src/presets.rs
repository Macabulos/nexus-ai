//! Provider presets and the function that turns saved settings into a provider.

use crate::anthropic::AnthropicProvider;
use crate::openai::OpenAiCompatProvider;
use nexus_core::{AiProvider, NexusError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
    pub needs_key: bool,
    pub local: bool,
}

/// Built-in provider presets. "offline" means no model at all.
pub fn presets() -> &'static [Preset] {
    &[
        Preset {
            id: "offline",
            label: "Offline planner (no model)",
            description: "No model is used. Direct commands work offline and nothing leaves this PC.",
            base_url: "",
            default_model: "",
            needs_key: false,
            local: true,
        },
        Preset {
            id: "qwen",
            label: "Qwen3 0.6B (small, runs in NEXUS)",
            description: "Small Qwen model that NEXUS starts on this PC. It answers questions; the offline planner runs your commands. Install it once with scripts/setup-qwen.ps1.",
            base_url: "http://127.0.0.1:8391/v1",
            default_model: "qwen3-0.6b",
            needs_key: false,
            local: true,
        },
        Preset {
            id: "lmstudio",
            label: "LM Studio (local)",
            description: "Local OpenAI-compatible server. Start the server in LM Studio, then load a model.",
            base_url: "http://127.0.0.1:1234/v1",
            default_model: "",
            needs_key: false,
            local: true,
        },
        Preset {
            id: "ollama",
            label: "Ollama (local)",
            description: "Local Ollama server using its OpenAI-compatible endpoint. No API key needed.",
            base_url: "http://127.0.0.1:11434/v1",
            default_model: "qwen2.5:7b",
            needs_key: false,
            local: true,
        },
        Preset {
            id: "llamacpp",
            label: "llama.cpp server (local)",
            description: "Local llama.cpp server started with llama-server (default port 8080).",
            base_url: "http://127.0.0.1:8080/v1",
            default_model: "",
            needs_key: false,
            local: true,
        },
        Preset {
            id: "anthropic",
            label: "Claude (Anthropic)",
            description: "Remote Claude API (native Messages protocol). Your prompts and tool results are sent to Anthropic.",
            base_url: "https://api.anthropic.com/v1",
            default_model: "claude-sonnet-5-5",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "openai",
            label: "OpenAI",
            description: "Remote OpenAI API. Your prompts and tool results are sent to OpenAI.",
            base_url: "https://api.openai.com/v1",
            default_model: "gpt-4o-mini",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "openrouter",
            label: "OpenRouter",
            description: "Remote OpenRouter API with many models. Your prompts are sent to OpenRouter.",
            base_url: "https://openrouter.ai/api/v1",
            default_model: "",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "groq",
            label: "Groq",
            description: "Remote Groq API. Fast hosted models. Your prompts are sent to Groq.",
            base_url: "https://api.groq.com/openai/v1",
            default_model: "llama-3.3-70b-versatile",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "gemini",
            label: "Google Gemini",
            description: "Remote Gemini API through its OpenAI-compatible endpoint. Your prompts are sent to Google.",
            base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
            default_model: "gemini-2.5-flash",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "mistral",
            label: "Mistral",
            description: "Remote Mistral API. Your prompts are sent to Mistral.",
            base_url: "https://api.mistral.ai/v1",
            default_model: "mistral-small-latest",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "deepseek",
            label: "DeepSeek",
            description: "Remote DeepSeek API. Your prompts are sent to DeepSeek.",
            base_url: "https://api.deepseek.com/v1",
            default_model: "deepseek-chat",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "xai",
            label: "xAI (Grok)",
            description: "Remote xAI API. Enter the model name from your xAI account. Your prompts are sent to xAI.",
            base_url: "https://api.x.ai/v1",
            default_model: "",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "together",
            label: "Together AI",
            description: "Remote Together AI API with many open models. Enter a model name. Your prompts are sent to Together.",
            base_url: "https://api.together.xyz/v1",
            default_model: "",
            needs_key: true,
            local: false,
        },
        Preset {
            id: "custom",
            label: "Custom OpenAI-compatible endpoint",
            description: "Any server that speaks the OpenAI /chat/completions format.",
            base_url: "",
            default_model: "",
            needs_key: false,
            local: false,
        },
    ]
}

pub fn preset(id: &str) -> Option<&'static Preset> {
    presets().iter().find(|p| p.id == id)
}

/// Provider settings as stored in the local database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSettings {
    pub preset: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub json_mode: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_timeout() -> u64 {
    120
}

impl Default for ProviderSettings {
    fn default() -> Self {
        Self {
            preset: "offline".to_string(),
            base_url: String::new(),
            model: String::new(),
            api_key: None,
            json_mode: false,
            timeout_secs: default_timeout(),
        }
    }
}

impl ProviderSettings {
    /// Resolve base URL, model and key against the selected preset defaults.
    pub fn resolved(&self) -> ProviderSettings {
        let mut out = self.clone();
        if let Some(p) = preset(&self.preset) {
            if out.base_url.trim().is_empty() {
                out.base_url = p.base_url.to_string();
            }
            if out.model.trim().is_empty() {
                out.model = p.default_model.to_string();
            }
        }
        out
    }

    pub fn is_offline(&self) -> bool {
        self.preset == "offline"
    }
}

/// Build a provider from settings. Returns `Ok(None)` for the offline preset.
pub fn build_provider(settings: &ProviderSettings) -> Result<Option<Arc<dyn AiProvider>>> {
    if settings.is_offline() {
        return Ok(None);
    }
    let resolved = settings.resolved();
    let Some(p) = preset(&resolved.preset) else {
        return Err(NexusError::ai(format!(
            "Unknown AI provider preset \"{}\".",
            resolved.preset
        )));
    };
    if resolved.base_url.trim().is_empty() {
        return Err(NexusError::ai("The provider URL is empty. Enter the base URL, for example http://127.0.0.1:1234/v1."));
    }
    if resolved.model.trim().is_empty() {
        return Err(NexusError::ai("The model name is empty. Enter the model to use."));
    }
    let has_key = resolved
        .api_key
        .as_deref()
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    if p.needs_key && !has_key {
        return Err(NexusError::ai(format!("{} needs an API key.", p.label)));
    }
    if resolved.preset == "anthropic" {
        let key = resolved.api_key.as_deref().unwrap_or_default();
        let provider = AnthropicProvider::new(&resolved.base_url, key, &resolved.model, resolved.timeout_secs)?;
        return Ok(Some(Arc::new(provider)));
    }
    let provider = OpenAiCompatProvider::new(
        &resolved.base_url,
        resolved.api_key.as_deref(),
        &resolved.model,
        resolved.json_mode,
        resolved.timeout_secs,
        p.local,
    )?;
    if p.id == "qwen" {
        return Ok(Some(Arc::new(provider.chat_only())));
    }
    Ok(Some(Arc::new(provider)))
}

/// Hide most of an API key for display in the UI.
pub fn mask_key(key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••••••{tail}")
}
