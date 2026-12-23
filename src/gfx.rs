//! GPU drawing layer: Direct3D11 device -> Direct2D 1.1 device context -> DXGI composition
//! swap chain -> DirectComposition visual on the HWND. DirectWrite for text (Segoe UI Variable).
//! The same device context also renders offscreen to a bitmap for PNG snapshots.

use crate::palette::Color;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
#[allow(unused_imports)]
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq)]
pub enum Align { Left, Center, Right }

pub fn c2d(c: Color) -> D2D1_COLOR_F { D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a } }
pub fn rf(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }
pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().collect() }
/// NUL-terminated, for Win32 path arguments
fn wz(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

pub struct Icon { geo: ID2D1PathGeometry, fill: bool }

pub struct Gfx {
    pub factory: ID2D1Factory1,
    pub dwrite: IDWriteFactory,
    pub d3d: ID3D11Device,
    pub dxgi_device: IDXGIDevice,
    pub dc: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    dash: ID2D1StrokeStyle,
    formats: RefCell<HashMap<(u32, u32), IDWriteTextFormat>>,
    layouts: RefCell<HashMap<(String, u32, u32, u32, u32, u8), IDWriteTextLayout>>,
    d2d_device: ID2D1Device,
    bound: std::cell::Cell<bool>,
    /// backdrop image, pre-scaled to the panel in pixels (cover fit): (w, h, bitmap)
    backdrop: RefCell<Option<(u32, u32, ID2D1Bitmap1)>>,
    typo: IDWriteTypography,
    icons: HashMap<&'static str, Vec<Icon>>,
    #[cfg_attr(not(feature = "proof"), allow(dead_code))]
    pub warp: bool,
}

pub struct WinTarget {
    pub swap: IDXGISwapChain1,
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    _root: IDCompositionVisual,
    vp: IDCompositionVisual,
    content: IDCompositionVisual,
    bar: IDCompositionVisual,
    surf: Option<(IDCompositionSurface, u32, u32)>,
    bar_surf: Option<(IDCompositionSurface, u32, u32, u32)>,
    /// 2.0.8: the answer ring's own small surface, on top of everything (None: not drawn yet)
    ring: IDCompositionVisual,
    ring_surf: Option<(IDCompositionSurface, u32)>,
    ring_on: bool,
    pub w: u32,
    pub h: u32,
}

/// Viewport top, viewport height and content scroll in whole pixels, as DirectComposition
/// shows them: set_layers places the layers with these and the clicks are tested on them
pub fn layer_px(dpi: f32, top: f32, vh: f32, scroll: f32) -> (f32, f32, f32) {
    let k = dpi / 96.0;
    ((top * k).round(), (vh * k).round(), (scroll * k).round())
}

/// 2.0.8: where the answer ring's own surface goes. The ring's box (x, y, size in DIP) lands on
/// a fractional pixel: the surface starts on the whole pixel one left/above it (a 1 px margin
/// for antialiasing), and the ring is drawn inside it at (dx, dy) DIP, so it covers exactly the
/// pixels it covers when drawn in the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingPx { pub ox: i32, pub oy: i32, pub side: u32, pub dx: f32, pub dy: f32 }
pub fn ring_px(x: f32, y: f32, size: f32, dpi: f32) -> RingPx {
    let k = dpi / 96.0;
    let (px, py) = (x * k, y * k);
    let (ox, oy) = (px.floor() as i32 - 1, py.floor() as i32 - 1);
    RingPx { ox, oy, side: (size * k).ceil() as u32 + 3, dx: (px - ox as f32) / k, dy: (py - oy as f32) / k }
}

/// Premultiplied source-over of `src` (sw x sh BGRA) onto `dst` (dw x dh) at (ox, oy), as
/// DirectComposition composes a visual over the one under it (the proofs of the ring surface)
#[cfg(any(feature = "proof", test))]
pub fn blend_over(dst: &mut [u8], dw: u32, dh: u32, src: &[u8], sw: u32, sh: u32, ox: i32, oy: i32) {
    for y in 0..sh as i32 {
        let ty = oy + y;
        if ty < 0 || ty >= dh as i32 { continue; }
        for x in 0..sw as i32 {
            let tx = ox + x;
            if tx < 0 || tx >= dw as i32 { continue; }
            let s = &src[((y * sw as i32 + x) * 4) as usize..][..4];
            let d = &mut dst[((ty * dw as i32 + tx) * 4) as usize..][..4];
            let inv = 255 - s[3] as u32;
            for c in 0..4 { d[c] = (s[c] as u32 + (d[c] as u32 * inv + 127) / 255).min(255) as u8; }
        }
    }
}

impl Gfx {
    /// gpu=false: WARP (Direct3D software rasterizer, multithreaded). Lowest RAM on UMA ARM64
    /// laptops, where every GPU allocation counts as process private memory. DWM still composes
    /// the window (Acrylic, rounded corners) on the GPU.
    pub fn new(gpu: bool) -> Result<Gfx> {
        unsafe {
            let mut dev: Option<ID3D11Device> = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let mut warp = false;
            if !gpu || D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).is_err() {
                warp = true;
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
            }
            let d3d = dev.unwrap();
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            let opts = D2D1_FACTORY_OPTIONS { debugLevel: D2D1_DEBUG_LEVEL_NONE };
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&opts))?;
            let d2d_device = factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let d2d_device: ID2D1Device = d2d_device.cast()?;
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, dashStyle: D2D1_DASH_STYLE_SOLID, dashOffset: 0.0,
                    transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                },
                None,
            )?;
            let dash = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_FLAT, endCap: D2D1_CAP_STYLE_FLAT, dashCap: D2D1_CAP_STYLE_FLAT,
                    lineJoin: D2D1_LINE_JOIN_MITER, miterLimit: 10.0, dashStyle: D2D1_DASH_STYLE_CUSTOM, dashOffset: 0.0,
                    transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                },
                Some(&[3.0, 3.0]),
            )?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(if std::env::var("FCR_ISO").is_ok() { DWRITE_FACTORY_TYPE_ISOLATED } else { DWRITE_FACTORY_TYPE_SHARED })?;
            let typo = dwrite.CreateTypography()?;
            typo.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let mut g = Gfx {
                factory, dwrite, d3d, dxgi_device, dc, brush: brush.cast()?, round: round.cast()?, dash: dash.cast()?,
                formats: RefCell::new(HashMap::new()), layouts: RefCell::new(HashMap::new()), d2d_device, bound: std::cell::Cell::new(false), backdrop: RefCell::new(None), typo, icons: HashMap::new(), warp,
            };
            g.load_icons()?;
            Ok(g)
        }
    }

    pub fn create_window_target(&self, hwnd: HWND, w: u32, h: u32) -> Result<WinTarget> {
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1), Height: h.max(1), Format: DXGI_FORMAT_B8G8R8A8_UNORM, Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2, Scaling: DXGI_SCALING_STRETCH, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED, Flags: 0,
            };
            let swap = factory.CreateSwapChainForComposition(&self.d3d, &desc, None)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&self.dxgi_device)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            // root (base swap chain) > viewport (clip) > content surface; scrollbar thumb on top
            let root = dcomp.CreateVisual()?;
            root.SetContent(&swap)?;
            let vp = dcomp.CreateVisual()?;
            let content = dcomp.CreateVisual()?;
            let bar = dcomp.CreateVisual()?;
            let ring = dcomp.CreateVisual()?;
            vp.AddVisual(&content, true, None::<&IDCompositionVisual>)?;
            root.AddVisual(&vp, true, None::<&IDCompositionVisual>)?;
            root.AddVisual(&bar, true, &vp)?;
            root.AddVisual(&ring, true, &bar)?;
            vp.SetOffsetX2(-100000.0)?;
            bar.SetOffsetX2(-100000.0)?;
            ring.SetOffsetX2(-100000.0)?;
            target.SetRoot(&root)?;
            dcomp.Commit()?;
            Ok(WinTarget { swap, dcomp, _target: target, _root: root, vp, content, bar, surf: None, bar_surf: None, ring, ring_surf: None, ring_on: false, w, h })
        }
    }

    pub fn bind_swap(&self, t: &WinTarget, dpi: f32) -> Result<()> {
        if self.bound.get() { unsafe { self.dc.SetDpi(dpi, dpi); } return Ok(()); }
        unsafe {
            let surface: IDXGISurface = t.swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi, dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bmp = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&bmp);
            self.dc.SetDpi(dpi, dpi);
            // bound only once the target is set: a failure above is tried again next frame
            self.bound.set(true);
            Ok(())
        }
    }

    pub fn unbind(&self) { self.bound.set(false); unsafe { self.dc.SetTarget(None::<&ID2D1Image>); } }

    /// Give memory back while the flyout is hidden: drop the target, D2D caches and text
    /// layouts, then ask the driver to trim (IDXGIDevice3::Trim).
    pub fn trim(&self) {
        self.unbind();
        self.layouts.borrow_mut().clear();
        unsafe {
            self.d2d_device.ClearResources(0);
            // deferred destruction: objects released above only die on a flush
            if let Ok(ctx) = self.d3d.GetImmediateContext() { ctx.ClearState(); ctx.Flush(); }
            if let Ok(d3) = self.dxgi_device.cast::<IDXGIDevice3>() { d3.Trim(); }
        }
    }

    pub fn resize(&self, t: &mut WinTarget, w: u32, h: u32) -> Result<()> {
        self.unbind();
        unsafe { t.swap.ResizeBuffers(0, w.max(1), h.max(1), DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?; }
        t.w = w;
        t.h = h;
        Ok(())
    }

    /// Draw the scrolled content into its own DirectComposition surface (redrawn only when it changes).
    pub fn draw_content_surface(&self, t: &mut WinTarget, wpx: u32, hpx: u32, dpi: f32, draw: &mut dyn FnMut(&Gfx)) -> Result<()> {
        unsafe {
            let wpx = wpx.max(1);
            let hpx = hpx.max(1).min(16384);
            if t.surf.as_ref().map(|s| s.1 != wpx || s.2 != hpx).unwrap_or(true) {
                let sf = t.dcomp.CreateSurface(wpx, hpx, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                t.content.SetContent(&sf)?;
                t.surf = Some((sf, wpx, hpx));
            }
            let sf = &t.surf.as_ref().unwrap().0;
            self.paint_surface(sf, wpx, hpx, dpi, draw)
        }
    }

    fn paint_surface(&self, sf: &IDCompositionSurface, wpx: u32, hpx: u32, dpi: f32, draw: &mut dyn FnMut(&Gfx)) -> Result<()> {
        unsafe {
            let mut off = POINT::default();
            let dxs: IDXGISurface = sf.BeginDraw(None, &mut off)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi, dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            // every exit after BeginDraw goes through EndDraw: the surface is never left open
            let bmp = match self.dc.CreateBitmapFromDxgiSurface(&dxs, Some(&props)) { Ok(b) => b, Err(e) => { let _ = sf.EndDraw(); return Err(e); } };
            self.unbind();
            self.dc.SetTarget(&bmp);
            self.dc.SetDpi(dpi, dpi);
            self.begin();
            let k = 96.0 / dpi;
            let (ox, oy) = (off.x as f32 * k, off.y as f32 * k);
            // the surface may live in an atlas: only touch our own rectangle
            self.dc.PushAxisAlignedClip(&rf(ox, oy, wpx as f32 * k, hpx as f32 * k), D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            self.dc.SetTransform(&Matrix3x2::translation(ox, oy));
            draw(self);
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.PopAxisAlignedClip();
            let r = self.end();
            let e = sf.EndDraw();
            self.unbind();
            r.and(e)
        }
    }

    /// Place the content (viewport clip + scroll offset) and the scrollbar thumb, then commit.
    /// The click targets use the same whole pixels (layer_px).
    /// Scrolling is just this call: DirectComposition moves pixels already drawn.
    pub fn set_layers(&self, t: &mut WinTarget, dpi: f32, top: f32, vh: f32, scroll: f32, thumb: Option<(f32, f32, f32, f32)>, thumb_color: Color) -> Result<()> {
        unsafe {
            let k = dpi / 96.0;
            let (tp, hp, op) = layer_px(dpi, top, vh, scroll);
            t.vp.SetOffsetX2(0.0)?;
            t.vp.SetOffsetY2(tp)?;
            t.vp.SetClip2(&rf(0.0, 0.0, t.w as f32, hp))?;
            t.content.SetOffsetY2(-op)?;
            match thumb {
                Some((x, y, w, h)) => {
                    let (wp, hp) = ((w * k).round() as u32, (h * k).round() as u32);
                    let col = ((thumb_color.r * 255.0) as u32) << 24 | ((thumb_color.g * 255.0) as u32) << 16 | ((thumb_color.b * 255.0) as u32) << 8 | ((thumb_color.a * 255.0) as u32);
                    if t.bar_surf.as_ref().map(|b| b.1 != wp || b.2 != hp || b.3 != col).unwrap_or(true) {
                        let sf = t.dcomp.CreateSurface(wp.max(1), hp.max(1), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                        self.paint_surface(&sf, wp.max(1), hp.max(1), dpi, &mut |g| g.fill_rr(0.0, 0.0, w, h, 3.0, thumb_color))?;
                        t.bar.SetContent(&sf)?;
                        t.bar_surf = Some((sf, wp, hp, col));
                    }
                    t.bar.SetOffsetX2((x * k).round())?;
                    t.bar.SetOffsetY2((y * k).round())?;
                }
                None => { t.bar.SetOffsetX2(-100000.0)?; }
            }
            t.dcomp.Commit()
        }
    }

    /// 2.0.8: the answer ring in its own surface over the frame: only its few pixels are drawn
    /// and composed on each turn, instead of the whole flyout. `at` = its box (x, y DIP), None
    /// = hidden. `draw` paints the ring at (dx, dy) DIP inside the surface (ring_px).
    pub fn set_ring(&self, t: &mut WinTarget, dpi: f32, at: Option<(f32, f32)>, size: f32, draw: &mut dyn FnMut(&Gfx, f32, f32)) -> Result<()> {
        unsafe {
            let Some((x, y)) = at else {
                if !t.ring_on { return Ok(()); }
                t.ring.SetOffsetX2(-100000.0)?;
                t.ring_on = false;
                return t.dcomp.Commit();
            };
            let r = ring_px(x, y, size, dpi);
            if t.ring_surf.as_ref().map(|s| s.1 != r.side).unwrap_or(true) {
                let sf = t.dcomp.CreateSurface(r.side, r.side, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                t.ring.SetContent(&sf)?;
                t.ring_surf = Some((sf, r.side));
            }
            let sf = t.ring_surf.as_ref().unwrap().0.clone();
            self.paint_surface(&sf, r.side, r.side, dpi, &mut |g| draw(g, r.dx, r.dy))?;
            t.ring.SetOffsetX2(r.ox as f32)?;
            t.ring.SetOffsetY2(r.oy as f32)?;
            t.ring_on = true;
            t.dcomp.Commit()
        }
    }

    pub fn hide_layers(&self, t: &mut WinTarget) -> Result<()> {
        unsafe {
            t.vp.SetOffsetX2(-100000.0)?;
            t.bar.SetOffsetX2(-100000.0)?;
            t.dcomp.Commit()
        }
    }

    /// Detach the composition tree so DWM lets go of every surface (before dropping the target)
    pub fn teardown_target(&self, t: &mut WinTarget) {
        self.unbind();
        unsafe {
            let _ = t.content.SetContent(None::<&windows::core::IUnknown>);
            let _ = t.bar.SetContent(None::<&windows::core::IUnknown>);
            let _ = t.ring.SetContent(None::<&windows::core::IUnknown>);
            let _ = t._root.SetContent(None::<&windows::core::IUnknown>);
            let _ = t._target.SetRoot(None::<&IDCompositionVisual>);
            let _ = t.dcomp.Commit();
            let _ = t.dcomp.WaitForCommitCompletion();
        }
        t.surf = None;
        t.bar_surf = None;
        t.ring_surf = None;
        t.ring_on = false;
    }

    /// D3D11 destroys objects lazily: clear and flush so the device really goes away
    pub fn flush_device(&self) {
        unsafe {
            self.dc.SetTarget(None::<&ID2D1Image>);
            self.layouts.borrow_mut().clear();
            self.d2d_device.ClearResources(0);
            if let Ok(ctx) = self.d3d.GetImmediateContext() { ctx.ClearState(); ctx.Flush(); }
        }
    }

    /// Release the content surfaces (called while hidden)
    pub fn drop_layers(&self, t: &mut WinTarget) {
        unsafe {
            let _ = t.content.SetContent(None::<&windows::core::IUnknown>);
            let _ = t.bar.SetContent(None::<&windows::core::IUnknown>);
            let _ = t.ring.SetContent(None::<&windows::core::IUnknown>);
            let _ = t.ring.SetOffsetX2(-100000.0);
            let _ = t.dcomp.Commit();
        }
        t.surf = None;
        t.bar_surf = None;
        t.ring_surf = None;
        t.ring_on = false;
    }

    /// Decode once with WIC, crop to cover the panel and scale to its pixel size, so the GPU
    /// side only holds one panel-sized bitmap (about 3 MB at 150 %).
    fn load_backdrop(&self, path: &std::path::Path, wpx: u32, hpx: u32) -> Result<(Vec<u8>, u32, u32)> {
        use windows::Win32::Graphics::Imaging::*;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        fn pixels(src: &IWICBitmapSource) -> Result<(Vec<u8>, u32, u32)> {
            let (mut w, mut h) = (0u32, 0u32);
            unsafe { src.GetSize(&mut w, &mut h)?; }
            let mut buf = vec![0u8; (w * h * 4) as usize];
            unsafe { src.CopyPixels(std::ptr::null(), w * 4, &mut buf)?; }
            Ok((buf, w, h))
        }
        let _com = crate::util::Com::sta();
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            // small pre-cropped copy next to the source: the 3.6 MB poster is decoded only once
            let (sw, sh) = ((wpx / 3).max(1), (hpx / 3).max(1));
            let cached = path.with_file_name(format!("backdrop-{sw}x{sh}.png"));
            let fresh = std::fs::metadata(&cached).and_then(|c| Ok((c.modified()?, std::fs::metadata(path)?.modified()?))).map(|(c, s)| c >= s).unwrap_or(false);
            if fresh {
                let cp = wz(&cached.to_string_lossy());
                if let Ok(dec) = wic.CreateDecoderFromFilename(PCWSTR(cp.as_ptr()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand) {
                    let fr = dec.GetFrame(0)?;
                    let conv = wic.CreateFormatConverter()?;
                    conv.Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
                    return pixels(&conv);
                }
            }
            let p = wz(&path.to_string_lossy());
            let dec = wic.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = dec.GetFrame(0)?;
            let (mut iw, mut ih) = (0u32, 0u32);
            frame.GetSize(&mut iw, &mut ih)?;
            // cover: keep the panel aspect, centred horizontally, anchored a little above centre
            let pa = wpx as f32 / hpx as f32;
            let ia = iw as f32 / ih as f32;
            let (cw, ch) = if ia > pa { ((ih as f32 * pa) as u32, ih) } else { (iw, (iw as f32 / pa) as u32) };
            // zoom 1.15 and start 12 % down: the cross and the quote land in the faded header
            // zone, the face and robe behind the calm part of the timeline
            let (cw, ch) = ((cw as f32 / 1.15) as u32, (ch as f32 / 1.15) as u32);
            let cx = (iw - cw) / 2;
            let cy = ((ih as f32 * 0.12) as u32).min(ih - ch);
            let clip = wic.CreateBitmapClipper()?;
            clip.Initialize(&frame, &WICRect { X: cx as i32, Y: cy as i32, Width: cw as i32, Height: ch as i32 })?;
            let sc = wic.CreateBitmapScaler()?;
            // a third of the panel size: drawn back up with cubic filtering it becomes a soft blur
            // (scanlines and the quote turn into texture) and weighs 9x less
            sc.Initialize(&clip, (wpx / 3).max(1), (hpx / 3).max(1), WICBitmapInterpolationModeHighQualityCubic)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            // materialise once, save the small copy, upload
            let mem = wic.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
            let _ = (|| -> Result<()> {
                let stream = wic.CreateStream()?;
                let cp = wz(&cached.to_string_lossy());
                stream.InitializeFromFilename(PCWSTR(cp.as_ptr()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
                let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
                enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
                let mut fr = None;
                enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
                let fr = fr.unwrap();
                fr.Initialize(None)?;
                fr.WriteSource(&mem, std::ptr::null())?;
                fr.Commit()?;
                enc.Commit()
            })();
            pixels(&mem)
        }
    }

    /// Atmospheric background (vibe-coding backdrop rule): low opacity, soft fade at the top and
    /// bottom bands where the controls live; drawn on the base layer, under everything.
    pub fn backdrop(&self, path: &std::path::Path, w: f32, h: f32, dpi: f32, opacity: f32, bg: Color) {
        let (wpx, hpx) = ((w * dpi / 96.0).round() as u32, (h * dpi / 96.0).round() as u32);
        let tag = ((opacity * 1000.0) as u32) ^ (((bg.r * 255.0) as u32) << 8) ^ (((bg.g * 255.0) as u32) << 16) ^ (((bg.b * 255.0) as u32) << 24);
        let have = self.backdrop.borrow().as_ref().map(|b| b.0 == wpx && b.1 == hpx ^ tag).unwrap_or(false);
        if !have {
            match self.compose_backdrop(path, w, h, wpx, hpx, dpi, opacity, bg) {
                Ok(b) => *self.backdrop.borrow_mut() = Some((wpx, hpx ^ tag, b)),
                Err(_) => { *self.backdrop.borrow_mut() = None; return; }
            }
        }
        let bb = self.backdrop.borrow();
        let Some((_, _, bmp)) = bb.as_ref() else { return };
        // pre-composed at the panel's pixel size: a 1:1 copy, cheap on every base redraw
        unsafe { self.dc.DrawBitmap(bmp, Some(&rf(0.0, 0.0, w, h)), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None); }
    }

    /// Image + fades + quote veil composed on the CPU (bilinear 3x upscale = soft blur), about
    /// 5 ms, then uploaded once as a panel-sized bitmap. Doing it with Direct2D on WARP cost
    /// ~35 ms per device creation.
    fn compose_backdrop(&self, path: &std::path::Path, _w: f32, h: f32, wpx: u32, hpx: u32, dpi: f32, opacity: f32, bg: Color) -> Result<ID2D1Bitmap1> {
        let t0 = std::time::Instant::now();
        let upload = |px: &[u8]| -> Result<ID2D1Bitmap1> {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi, dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: wpx, height: hpx }, Some(px.as_ptr() as *const _), wpx * 4, &props) }
        };
        // composed pixels are cached on disk per size and theme: later opens just read 3 MB
        let tag = format!("{:02x}{:02x}{:02x}{:03}", (bg.r * 255.0) as u8, (bg.g * 255.0) as u8, (bg.b * 255.0) as u8, (opacity * 1000.0) as u32);
        let raw = path.with_file_name(format!("backdrop-{wpx}x{hpx}-{tag}.bgra"));
        let src_time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let (Ok(m), Some(st)) = (std::fs::metadata(&raw), src_time) {
            if m.modified().map(|t| t >= st).unwrap_or(false) && m.len() == (wpx * hpx * 4) as u64 {
                if let Ok(px) = std::fs::read(&raw) {
                    if std::env::var("FCR_TIME").is_ok() { eprintln!("backdrop from cache {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0); }
                    return upload(&px);
                }
            }
        }
        let (src, sw, sh) = self.load_backdrop(path, wpx, hpx)?;
        let t_load = t0.elapsed().as_secs_f64() * 1000.0;
        let mut out = vec![0u8; (wpx * hpx * 4) as usize];
        let (bb, bgc, br) = (bg.b * 255.0, bg.g * 255.0, bg.r * 255.0);
        let band = |y: f32, y0: f32, y1: f32, st: &[(f32, f32)]| -> f32 {
            if y < y0 || y > y1 { return 0.0; }
            let p = (y - y0) / (y1 - y0);
            for wnd in st.windows(2) { let ((p0, a0), (p1, a1)) = (wnd[0], wnd[1]); if p >= p0 && p <= p1 { return a0 + (a1 - a0) * (p - p0) / (p1 - p0).max(1e-6); } }
            0.0
        };
        let fx = sw as f32 / wpx as f32;
        let fy = sh as f32 / hpx as f32;
        let xs: Vec<(usize, usize, f32)> = (0..wpx).map(|x| {
            let sx = ((x as f32 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as usize;
            (x0 * 4, (x0 + 1).min(sw as usize - 1) * 4, sx.fract())
        }).collect();
        let mut row = vec![0f32; sw as usize * 4];
        for y in 0..hpx {
            let yd = (y as f32 + 0.5) * h / hpx as f32; // DIP
            // three veils of the same colour combine into one: A = 1 - prod(1 - a)
            let keep: f32 = [
                band(yd, 0.0, h * 0.38, &[(0.0, 0.92), (1.0, 0.0)]),
                band(yd, h * 0.80, h, &[(0.0, 0.0), (1.0, 0.75)]),
                band(yd, h * 0.10, h * 0.58, &[(0.0, 0.0), (0.21, 0.90), (0.80, 0.90), (1.0, 0.0)]),
            ].iter().map(|a| 1.0 - a).product();
            let av = 1.0 - keep;
            let cb = [bb * av, bgc * av, br * av, 255.0 * av];
            let k = keep * opacity;
            let sy = ((y as f32 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f32);
            let (y0, ty) = (sy.floor() as usize, sy.fract());
            let y1 = (y0 + 1).min(sh as usize - 1);
            let (r0, r1) = (&src[y0 * sw as usize * 4..(y0 + 1) * sw as usize * 4], &src[y1 * sw as usize * 4..(y1 + 1) * sw as usize * 4]);
            for i in 0..row.len() { row[i] = r0[i] as f32 * (1.0 - ty) + r1[i] as f32 * ty; }
            let o = &mut out[(y * wpx * 4) as usize..((y + 1) * wpx * 4) as usize];
            for (x, &(i0, i1, t)) in xs.iter().enumerate() {
                for c in 0..4 {
                    let v = row[i0 + c] * (1.0 - t) + row[i1 + c] * t;
                    o[x * 4 + c] = (cb[c] + v * k + 0.5).min(255.0) as u8;
                }
            }
        }
        if std::env::var("FCR_TIME").is_ok() { eprintln!("backdrop load {:.1} ms, cpu compose {:.1} ms", t_load, t0.elapsed().as_secs_f64() * 1000.0 - t_load); }
        if let Some(dir) = raw.parent() {
            if let Ok(rd) = std::fs::read_dir(dir) { for e in rd.flatten() { let n = e.file_name().to_string_lossy().to_string(); if n.ends_with(".bgra") && n.starts_with(&format!("backdrop-{wpx}x{hpx}-")) { let _ = std::fs::remove_file(e.path()); } } }
        }
        let _ = std::fs::write(&raw, &out);
        upload(&out)
    }

    pub fn dpi(&self) -> f32 { let (mut x, mut y) = (96.0f32, 96.0f32); unsafe { self.dc.GetDpi(&mut x, &mut y); } x }

    pub fn drop_backdrop(&self) { *self.backdrop.borrow_mut() = None; }

    pub fn begin(&self) {
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }
    pub fn end(&self) -> Result<()> { unsafe { self.dc.EndDraw(None, None) } }
    pub fn clear(&self, c: Color) { unsafe { self.dc.Clear(Some(&c2d(c))) } }

    fn b(&self, c: Color) -> &ID2D1SolidColorBrush { unsafe { self.brush.SetColor(&c2d(c)); } &self.brush }

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color) { if dbg("norect") { return; } unsafe { self.dc.FillRectangle(&rf(x, y, w, h), self.b(c)) } }
    pub fn fill_rr(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if dbg("norr") { return; }
        unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rf(x, y, w, h), radiusX: r, radiusY: r }, self.b(c)) }
    }
    pub fn stroke_rr(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color, sw: f32) {
        if dbg("norr") { return; }
        let i = sw / 2.0;
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rf(x + i, y + i, w - sw, h - sw), radiusX: (r - i).max(0.0), radiusY: (r - i).max(0.0) }, self.b(c), sw, None) }
    }
    pub fn stroke_rr_dashed(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color, sw: f32) {
        let i = sw / 2.0;
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rf(x + i, y + i, w - sw, h - sw), radiusX: r - i, radiusY: r - i }, self.b(c), sw, &self.dash) }
    }
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        if dbg("noline") { return; }
        unsafe { self.dc.DrawLine(Vector2 { x: x0, y: y0 }, Vector2 { x: x1, y: y1 }, self.b(c), w, None) }
    }
    pub fn line_dashed(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        if dbg("nodash") { return; }
        unsafe { self.dc.DrawLine(Vector2 { x: x0, y: y0 }, Vector2 { x: x1, y: y1 }, self.b(c), w, &self.dash) }
    }
    pub fn circle(&self, cx: f32, cy: f32, r: f32, c: Color) {
        if dbg("nocircle") { return; }
        unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r }, self.b(c)) }
    }
    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32) { if dbg("noclip") { return; } unsafe { self.dc.PushAxisAlignedClip(&rf(x, y, w, h), if dbg("aaclip") { D2D1_ANTIALIAS_MODE_PER_PRIMITIVE } else { D2D1_ANTIALIAS_MODE_ALIASED }) } }
    pub fn unclip(&self) { if dbg("noclip") { return; } unsafe { self.dc.PopAxisAlignedClip() } }
    pub fn set_opacity_layer(&self, opacity: f32, dy: f32, scale: f32, cx: f32, cy: f32) {
        unsafe {
            let m = Matrix3x2::scale_around(scale, scale, Vector2 { x: cx, y: cy }) * Matrix3x2::translation(0.0, dy);
            self.dc.SetTransform(&m);
            let p = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&p, None::<&ID2D1Layer>);
        }
    }
    /// No scale, move or turn in force (a sheet that finished its entrance)
    pub fn transform_is_identity(&self) -> bool {
        let mut m = Matrix3x2::identity();
        unsafe { self.dc.GetTransform(&mut m); }
        m == Matrix3x2::identity()
    }
    pub fn pop_layer(&self) { unsafe { self.dc.PopLayer(); self.dc.SetTransform(&Matrix3x2::identity()); } }

    /// Soft neutral drop shadow approximated with stacked translucent rounded rects.
    pub fn shadow(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color, blur: f32, dy: f32) {
        let steps = 10;
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let grow = blur * (1.0 - t);
            let a = c.a * (1.0 / steps as f32) * (0.4 + t);
            self.fill_rr(x - grow, y + dy - grow, w + grow * 2.0, h + grow * 2.0, r + grow, Color { a, ..c });
        }
    }

    fn format(&self, size: f32, weight: u32) -> IDWriteTextFormat {
        let key = ((size * 10.0) as u32, weight);
        if let Some(f) = self.formats.borrow().get(&key) { return f.clone(); }
        let f = unsafe {
            self.dwrite.CreateTextFormat(w!("Segoe UI Variable Text"), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("fr-fr"))
                .or_else(|_| self.dwrite.CreateTextFormat(w!("Segoe UI"), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("fr-fr")))
                .unwrap()
        };
        self.formats.borrow_mut().insert(key, f.clone());
        f
    }

    pub fn layout(&self, s: &str, size: f32, weight: u32, w: f32, h: f32, wrap: bool, align: Align) -> IDWriteTextLayout {
        let key = (s.to_string(), (size * 10.0) as u32 | (weight << 16), (w * 4.0) as u32, (h * 4.0) as u32, 0, (wrap as u8) | ((align as u8) << 1));
        if let Some(l) = self.layouts.borrow().get(&key) { return l.clone(); }
        let l = self.make_layout(s, size, weight, w, h, wrap, align);
        let mut c = self.layouts.borrow_mut();
        // a text layout weighs ~10-20 KB: keep a few hundred (one screen needs ~150)
        if c.len() > 600 { c.clear(); }
        c.insert(key, l.clone());
        l
    }

    fn make_layout(&self, s: &str, size: f32, weight: u32, w: f32, h: f32, wrap: bool, align: Align) -> IDWriteTextLayout {
        let ws = wide(s);
        let f = self.format(size, weight);
        unsafe {
            let l = self.dwrite.CreateTextLayout(&ws, &f, w.max(1.0), h.max(1.0)).unwrap();
            let _ = l.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&f) { let _ = l.SetTrimming(&trim, &sign); }
            let _ = l.SetTextAlignment(match align { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING });
            let _ = l.SetParagraphAlignment(if wrap { DWRITE_PARAGRAPH_ALIGNMENT_NEAR } else { DWRITE_PARAGRAPH_ALIGNMENT_CENTER });
            let _ = l.SetTypography(&self.typo, DWRITE_TEXT_RANGE { startPosition: 0, length: ws.len() as u32 });
            l
        }
    }

    /// Single line, vertically centred in (y, h), ellipsis when too long. Returns drawn width.
    pub fn text(&self, s: &str, size: f32, weight: u32, x: f32, y: f32, w: f32, h: f32, c: Color, align: Align) -> f32 {
        if s.is_empty() { return 0.0; }
        if dbg("notext") { return 0.0; }
        let l = self.layout(s, size, weight, w, h, false, align);
        unsafe {
            self.dc.DrawTextLayout(Vector2 { x, y }, &l, self.b(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.width.min(w)
        }
    }
    pub fn text_strike(&self, s: &str, size: f32, weight: u32, x: f32, y: f32, w: f32, h: f32, c: Color) {
        if dbg("notext") { return; }
        let l = self.make_layout(s, size, weight, w, h, false, Align::Left);
        unsafe {
            let _ = l.SetStrikethrough(true, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX });
            self.dc.DrawTextLayout(Vector2 { x, y }, &l, self.b(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }
    /// Wrapped text clamped to max_h; returns used height.
    pub fn text_wrap(&self, s: &str, size: f32, weight: u32, x: f32, y: f32, w: f32, max_h: f32, c: Color, line_h: Option<f32>) -> f32 {
        if dbg("notext") { return 0.0; }
        let key = (s.to_string(), (size * 10.0) as u32 | (weight << 16), (w * 4.0) as u32, (max_h * 4.0) as u32, line_h.map(|v| (v * 10.0) as u32).unwrap_or(0), 9);
        let cached = self.layouts.borrow().get(&key).cloned();
        let l = match cached {
            Some(l) => l,
            None => {
                let l = self.make_layout(s, size, weight, w, max_h, true, Align::Left);
                if let Some(lh) = line_h { unsafe { let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, lh * 0.8); } }
                self.layouts.borrow_mut().insert(key, l.clone());
                l
            }
        };
        unsafe {
            self.dc.DrawTextLayout(Vector2 { x, y }, &l, self.b(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.height.min(max_h)
        }
    }
    /// Wrapped lines, each centred, the block centred in (y, h): a toast too long for one line
    /// (2.0.10)
    pub fn text_center_wrap(&self, s: &str, size: f32, weight: u32, x: f32, y: f32, w: f32, h: f32, c: Color) {
        if s.is_empty() || dbg("notext") { return; }
        let key = (s.to_string(), (size * 10.0) as u32 | (weight << 16), (w * 4.0) as u32, (h * 4.0) as u32, 0, 7);
        let cached = self.layouts.borrow().get(&key).cloned();
        let l = match cached {
            Some(l) => l,
            None => {
                let l = self.make_layout(s, size, weight, w, h, true, Align::Center);
                unsafe { let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER); }
                self.layouts.borrow_mut().insert(key, l.clone());
                l
            }
        };
        unsafe { self.dc.DrawTextLayout(Vector2 { x, y }, &l, self.b(c), D2D1_DRAW_TEXT_OPTIONS_CLIP); }
    }
    pub fn measure(&self, s: &str, size: f32, weight: u32) -> f32 {
        let l = self.layout(s, size, weight, 10000.0, 100.0, false, Align::Left);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.widthIncludingTrailingWhitespace
    }
    /// height of wrapped text drawn by text_wrap with a uniform line height `lh`
    pub fn measure_wrap_lh(&self, s: &str, size: f32, weight: u32, w: f32, lh: f32) -> f32 {
        let l = self.layout(s, size, weight, w, 10000.0, true, Align::Left);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.lineCount.max(1) as f32 * lh
    }

    pub fn measure_wrap(&self, s: &str, size: f32, weight: u32, w: f32) -> f32 {
        let l = self.layout(s, size, weight, w, 10000.0, true, Align::Left);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.height
    }

    /// Icon in its SVG viewBox units (24 for most), drawn at `size` DIPs.
    pub fn icon(&self, name: &str, x: f32, y: f32, size: f32, c: Color, stroke: f32) {
        if dbg("noicon") { return; }
        let Some(parts) = self.icons.get(name) else { return };
        let vb = if name == "brand" || name == "bolt" { 20.0 } else { 24.0 };
        let k = size / vb;
        unsafe {
            let mut cur = Matrix3x2::identity();
            self.dc.GetTransform(&mut cur);
            let m = Matrix3x2::scale(k, k) * Matrix3x2::translation(x, y) * cur;
            self.dc.SetTransform(&m);
            for p in parts {
                if p.fill { self.dc.FillGeometry(&p.geo, self.b(c), None); } else { self.dc.DrawGeometry(&p.geo, self.b(c), stroke, &self.round); }
            }
            self.dc.SetTransform(&cur);
        }
    }

    /// An icon turned by `deg` degrees around the centre of its box (the answer ring, 2.0.7)
    pub fn icon_turned(&self, name: &str, x: f32, y: f32, size: f32, c: Color, stroke: f32, deg: f32) {
        if dbg("noicon") { return; }
        let Some(parts) = self.icons.get(name) else { return };
        let k = size / 24.0;
        unsafe {
            let mut cur = Matrix3x2::identity();
            self.dc.GetTransform(&mut cur);
            let m = Matrix3x2::rotation_around(deg, Vector2 { x: 12.0, y: 12.0 }) * Matrix3x2::scale(k, k) * Matrix3x2::translation(x, y) * cur;
            self.dc.SetTransform(&m);
            for p in parts { self.dc.DrawGeometry(&p.geo, self.b(c), stroke, &self.round); }
            self.dc.SetTransform(&cur);
        }
    }

    fn load_icons(&mut self) -> Result<()> {
        let rect = |x: f32, y: f32, w: f32, h: f32, r: f32| format!(
            "M{} {}H{}A{r} {r} 0 0 1 {} {}V{}A{r} {r} 0 0 1 {} {}H{}A{r} {r} 0 0 1 {} {}V{}A{r} {r} 0 0 1 {} {}Z",
            x + r, y, x + w - r, x + w, y + r, y + h - r, x + w - r, y + h, x + r, x, y + h - r, y + r, x + r, y);
        let circ = |cx: f32, cy: f32, r: f32| format!("M{} {}A{r} {r} 0 1 0 {} {}A{r} {r} 0 1 0 {} {}Z", cx - r, cy, cx + r, cy, cx - r, cy);
        let defs: Vec<(&'static str, Vec<(String, bool)>)> = vec![
            ("clock", vec![(circ(12.0, 12.0, 9.0), false), ("M12 7v5l3 2".into(), false)]),
            ("layers", vec![("M12 2L2 7l10 5 10-5-10-5z".into(), false), ("M2 12l10 5 10-5".into(), false), ("M2 17l10 5 10-5".into(), false)]),
            ("refresh", vec![("M21 12a9 9 0 1 1-2.64-6.36".into(), false), ("M21 3v6h-6".into(), false)]),
            ("pin", vec![("M12 17v5".into(), false), ("M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16h14v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z".into(), false)]),
            ("gear", vec![(circ(12.0, 12.0, 3.0), false), ("M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z".into(), false)]),
            ("search", vec![(circ(11.0, 11.0, 7.5), false), ("M20.5 20.5L16.4 16.4".into(), false)]),
            ("close", vec![("M18 6L6 18M6 6l12 12".into(), false)]),
            ("plus", vec![("M12 5v14M5 12h14".into(), false)]),
            ("left", vec![("M15 18l-6-6 6-6".into(), false)]),
            ("right", vec![("M9 18l6-6-6-6".into(), false)]),
            ("down", vec![("M6 9l6 6 6-6".into(), false)]),
            ("video", vec![(rect(2.0, 6.0, 14.0, 12.0, 2.0), false), ("M16 10l6-3v10l-6-3z".into(), false)]),
            ("chat", vec![("M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z".into(), false)]),
            ("copy", vec![(rect(9.0, 9.0, 13.0, 13.0, 2.0), false), ("M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1".into(), false)]),
            ("recur", vec![("M17 2l4 4-4 4".into(), false), ("M3 11v-1a4 4 0 0 1 4-4h14".into(), false), ("M7 22l-4-4 4-4".into(), false), ("M21 13v1a4 4 0 0 1-4 4H3".into(), false)]),
            ("brand", vec![(rect(2.25, 3.5, 15.5, 14.25, 3.0), false), ("M2.5 7.5H17.5".into(), false), ("M6.5 2V4.75M13.5 2V4.75".into(), false)]),
            ("check", vec![("M20 6L9 17l-5-5".into(), false)]),
            ("lock", vec![(rect(4.0, 11.0, 16.0, 10.0, 2.0), false), ("M8 11V7a4 4 0 0 1 8 0v4".into(), false)]),
            ("cal", vec![(rect(3.0, 4.0, 18.0, 18.0, 2.0), false), ("M16 2v4M8 2v4M3 10h18".into(), false)]),
            ("bolt", vec![("M10.9 9.5L8.2 13.1H10.3L9.4 16L12.1 12.2H10L10.9 9.5Z".into(), true)]),
            // a quarter of a circle: the answer ring (icon_turned)
            ("arc", vec![("M12 3a9 9 0 0 1 9 9".into(), false)]),
            ("ring", vec![(circ(12.0, 12.0, 9.0), false)]),
        ];
        for (name, parts) in defs {
            let mut v = vec![];
            for (d, fill) in parts { v.push(Icon { geo: crate::svg::path(&self.factory, &d, fill)?, fill }); }
            self.icons.insert(name, v);
        }
        Ok(())
    }

    /// Offscreen render to BGRA pixels (premultiplied) for PNG snapshots.
    #[cfg(any(feature = "proof", test))]
    pub fn render_offscreen(&self, w: u32, h: u32, dpi: f32, draw: &mut dyn FnMut(&Gfx)) -> Result<Vec<u8>> {
        unsafe {
            let pf = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let size = D2D_SIZE_U { width: w, height: h };
            let tprops = D2D1_BITMAP_PROPERTIES1 { pixelFormat: pf, dpiX: dpi, dpiY: dpi, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, colorContext: std::mem::ManuallyDrop::new(None) };
            let target = self.dc.CreateBitmap(size, None, 0, &tprops)?;
            self.dc.SetTarget(&target);
            self.dc.SetDpi(dpi, dpi);
            self.begin();
            draw(self);
            self.end()?;
            let cprops = D2D1_BITMAP_PROPERTIES1 { pixelFormat: pf, dpiX: dpi, dpiY: dpi, bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, colorContext: std::mem::ManuallyDrop::new(None) };
            let cpu = self.dc.CreateBitmap(size, None, 0, &cprops)?;
            cpu.CopyFromBitmap(None, &target, None)?;
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = vec![0u8; (w * h * 4) as usize];
            for row in 0..h as usize {
                let src = std::slice::from_raw_parts(map.bits.add(row * map.pitch as usize), (w * 4) as usize);
                out[row * (w * 4) as usize..(row + 1) * (w * 4) as usize].copy_from_slice(src);
            }
            cpu.Unmap()?;
            self.unbind();
            Ok(out)
        }
    }
}

/// Debug switches for render bisection (FCR_DBG=notext,noicon,...), read once.
pub fn dbg(k: &str) -> bool {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let v = V.get_or_init(|| std::env::var("FCR_DBG").unwrap_or_default());
    !v.is_empty() && v.split(',').any(|x| x == k)
}

#[allow(dead_code)]
pub fn premul(c: Color) -> Color { Color { r: c.r * c.a, g: c.g * c.a, b: c.b * c.a, a: c.a } }

#[allow(dead_code)]
pub fn pcwstr(v: &[u16]) -> PCWSTR { PCWSTR(v.as_ptr()) }
