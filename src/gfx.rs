//! The graphics card: pictures as textures, and the few effects Slint cannot draw (light rim, soft sides).
use image::{RgbaImage, imageops::{self, FilterType}};
use slint::wgpu_30::wgpu;
use std::path::Path;

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Gfx {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipe: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
}

/// One effect picture. Units are logical pixels, angles are degrees.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Effect {
    pub size: [f32; 2],   // the picture
    pub cover: [f32; 2],  // the cover inside it
    pub race: f32,        // how far the sparks are, 0 to 181
    pub sparks: f32,
    pub orbit: f32,
    pub orbit_light: f32,
    pub glow: [f32; 4],
    pub sheen: f32,       // -0.7 to 0.7, crossing the cover
    pub soft: f32,        // soft sides, part of the width
    pub alpha: f32,
    pub mode: f32,        // 0 light, 1 soft cover
}

impl Gfx {
    pub fn new() -> Self {
        let mut backend_options = wgpu::BackendOptions::from_env_or_default();
        backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromHwnd;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            backend_options,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = wait(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })).expect("no graphics card with Direct3D 12");
        let (device, queue) = wait(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            required_features: adapter.features() & Clock::NEEDS,
            // small blocks: with larger ones a few leftovers of the covers' upload keep 100 MB alive
            memory_hints: wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: 8 << 20..8 << 20 },
            ..Default::default()
        })).expect("could not open the graphics card");
        let shader = device.create_shader_module(wgpu::include_wgsl!("effects.wgsl"));
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            primitive: Default::default(), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: size_of::<Effect>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        Self { instance, adapter, device, queue, pipe, sampler, uniform }
    }

    /// What another thread needs to share pictures with this card.
    pub fn parts(&self) -> (wgpu::Adapter, wgpu::Device) { (self.adapter.clone(), self.device.clone()) }

    pub fn draw(&self, target: &wgpu::Texture, picture: &wgpu::Texture, e: Effect) {
        let bytes = unsafe { std::slice::from_raw_parts((&raw const e).cast::<u8>(), size_of::<Effect>()) };
        self.queue.write_buffer(&self.uniform, 0, bytes);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None, layout: &self.pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&picture.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let view = target.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }
}

/// An empty texture Slint can show and we can draw into.
pub fn texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Send a picture to the graphics card. Works from any thread. Slint multiplies the colors by the alpha itself.
pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, p: RgbaImage) -> wgpu::Texture {
    let t = texture(device, p.width(), p.height());
    // in strips, so a big background never holds up the frame being drawn
    let (w, row) = (p.width(), p.width() as usize * 4);
    for (i, part) in p.as_raw().chunks(row * 128).enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: i as u32 * 128, z: 0 }, aspect: wgpu::TextureAspect::All },
            part,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: (part.len() / row) as u32, depth_or_array_layers: 1 },
        );
    }
    t
}

pub fn open(path: &Path) -> Option<RgbaImage> {
    image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok().map(|i| i.into_rgba8())
}

/// Steam's descriptions use AVIF, which Windows can read when `image` cannot.
pub fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    use windows::Win32::{Graphics::Imaging::*, System::Com::*};
    if let Ok(p) = image::load_from_memory(bytes) { return Some(p.into_rgba8()) }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let s = f.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let frame = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom).ok()?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 8192 || h > 8192 { return None }
        let mut px = vec![0u8; (w * h * 4) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        RgbaImage::from_raw(w, h, px)
    }
}

/// Stands in for a cover that does not exist: a quiet color that belongs to the name.
pub fn plain(name: &str) -> RgbaImage {
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    RgbaImage::from_fn(60, 90, |_, y| { let c = hsl(h as f32, 0.35, 0.30 - 0.16 * y as f32 / 90.); image::Rgba([(c[0] * 255.) as u8, (c[1] * 255.) as u8, (c[2] * 255.) as u8, 255]) })
}

/// A cover for a game that has only an icon: the icon, never enlarged, on its own color.
pub fn icon_cover(icon: &RgbaImage) -> RgbaImage {
    let seen = RgbaImage::from_fn(icon.width(), icon.height(), |x, y| { let p = *icon.get_pixel(x, y); if p[3] > 128 { p } else { image::Rgba([0, 0, 0, 255]) } });
    let h = hue(&seen);
    let mut p = RgbaImage::from_fn(600, 900, |_, y| { let c = hsl(h, 0.45, 0.34 - 0.2 * y as f32 / 900.); image::Rgba([(c[0] * 255.) as u8, (c[1] * 255.) as u8, (c[2] * 255.) as u8, 255]) });
    imageops::overlay(&mut p, icon, (600 - icon.width() as i64) / 2, (900 - icon.height() as i64) / 2);
    p
}

/// Like CSS `object-fit: cover`.
pub fn fill(p: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let k = (p.width() as f32 / w as f32).min(p.height() as f32 / h as f32);
    let (cw, ch) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let part = imageops::crop_imm(p, (p.width() - cw) / 2, (p.height() - ch) / 2, cw, ch);
    imageops::resize(&*part, w, h, FilterType::Triangle)
}

/// Like CSS `object-fit: contain`, never larger than it is.
pub fn inside(p: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let k = (w as f32 / p.width() as f32).min(h as f32 / p.height() as f32).min(1.);
    let p = imageops::resize(p, ((p.width() as f32 * k) as u32).max(1), ((p.height() as f32 * k) as u32).max(1), FilterType::Triangle);
    // empty pixels take the color beside them, or a logo gets a dark edge when the card scales it
    let mut o = p.clone();
    for (x, y, px) in o.enumerate_pixels_mut().filter(|x| x.2[3] == 0) {
        let near = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().filter_map(|(a, b)| p.get_pixel_checked(x.wrapping_add_signed(*a), y.wrapping_add_signed(*b))).max_by_key(|q| q[3]);
        if let Some(q) = near { *px = image::Rgba([q[0], q[1], q[2], 0]) }
    }
    o
}

fn tint(p: &mut RgbaImage, saturate: f32, brightness: f32) {
    for px in p.pixels_mut() {
        let l = 0.213 * px[0] as f32 + 0.715 * px[1] as f32 + 0.072 * px[2] as f32;
        for c in 0..3 { px[c] = ((l + (px[c] as f32 - l) * saturate) * brightness).clamp(0., 255.) as u8 }
    }
}

/// Glow's background: the picture blurred by `blur` px (at 1920 wide), a little more colorful, slightly zoomed. As small as the blur allows.
pub fn blurred_stage(hero: &RgbaImage, blur: f32) -> RgbaImage {
    let w = (9600. / blur.max(5.)) as u32;
    let h = w * 9 / 16;
    let mut p = imageops::fast_blur(&fill(hero, w, h), 5.);
    tint(&mut p, 1.3, 1.);
    imageops::crop_imm(&p, w * 19 / 192, h * 11 / 108, w * 154 / 192, h * 86 / 108).to_image()
}

/// The light behind a cover, made from its own colors. Matches the picture box in the Glow theme (1.6 x 1.4 covers).
/// `spill`: the wider light of Spill and Combined, for a box of 2.8 x 2.4 covers.
pub fn bloom(cover: &RgbaImage, spill: bool) -> RgbaImage {
    let ((w, h), (bw, bh), blur, saturate, light) = if spill { ((40, 59), (84, 108), 8.3, 2.2, 1.5) } else { ((50, 76), (84, 110), 7.5, 1.9, 1.25) };
    let small = fill(cover, w, h);
    // blurred with the colors weighed by the alpha, and in fractions: far out there is little of both
    let mut p = image::Rgba32FImage::new(bw, bh);
    for (x, y, px) in small.enumerate_pixels() { p.put_pixel(x + (bw - w) / 2, y + (bh - h) / 2, image::Rgba(px.0.map(|c| c as f32 / 255.))) }
    let p = imageops::fast_blur(&p, blur);
    let mut p = RgbaImage::from_fn(bw, bh, |x, y| { let [r, g, b, a] = p.get_pixel(x, y).0; image::Rgba([r / a.max(1e-6), g / a.max(1e-6), b / a.max(1e-6), a].map(|c| (c * 255.).round() as u8)) });
    tint(&mut p, saturate, light);
    p
}

/// The colors the lit rim takes from the cover next to it.
pub fn rim_colors(cover: &RgbaImage) -> RgbaImage {
    let mut p = imageops::fast_blur(&fill(cover, 48, 72), 1.8);
    tint(&mut p, 2.6, 1.7);
    p
}

/// The hue of the most colorful pixel.
pub fn hue(cover: &RgbaImage) -> f32 {
    let small = imageops::resize(cover, 24, 36, FilterType::Triangle);
    let (r, g, b) = small.pixels().map(|p| (p[0] as f32, p[1] as f32, p[2] as f32))
        .max_by(|a, b| { let k = |c: &(f32, f32, f32)| c.0.max(c.1).max(c.2) - c.0.min(c.1).min(c.2); k(a).total_cmp(&k(b)) }).unwrap();
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = (hi - lo).max(1.);
    let h = if hi == r { (g - b) / d } else if hi == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
    (h * 60.).rem_euclid(360.)
}

pub fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let f = |n: f32| { let k = (n + h / 30.) % 12.; l - s * l.min(1. - l) * (k - 3.).min(9. - k).clamp(-1., 1.) };
    [f(0.), f(8.), f(4.)]
}

/// wgpu finishes these on the spot on Windows; this just takes the answer.
fn wait<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop { if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v } std::thread::yield_now() }
}

/// Times the graphics card itself, for the measured run.
pub struct Clock { sets: Vec<wgpu::QuerySet>, used: u32 }
impl Clock {
    const NEEDS: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    pub fn new(g: &Gfx) -> Option<Self> { g.device.features().contains(Self::NEEDS).then(|| Self { sets: vec![], used: 0 }) }
    /// Notes the moment the card gets here; returns which note it is.
    pub fn mark(&mut self, g: &Gfx) -> u32 {
        let (n, i) = (self.used, self.used % 4096);
        if i == 0 { self.sets.push(g.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 4096 })) }
        let mut e = g.device.create_command_encoder(&Default::default());
        e.write_timestamp(self.sets.last().unwrap(), i);
        g.queue.submit([e.finish()]);
        self.used += 1;
        n
    }
    /// All notes so far, in milliseconds.
    pub fn read(&self, g: &Gfx) -> Vec<f64> {
        let mut all = vec![];
        for (k, set) in self.sets.iter().enumerate() {
            let n = (self.used - k as u32 * 4096).min(4096);
            let buf = |usage| g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: n as u64 * 8, usage, mapped_at_creation: false });
            let (a, b) = (buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC), buf(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ));
            let mut e = g.device.create_command_encoder(&Default::default());
            e.resolve_query_set(set, 0..n, &a, 0);
            e.copy_buffer_to_buffer(&a, 0, &b, 0, n as u64 * 8);
            g.queue.submit([e.finish()]);
            b.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
            let k = g.queue.get_timestamp_period() as f64 / 1e6;
            all.extend(b.slice(..).get_mapped_range().expect("times").chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap()) as f64 * k));
        }
        all
    }
}
