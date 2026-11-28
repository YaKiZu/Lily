//! winit window + wgpu surface: runs the screen state machine, draws screens, routes input.
//! All decisions live in the pure modules (`screen`, `menu`, `select`, `options`, `results`,
//! `hud`); this file only wires them to the window, audio and save file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use wacca_audio::{BgmBank, DEFAULT_SE_SET, HitSounds, Player, SeBank};
use wacca_game::grade::PlayResult;
use wacca_game::save::{self, DisplayMode, SaveData, Settings};
use wacca_game::{points, rating};
use wacca_render::layout::{Rect, playfield_viewport};
use wacca_render::menu_bg::MenuBackdrop;
use wacca_render::text::{Fonts, TextRenderer};
use wacca_render::{
    BgFrame, JudgeSprite, MeshVertex, Renderer, Sprite, SpriteSheet, Stage, Vertex,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    ElementState, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::canvas::{Canvas, ease};
use crate::chrome::{self, Player as Plate};
use crate::custom_charts::CustomRegistry;
use crate::display_options::{
    self, clean_resolution, effective_display_mode, is_vsync_mode, monitor_resolutions,
    pick_video_mode, select_present_mode,
};
use crate::gesture::{Gesture, Pointer, Scroller};
use crate::menu::Menu;
use crate::menu_audio::{self, MenuMusic, MenuSounds};
use crate::pacer::Pacer;
use crate::perf::{Drift, Perf};
use crate::play::{
    PlayOptions, PlaySpec, PlayState, PreloadedAudio, VideoSetup, load_chart, movie_path,
};
use crate::results::Summary;
use crate::screen::{self, Event, Next, Screen};
use crate::select::SongList;
use crate::setup_backend::Backend;
use crate::setup_flow::{Input, Reason, Step};
use crate::setup_task::{Exit, SetupRun};
use crate::ui::{Action, Item, View, WHITE};
use crate::{
    calibrate, category, hud, jacket, mode, name_prompt, options, play, preview, record, results,
    select_ui, setup_task, setup_ui, title, wipe,
};

/// Contact id used for the mouse (touch ids come from the OS).
const MOUSE_ID: u64 = u64::MAX;
/// Pointer ids of trackpad fingers ([`crate::trackpad`]): this plus the finger's id.
const TRACKPAD_ID: u64 = 1 << 40;
const SPEED_STEP: f64 = 0.5;
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Decodes the embedded 512×512 PNG application icon into `(rgba, width, height)`.
fn decode_app_icon_rgba() -> Result<(Vec<u8>, u32, u32), image::ImageError> {
    let img =
        image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png)?.into_rgba8();
    let (w, h) = img.dimensions();
    Ok((img.into_raw(), w, h))
}

fn load_window_icon() -> Option<winit::window::Icon> {
    let (rgba, w, h) = match decode_app_icon_rgba() {
        Ok(decoded) => decoded,
        Err(err) => {
            log::warn!("failed to decode embedded application icon: {err}");
            return None;
        }
    };
    let Some(img) = image::RgbaImage::from_raw(w, h, rgba) else {
        log::warn!("embedded application icon buffer size mismatch ({w}x{h})");
        return None;
    };
    let scaled = image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Lanczos3);
    match winit::window::Icon::from_rgba(scaled.into_raw(), 256, 256) {
        Ok(icon) => Some(icon),
        Err(err) => {
            log::warn!("failed to build winit window icon: {err}");
            None
        }
    }
}
/// Time constant of the wheel scroll easing (s).
const WHEEL_TAU: f32 = 0.07;

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("event loop: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    #[error("graphics: {0}")]
    Graphics(String),
}

fn ms(d: std::time::Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

fn gfx_err(e: impl std::fmt::Display) -> ShellError {
    ShellError::Graphics(e.to_string())
}

/// How setup opens at start.
#[derive(Debug)]
pub struct SetupStart {
    pub reason: Reason,
    /// Inspect this folder right away (`--setup-source`).
    pub source: Option<PathBuf>,
    /// Download this pack right away (`--setup-url`).
    pub url: Option<String>,
    /// And start (`--setup-start`).
    pub start: bool,
}

/// Everything the game needs, prepared by `main`.
#[derive(Debug)]
pub struct Setup {
    pub assets: PathBuf,
    pub data: PathBuf,
    pub custom_charts: PathBuf,
    pub custom: CustomRegistry,
    /// `None` until the game files are set up.
    pub bgm: Option<BgmBank>,
    /// The one output device, opened for the app's lifetime (preview and play share it).
    pub player: Arc<Player>,
    pub se: Option<SeBank>,
    pub save_path: Option<PathBuf>,
    pub save: SaveData,
    pub menu: Menu,
    /// Play this right away (`--chart`).
    pub start: Option<PlaySpec>,
    /// Open this menu screen instead of the title (`--screen`).
    pub screen: Option<Screen>,
    /// Open setup first (game files missing, or `--screen setup`).
    pub setup: Option<SetupStart>,
    /// Where setup writes `assets/` and `data/`.
    pub setup_root: PathBuf,
    /// Setup asks for a Lily pack's address instead of a folder (iPad, `--setup-url`).
    pub setup_by_url: bool,
    pub backend: Arc<dyn Backend>,
    pub windowed: bool,
    /// External decoder for background movies (`None` = no movies).
    pub ffmpeg: Option<PathBuf>,
    /// Process start (startup time).
    pub started: Instant,
}

pub fn run(setup: Setup, fonts: Fonts) -> Result<(), ShellError> {
    let data = setup.data.clone();
    let custom_jackets = setup.custom.jackets().clone();
    let mut app = App {
        s: setup,
        fonts: Some(fonts),
        gfx: None,
        screen: Screen::Title,
        entered: Instant::now(),
        wipe: None,
        play: None,
        summary: None,
        results_at: Instant::now(),
        results_skip: ResultsSkip::default(),
        rim_flash: None,
        timer_at: Instant::now(),
        last_spec: None,
        hits: None,
        preview: PreviewPlayer::default(),
        pointers: HashMap::new(),
        hud_touches: HashSet::new(),
        trackpad_ids: HashSet::new(),
        trackpad_captured: false,
        menu_music: MenuMusic::default(),
        menu_sounds: MenuSounds::default(),
        scroller: Scroller::default(),
        cursor: None,
        mouse_down: false,
        alt: false,
        images: Images::new(data, custom_jackets),
        wheel: 0.0,
        last_frame: None,
        error: None,
        perf: Perf::default(),
        drift: Drift::default(),
        input_at: None,
        first_frame: false,
        pacer: Pacer::new(std::time::Duration::ZERO),
        scene: Vec::new(),
        notes: Vec::new(),
        stage: Stage::default(),
        monitor: None,
        monitor_video: None,
        setup: None,
    };
    #[cfg(target_os = "android")]
    let event_loop = {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        let android = crate::android::app().ok_or_else(|| gfx_err("no Android activity"))?;
        EventLoop::builder().with_android_app(android).build()?
    };
    #[cfg(not(target_os = "android"))]
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

struct Gfx {
    window: Arc<Window>,
    instance: wgpu::Instance,
    /// `None` while the app is suspended (Android destroys the window's surface then).
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    ui_dir: PathBuf,
    render_scale: u8,
    renderer: Renderer,
    text: TextRenderer,
    /// `uM_WCbg000` behind the select menus (`None` without the exported textures).
    backdrop: Option<MenuBackdrop>,
    blit: BlitPipeline,
    offscreen: Option<OffscreenTarget>,
    /// Clock of the backdrop material (`View.GameTime`).
    started: Instant,
    /// Supported surface present modes cached from adapter capabilities.
    present_modes: Vec<wgpu::PresentMode>,
    /// Present mode and frame latency (for the perf overlay).
    mode: String,
    /// Seconds per refresh of the window's monitor (0 = unknown).
    period: f64,
}

const BLIT_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let corner = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    var o: VsOut;
    o.pos = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    o.uv = corner;
    return o;
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(src_tex, src_samp, in.uv);
}
"#;

struct BlitPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl BlitPipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render scale blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render scale blit"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render scale blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render scale blit"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render scale blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            bind_layout,
            sampler,
        }
    }

    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::BindGroup,
        dst: &wgpu::TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render scale blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, src, &[]);
        pass.draw(0..4, 0..1);
    }
}

struct OffscreenTarget {
    size: [u32; 2],
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

impl OffscreenTarget {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        blit: &BlitPipeline,
        [width, height]: [u32; 2],
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scaled frame"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scaled frame"),
            layout: &blit.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&blit.sampler),
                },
            ],
        });
        Self {
            size: [width.max(1), height.max(1)],
            _texture: texture,
            view,
            bind,
        }
    }
}

fn scale_input_pos(physical: [f32; 2], swap_size: [u32; 2], render_size: [u32; 2]) -> [f32; 2] {
    if swap_size == render_size || swap_size.contains(&0) {
        return physical;
    }
    [
        physical[0] * (render_size[0] as f32 / swap_size[0] as f32),
        physical[1] * (render_size[1] as f32 / swap_size[1] as f32),
    ]
}

fn backdrop_circle_r_uv_sq(size: [u32; 2], rect: Rect) -> f32 {
    if rect.w <= 0.0 || size.contains(&0) {
        return 0.0;
    }
    let side = 2.0 * (crate::canvas::CIRCLE_R + 4.0);
    let circle_w = Canvas::fit(size[0] as f32, size[1] as f32)
        .rect([0.0, 0.0], [side, side], crate::canvas::MID)
        .w;
    let r_uv = 0.5 * (circle_w / rect.w);
    r_uv * r_uv
}

/// Where one [`Gfx::draw`] spent its time.
#[derive(Clone, Copy, Debug)]
struct DrawTimes {
    submit: std::time::Duration,
    present: std::time::Duration,
}

impl Gfx {
    /// `ui_dir`: exported UI/Vfx textures (`data/ui`) for the playfield sprites.
    fn new(
        window: Arc<Window>,
        fonts: Fonts,
        ui_dir: &Path,
        settings: &Settings,
    ) -> Result<Self, ShellError> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let surface = instance.create_surface(window.clone()).map_err(gfx_err)?;
        let power_preference = wgpu::PowerPreference::from_env().unwrap_or_default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(gfx_err)?;
        log::info!("adapter: {:?}", adapter.get_info());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(gfx_err)?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| gfx_err("surface not supported by adapter"))?;
        let caps = surface.get_capabilities(&adapter);
        log::info!("present modes: {:?}", caps.present_modes);
        let env_present = std::env::var("WACCA_PRESENT").ok();
        config.present_mode =
            select_present_mode(settings.vsync, &caps.present_modes, env_present.as_deref());
        surface.configure(&device, &config);
        let mode = format!(
            "{:?}, latency {}",
            config.present_mode, config.desired_maximum_frame_latency
        );
        log::info!(
            "surface: {:?} {}x{}, {mode}",
            config.format,
            config.width,
            config.height
        );
        let period = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map_or(0.0, |mhz| 1000.0 / f64::from(mhz));
        let render_scale = save::clamp_render_scale(settings.render_scale);
        let msaa_samples = u32::from(save::clamp_msaa_samples(settings.msaa_samples));
        let mut renderer = Renderer::new_with_samples(&device, &queue, config.format, msaa_samples);
        renderer.load_sprites(ui_dir);
        let mut text = TextRenderer::new(&device, &queue, config.format, fonts);
        text.set_image_texture(options::MONITOR_KEY, renderer.background_display());
        let backdrop = MenuBackdrop::new(
            &device,
            &queue,
            config.format,
            &ui_dir.join("UI").join("Textures"),
        );
        let blit = BlitPipeline::new(&device, config.format);
        Ok(Self {
            window,
            instance,
            surface: Some(surface),
            device,
            queue,
            config,
            ui_dir: ui_dir.to_path_buf(),
            render_scale,
            renderer,
            text,
            backdrop,
            blit,
            offscreen: None,
            started: Instant::now(),
            present_modes: caps.present_modes,
            mode,
            period,
        })
    }

    fn apply_display(&mut self, settings: &Settings, cli_windowed: bool) -> bool {
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        apply_window_settings(&self.window, settings, cli_windowed);
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let _ = cli_windowed;

        let env_present = std::env::var("WACCA_PRESENT").ok();
        let mode = select_present_mode(settings.vsync, &self.present_modes, env_present.as_deref());
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 {
            (self.config.width, self.config.height) = (size.width, size.height);
        }
        self.config.present_mode = mode;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
        }
        self.render_scale = save::clamp_render_scale(settings.render_scale);
        let render_size = self.render_size();
        if render_size == [self.config.width.max(1), self.config.height.max(1)] {
            self.offscreen = None;
        }
        let want_samples = u32::from(save::clamp_msaa_samples(settings.msaa_samples));
        if self.renderer.samples() != want_samples {
            let mut renderer = Renderer::new_with_samples(
                &self.device,
                &self.queue,
                self.config.format,
                want_samples,
            );
            renderer.load_sprites(&self.ui_dir);
            renderer.set_background_brightness(save::bg_brightness_factor(
                settings.background_brightness,
            ));
            self.text
                .set_image_texture(options::MONITOR_KEY, renderer.background_display());
            self.renderer = renderer;
        }
        self.period = self
            .window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map_or(0.0, |mhz| 1000.0 / f64::from(mhz));
        self.mode = format!(
            "{:?}, latency {}",
            self.config.present_mode, self.config.desired_maximum_frame_latency
        );
        log::info!(
            "display applied: {}x{} (render {}x{}, {}%, {}x MSAA), {}{}",
            self.config.width,
            self.config.height,
            render_size[0],
            render_size[1],
            self.render_scale,
            want_samples,
            self.mode,
            if cli_windowed { " (--windowed)" } else { "" }
        );
        is_vsync_mode(mode)
    }

    fn render_size(&self) -> [u32; 2] {
        save::scaled_render_size([self.config.width, self.config.height], self.render_scale)
    }

    fn size(&self) -> [f32; 2] {
        let [w, h] = self.render_size();
        [w as f32, h as f32]
    }

    fn to_render_px(&self, physical: [f32; 2]) -> [f32; 2] {
        scale_input_pos(
            physical,
            [self.config.width.max(1), self.config.height.max(1)],
            self.render_size(),
        )
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            if let Some(s) = &self.surface {
                s.configure(&self.device, &self.config);
            }
        }
    }

    /// The app went to the background: let go of the surface (Android destroys its window).
    fn suspend(&mut self) {
        self.surface = None;
    }

    /// Back in the foreground: a new surface for the window, configured as before.
    fn resume(&mut self) -> Result<(), ShellError> {
        if self.surface.is_some() {
            return Ok(());
        }
        let surface = self
            .instance
            .create_surface(self.window.clone())
            .map_err(gfx_err)?;
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 {
            (self.config.width, self.config.height) = (size.width, size.height);
        }
        surface.configure(&self.device, &self.config);
        self.surface = Some(surface);
        log::info!(
            "surface recreated {}x{}",
            self.config.width,
            self.config.height
        );
        Ok(())
    }

    /// The next swap-chain image; with vsync this waits for the display.
    fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        let surface = self.surface.as_ref()?;
        surface
            .get_current_texture()
            .map_err(|e| {
                log::warn!("surface: {e}; reconfiguring");
                surface.configure(&self.device, &self.config);
            })
            .ok()
    }

    /// Playfield `scene` (may be empty), then the `view` overlay, onto `frame`.
    fn draw(
        &mut self,
        frame: wgpu::SurfaceTexture,
        (scene, notes, stage): (&[Vertex], &[MeshVertex], &Stage),
        (view, monitor): (&View, MonitorDraw<'_>),
        images: &mut Images,
    ) -> DrawTimes {
        let t1 = Instant::now();
        images.receive(&mut self.text);
        let swap_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let swap_size = [self.config.width.max(1), self.config.height.max(1)];
        let render_size = self.render_size();
        let use_offscreen = render_size != swap_size;
        if use_offscreen {
            if self
                .offscreen
                .as_ref()
                .is_none_or(|o| o.size != render_size)
            {
                self.offscreen = Some(OffscreenTarget::new(
                    &self.device,
                    self.config.format,
                    &self.blit,
                    render_size,
                ));
            }
        } else {
            self.offscreen = None;
        }
        let target = self
            .offscreen
            .as_ref()
            .filter(|_| use_offscreen)
            .map_or(&swap_view, |o| &o.view);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer
            .render_with_notes(&mut encoder, target, render_size, scene, notes, stage);
        match monitor {
            MonitorDraw::Static(frame) => {
                self.renderer.render_background_display(&mut encoder, frame);
            }
            MonitorDraw::Video => {
                self.renderer.render_video_display(&mut encoder);
            }
            MonitorDraw::None => {}
        }
        if let (Some(rect), Some(b)) = (view.backdrop, &self.backdrop) {
            let t = self.started.elapsed().as_secs_f32();
            let circle_r2 = backdrop_circle_r_uv_sq(render_size, rect);
            b.draw_circle(
                &self.queue,
                &mut encoder,
                target,
                render_size,
                rect,
                t,
                circle_r2,
            );
        }
        self.text.begin(render_size);
        for item in &view.items {
            match item {
                Item::Fill { rect, color } => self.text.fill(*rect, *color),
                Item::Text {
                    text,
                    at,
                    px,
                    color,
                    align,
                    max_width,
                    face,
                } => self
                    .text
                    .text(text, *at, *px, *color, *align, *max_width, *face),
                Item::TurnedText {
                    text,
                    at,
                    px,
                    color,
                    align,
                    angle,
                } => self
                    .text
                    .text_turned(text, *at, *px, *color, *align, *angle),
                Item::Image {
                    key,
                    rect,
                    uv,
                    angle,
                    tint,
                } => {
                    images.ensure(key, Folder::Ui);
                    self.text.image_region(key, *rect, *uv, *angle, *tint);
                }
                Item::Jacket { rect, key } => {
                    images.ensure(key, Folder::Jackets);
                    if self.text.has_image(key) {
                        self.text.image(key, *rect, WHITE);
                    } else {
                        self.text.fill(*rect, jacket::placeholder_color(key));
                    }
                }
                Item::Poly { points, colors } => self.text.fill_poly(points, colors),
                Item::ImagePoly {
                    key,
                    points,
                    uvs,
                    tint,
                } => {
                    images.ensure(key, Folder::Ui);
                    self.text.image_poly(key, points, uvs, *tint);
                }
                Item::Material {
                    material,
                    rect,
                    uv,
                    angle,
                    textures,
                    params,
                    tint,
                } => {
                    for key in textures {
                        images.ensure(key, Folder::Ui);
                    }
                    let keys: Vec<&str> = textures.iter().map(String::as_str).collect();
                    self.text
                        .material(*material, *rect, *angle, *uv, &keys, params, *tint);
                }
            }
        }
        self.text.render(&mut encoder, target);
        if use_offscreen && let Some(offscreen) = &self.offscreen {
            self.blit.draw(&mut encoder, &offscreen.bind, &swap_view);
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        let t2 = Instant::now();
        frame.present();
        DrawTimes {
            submit: t2 - t1,
            present: t2.elapsed(),
        }
    }
}

/// Where an image key lives under `data/`.
#[derive(Clone, Copy, Debug)]
enum Folder {
    Jackets,
    Ui,
}

/// Loads each image (`data/<folder>/<key>.png`) once, on first use, in the background; until it
/// arrives jackets show their placeholder and UI textures nothing. Jacket keys
/// (`S03/uT_J_S03_30`) and UI texture keys (`UI/Textures/...`) never collide.
#[derive(Debug)]
struct Images {
    data: PathBuf,
    custom_jackets: HashMap<String, PathBuf>,
    tried: HashSet<String>,
    loader: jacket::Loader,
    /// Images uploaded so far and the UI-thread time that took.
    loads: u64,
    spent: std::time::Duration,
}

impl Images {
    fn new(data: PathBuf, custom_jackets: HashMap<String, PathBuf>) -> Self {
        let mut me = Self {
            data,
            custom_jackets,
            tried: HashSet::new(),
            loader: jacket::Loader::spawn(),
            loads: 0,
            spent: std::time::Duration::ZERO,
        };
        for key in options::CHARA_TEXTURES {
            me.ensure(key, Folder::Ui);
        }
        me
    }

    fn ensure(&mut self, key: &str, folder: Folder) {
        if key.is_empty() || !self.tried.insert(key.to_string()) {
            return;
        }
        if matches!(folder, Folder::Jackets) && key.starts_with("custom/") {
            if let Some(path) = self.custom_jackets.get(key) {
                self.loader.request(key, path.clone());
            }
            return;
        }
        let dir = match folder {
            Folder::Jackets => "jackets",
            Folder::Ui => "ui",
        };
        let path = self.data.join(dir).join(format!("{key}.png"));
        self.loader.request(key, path);
    }

    /// Upload the images decoded since the last frame.
    fn receive(&mut self, text: &mut TextRenderer) {
        let t = Instant::now();
        for (key, image) in self.loader.finished() {
            match image {
                Some((size, rgba)) => text.set_image(&key, size, &rgba),
                None => log::debug!("no image {key}"),
            }
            self.loads += 1;
        }
        self.spent += t.elapsed();
    }
}

/// Song-select preview through the shared [`Player`], started after the cursor rests.
#[derive(Debug, Default)]
struct PreviewPlayer {
    song: Option<u32>,
    since: Option<Instant>,
    /// The preview loaded into the player.
    window: Option<preview::Window>,
    /// Source currently loaded inside [`Setup::player`] (transferable on `GO`).
    loaded: Option<PreloadedAudio>,
    /// Starting failed for this song; do not retry every frame.
    failed: bool,
    /// Song id → BGM cue (from its chart header).
    cues: HashMap<u32, String>,
}

impl PreviewPlayer {
    fn stop(&mut self, player: &Player) {
        if self.window.take().is_some() {
            player.pause();
        }
        self.song = None;
        self.loaded = None;
    }

    /// Pauses any running preview and hands back the loaded source identifier for play reuse.
    fn stop_for_play(&mut self, player: &Player) -> Option<PreloadedAudio> {
        if self.window.take().is_some() {
            player.pause();
        }
        self.song = None;
        self.loaded.take()
    }

    fn update(&mut self, s: &Setup, immediate: bool) {
        let song = s.menu.list.current();
        let id = song.map(|s| s.id);
        if id != self.song {
            self.stop(&s.player);
            self.song = id;
            self.since = Some(Instant::now());
            self.failed = false;
        }
        let Some(song) = song else { return };
        let rested = immediate
            || self
                .since
                .is_some_and(|t| t.elapsed().as_secs_f64() >= preview::DEBOUNCE_SECS);
        if self.window.is_none() && !self.failed && rested {
            let w = preview::Window::new(song.preview_begin, song.preview_seconds);
            match self.start(s, song, w) {
                Ok(src) => {
                    self.window = Some(w);
                    self.loaded = Some(src);
                }
                Err(e) => {
                    log::warn!("preview of {}: {e}", song.folder);
                    self.failed = true;
                }
            }
        }
        if let Some(w) = &self.window {
            let p = &s.player;
            let pos = p.position();
            if w.over(pos)
                && let Err(e) = p.seek(w.begin)
            {
                log::warn!("preview seek: {e}");
            }
            p.set_volume(w.gain(pos));
        }
    }

    fn start(
        &mut self,
        s: &Setup,
        song: &wacca_game::catalog::Song,
        w: preview::Window,
    ) -> Result<PreloadedAudio, Box<dyn std::error::Error>> {
        let player = &s.player;
        if let Some(audio_path) = s.custom.audio_path(song.id) {
            player.load(Box::new(wacca_audio::open_audio_file(audio_path)?))?;
            player.seek(w.begin)?;
            player.set_volume(0.0);
            player.play();
            log::debug!(
                "preview {} from {:.1} s for {:.1} s",
                audio_path.display(),
                w.begin,
                w.len
            );
            return Ok(PreloadedAudio::File(audio_path.to_path_buf()));
        }
        let cue = match self.cues.get(&song.id) {
            Some(c) => c.clone(),
            None => {
                let entry = song.charts.first().ok_or("no chart")?;
                let chart = load_chart(&s.assets.join(&entry.chart_path))?;
                let cue = chart.header.music_file_path;
                self.cues.insert(song.id, cue.clone());
                cue
            }
        };
        let bgm = s.bgm.as_ref().ok_or("no BGM bank")?;
        player.load(Box::new(bgm.open_cue(&cue)?))?;
        player.seek(w.begin)?;
        player.set_volume(0.0);
        player.play();
        log::debug!("preview {cue} from {:.1} s for {:.1} s", w.begin, w.len);
        Ok(PreloadedAudio::Cue(cue))
    }
}

/// Hit sounds at `rate`, decoded on first use (and again if the rate changes). A bank that
/// fails to decode is dropped so the game plays silently instead of retrying.
fn hit_sounds(
    cache: &mut Option<HitSounds>,
    se: &mut Option<SeBank>,
    rate: u32,
) -> Option<HitSounds> {
    let stale = cache
        .as_ref()
        .is_none_or(|h| h.marvelous.first().is_some_and(|s| s.rate != rate));
    if stale && let Some(bank) = se {
        match HitSounds::load(bank, &DEFAULT_SE_SET, rate) {
            Ok(h) => *cache = Some(h),
            Err(e) => {
                log::warn!("hit sounds: {e}; playing without them");
                *se = None;
            }
        }
    }
    cache
        .clone()
        .filter(|h| h.marvelous.first().is_none_or(|s| s.rate == rate))
}

struct App {
    s: Setup,
    /// Moved into the text renderer once the window exists.
    fonts: Option<Fonts>,
    gfx: Option<Gfx>,
    screen: Screen,
    /// When the current screen appeared (title / mode select animations).
    entered: Instant,
    /// Screen being wiped away and when the wipe started ([`wipe`]).
    wipe: Option<(Screen, Instant)>,
    play: Option<PlayState>,
    summary: Option<Summary>,
    /// When the results screen appeared (its entry animation).
    results_at: Instant,
    /// One-click skip state for [`Screen::Results`] entry animation (prevents click-through).
    results_skip: ResultsSkip,
    /// Last triggered or pressed rim button action and timestamp for brief flash highlight.
    rim_flash: Option<(Action, Instant)>,
    /// When the running menu countdown started ([`screen::time_limit`]).
    timer_at: Instant,
    last_spec: Option<PlaySpec>,
    /// Decoded once, at the first play.
    hits: Option<HitSounds>,
    preview: PreviewPlayer,
    /// Menu gestures per contact.
    pointers: HashMap<u64, Pointer>,
    /// Touches that pressed a HUD button during play: they never reach the sensors.
    hud_touches: HashSet<u64>,
    /// Trackpad fingers currently down on the ring (pointer ids).
    trackpad_ids: HashSet<u64>,
    /// The cursor is hidden and locked for the trackpad mode.
    trackpad_captured: bool,
    menu_music: MenuMusic,
    menu_sounds: MenuSounds,
    scroller: Scroller,
    /// Last cursor position in window pixels.
    cursor: Option<[f32; 2]>,
    mouse_down: bool,
    alt: bool,
    images: Images,
    /// Visual offset of the category / song wheel in panels; eases to 0 after a move.
    wheel: f32,
    last_frame: Option<Instant>,
    error: Option<ShellError>,
    perf: Perf,
    drift: Drift,
    /// First play input not yet on screen.
    input_at: Option<Instant>,
    /// The first frame was presented (startup time logged).
    first_frame: bool,
    pacer: Pacer,
    /// Playfield triangles, reused every frame.
    scene: Vec<Vertex>,
    /// 3D note triangles, reused every frame.
    notes: Vec<MeshVertex>,
    /// 3D stage (guide lanes, hold ribbons, chevrons), reused every frame.
    stage: Stage,
    /// The final check's live monitor (static background scene fallback / `BG MOVIE = OFF`).
    monitor: Option<options::Monitor>,
    /// Looping BGA preview decoder on [`Screen::Options`] when `BG MOVIE = ON`.
    monitor_video: Option<MonitorVideo>,
    /// First-run setup while [`Screen::Setup`] shows.
    setup: Option<SetupRun>,
}

enum MonitorDraw<'a> {
    None,
    Static(&'a BgFrame),
    Video,
}

/// 1-click/tap skip state for [`Screen::Results`] entry animations: snapping immediately to the
/// settled state on press/confirm while consuming the matching release/tap so `GO`/`RETRY`
/// cannot trigger on the same click.
#[derive(Debug, Default)]
struct ResultsSkip {
    skipped_at: Option<Instant>,
    consumed_pointers: HashSet<u64>,
}

impl ResultsSkip {
    fn reset(&mut self) {
        self.skipped_at = None;
        self.consumed_pointers.clear();
    }

    fn elapsed(&self, results_at: Instant) -> f32 {
        match self.skipped_at {
            Some(at) => results::GO_AT + at.elapsed().as_secs_f32(),
            None => results_at.elapsed().as_secs_f32(),
        }
    }

    fn skip_now(&mut self, screen: Screen, wipe_active: bool, results_at: Instant) -> bool {
        if screen != Screen::Results || wipe_active || results::is_settled(self.elapsed(results_at))
        {
            return false;
        }
        self.skipped_at = Some(Instant::now());
        true
    }

    fn on_pointer_press(
        &mut self,
        id: u64,
        screen: Screen,
        wipe_active: bool,
        results_at: Instant,
    ) -> bool {
        if self.skip_now(screen, wipe_active, results_at) {
            self.consumed_pointers.insert(id);
            true
        } else {
            false
        }
    }

    fn on_pointer_tap(
        &mut self,
        id: u64,
        screen: Screen,
        wipe_active: bool,
        results_at: Instant,
    ) -> bool {
        self.consumed_pointers.remove(&id) || self.skip_now(screen, wipe_active, results_at)
    }

    fn release(&mut self, id: u64) {
        self.consumed_pointers.remove(&id);
    }
}

#[derive(Debug)]
struct MonitorVideo {
    song_id: u32,
    path: PathBuf,
    play_size: u32,
    player: Option<wacca_video::VideoPlayer>,
    fallback_clock: Instant,
    shown_index: Option<u64>,
    uploaded: bool,
    failed: bool,
}

fn preview_start_secs(
    song_id: u32,
    song_preview_begin: f64,
    song_preview_seconds: f64,
    preview_song: Option<u32>,
    preview_window: Option<preview::Window>,
    audio_pos: f64,
) -> f64 {
    let base = preview::Window::new(song_preview_begin, song_preview_seconds).begin;
    if preview_song == Some(song_id)
        && let Some(w) = preview_window
        && audio_pos.is_finite()
        && audio_pos >= w.begin
        && audio_pos + 1.0 < w.begin + w.len
    {
        return audio_pos;
    }
    base
}

/// Target movie timestamp (s) for live BGA preview on `Screen::Options`: follows active
/// preview audio strictly (including loops back to `w.begin`), falling back to looping
/// over `preview::Window` when preview audio is unavailable.
#[allow(clippy::too_many_arguments)]
fn monitor_target_secs(
    song_id: u32,
    song_preview_begin: f64,
    song_preview_seconds: f64,
    preview_song: Option<u32>,
    preview_window: Option<preview::Window>,
    audio_pos: f64,
    fallback_elapsed: f64,
    ended: bool,
) -> f64 {
    if preview_song == Some(song_id)
        && let Some(w) = preview_window
        && audio_pos.is_finite()
        && audio_pos >= 0.0
    {
        return if audio_pos < w.begin + w.len {
            audio_pos
        } else {
            w.begin
        };
    }
    let w = preview::Window::new(song_preview_begin, song_preview_seconds);
    if ended {
        return w.begin;
    }
    if w.len > 0.0 && fallback_elapsed.is_finite() && fallback_elapsed >= 0.0 {
        return w.begin + (fallback_elapsed % w.len);
    }
    w.begin
}

impl MonitorVideo {
    fn matches(&self, song_id: u32, path: &Path, play_size: u32) -> bool {
        self.song_id == song_id && self.path == path && self.play_size == play_size
    }
}

impl App {
    fn clear_monitor(&mut self) {
        self.monitor = None;
        self.monitor_video = None;
    }

    fn exit_app(&mut self, event_loop: &ActiveEventLoop) {
        self.clear_monitor();
        self.preview.stop(&self.s.player);
        self.play = None;
        event_loop.exit();
    }

    fn take_monitor_video(
        &mut self,
        movie_path: Option<&Path>,
        play_size: u32,
    ) -> Option<wacca_video::VideoPlayer> {
        self.monitor = None;
        let mv = self.monitor_video.take()?;
        let want = movie_path?;
        (!mv.failed && mv.path == want && mv.play_size == play_size)
            .then_some(mv.player)
            .flatten()
    }

    fn monitor_has_video(&self) -> bool {
        self.screen == Screen::Options
            && self
                .monitor_video
                .as_ref()
                .is_some_and(|mv| !mv.failed && mv.uploaded)
    }

    /// Runs the final check's live preview monitor: looping BGA video when `BG MOVIE` is ON
    /// and the chart has a movie, otherwise the chart's playfield background scene.
    fn update_monitor(&mut self, dt: f32) {
        if self.screen != Screen::Options {
            self.clear_monitor();
            return;
        }
        let Some((song_id, _difficulty, bpm, preview_begin, preview_seconds, movie_name)) =
            self.s.menu.list.chart().map(|(s, c)| {
                (
                    s.id,
                    c.difficulty,
                    options::bpm_of(&s.bpm),
                    s.preview_begin,
                    s.preview_seconds,
                    c.movie.clone(),
                )
            })
        else {
            self.clear_monitor();
            return;
        };
        let want_movie = if self.s.menu.settings.background_video {
            self.s
                .ffmpeg
                .as_ref()
                .zip(movie_path(&self.s.assets, movie_name.as_deref()))
        } else {
            None
        };
        let play_size = self
            .gfx
            .as_ref()
            .map_or(wacca_video::MAX_DECODE_SIZE, |g| {
                let [w, h] = g.size();
                w.min(h).round() as u32
            })
            .clamp(2, wacca_video::MAX_DECODE_SIZE);
        match want_movie {
            Some((ffmpeg, path)) => {
                let need_new = self
                    .monitor_video
                    .as_ref()
                    .is_none_or(|mv| !mv.matches(song_id, &path, play_size));
                if need_new {
                    // Stop any active preview ffmpeg child before opening the new stream.
                    self.monitor_video = None;
                    let start_secs = preview_start_secs(
                        song_id,
                        preview_begin,
                        preview_seconds,
                        self.preview.song,
                        self.preview.window,
                        self.s.player.position(),
                    );
                    let ffmpeg = ffmpeg.clone();
                    let opened = if path.is_file() {
                        Some(wacca_video::VideoPlayer::open_at(
                            &path,
                            &ffmpeg,
                            Some(play_size),
                            start_secs,
                        ))
                    } else {
                        None
                    };
                    let (player, failed) = match opened {
                        Some(Ok(p)) => {
                            let failed = p.is_failed();
                            (Some(p), failed)
                        }
                        Some(Err(e)) => {
                            log::warn!(
                                "monitor movie {}: {e}; using background scene",
                                path.display()
                            );
                            (None, true)
                        }
                        None => (None, true),
                    };
                    self.monitor_video = Some(MonitorVideo {
                        song_id,
                        path,
                        play_size,
                        player,
                        fallback_clock: Instant::now(),
                        shown_index: None,
                        uploaded: false,
                        failed,
                    });
                }
                if let Some(mv) = &mut self.monitor_video
                    && !mv.failed
                    && let Some(player) = &mut mv.player
                {
                    let audio_synced =
                        self.preview.song == Some(song_id) && self.preview.window.is_some();
                    if player.is_ended() && !audio_synced {
                        mv.fallback_clock = Instant::now();
                    }
                    let seeking_before = player.is_seeking();
                    if seeking_before && !audio_synced {
                        mv.fallback_clock = Instant::now();
                    }
                    let t = monitor_target_secs(
                        song_id,
                        preview_begin,
                        preview_seconds,
                        self.preview.song,
                        self.preview.window,
                        self.s.player.position(),
                        mv.fallback_clock.elapsed().as_secs_f64(),
                        player.is_ended(),
                    );
                    if let Some(frame) = player.frame_at(t) {
                        let is_new = !mv.uploaded || mv.shown_index != Some(frame.index);
                        if is_new
                            && let Some(planes) = frame.planes()
                            && let Some(gfx) = &mut self.gfx
                        {
                            gfx.renderer
                                .set_video_frame([frame.width, frame.height], planes);
                            mv.shown_index = Some(frame.index);
                            mv.uploaded = true;
                        }
                    }
                    if seeking_before && !player.is_seeking() && !audio_synced {
                        mv.fallback_clock = Instant::now();
                    }
                    if player.is_failed() {
                        mv.failed = true;
                    }
                }
            }
            None => {
                self.monitor_video = None;
            }
        }
        if self.monitor_has_video() {
            self.monitor = None;
            return;
        }
        let lib = self
            .gfx
            .as_ref()
            .and_then(|g| g.renderer.background_library());
        let Some(lib) = lib else {
            self.monitor = None;
            return;
        };
        self.monitor
            .get_or_insert_with(|| options::Monitor::new(lib))
            .update(dt, bpm);
    }

    fn size(&self) -> [f32; 2] {
        self.gfx.as_ref().map_or([1.0, 1.0], Gfx::size)
    }

    fn to_render_px(&self, physical: [f32; 2]) -> [f32; 2] {
        self.gfx
            .as_ref()
            .map_or(physical, |g| g.to_render_px(physical))
    }

    fn rescale_cursor(&mut self, old_size: [f32; 2]) {
        let new_size = self.size();
        if old_size != new_size
            && old_size[0] > 0.0
            && old_size[1] > 0.0
            && let Some(c) = &mut self.cursor
        {
            c[0] *= new_size[0] / old_size[0];
            c[1] *= new_size[1] / old_size[1];
        }
    }

    fn view(&self) -> View {
        let [w, h] = self.size();
        let Some((from, at)) = self.wipe else {
            let mut v = self.screen_view(self.screen);
            if let Some(secs) = self.countdown() {
                let mut p = crate::canvas::Painter::new(Canvas::fit(w, h));
                chrome::countdown(&mut p, secs);
                v.items.extend(p.finish().items);
            }
            return v;
        };
        let t = at.elapsed().as_secs_f32();
        let shown = if wipe::covering(t) { from } else { self.screen };
        let mut v = self.screen_view(shown);
        v.items.extend(wipe::view(Canvas::fit(w, h), t).items);
        // No input while the screens change.
        v.buttons.clear();
        v
    }

    /// The user plate from the save.
    fn plate(&self) -> Plate {
        let save = &self.s.save;
        let rate = rating::save_rating(save, self.s.menu.list.songs());
        Plate {
            name: save.settings.player_name.clone(),
            title: save.settings.player_title.clone(),
            level: points::player_level(save.total_plays()),
            rp: save.reverse_points,
            rate: results::Rating::shown(rate),
        }
    }

    fn results_elapsed(&self) -> f32 {
        self.results_skip.elapsed(self.results_at)
    }

    fn trigger_rim_flash(&mut self, action: Action) {
        self.rim_flash = Some((action, Instant::now()));
    }

    fn rim_anim(&self) -> crate::canvas::RimAnim {
        let time = self.s.started.elapsed().as_secs_f32();
        let flash = self.rim_flash.and_then(|(action, at)| {
            let intensity = chrome::rim_flash_intensity(at.elapsed().as_secs_f32());
            (intensity > 0.0).then_some((action, intensity))
        });
        crate::canvas::RimAnim { time, flash }
    }

    /// Seconds left on the current screen's countdown, if the `menu_timers` setting shows one.
    fn countdown(&self) -> Option<u32> {
        let limit = screen::time_limit(self.screen).filter(|_| self.s.menu.settings.menu_timers)?;
        let mut elapsed = self.timer_at.elapsed().as_secs_f32();
        if self.screen == Screen::Results {
            // The results countdown starts with GO (E3: "15" when GO appears).
            elapsed = self.results_elapsed() - results::GO_AT;
            if elapsed < 0.0 {
                return None;
            }
        }
        Some(screen::countdown(limit, elapsed))
    }

    fn screen_view(&self, screen: Screen) -> View {
        let m = &self.s.menu;
        let [w, h] = self.size();
        let canvas = Canvas::fit(w, h);
        let since = self.entered.elapsed().as_secs_f32();
        let rim = self.rim_anim();
        match screen {
            Screen::Title => title::view_with_rim(canvas, since, rim),
            Screen::NamePrompt => name_prompt::view(canvas, &m.name_prompt, since),
            Screen::DisplayOptions => display_options::view_with_rim(
                canvas,
                &m.display,
                &m.settings,
                self.s.windowed,
                rim,
            ),
            Screen::ModeSelect => mode::view_with_rim(canvas, since, &self.plate(), rim),
            Screen::Category => category::view_with_rim(
                canvas,
                &m.list,
                m.category,
                self.wheel,
                since,
                &self.s.save,
                &self.plate(),
                rim,
            ),
            Screen::SongSelect => select_ui::view_with_rim(
                canvas,
                &m.list,
                self.wheel,
                since,
                &self.s.save,
                &self.plate(),
                rim,
            ),
            Screen::Options => options::view_with_rim(
                canvas,
                &m.options,
                (&m.settings, m.autoplay),
                &m.list,
                &self.s.save,
                &self.plate(),
                (
                    self.monitor.is_some() || self.monitor_has_video(),
                    options::blink_time(since, |k| {
                        self.gfx.as_ref().is_some_and(|g| g.text.has_image(k))
                    }),
                ),
                rim,
            ),
            Screen::Calibrate => {
                let pos = self.s.player.position();
                calibrate::view(&m.calibration, &m.settings, pos, canvas)
            }
            Screen::Setup => self.setup.as_ref().map_or_else(View::default, |r| {
                setup_ui::view(canvas, &r.flow, r.now(), since)
            }),
            Screen::Results => self
                .summary
                .as_ref()
                .map(|s| results::view_with_rim(s, canvas, self.results_elapsed(), rim))
                .unwrap_or_default(),
            Screen::Play => {
                let [w, h] = self.size();
                let window = Rect {
                    x: 0.0,
                    y: 0.0,
                    w,
                    h,
                };
                let art = self.gfx.as_ref().is_some_and(|g| {
                    let sprites = g.renderer.sprites();
                    [Sprite::Judge(JudgeSprite::Marvelous), Sprite::Digit(0)]
                        .into_iter()
                        .all(|s| sprites.get(s).is_some())
                });
                self.play.as_ref().map_or_else(View::default, |p| {
                    let hud = p.hud(art);
                    hud::view(&hud, &p.spec.title, window, playfield_viewport(w, h))
                })
            }
        }
    }

    fn event(&mut self, event_loop: &ActiveEventLoop, e: Event) {
        if e == Event::ApplyDisplay && self.screen == Screen::DisplayOptions {
            self.s.menu.display.apply_to(&mut self.s.menu.settings);
            self.save_settings();
            let old_size = self.size();
            if let Some(gfx) = &mut self.gfx {
                let vsync = gfx.apply_display(&self.s.menu.settings, self.s.windowed);
                self.pacer = pacer_for(vsync, gfx.period);
            }
            self.rescale_cursor(old_size);
            return;
        }
        if e == Event::Confirm && self.screen == Screen::NamePrompt {
            self.commit_initial_player_name();
        }
        match screen::next(self.screen, e) {
            Next::Stay => {}
            Next::Quit => self.exit_app(event_loop),
            Next::Go(Screen::Play) => {
                let spec = if self.screen == Screen::Results {
                    self.last_spec.clone()
                } else {
                    self.spec_from_menu()
                };
                if self.screen == Screen::Options {
                    self.save_settings();
                }
                match spec {
                    Some(spec) => self.start_play(spec),
                    None => log::warn!("no chart selected"),
                }
            }
            Next::Go(s) => {
                if self.screen == Screen::Calibrate {
                    self.end_calibration(e == Event::Confirm);
                }
                if s == Screen::Calibrate {
                    self.start_calibration();
                }
                if s == Screen::Setup {
                    self.open_setup(Reason::Requested);
                }
                if s == Screen::NamePrompt {
                    self.s.menu.name_prompt = name_prompt::NamePrompt::default();
                }
                if s == Screen::DisplayOptions {
                    let resolutions = self.gfx.as_ref().map_or_else(Vec::new, |g| {
                        monitor_resolutions(g.window.current_monitor().as_ref())
                    });
                    self.s
                        .menu
                        .display
                        .open_from(&self.s.menu.settings, resolutions);
                }
                if wipe::applies(self.screen, s) {
                    self.wipe = Some((self.screen, Instant::now()));
                }
                if !screen::keeps_timer(self.screen, s) {
                    self.timer_at = Instant::now();
                }
                if s != Screen::Options {
                    self.clear_monitor();
                }
                if self.screen == Screen::Results && s != Screen::Results {
                    self.results_skip.reset();
                }
                self.screen = s;
                self.entered = Instant::now();
            }
        }
    }

    fn spec_from_menu(&self) -> Option<PlaySpec> {
        let (song, c) = self.s.menu.list.chart()?;
        let chart_path = self
            .s
            .custom
            .chart_path(song.id, c.difficulty)
            .map_or_else(|| self.s.assets.join(&c.chart_path), Path::to_path_buf);
        let audio_file = self.s.custom.audio_path(song.id).map(Path::to_path_buf);
        Some(PlaySpec {
            title: song.title.clone(),
            jacket: song.jacket.clone(),
            song_id: Some(song.id),
            difficulty: Some(c.difficulty),
            level: Some(c.level),
            chart_path,
            audio_file,
            norma: c.norma,
            movie: movie_path(&self.s.assets, c.movie.as_deref()),
        })
    }

    fn start_play(&mut self, spec: PlaySpec) {
        let [w, h] = self
            .gfx
            .as_ref()
            .map_or([wacca_video::MAX_DECODE_SIZE as f32; 2], Gfx::size);
        let video_size = (w.min(h).round() as u32).clamp(2, wacca_video::MAX_DECODE_SIZE);
        let preloaded_audio = self.preview.stop_for_play(&self.s.player);
        let preloaded_video = if self.s.menu.settings.background_video {
            self.take_monitor_video(spec.movie.as_deref(), video_size)
        } else {
            self.clear_monitor();
            None
        };
        self.menu_music.forget();
        let m = &self.s.menu;
        let opts = PlayOptions {
            note_speed: f64::from(m.settings.note_speed),
            offset: options::offset_secs(m.settings.judge_offset),
            autoplay: m.autoplay,
            mirror: m.settings.mirror,
            bonus_effect: m.settings.bonus_effect,
            bar_lines: m.settings.bar_lines,
            touch_guide: m.settings.touch_guide,
            low_effects: m.settings.effects_quality == save::EffectsQuality::Low,
            speed: f64::from(m.settings.practice_speed),
        };
        if let Some(gfx) = &mut self.gfx {
            gfx.renderer
                .set_rim_texts(&play::rim_difficulty(&spec), &spec.title);
        }
        self.last_spec = Some(spec.clone());
        let (cache, se) = (&mut self.hits, &mut self.s.se);
        let hits = |rate| hit_sounds(cache, se, rate);
        let video = self
            .s
            .ffmpeg
            .as_deref()
            .filter(|_| m.settings.background_video)
            .map(|ffmpeg| VideoSetup {
                ffmpeg,
                size: video_size,
            });
        let player = Arc::clone(&self.s.player);
        let t = Instant::now();
        self.drift.reset();
        if spec.audio_file.is_none() && self.s.bgm.is_none() {
            log::error!("cannot start play: no BGM bank");
            self.screen = Screen::SongSelect;
            return;
        }
        let bgm = self.s.bgm.as_ref();
        match PlayState::new(
            spec,
            opts,
            player,
            bgm,
            hits,
            video,
            preloaded_audio.as_ref(),
            preloaded_video,
        )
        .and_then(|mut p| {
            p.start()?;
            Ok(p)
        }) {
            Ok(mut p) => {
                log::info!("song loaded in {:.0} ms", ms(t.elapsed()));
                let renderer = self.gfx.as_ref().map(|g| &g.renderer);
                p.set_effect_library(renderer.and_then(|r| r.effect_library()));
                p.set_background_library(renderer.and_then(|r| r.background_library()));
                self.play = Some(p);
                self.screen = Screen::Play;
            }
            Err(e) => {
                log::error!("cannot start play: {e}");
                self.screen = Screen::SongSelect;
            }
        }
    }

    fn end_play(&mut self, event_loop: &ActiveEventLoop, result: PlayResult, completed: bool) {
        let Some(play) = self.play.take() else { return };
        let spec = &play.spec;
        let key = spec.song_id.zip(spec.difficulty);
        let songs = self.s.menu.list.songs();
        let before = rating::save_rating(&self.s.save, songs);
        let rp = points::reverse_points(result.grade, spec.level.unwrap_or(1.0));
        let (mut new_best, mut not_saved) = (false, None);
        match (key, &self.s.save_path) {
            _ if play.opts.autoplay => not_saved = Some("AUTOPLAY: NOT SAVED".to_string()),
            _ if play.opts.practice() => {
                not_saved = Some(format!("PRACTICE x{:.1}: NOT SAVED", play.opts.speed));
            }
            (None, _) => not_saved = Some("UNKNOWN SONG: NOT SAVED".into()),
            (_, None) => not_saved = Some("NO SAVE LOCATION: NOT SAVED".into()),
            (Some((id, d)), Some(path)) => {
                self.s.save.reverse_points += u64::from(rp);
                match record::save_result(path, &mut self.s.save, id, d, &result) {
                    Ok(best) => {
                        new_best = best;
                        log::info!(
                            "saved to {}{}",
                            path.display(),
                            if best { " (new best)" } else { "" }
                        );
                    }
                    Err(e) => {
                        log::error!("save: {e}");
                        not_saved = Some("SAVE FAILED".into());
                    }
                }
            }
        }
        let songs = self.s.menu.list.songs();
        let artist = spec
            .song_id
            .and_then(|id| songs.iter().find(|s| s.id == id))
            .map(|s| s.artist.clone())
            .unwrap_or_default();
        self.summary = Some(Summary {
            title: spec.title.clone(),
            artist,
            jacket: spec.jacket.clone(),
            difficulty: spec.difficulty,
            level: spec.level,
            result,
            completed,
            new_best,
            not_saved,
            player: self.plate(),
            rating: results::Rating {
                before,
                after: rating::save_rating(&self.s.save, songs),
            },
            rp,
        });
        self.results_at = Instant::now();
        self.results_skip.reset();
        self.event(event_loop, Event::PlayOver);
    }

    /// Replace the preview with the timing check's click track.
    fn start_calibration(&mut self) {
        self.clear_monitor();
        self.preview.stop(&self.s.player);
        self.menu_music.forget();
        let rate = self.s.player.sample_rate();
        let click = hit_sounds(&mut self.hits, &mut self.s.se, rate)
            .and_then(|h| h.marvelous.first().cloned())
            .unwrap_or_else(|| calibrate::beep(rate));
        let track = calibrate::Metronome::new(&click);
        match self.s.player.load(Box::new(track)) {
            Ok(()) => self.s.player.play(),
            Err(e) => log::warn!("timing check: {e}"),
        }
    }

    /// Stop the clicks; `applied`: the offset was set, so save it.
    fn end_calibration(&mut self, applied: bool) {
        self.s.player.pause();
        if applied {
            log::info!(
                "timing check: offset {:+.1}",
                self.s.menu.settings.judge_offset
            );
            self.save_settings();
        }
    }

    fn calibration_tap(&mut self) {
        let pos = self.s.player.position();
        if let Some(e) = self.s.menu.calibration.tap(pos) {
            log::info!("timing check tap at {pos:.4}: {:+.1} ms", e * 1000.0);
        }
    }

    fn commit_player_name(&mut self) {
        let name = self.s.menu.display.finish_name_edit();
        self.s.menu.settings.player_name = name;
        self.s.menu.settings.player_name_configured = true;
        self.save_settings();
        self.s.menu.display.applied = true;
    }

    fn commit_initial_player_name(&mut self) {
        let name = self.s.menu.name_prompt.finish();
        self.s.menu.settings.player_name = name;
        self.s.menu.settings.player_name_configured = true;
        self.save_settings();
    }

    fn save_settings(&mut self) {
        self.s.save.settings = self.s.menu.settings.clone();
        if let Some(path) = &self.s.save_path
            && let Err(e) = save::save(path, &self.s.save)
        {
            log::error!("save settings: {e}");
        }
    }

    /// Wheel position on the category / song screens: (cursor, length).
    fn wheel_pos(&self) -> Option<(usize, usize)> {
        let m = &self.s.menu;
        match self.screen {
            Screen::Category => Some((m.category, m.list.genres().len())),
            Screen::SongSelect => Some((m.list.cursor(), m.list.len())),
            _ => None,
        }
    }

    /// Shows setup with a fresh flow.
    fn open_setup(&mut self, reason: Reason) {
        self.clear_monitor();
        self.preview.stop(&self.s.player);
        let owner = self.gfx.as_ref().map_or(0, |g| native_handle(&g.window));
        self.setup = Some(SetupRun::new(
            reason,
            Arc::clone(&self.s.backend),
            self.s.setup_root.clone(),
            owner,
            self.s.setup_by_url,
        ));
        self.screen = Screen::Setup;
        self.entered = Instant::now();
    }

    /// Setup ended.
    fn setup_exit(&mut self, event_loop: &ActiveEventLoop, exit: Exit) {
        match exit {
            Exit::Quit => self.exit_app(event_loop),
            Exit::Left => {
                self.setup = None;
                self.event(event_loop, Event::SetupDone);
            }
            Exit::Finished => match self.reload() {
                Ok(()) => {
                    self.setup = None;
                    let ev = post_setup_event(self.s.menu.settings.has_configured_player_name());
                    self.event(event_loop, ev);
                }
                Err(missing) => {
                    if let Some(r) = &mut self.setup {
                        r.flow.step = Step::Failed {
                            failure: setup_task::still_missing(&missing),
                            dir: None,
                        };
                    }
                }
            },
        }
    }

    /// Loads the game from the files setup wrote; `Err`: what is still missing.
    fn reload(&mut self) -> Result<(), Vec<String>> {
        let root = &self.s.setup_root;
        let (assets, data) = (root.join("assets"), root.join("data"));
        let game = crate::load_game(&assets, &data, &self.s.custom_charts)
            .map_err(|e| vec![e.to_string()])?;
        let missing = crate::missing_parts(&assets, &data, &game);
        if !missing.is_empty() {
            return Err(missing);
        }
        if let Some(g) = self.gfx.take() {
            let window = Arc::clone(&g.window);
            drop(g);
            match Gfx::new(window, game.fonts, &data.join("ui"), &self.s.menu.settings) {
                Ok(g) => self.gfx = Some(g),
                Err(e) => return Err(vec![e.to_string()]),
            }
        }
        log::info!("game files ready: {} songs", game.songs.len());
        self.s.menu.list = SongList::new(game.songs);
        self.s.menu.category = 0;
        self.s.custom = game.custom;
        self.s.bgm = game.bgm;
        self.s.se = game.se;
        self.hits = None;
        self.preview = PreviewPlayer::default();
        self.images = Images::new(data.clone(), self.s.custom.jackets().clone());
        (self.s.assets, self.s.data) = (assets, data);
        Ok(())
    }

    /// A menu action on the setup screen.
    fn setup_action(&mut self, event_loop: &ActiveEventLoop, a: Action) {
        let Some(run) = &mut self.setup else { return };
        // On the report: ←/→ or the first row = videos, ↑/↓ or the second row = checksums.
        let input = match a {
            Action::Confirm => Input::Confirm,
            Action::Back => Input::Back,
            Action::Left | Action::Right | Action::Pick(0) => Input::ToggleMovies,
            Action::Up | Action::Down | Action::Pick(1) => Input::ToggleVerify,
            Action::Import => Input::Import,
            _ => return,
        };
        if let Some(exit) = run.input(input) {
            self.setup_exit(event_loop, exit);
        }
    }

    fn action(&mut self, event_loop: &ActiveEventLoop, a: Action) {
        if self.wipe.is_some() {
            return;
        }
        if matches!(a, Action::Confirm | Action::Retry | Action::Back)
            && self
                .results_skip
                .skip_now(self.screen, false, self.results_at)
        {
            return;
        }
        self.trigger_rim_flash(a);
        if let Some(sound) = menu_audio::sound_for(a) {
            let s = &self.s;
            self.menu_sounds.play(sound, &s.player, s.se.as_ref());
        }
        if self.screen == Screen::Setup {
            self.setup_action(event_loop, a);
            return;
        }
        let (screen, before, was_editing) = (
            self.screen,
            self.wheel_pos(),
            self.screen == Screen::DisplayOptions && self.s.menu.display.editing_name,
        );
        if let Some(e) = self.s.menu.act(self.screen, a) {
            if e == Event::Back && self.screen == Screen::DisplayOptions {
                self.s.menu.display.cancel_name_edit();
            }
            self.event(event_loop, e);
        } else if was_editing
            && self.screen == Screen::DisplayOptions
            && !self.s.menu.display.editing_name
        {
            self.commit_player_name();
        }
        if self.screen != screen {
            self.wheel = 0.0;
        } else if let (Some((b, len)), Some((c, _))) = (before, self.wheel_pos()) {
            self.wheel += select_ui::wrap_delta(b, c, len) as f32;
        }
    }

    fn toggle_fullscreen(&self) {
        if let Some(g) = &self.gfx {
            let full = g.window.fullscreen().is_some();
            g.window
                .set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
        }
    }

    fn handle_name_edit_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        code: KeyCode,
        text: Option<&str>,
        repeat: bool,
    ) -> bool {
        let on_prompt = self.screen == Screen::NamePrompt;
        let on_display_edit =
            self.screen == Screen::DisplayOptions && self.s.menu.display.editing_name;
        if !on_prompt && !on_display_edit {
            return false;
        }
        if code == KeyCode::F11 || (code == KeyCode::Enter && self.alt) {
            self.toggle_fullscreen();
            return true;
        }
        if on_prompt {
            match code {
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    if !repeat {
                        self.action(event_loop, Action::Confirm);
                    }
                }
                KeyCode::Backspace => {
                    self.s.menu.name_prompt.pop_char();
                }
                _ => {
                    for ch in text.into_iter().flat_map(str::chars) {
                        self.s.menu.name_prompt.push_char(ch);
                    }
                }
            }
            return true;
        }
        let played = match code {
            KeyCode::Escape => {
                self.s.menu.display.cancel_name_edit();
                Some(menu_audio::Sound::Back)
            }
            KeyCode::Enter | KeyCode::NumpadEnter => (!repeat).then(|| {
                self.commit_player_name();
                menu_audio::Sound::Confirm
            }),
            KeyCode::Backspace => {
                self.s.menu.display.pop_name_char();
                None
            }
            KeyCode::ArrowUp => {
                self.commit_player_name();
                self.s.menu.display.move_by(-1);
                Some(menu_audio::Sound::Move)
            }
            KeyCode::ArrowDown => {
                self.commit_player_name();
                self.s.menu.display.move_by(1);
                Some(menu_audio::Sound::Move)
            }
            _ => {
                for ch in text.into_iter().flat_map(str::chars) {
                    self.s.menu.display.push_name_char(ch);
                }
                None
            }
        };
        if let Some(snd) = played {
            self.menu_sounds
                .play(snd, &self.s.player, self.s.se.as_ref());
        }
        true
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, code: KeyCode) {
        if code == KeyCode::F11 || (code == KeyCode::Enter && self.alt) {
            self.toggle_fullscreen();
            return;
        }
        if code == KeyCode::F3 {
            let s = &mut self.s.menu.settings;
            s.perf_info = !s.perf_info;
            return;
        }
        if self.screen == Screen::Play {
            match code {
                KeyCode::Escape => {
                    if let Some(p) = &mut self.play {
                        let r = p.give_up();
                        self.end_play(event_loop, r, false);
                    }
                }
                KeyCode::Space => self.play.iter_mut().for_each(PlayState::toggle_pause),
                KeyCode::ArrowUp => self
                    .play
                    .iter_mut()
                    .for_each(|p| p.change_speed(SPEED_STEP)),
                KeyCode::ArrowDown => self
                    .play
                    .iter_mut()
                    .for_each(|p| p.change_speed(-SPEED_STEP)),
                _ => {}
            }
            return;
        }
        if self.screen == Screen::Calibrate && code == KeyCode::Space {
            self.calibration_tap();
            return;
        }
        let action = match code {
            KeyCode::ArrowUp => Action::Up,
            KeyCode::ArrowDown => Action::Down,
            KeyCode::ArrowLeft => Action::Left,
            KeyCode::ArrowRight => Action::Right,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => Action::Confirm,
            KeyCode::Escape | KeyCode::Backspace => Action::Back,
            KeyCode::KeyS => Action::NextSort,
            KeyCode::KeyD => Action::Difficulty,
            KeyCode::PageUp => Action::Genre(-1),
            KeyCode::PageDown => Action::Genre(1),
            KeyCode::KeyF => Action::ToggleFilter,
            KeyCode::KeyR => Action::Retry,
            KeyCode::F2 => Action::Setup,
            _ => return,
        };
        self.action(event_loop, action);
    }

    /// Pointer `id` pressed (`Some(true)`), moved (`None`) or released (`Some(false)`) at `p`.
    fn pointer(&mut self, event_loop: &ActiveEventLoop, id: u64, p: [f32; 2], down: Option<bool>) {
        if self.screen == Screen::Play {
            // Trackpad mode: the cursor is locked, so clicks (tap-to-click) are not notes.
            if self.trackpad_captured && id == MOUSE_ID {
                return;
            }
            if down == Some(true)
                && let Some(a) = self.view().hit(p)
            {
                self.hud_touches.insert(id);
                self.play_action(event_loop, a);
                return;
            }
            if self.hud_touches.contains(&id) {
                if down == Some(false) {
                    self.hud_touches.remove(&id);
                }
                return;
            }
            let [w, h] = self.size();
            let at = (down != Some(false)).then_some(p);
            self.input_at.get_or_insert_with(Instant::now);
            if let Some(play) = &mut self.play {
                play.pointer(id, at, playfield_viewport(w, h));
            }
            return;
        }
        // Timing check: a press anywhere but on a button is a tap, timed at the press.
        if self.screen == Screen::Calibrate && down == Some(true) && self.view().hit(p).is_none() {
            self.calibration_tap();
        }
        // Results intro: skip straight to final results on press and consume the matching tap.
        let skip_consumed = down == Some(true)
            && self.results_skip.on_pointer_press(
                id,
                self.screen,
                self.wipe.is_some(),
                self.results_at,
            );
        if down == Some(true)
            && self.wipe.is_none()
            && !skip_consumed
            && let Some(a) = self.view().hit(p)
        {
            self.trigger_rim_flash(a);
        }
        let g = self.pointers.entry(id).or_default();
        let gesture = match down {
            Some(true) => {
                g.down(p);
                None
            }
            None => g.moved(p),
            Some(false) => g.up(p),
        };
        match gesture {
            Some(Gesture::Tap(at)) => {
                if skip_consumed
                    || self.results_skip.on_pointer_tap(
                        id,
                        self.screen,
                        self.wipe.is_some(),
                        self.results_at,
                    )
                {
                    return;
                }
                if let Some(a) = self.view().hit(at) {
                    self.action(event_loop, a);
                }
            }
            Some(Gesture::Drag([dx, _])) if self.wheel_pos().is_some() => {
                let step = Canvas::fit(self.size()[0], self.size()[1]).scale * 250.0;
                let n = self.scroller.steps(dx, step);
                if n != 0 {
                    self.action(event_loop, Action::Scroll(n));
                }
            }
            _ => {}
        }
        if down == Some(false) {
            self.results_skip.release(id);
        }
    }

    /// The pause button and the pause menu ([`hud`]): Back pauses, then RESUME (Confirm), RETRY
    /// (Retry) or QUIT (Back). Retry and quit give up the song (nothing is saved).
    fn play_action(&mut self, event_loop: &ActiveEventLoop, a: Action) {
        let paused = self.play.as_ref().is_some_and(|p| p.paused);
        if paused && let Some(sound) = menu_audio::sound_for(a) {
            self.menu_sounds
                .play(sound, &self.s.player, self.s.se.as_ref());
        }
        let Some(p) = &mut self.play else { return };
        match (p.paused, a) {
            (false, Action::Back) | (true, Action::Confirm) => p.toggle_pause(),
            (true, Action::Retry) => {
                let spec = p.spec.clone();
                p.give_up();
                self.play = None;
                self.start_play(spec);
            }
            (true, Action::Back) => {
                p.give_up();
                self.play = None;
                self.event(event_loop, Event::Abandon);
            }
            _ => {}
        }
    }

    fn touch(&mut self, event_loop: &ActiveEventLoop, t: Touch) {
        let p = self.to_render_px([t.location.x as f32, t.location.y as f32]);
        let down = match t.phase {
            TouchPhase::Started => Some(true),
            TouchPhase::Moved => None,
            TouchPhase::Ended | TouchPhase::Cancelled => Some(false),
        };
        self.pointer(event_loop, t.id, p, down);
    }

    /// The trackpad mode ([`crate::trackpad`]): while a song plays (not paused) with the
    /// setting on, the cursor is hidden and locked and the trackpad's fingers are touches on the
    /// ring; otherwise everything is let go.
    fn sync_trackpad(&mut self) {
        let want = self.s.menu.settings.trackpad_touch
            && self.screen == Screen::Play
            && self.play.as_ref().is_some_and(|p| !p.paused)
            // No trackpad (a Mac with only a mouse): keep the cursor. The reason is logged once.
            && crate::trackpad::start().is_ok();
        if want != self.trackpad_captured {
            log::info!("trackpad mode {}", if want { "on" } else { "off" });
            crate::trackpad::capture_cursor(want);
            if let Some(g) = &self.gfx {
                g.window.set_cursor_visible(!want);
                let mode = if want {
                    CursorGrabMode::Locked
                } else {
                    CursorGrabMode::None
                };
                if let Err(e) = g.window.set_cursor_grab(mode) {
                    log::debug!("cursor grab {mode:?}: {e}");
                    if want {
                        let _ = g.window.set_cursor_grab(CursorGrabMode::Confined);
                    }
                }
            }
            self.trackpad_captured = want;
        }
        let [w, h] = self.size();
        let vp = playfield_viewport(w, h);
        let aspect = crate::trackpad::aspect();
        let now: Vec<(u64, [f32; 2])> = if want {
            crate::trackpad::contacts()
                .into_iter()
                .map(|c| {
                    let p = crate::touch_mapping::trackpad_to_playfield(c.pos, aspect);
                    let id = TRACKPAD_ID + u64::from(c.id as u32);
                    (id, crate::touch_mapping::from_playfield(p, vp))
                })
                .collect()
        } else {
            Vec::new()
        };
        let lifted: Vec<u64> = self
            .trackpad_ids
            .iter()
            .copied()
            .filter(|id| !now.iter().any(|(n, _)| n == id))
            .collect();
        self.trackpad_ids = now.iter().map(|(id, _)| *id).collect();
        let Some(play) = &mut self.play else { return };
        for id in lifted {
            play.pointer(id, None, vp);
        }
        for (id, px) in now {
            play.pointer(id, Some(px), vp);
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        // Setup results first: finishing it rebuilds the graphics, which must not happen while
        // a swap-chain image is held.
        if self.screen == Screen::Setup
            && let Some(exit) = self.setup.as_mut().and_then(SetupRun::poll)
        {
            self.setup_exit(event_loop, exit);
        }
        let start = Instant::now();
        // Acquire first: with vsync it waits for the display, and the frame should show the
        // song time after that wait, not before it.
        let Some(target) = self.gfx.as_mut().and_then(Gfx::acquire) else {
            return;
        };
        let acquired = Instant::now();
        self.pacer.acquired(start, acquired);
        self.perf.acquire.push(ms(acquired - start));
        let mut scene = std::mem::take(&mut self.scene);
        let mut notes = std::mem::take(&mut self.notes);
        scene.clear();
        notes.clear();
        let mut stage = std::mem::take(&mut self.stage);
        stage.clear();
        self.sync_trackpad();
        match self.screen {
            Screen::Play => {
                let over = self.play.as_mut().and_then(PlayState::frame);
                if let Some(r) = over {
                    self.end_play(event_loop, r, true);
                } else if let Some(p) = &mut self.play {
                    let video = p.video_frame();
                    if let Some(gfx) = &mut self.gfx {
                        gfx.renderer.show_video(video.is_some());
                        gfx.renderer
                            .set_background_brightness(save::bg_brightness_factor(
                                self.s.menu.settings.background_brightness,
                            ));
                        if let Some((f, true)) = video
                            && let Some(planes) = f.planes()
                        {
                            gfx.renderer.set_video_frame([f.width, f.height], planes);
                        }
                    }
                    let empty = SpriteSheet::default();
                    let sprites = self.gfx.as_ref().map_or(&empty, |g| g.renderer.sprites());
                    let meshes = self.gfx.as_ref().and_then(|g| g.renderer.note_meshes());
                    p.scene(sprites, meshes, &mut scene, &mut notes, &mut stage);
                    if p.paused {
                        self.drift.reset();
                    } else {
                        // Song time advances `speed` times as fast as the wall clock.
                        let wall = (acquired - self.s.started).as_secs_f64() * p.opts.speed;
                        let (drift, step) = self.drift.sample(wall, p.now());
                        self.perf.drift = drift;
                        self.perf.jitter.push(step.abs());
                    }
                }
            }
            Screen::SongSelect | Screen::Options => {
                let s = &self.s;
                self.menu_music
                    .update(self.screen, &s.player, s.bgm.as_ref());
                self.preview.update(s, self.screen == Screen::Options);
            }
            Screen::Title
            | Screen::NamePrompt
            | Screen::DisplayOptions
            | Screen::ModeSelect
            | Screen::Category => {
                self.preview.stop(&self.s.player);
                let s = &self.s;
                self.menu_music
                    .update(self.screen, &s.player, s.bgm.as_ref());
            }
            Screen::Results | Screen::Calibrate | Screen::Setup => {}
        }
        let dt = self
            .last_frame
            .replace(start)
            .map_or(0.0, |t| (start - t).as_secs_f32());
        if dt > 0.0 {
            self.perf.frame(f64::from(dt));
        }
        self.wheel = ease(self.wheel, dt, WHEEL_TAU);
        self.update_monitor(dt);
        // A menu countdown that ran out moves on as if GO was pressed (arcade behaviour).
        if self.wipe.is_none() && self.countdown() == Some(0) {
            self.timer_at = Instant::now();
            self.action(event_loop, Action::Confirm);
        }
        if self
            .wipe
            .is_some_and(|(_, at)| wipe::done(at.elapsed().as_secs_f32()))
        {
            self.wipe = None;
        }
        if self.screen != Screen::Play
            && let Some(gfx) = &mut self.gfx
        {
            gfx.renderer.show_video(false);
            if self.screen == Screen::Options {
                gfx.renderer
                    .set_background_brightness(save::bg_brightness_factor(
                        self.s.menu.settings.background_brightness,
                    ));
            }
        }
        let mut view = self.view();
        if self.s.menu.settings.perf_info {
            let [w, h] = self.size();
            let window = Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            };
            view.items.extend(self.perf.view(window).items);
        }
        self.perf.build.push(ms(acquired.elapsed()));
        let monitor = if self.monitor_has_video() {
            MonitorDraw::Video
        } else if let Some(m) = &self.monitor {
            MonitorDraw::Static(&m.frame)
        } else {
            MonitorDraw::None
        };
        let Some(gfx) = &mut self.gfx else { return };
        let t = gfx.draw(
            target,
            (&scene, &notes, &stage),
            (&view, monitor),
            &mut self.images,
        );
        self.scene = scene;
        self.notes = notes;
        self.stage = stage;
        let p = &mut self.perf;
        (p.image_loads, p.image_ms) = (self.images.loads, ms(self.images.spent));
        p.submit.push(ms(t.submit));
        p.present.push(ms(t.present));
        if let Some(at) = self.input_at.take() {
            p.input.push(ms(at.elapsed()));
        }
        (p.period, p.mode) = (gfx.period, gfx.mode.clone());
        p.audio = self
            .s
            .player
            .output_stats()
            .map(|(frames, latency)| (frames, ms(latency)));
        if p.frames.is_multiple_of(240) {
            p.log();
        }
        if !self.first_frame {
            self.first_frame = true;
            log::info!(
                "first frame {:.0} ms after start",
                ms(self.s.started.elapsed())
            );
        }
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), ShellError> {
        let mut attrs = Window::default_attributes().with_title("Lily");
        if let Some(icon) = load_window_icon() {
            attrs = attrs.with_window_icon(Some(icon.clone()));
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_taskbar_icon(Some(icon));
            }
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let startup_window_size = {
            let saved = &self.s.menu.settings;
            let mode = effective_display_mode(saved.display_mode, self.s.windowed);
            let res = clean_resolution(saved.resolution);
            match res {
                Some([w, h]) => attrs = attrs.with_inner_size(PhysicalSize::new(w, h)),
                None => attrs = attrs.with_inner_size(LogicalSize::new(450.0, 800.0)),
            }
            match mode {
                DisplayMode::Borderless => {
                    attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
                }
                DisplayMode::Fullscreen => {
                    let monitor = event_loop
                        .primary_monitor()
                        .or_else(|| event_loop.available_monitors().next());
                    let fs = monitor
                        .as_ref()
                        .and_then(|m| pick_video_mode(m, res))
                        .map(Fullscreen::Exclusive)
                        .or(Some(Fullscreen::Borderless(monitor)));
                    attrs = attrs.with_fullscreen(fs);
                }
                DisplayMode::Windowed => {}
            }
            (mode, res)
        };
        #[cfg(target_os = "ios")]
        {
            use winit::platform::ios::{ScreenEdge, WindowAttributesExtIOS};
            // Touches near the edges are notes, not system swipes; no status bar or home bar.
            attrs = attrs
                .with_preferred_screen_edges_deferring_system_gestures(ScreenEdge::ALL)
                .with_prefers_home_indicator_hidden(true)
                .with_prefers_status_bar_hidden(true);
        }
        let window = event_loop.create_window(attrs).map_err(gfx_err)?;
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        if startup_window_size.0 == DisplayMode::Windowed && startup_window_size.1.is_some() {
            center_window(&window, startup_window_size.1);
        }
        let fonts = self
            .fonts
            .take()
            .ok_or_else(|| gfx_err("window created twice"))?;
        let ui_dir = self.s.data.join("ui");
        let t = Instant::now();
        let gfx = Gfx::new(Arc::new(window), fonts, &ui_dir, &self.s.menu.settings)?;
        self.pacer = pacer_for(is_vsync_mode(gfx.config.present_mode), gfx.period);
        self.gfx = Some(gfx);
        log::info!(
            "graphics ready in {:.0} ms ({:.0} ms after start)",
            ms(t.elapsed()),
            ms(self.s.started.elapsed())
        );
        if let Some(start) = self.s.setup.take() {
            self.open_setup(start.reason);
            let exit = self
                .setup
                .as_mut()
                .and_then(|r| match (start.url, start.source) {
                    (Some(url), _) => r.preselect_url(url, start.start),
                    (None, Some(dir)) => r.preselect(dir, start.start),
                    (None, None) => None,
                });
            if let Some(exit) = exit {
                self.setup_exit(event_loop, exit);
            }
            return Ok(());
        }
        let requested = self.s.screen.take();
        if let Some(s) = requested {
            if s == Screen::Calibrate {
                self.start_calibration();
            }
            if s == Screen::Results {
                let song = self.s.menu.list.current();
                let field = |f: fn(&wacca_game::catalog::Song) -> &String| {
                    song.map_or(String::new(), |s| f(s).clone())
                };
                let (title, artist, jacket) = (
                    field(|s| &s.title),
                    field(|s| &s.artist),
                    field(|s| &s.jacket),
                );
                self.summary = Some(results::demo(&title, &artist, &jacket, self.plate()));
                self.results_at = Instant::now();
                self.results_skip.reset();
            }
        }
        self.screen = initial_screen(
            requested,
            self.s.start.is_some(),
            self.s.menu.settings.has_configured_player_name(),
        );
        if self.screen == Screen::NamePrompt {
            self.s.menu.name_prompt = name_prompt::NamePrompt::default();
        }
        if let Some(spec) = self.s.start.take() {
            self.start_play(spec);
        }
        Ok(())
    }
}

fn initial_screen(
    requested: Option<Screen>,
    start_spec: bool,
    has_configured_name: bool,
) -> Screen {
    if let Some(s) = requested {
        return s;
    }
    if !start_spec && !has_configured_name {
        return Screen::NamePrompt;
    }
    Screen::Title
}

fn post_setup_event(has_configured_name: bool) -> Event {
    if has_configured_name {
        Event::SetupDone
    } else {
        Event::NamePrompt
    }
}

/// Pacers active only under VSync (unless `WACCA_PACE=0`).
fn pacer_for(vsync: bool, period: f64) -> Pacer {
    if vsync && std::env::var("WACCA_PACE").as_deref() != Ok("0") {
        Pacer::new(std::time::Duration::from_secs_f64(period))
    } else {
        Pacer::new(std::time::Duration::ZERO)
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn center_window(window: &Window, resolution: Option<[u32; 2]>) {
    let Some(monitor) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let win_size = match resolution {
        Some([w, h]) => PhysicalSize::new(w, h),
        None => window.outer_size(),
    };
    let mp = monitor.position();
    let ms = monitor.size();
    let x = mp.x + ((ms.width as i32 - win_size.width as i32) / 2).max(0);
    let y = mp.y + ((ms.height as i32 - win_size.height as i32) / 2).max(0);
    window.set_outer_position(PhysicalPosition::new(x, y));
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn apply_window_settings(window: &Window, settings: &Settings, cli_windowed: bool) {
    let mode = effective_display_mode(settings.display_mode, cli_windowed);
    let res = clean_resolution(settings.resolution);
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
        .or_else(|| window.available_monitors().next());
    match mode {
        DisplayMode::Borderless => {
            window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
        }
        DisplayMode::Fullscreen => {
            let fs = monitor
                .as_ref()
                .and_then(|m| pick_video_mode(m, res))
                .map(Fullscreen::Exclusive)
                .or(Some(Fullscreen::Borderless(monitor)));
            window.set_fullscreen(fs);
        }
        DisplayMode::Windowed => {
            window.set_fullscreen(None);
            let target = match res {
                Some([w, h]) => {
                    let p = PhysicalSize::new(w, h);
                    let _ = window.request_inner_size(p);
                    Some([w, h])
                }
                None => {
                    let l = LogicalSize::new(450.0, 800.0);
                    let _ = window.request_inner_size(l);
                    let p = l.to_physical::<u32>(window.scale_factor());
                    Some([p.width, p.height])
                }
            };
            center_window(window, target);
        }
    }
}

/// The window's `HWND` (to own the folder dialog) or `UIView` (to show the address prompt over);
/// 0 if unavailable.
fn native_handle(window: &Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        Ok(RawWindowHandle::UiKit(h)) => h.ui_view.as_ptr() as isize,
        _ => 0,
    }
}

impl ApplicationHandler for App {
    fn suspended(&mut self, _: &ActiveEventLoop) {
        // Pause a song rather than let it play on unseen.
        if let Some(p) = self.play.as_mut().filter(|p| !p.paused) {
            p.toggle_pause();
        }
        self.clear_monitor();
        self.preview.stop(&self.s.player);
        if self.play.is_none() {
            // Menu music restarts when the app is back.
            self.s.player.pause();
            self.menu_music.forget();
        }
        if let Some(g) = &mut self.gfx {
            g.suspend();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(g) = &mut self.gfx {
            if let Err(e) = g.resume() {
                self.error = Some(e);
                event_loop.exit();
            }
            return;
        }
        if let Err(e) = self.start(event_loop) {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if let Some(p) = &mut self.play {
                    let r = p.give_up();
                    self.end_play(event_loop, r, false);
                }
                self.exit_app(event_loop);
            }
            WindowEvent::Resized(size) => {
                let old_size = self.size();
                if let Some(gfx) = &mut self.gfx {
                    gfx.resize(size.width, size.height);
                }
                self.rescale_cursor(old_size);
            }
            WindowEvent::ModifiersChanged(m) => self.alt = m.state().alt_key(),
            // Android's back button: pause (and quit from the pause menu) in play, back elsewhere.
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::BrowserBack),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                if self.screen == Screen::Play {
                    self.play_action(event_loop, Action::Back);
                } else {
                    self.key(event_loop, KeyCode::Escape);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        repeat,
                        text,
                        ..
                    },
                ..
            }
                // Menus scroll on key repeat; play and the timing check ignore it.
                if !repeat || !matches!(self.screen, Screen::Play | Screen::Calibrate) =>
            {
                if !self.handle_name_edit_key(event_loop, code, text.as_deref(), repeat) {
                    self.key(event_loop, code);
                }
            }
            WindowEvent::Touch(t) => self.touch(event_loop, t),
            WindowEvent::CursorMoved {
                position: PhysicalPosition { x, y },
                ..
            } => {
                let p = self.to_render_px([x as f32, y as f32]);
                self.cursor = Some(p);
                if self.mouse_down {
                    self.pointer(event_loop, MOUSE_ID, p, None);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(p) = self.cursor.filter(|_| self.mouse_down) {
                    self.mouse_down = false;
                    self.pointer(event_loop, MOUSE_ID, p, Some(false));
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.mouse_down = state == ElementState::Pressed;
                if let Some(p) = self.cursor {
                    self.pointer(event_loop, MOUSE_ID, p, Some(self.mouse_down));
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.wheel_pos().is_some() => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                if dy.abs() >= 1.0 {
                    self.action(event_loop, Action::Scroll(-dy.round() as i32));
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(gfx) = &self.gfx else { return };
        match self.pacer.next_start().filter(|&t| t > Instant::now()) {
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => {
                event_loop.set_control_flow(ControlFlow::Wait);
                gfx.window.request_redraw();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_preview_start_syncs_to_active_preview_or_falls_back_to_begin() {
        let win = preview::Window::new(16.0, 20.0);
        // Active preview audio comfortably inside the preview window -> starts video there.
        assert_eq!(
            preview_start_secs(42, 16.0, 20.0, Some(42), Some(win), 18.5),
            18.5
        );
        // Audio near the end of the loop (< 1s left) -> starts cleanly at preview_begin.
        assert_eq!(
            preview_start_secs(42, 16.0, 20.0, Some(42), Some(win), 35.5),
            16.0
        );
        // Audio for another song or uninitialized -> uses sanitized preview_begin.
        assert_eq!(
            preview_start_secs(42, 16.0, 20.0, Some(99), Some(win), 18.5),
            16.0
        );
        assert_eq!(preview_start_secs(42, f64::NAN, 20.0, None, None, 0.0), 0.0);
    }

    #[test]
    fn monitor_video_tracks_live_audio_and_loops_with_preview_window() {
        let win = preview::Window::new(45.0, 30.0);
        // Tracks live audio position from the very beginning and across every loop wrap.
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, Some(7), Some(win), 45.0, 0.5, false),
            45.0
        );
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, Some(7), Some(win), 62.35, 99.0, false),
            62.35
        );
        // Right past window end (before/as PreviewPlayer::update wraps audio) returns win.begin.
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, Some(7), Some(win), 75.05, 30.1, false),
            45.0
        );
        // Once audio seeks back to win.begin, BGA stays locked to win.begin.
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, Some(7), Some(win), 45.02, 30.2, false),
            45.02
        );
        // Silent fallback (no active preview audio) loops cleanly over preview::Window.
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, None, None, 0.0, 35.0, false),
            50.0
        );
        assert_eq!(
            monitor_target_secs(7, 45.0, 30.0, None, None, 0.0, 10.0, true),
            45.0
        );
    }

    #[test]
    fn results_skip_completes_intro_once_without_click_through() {
        let mut skip = ResultsSkip::default();
        let fresh = Instant::now();

        // Wipe active or non-results screens never consume or skip.
        assert!(!skip.on_pointer_press(1, Screen::SongSelect, false, fresh));
        assert!(!skip.on_pointer_press(1, Screen::Results, true, fresh));

        // First press during Results entry intro completes animation AND marks pointer consumed.
        assert!(skip.on_pointer_press(1, Screen::Results, false, fresh));
        assert!(results::is_settled(skip.elapsed(fresh)));

        // Matching release/tap of the SAME click/touch is swallowed (no click-through to GO/RETRY).
        assert!(skip.on_pointer_tap(1, Screen::Results, false, fresh));

        // Next click after settling passes straight through to GO/RETRY.
        assert!(!skip.on_pointer_press(1, Screen::Results, false, fresh));
        assert!(!skip.on_pointer_tap(1, Screen::Results, false, fresh));

        // Reset restores normal entry timing for the next play's Results screen.
        skip.reset();
        assert!(!results::is_settled(skip.elapsed(fresh)));
    }

    #[test]
    fn initial_screen_prompts_name_before_title_only_when_unconfigured() {
        assert_eq!(initial_screen(None, false, false), Screen::NamePrompt);
        assert_eq!(initial_screen(None, false, true), Screen::Title);
        assert_eq!(
            initial_screen(Some(Screen::Title), false, false),
            Screen::Title
        );
        assert_eq!(initial_screen(None, true, false), Screen::Title);
        assert_eq!(post_setup_event(false), Event::NamePrompt);
        assert_eq!(post_setup_event(true), Event::SetupDone);
        assert_eq!(
            screen::next(Screen::Setup, post_setup_event(false)),
            Next::Go(Screen::NamePrompt)
        );
        assert_eq!(
            screen::next(Screen::Setup, post_setup_event(true)),
            Next::Go(Screen::Title)
        );
    }

    #[test]
    fn embedded_app_icon_decodes_as_non_empty_transparent_512x512_rgba() {
        let (rgba, w, h) = decode_app_icon_rgba().expect("embedded icon PNG must decode");
        assert_eq!((w, h), (512, 512));
        assert_eq!(rgba.len(), 512 * 512 * 4);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] > 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0))
        );
        // Circular mask keeps corners 100% transparent while the center portrait stays opaque.
        for (x, y) in [(0, 0), (511, 0), (0, 511), (511, 511)] {
            let alpha = rgba[((y * 512 + x) * 4 + 3) as usize];
            assert_eq!(alpha, 0, "corner ({x}, {y}) should be transparent");
        }
        let center_alpha = rgba[((256 * 512 + 256) * 4 + 3) as usize];
        assert_eq!(center_alpha, 255);
        assert!(winit::window::Icon::from_rgba(rgba, w, h).is_ok());
        assert!(load_window_icon().is_some());
    }

    #[test]
    fn scale_input_and_blit_shader_and_backdrop_radius() {
        assert_eq!(
            scale_input_pos([1368.0, 912.0], [2736, 1824], [2736, 1824]),
            [1368.0, 912.0]
        );
        assert_eq!(
            scale_input_pos([1368.0, 912.0], [2736, 1824], [1368, 912]),
            [684.0, 456.0]
        );
        assert_eq!(
            scale_input_pos([50.0, 50.0], [0, 1080], [50, 540]),
            [50.0, 50.0]
        );

        let size = [1920, 1080];
        let c = Canvas::fit(size[0] as f32, size[1] as f32);
        let select_rect = c.rect([0.0, 0.0], [chrome::SELECT_BACKDROP; 2], crate::canvas::MID);
        let r2_select = backdrop_circle_r_uv_sq(size, select_rect);
        assert!(r2_select > 0.14 && r2_select < 0.16, "r2={r2_select}");

        let mode_rect = c.rect([0.0, 0.0], [chrome::MODE_BACKDROP; 2], crate::canvas::MID);
        let r2_mode = backdrop_circle_r_uv_sq(size, mode_rect);
        assert!(r2_mode > 0.24 && r2_mode < 0.25, "r2={r2_mode}");

        let module = wgpu::naga::front::wgsl::parse_str(BLIT_WGSL).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
