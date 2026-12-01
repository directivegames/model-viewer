//! GPU device setup.

pub struct Gpu {
    /// Kept alive alongside the surfaces and devices created from it; the
    /// desktop window makes its surface with it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// An instance with every backend wgpu was built with (or `WGPU_BACKEND`):
/// the browser's WebGPU.
#[cfg(target_arch = "wasm32")]
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

/// The backends to try, one at a time. Setting up several at once costs
/// startup time for nothing: on Windows, Vulkan and DX12 together take about
/// 300 ms longer than Vulkan alone, which wgpu picked anyway when both were
/// there. So Vulkan first, then DX12 (no Vulkan driver). Elsewhere the build
/// has one backend; `WGPU_BACKEND` overrides.
#[cfg(not(target_arch = "wasm32"))]
fn backend_order() -> Vec<wgpu::Backends> {
    if cfg!(windows) && wgpu::Backends::from_env().is_none() {
        vec![wgpu::Backends::VULKAN, wgpu::Backends::DX12]
    } else {
        vec![wgpu::InstanceDescriptor::new_without_display_handle_from_env().backends]
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn instance_with(backends: wgpu::Backends) -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    desc.backends = backends;
    wgpu::Instance::new(desc)
}

/// Opens the GPU without a window: for screenshots, and for the window while
/// it is being created (see [`for_window`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn open() -> Result<Gpu, String> {
    let mut error = String::from("no GPU backend");
    for backends in backend_order() {
        match pollster::block_on(open_async(instance_with(backends), None)) {
            Ok(gpu) => return Ok(gpu),
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// The GPU and a surface for `window`: `early` (from [`open`], started
/// before the window existed) if it can draw in the window, else the first
/// backend with an adapter that can.
#[cfg(not(target_arch = "wasm32"))]
pub fn for_window(
    early: Result<Gpu, String>,
    window: std::sync::Arc<winit::window::Window>,
) -> Result<(Gpu, wgpu::Surface<'static>), String> {
    if let Ok(gpu) = early
        && let Ok(surface) = gpu.instance.create_surface(window.clone())
        && gpu.adapter.is_surface_supported(&surface)
    {
        return Ok((gpu, surface));
    }
    let mut error = String::from("no GPU backend");
    for backends in backend_order() {
        let instance = instance_with(backends);
        let surface = match instance.create_surface(window.clone()) {
            Ok(surface) => surface,
            Err(e) => {
                error = format!("cannot create a drawing surface: {e}");
                continue;
            }
        };
        match pollster::block_on(open_async(instance, Some(&surface))) {
            Ok(gpu) => return Ok((gpu, surface)),
            Err(e) => error = e,
        }
    }
    Err(error)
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
        instance,
        adapter,
        device,
        queue,
    })
}
