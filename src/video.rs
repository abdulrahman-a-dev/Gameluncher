//! Trailers: Windows' own player (Media Foundation) decodes on the graphics card and hands us each picture.
//! It plays Steam's HLS streams with sound, and local files.
use crate::gfx::{FORMAT, Gfx};
use slint::wgpu_30::wgpu::{self, hal};
use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::*}, mpsc::{Receiver, RecvTimeoutError, Sender, channel}};
use std::time::Duration;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct3D::*, Direct3D11::*, Direct3D12::*, Dxgi::{Common::*, *}},
        Media::MediaFoundation::*,
        System::Com::*,
    },
    core::*,
};

const RING: usize = 3;
const SIZE: (u32, u32) = (1920, 1080);

pub enum Cmd { Load(String), Play, Pause, Stop, Sound(bool, f64) }

/// Newest picture: which texture, and the fence value that says it is finished. Packed as value * RING + index.
#[derive(Default)]
struct Shared { newest: AtomicU64, error: Mutex<Option<String>> }

pub struct Player {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    fence: ID3D12Fence,
    pub textures: Vec<wgpu::Texture>,
    seen: u64,
}

// Direct3D 12 fences may be used from any thread
unsafe impl Send for Player {}

impl Player {
    pub fn new((adapter, device): &(wgpu::Adapter, wgpu::Device), wake: impl Fn() + Send + 'static) -> Result<Self> {
        unsafe {
            let dx12 = device.as_hal::<hal::api::Dx12>().ok_or(E_FAIL)?;
            let card: IDXGIAdapter = adapter.as_hal::<hal::api::Dx12>().ok_or(E_FAIL)?.as_raw().cast()?;
            let mut dev = None;
            D3D11CreateDevice(&card, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
            let dev: ID3D11Device5 = dev.ok_or(E_FAIL)?.cast()?;
            let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);

            // pictures and a fence that both Direct3D 11 (video) and 12 (Slint) can use without copying
            let mut fence11: Option<ID3D11Fence> = None;
            dev.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut fence11)?;
            let fence11 = fence11.ok_or(E_FAIL)?;
            let h = fence11.CreateSharedHandle(None, GENERIC_ALL.0, None)?;
            let mut fence: Option<ID3D12Fence> = None;
            dx12.raw_device().OpenSharedHandle(h, &mut fence)?;
            CloseHandle(h)?;
            let (mut pics, mut textures) = (vec![], vec![]);
            for _ in 0..RING {
                let mut t = None;
                dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                    Width: SIZE.0, Height: SIZE.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, CPUAccessFlags: 0,
                    MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED.0) as u32,
                }, None, Some(&mut t))?;
                let t = t.ok_or(E_FAIL)?;
                let h = t.cast::<IDXGIResource1>()?.CreateSharedHandle(None, (DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE).0, None)?;
                let mut r: Option<ID3D12Resource> = None;
                dx12.raw_device().OpenSharedHandle(h, &mut r)?;
                CloseHandle(h)?;
                let size = wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 };
                let raw = hal::dx12::Device::texture_from_raw(r.ok_or(E_FAIL)?, FORMAT, wgpu::TextureDimension::D2, size, 1, 1);
                textures.push(device.create_texture_from_hal::<hal::api::Dx12>(raw, &wgpu::TextureDescriptor {
                    label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
                }, wgpu::TextureUses::PRESENT));
                pics.push(t);
            }
            let (tx, rx) = channel();
            let shared = Arc::new(Shared::default());
            let s = shared.clone();
            std::thread::Builder::new().name("trailer".into()).spawn(move || {
                if let Err(e) = run(dev, fence11, pics, rx, &s, wake) { *s.error.lock().unwrap() = Some(e.to_string()) }
            }).map_err(|_| Error::from(E_FAIL))?;
            Ok(Self { tx, shared, fence: fence.ok_or(E_FAIL)?, textures, seen: 0 })
        }
    }
    pub fn send(&self, c: Cmd) { let _ = self.tx.send(c); }
    pub fn error(&self) -> Option<String> { self.shared.error.lock().unwrap().take() }
    /// Forget pictures of the previous trailer.
    pub fn reset(&mut self) { self.seen = self.shared.newest.load(Acquire) }
    /// Index of a new picture, if one arrived. The graphics card waits until it is fully written.
    pub fn newest(&mut self, g: &Gfx) -> Option<usize> {
        let n = self.shared.newest.load(Acquire);
        if n <= self.seen { return None }
        self.seen = n;
        unsafe { g.queue.as_hal::<hal::api::Dx12>()?.as_raw().Wait(&self.fence, n / RING as u64).ok()? };
        Some((n % RING as u64) as usize)
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<Mutex<Option<String>>>);
impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, p1: usize, p2: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 { *self.0.lock().unwrap() = Some(format!("trailer error {p1}, {p2:#x}")) }
        Ok(())
    }
}

fn run(dev: ID3D11Device5, fence: ID3D11Fence, pics: Vec<ID3D11Texture2D>, rx: Receiver<Cmd>, s: &Shared, wake: impl Fn()) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let ctx: ID3D11DeviceContext4 = dev.GetImmediateContext()?.cast()?;
        let (mut token, mut mgr) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
        let mgr = mgr.ok_or(E_FAIL)?;
        mgr.ResetDevice(&dev, token)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 3)?;
        let attrs = attrs.ok_or(E_FAIL)?;
        let failed = Arc::new(Mutex::new(None));
        let notify: IMFMediaEngineNotify = Notify(failed.clone()).into();
        attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &mgr)?;
        attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM.0 as u32)?;
        let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_ALL)?;
        let engine = factory.CreateInstance(0, &attrs)?;
        engine.SetLoop(true)?;
        engine.SetMuted(true)?;

        let (mut value, mut playing) = (0u64, false);
        loop {
            // between pictures: wait for orders, at most one refresh
            match if playing { rx.recv_timeout(Duration::from_millis(3)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } {
                Ok(Cmd::Load(url)) => { failed.lock().unwrap().take(); engine.SetSource(&BSTR::from(url))?; engine.Load()?; }
                Ok(Cmd::Play) => { engine.Play()?; playing = true }
                Ok(Cmd::Pause) => { playing = false; engine.Pause()? }
                Ok(Cmd::Stop) => { playing = false; engine.Pause()?; engine.SetSource(&BSTR::new()).ok(); }
                Ok(Cmd::Sound(on, volume)) => { engine.SetMuted(!on)?; engine.SetVolume(volume)?; }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => { engine.Shutdown()?; return Ok(()) }
            }
            if let Some(e) = failed.lock().unwrap().take() { *s.error.lock().unwrap() = Some(e); wake() }
            if playing && engine.OnVideoStreamTick().is_ok_and(|t| t > 0) {
                value += 1;
                let i = value as usize % RING;
                let all = RECT { left: 0, top: 0, right: SIZE.0 as i32, bottom: SIZE.1 as i32 };
                if engine.TransferVideoFrame(&pics[i], None, &all, None).is_ok() {
                    ctx.Signal(&fence, value)?;
                    ctx.Flush();
                    s.newest.store(value * RING as u64 + i as u64, Release);
                    wake();
                }
            }
        }
    }
}
