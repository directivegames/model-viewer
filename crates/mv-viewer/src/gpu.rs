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
pub fn open(instance: wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Gpu, String> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: surface,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| {
        if cfg!(target_os = "linux") {
            format!(
                "no suitable GPU adapter: {e}. Model Viewer needs Vulkan; install your                  graphics driver's Vulkan support (on Ubuntu or Debian: mesa-vulkan-drivers)"
            )
        } else {
            format!("no suitable GPU adapter: {e}")
        }
    })?;

    let optional = wgpu::Features::POLYGON_MODE_LINE;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("model viewer"),
        required_features: adapter.features() & optional,
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .map_err(|e| format!("cannot open GPU device: {e}"))?;

    Ok(Gpu {
        _instance: instance,
        adapter,
        device,
        queue,
    })
}
