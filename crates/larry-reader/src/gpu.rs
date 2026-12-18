//! The reader drawn into Larry's window: stepped, drawn by a Rune renderer of its own into a
//! texture on the window's device, and that texture blitted into the reader's effect slot, one
//! texel per device pixel (`blit.wgsl`). The blit is `features/office/src/compositor.rs`'s.

use std::collections::HashMap;
use std::sync::Arc;

use rune::compose::{DeviceKey, Frame};
use rune::render::{EffectSite, Instance, KIND_EFFECT, Renderer};
use rune::wgpu;

use crate::pace::{Bell, Pace};
use crate::reader::Reader;

/// The reader's effect slot. The Easter egg's are `0x4547 << 16`, an Office page's count from 1.
pub(crate) const MARK: u32 = 0x5244 << 16 | 1;

/// The format the reader's renderer draws in: its colours as it blends them.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The frames a scripted run's picture gets to open a book, lay it out, jump and draw its pages.
const SETTLE: usize = 12;

/// The bytes of the shader's `Slot`.
const SLOT: usize = 80;

/// Whether an effect slot is the reader's.
pub fn is_mark(mark: u32) -> bool {
    mark == MARK
}

/// One window's reader on the GPU.
#[derive(Default)]
pub struct ReaderGpu {
    gpu: Option<Gpu>,
    pace: Pace,
    bell: Option<Arc<Bell>>,
}

struct Gpu {
    key: DeviceKey,
    renderer: Renderer,
    blit: Blit,
    picture: Option<Picture>,
}

struct Picture {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    size: (u32, u32),
}

struct Blit {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    sampler: wgpu::Sampler,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl ReaderGpu {
    /// Whether the window's frame has the reader in it.
    pub fn draws_own(&self) -> bool {
        self.pace != Pace::Away
    }

    /// Whether the window must keep drawing frames for the reader.
    pub fn animating(&self) -> bool {
        match self.pace {
            Pace::Away => false,
            Pace::Still => self.bell.as_ref().is_some_and(|bell| bell.asked()),
            Pace::Moving => true,
        }
    }

    /// Steps the reader and draws it, when its slot is in the frame; whether it is.
    pub fn prepare<S>(&mut self, f: &mut Frame<'_, S>, cell: impl for<'a> Fn(&'a S) -> &'a crate::Cell) -> bool {
        let slot = f.rt.instances.iter().find(|i| i.params[1] == KIND_EFFECT && is_mark(mark(i))).map(|i| i.rect);
        let key = f.device_key();
        let (scale, zoom, now) = (f.rt.window_scale(), f.rt.zoom(), f.rt.clock);
        let Ok(mut cell) = cell(&f.rt.state).try_borrow_mut() else { return self.draws_own() };
        let (Some([_, _, w, h]), Some(reader)) = (slot, cell.as_mut()) else {
            self.pace = Pace::Away;
            if let Some(reader) = cell.as_mut() {
                reader.pace = Pace::Away;
            }
            return false;
        };
        let most = f.device.limits().max_texture_dimension_2d;
        let size = ((w.round() as u32).clamp(1, most), (h.round() as u32).clamp(1, most));
        if self.gpu.as_ref().is_none_or(|gpu| gpu.key != key) {
            match Gpu::new(f.device, key) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(why) => {
                    eprintln!("larry-reader: the reader cannot be drawn: {why}");
                    self.pace = Pace::Away;
                    return false;
                }
            }
            // What the reader drew with went with the old device.
            reader.rt.text.atlas.invalidate();
            reader.rt.images.invalidate();
        }
        let Some(gpu) = self.gpu.as_mut() else { return false };
        let points = (size.0 as f32 / scale, size.1 as f32 / scale);
        let fresh = gpu.picture.as_ref().is_none_or(|picture| picture.size != size);
        reader.zoom = zoom.max(0.01);
        if fresh || reader.due(points, scale, now) {
            reader.frame(points, scale, now);
            // A scripted run draws a frame here and there, and each is one to look at: it waits for
            // what a window would have drawn over the next few.
            let settling = if rune::is_headless() { SETTLE } else { 0 };
            for _ in 0..settling {
                reader.frame(points, scale, now);
            }
            gpu.draw(f.device, f.queue, f.encoder, reader, size);
        }
        self.pace = reader.pace;
        self.bell = Some(reader.bell.clone());
        true
    }

    /// Draws the reader's slot into the open render pass.
    pub fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, site: &EffectSite<'_>, queue: &wgpu::Queue, device: &wgpu::Device) {
        let Some(gpu) = self.gpu.as_mut() else { return };
        let Some(picture) = &gpu.picture else { return };
        let i = site.instance;
        let floats = |values: [f32; 4]| values.map(f32::to_ne_bytes);
        let words = [
            floats([i.rect[0].round() - site.origin[0], i.rect[1].round() - site.origin[1], picture.size.0 as f32, picture.size.1 as f32]),
            floats(i.clip),
            floats([site.origin[0], site.origin[1], site.size[0] as f32, site.size[1] as f32]),
            i.fade.map(u32::to_ne_bytes),
            floats([if site.srgb_blend { 1.0 } else { 0.0 }, 1.0, 1.0, 0.0]),
        ];
        queue.write_buffer(&picture.uniform, 0, words.as_flattened().as_flattened());
        pass.set_pipeline(gpu.blit.pipeline(device, site.format));
        pass.set_bind_group(0, &picture.bind, &[]);
        pass.draw(0..4, 0..1);
    }

    /// Lets go of everything made on the window's device.
    pub fn release(&mut self) {
        self.gpu = None;
    }
}

fn mark(i: &Instance) -> u32 {
    (i.border[0] as u32 & 0xFFFF) | (i.border[1] as u32 & 0xFFFF) << 16
}

impl Gpu {
    fn new(device: &wgpu::Device, key: DeviceKey) -> Result<Self, String> {
        Ok(Self { key, renderer: Renderer::try_new(device, FORMAT)?, blit: Blit::new(device), picture: None })
    }

    /// The reader's last frame into its texture, `size` device pixels.
    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, reader: &mut Reader, size: (u32, u32)) {
        if self.picture.as_ref().is_none_or(|picture| picture.size != size) {
            self.picture = Some(Picture::new(device, &self.blit, size));
        }
        let Some(picture) = &self.picture else { return };
        let (rt, renderer) = (&mut reader.rt, &mut self.renderer);
        renderer.set_fade_stops(rt.fade_stops());
        renderer.upload_images(device, queue, &mut rt.images);
        renderer.prepare_surfaces(device, queue, &rt.surfaces, size);
        renderer.prepare(device, queue, &mut rt.text.atlas, &rt.instances, size);
        renderer.draw(encoder, &picture.view, rt.clear_color());
    }
}

impl Picture {
    fn new(device: &wgpu::Device, blit: &Blit, size: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("larry reader"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            // Rune's renderer copies from its target to blur what is behind a popover.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("larry reader slot"),
            size: SLOT as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("larry reader slot"),
            layout: &blit.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&blit.sampler) },
            ],
        });
        Self { view, bind, uniform, size }
    }
}

impl Blit {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("larry reader blit"),
            source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", rune::render::CLIP_WGSL, include_str!("blit.wgsl")).into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("larry reader blit"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("larry reader blit"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // One texel per device pixel: nothing is ever between two.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("larry reader"), ..Default::default() });
        Self { layout, pipeline_layout, shader, sampler, pipelines: HashMap::new() }
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let (shader, layout) = (&self.shader, &self.pipeline_layout);
        self.pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("larry reader blit"),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}
