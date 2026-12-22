use nvml_wrapper::Nvml;

#[derive(Clone, Debug, Default)]
pub struct GpuInfo {
    pub name: String,
    pub memory_total: u64,
    pub memory_used: u64,
    pub driver: String,
    pub driver_major: u32,
}

pub fn gpu_info() -> Option<GpuInfo> {
    let nvml = Nvml::init().ok()?;
    let device = nvml.device_by_index(0).ok()?;
    let name = device.name().unwrap_or_else(|_| "NVIDIA GPU".to_string());
    let memory = device.memory_info().ok();
    let driver = nvml.sys_driver_version().unwrap_or_default();
    let driver_major = driver
        .trim()
        .split('.')
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    Some(GpuInfo {
        name,
        memory_total: memory.as_ref().map_or(0, |m| m.total),
        memory_used: memory.as_ref().map_or(0, |m| m.used),
        driver,
        driver_major,
    })
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while value >= 1024.0 && index < UNITS.len() - 1 {
        value /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{} {}", bytes, UNITS[index])
    } else {
        format!("{value:.1} {}", UNITS[index])
    }
}
