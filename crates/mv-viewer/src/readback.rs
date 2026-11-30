//! Copying a rendered texture back from the GPU: waited for on the desktop
//! (screenshots, Copy View, Save View), awaited in the browser, where the
//! page's thread must not block.

/// A texture of 4-byte pixels being copied into a buffer the CPU can read.
pub struct Readback {
    buffer: wgpu::Buffer,
    size: (u32, u32),
    /// Bytes per row in the buffer (rows are padded for the copy).
    padded: u32,
    /// The texture is BGRA: swap to RGBA when reading.
    bgra: bool,
}

impl Readback {
    /// Starts copying `texture` (`size` pixels) back from the GPU.
    pub fn start(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        size: (u32, u32),
    ) -> Readback {
        let row = size.0 * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded * size.1) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.1),
                },
            },
            wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let bgra = matches!(
            texture.format(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        Readback {
            buffer,
            size,
            padded,
            bgra,
        }
    }

    /// Waits for the copy and returns the pixels as RGBA, rows packed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait(self, device: &wgpu::Device) -> Result<Vec<u8>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU readback failed: {e}"))?;
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("GPU readback failed: {e}"))?;
        self.pixels()
    }

    /// The pixels as RGBA, rows packed, once the browser has copied them.
    #[cfg(target_arch = "wasm32")]
    pub async fn read(self) -> Result<Vec<u8>, String> {
        use std::cell::Cell;
        use std::rc::Rc;
        let mapped = Rc::new(Cell::new(None));
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            let mapped = mapped.clone();
            self.buffer.map_async(wgpu::MapMode::Read, .., move |r| {
                mapped.set(Some(r));
                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
            });
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        mapped
            .take()
            .ok_or("GPU readback failed")?
            .map_err(|e| format!("GPU readback failed: {e}"))?;
        self.pixels()
    }

    fn pixels(&self) -> Result<Vec<u8>, String> {
        let (w, h) = self.size;
        let row = (w * 4) as usize;
        let data = self
            .buffer
            .get_mapped_range(..)
            .map_err(|e| e.to_string())?;
        let mut pixels = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            let start = y * self.padded as usize;
            pixels.extend_from_slice(&data[start..start + row]);
        }
        if self.bgra {
            for px in pixels.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        Ok(pixels)
    }
}
