//! AI provider layer for NEXUS.
//!
//! NEXUS talks to any OpenAI-compatible endpoint (local or remote). The task
//! engine never depends on a specific vendor.

pub mod openai;
pub mod presets;

pub use openai::{parse_completion, OpenAiCompatProvider};
pub use presets::{build_provider, mask_key, preset, presets, Preset, ProviderSettings};
