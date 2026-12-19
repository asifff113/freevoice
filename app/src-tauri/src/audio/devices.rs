//! Listing microphones (T05).

use cpal::traits::{DeviceTrait, HostTrait};

use super::MicInfo;

pub fn list_mics() -> anyhow::Result<Vec<MicInfo>> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|i| i.to_string());
    let mut mics = Vec::new();
    for d in host.input_devices()? {
        let Ok(id) = d.id().map(|i| i.to_string()) else {
            continue;
        };
        let name = d
            .description()
            .map(|x| x.name().to_string())
            .unwrap_or_else(|_| id.clone());
        mics.push(MicInfo {
            is_default: Some(&id) == default_id.as_ref(),
            id,
            name,
        });
    }
    Ok(mics)
}
