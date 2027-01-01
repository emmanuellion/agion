//! The local model Agion offers to download at the first launch: one, picked
//! for the memory of the computer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::config::Config;
use crate::download::ModelFile;

struct Starter {
    name: &'static str,
    file_name: &'static str,
    file: ModelFile,
}

const SMALL: Starter = Starter {
    name: "Qwen3.5 4B",
    file_name: "Qwen3.5-4B-Q4_K_M.gguf",
    file: ModelFile {
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
        sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
        size: 2_740_937_888,
    },
};

const LARGE: Starter = Starter {
    name: "Qwen3.5 9B",
    file_name: "Qwen3.5-9B-Q4_K_M.gguf",
    file: ModelFile {
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf",
        sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
        size: 5_680_522_464,
    },
};

/// Below this memory, the large one would leave no room to the other programs.
const ROOMY: u64 = 20 * 1024 * 1024 * 1024;

fn pick(ram: Option<u64>) -> &'static Starter {
    if ram.is_some_and(|ram| ram >= ROOMY) {
        &LARGE
    } else {
        &SMALL
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Offer {
    pub name: String,
    pub size: u64,
}

pub fn offer() -> Offer {
    let starter = pick(crate::config::total_ram_bytes());
    Offer {
        name: starter.name.into(),
        size: starter.file.size,
    }
}

static STOP: AtomicBool = AtomicBool::new(false);
static WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Downloads the model offered and gives its path. `progress` gets the bytes received.
pub async fn install(models_dir: &Path, progress: impl Fn(u64)) -> Result<PathBuf, String> {
    let Ok(_work) = WORK.try_lock() else {
        return Err("Ce model est déjà en train de se télécharger.".into());
    };
    STOP.store(false, Ordering::Relaxed);
    let starter = pick(crate::config::total_ram_bytes());
    let target = models_dir.join(starter.file_name);
    starter.file.fetch(&target, &STOP, progress).await?;
    Ok(target)
}

pub fn cancel() {
    STOP.store(true, Ordering::Relaxed);
}

/// These two are small enough for the graphics chip of any Apple computer, which
/// reads a prompt four times faster than the processor, and are made for long contexts.
pub fn suit(cfg: &mut Config, model: &Path) {
    let name = model.file_name().unwrap_or_default();
    if [&SMALL, &LARGE]
        .iter()
        .any(|starter| name == starter.file_name)
    {
        cfg.server.ctx = 32_768;
        cfg.server.lazy_mode = false;
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            cfg.server.gpu_layers = 99;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_decides_which_model_is_offered() {
        let gb = 1024 * 1024 * 1024;
        assert_eq!(pick(Some(8 * gb)).name, SMALL.name);
        assert_eq!(pick(Some(16 * gb)).name, SMALL.name);
        assert_eq!(pick(Some(24 * gb)).name, LARGE.name);
        assert_eq!(pick(None).name, SMALL.name);
    }

    #[test]
    fn only_the_models_offered_get_their_settings() {
        let mut cfg = Config::default();
        let before = cfg.server.ctx;
        suit(&mut cfg, Path::new("/m/Olala-q5_k_m.gguf"));
        assert_eq!(cfg.server.ctx, before);
        suit(&mut cfg, &Path::new("/m").join(LARGE.file_name));
        assert_eq!(cfg.server.ctx, 32_768);
    }
}
