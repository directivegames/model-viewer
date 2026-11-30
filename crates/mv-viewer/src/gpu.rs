//! GPU device setup.

pub struct Gpu {
    /// Kept alive alongside the surfaces and devices created from it.
    pub _instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

/// Picks an adapter (compatible with `surface`, if given) and opens a device.
#[cfg(not(target_arch = "wasm32"))]
pub fn open(instance: wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Gpu, String> {
    pollster::block_on(open_async(instance, surface))
}

/// [`open`], for the browser, where the GPU answers asynchronously.
pub async fn open_async(
    instance: wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<Gpu, String> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|e| {
            if cfg!(target_os = "linux") {
                format!(
                    "no suitable GPU adapter: {e}. Model Viewer needs Vulkan; install your \
                     graphics driver's Vulkan support (on Ubuntu or Debian: mesa-vulkan-drivers)"
                )
            } else if cfg!(target_arch = "wasm32") {
                format!(
                    "no suitable GPU adapter: {e}. The web version needs WebGPU: a current \
                     Chrome, Edge or Safari, or Firefox on Windows"
                )
            } else {
                format!("no suitable GPU adapter: {e}")
            }
        })?;

    let optional = wgpu::Features::POLYGON_MODE_LINE;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("model viewer"),
            required_features: adapter.features() & optional,
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .map_err(|e| format!("cannot open GPU device: {e}"))?;

    Ok(Gpu {
        _instance: instance,
        adapter,
        device,
        queue,
    })
}
