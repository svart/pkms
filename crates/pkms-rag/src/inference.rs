use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use ort::{environment::Environment, memory::DeviceType};

use crate::embeddings::OPENVINO_LINUX_PLUGIN;

const OPENVINO_PROVIDER: &str = "OpenVINOExecutionProvider";

pub(crate) fn environment() -> Result<Environment> {
    static ENVIRONMENT: OnceLock<Result<Environment, String>> = OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| {
            ort::init()
                .with_name("pkms-rag")
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .cloned()
        .map_err(|error| anyhow!("failed to initialize ONNX Runtime: {error}"))
}

pub(crate) fn require_gpu(configured_plugin: Option<&Path>) -> Result<()> {
    static REGISTERED_PLUGIN: Mutex<Option<PathBuf>> = Mutex::new(None);

    let library = configured_plugin
        .map(std::path::absolute)
        .transpose()
        .context("failed to resolve the OpenVINO plugin path")?
        .or_else(find_system_plugin)
        .context("OpenVINO plugin not found in standard library directories")?;
    let env = environment()?;
    let mut registered = REGISTERED_PLUGIN
        .lock()
        .map_err(|_| anyhow!("OpenVINO plugin registration lock is poisoned"))?;
    match registered.as_deref() {
        Some(path) if path != library => bail!("OpenVINO was already loaded from a different path"),
        Some(_) => {}
        None => {
            env.register_ep_library(OPENVINO_PROVIDER, &library)
                .with_context(|| format!("failed to load OpenVINO plugin {}", library.display()))?;
            *registered = Some(library);
        }
    }
    ensure!(
        env.devices()
            .any(|device| matches!(device.ep(), Ok(OPENVINO_PROVIDER))
                && device.hardware_device().ty() == DeviceType::GPU),
        "OpenVINO did not expose a GPU device to ONNX Runtime"
    );
    Ok(())
}

fn find_system_plugin() -> Option<PathBuf> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return None;
    }

    // ONNX Runtime interprets a bare filename relative to the executable.
    [
        "/usr/local/lib",
        "/usr/local/lib64",
        "/usr/local/lib/x86_64-linux-gnu",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
    ]
    .into_iter()
    .map(|dir| Path::new(dir).join(OPENVINO_LINUX_PLUGIN))
    .find(|path| path.is_file())
}
