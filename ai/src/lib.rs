//! AI provider layer for NEXUS.
//!
//! NEXUS talks to any OpenAI-compatible endpoint (local or remote) and to Claude through
//! its native Messages API. The task engine never depends on a specific vendor.

pub mod anthropic;
pub mod openai;
pub mod presets;

pub use anthropic::AnthropicProvider;
pub use openai::{parse_completion, OpenAiCompatProvider};
pub use presets::{build_provider, mask_key, preset, presets, Preset, ProviderSettings};
