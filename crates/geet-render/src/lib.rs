pub mod asset_loader;
pub mod camera;
pub mod character;
pub mod dynamic;
pub mod mesh_gen;
pub mod pbr_assets;
pub mod shadow;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use geet_data::{map_to_world, GeoData};
use geet_sim::Simulation;
use geet_world::{Aabb, BuiltWorld, InstanceKind, InstanceRaw, QualityPreset, Vertex};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::camera::{aabb_in_frustum, extract_frustum_planes, CameraData};
use crate::character::CharacterRenderer;
use crate::dynamic::{DynamicArchetype, DynamicRenderer};
use crate::mesh_gen::build_instance_unit_mesh_with_assets;
use crate::pbr_assets::PbrAssetBundle;
use crate::shadow::ShadowSystem;

#[derive(Debug, Clone, Default)]
pub struct RenderStats {
    pub draw_calls: usize,
    pub culled_chunks: usize,
    pub visible_chunks: usize,
    pub visible_instances: usize,
}

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const INSTANCE_CELL_SIZE: f32 = 96.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    light_view_proj_0: [[f32; 4]; 4],
    light_view_proj_1: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    ambient_color: [f32; 4],
    fog_color: [f32; 4],
    params: [f32; 4],       // x = fog_density, y = time_sec, z = hour, w = shadow_enabled
    render_flags: [f32; 4], // x = apply_srgb_encode
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    params: [f32; 4], // x = apply_srgb_encode, y = bloom_strength, z = texel_x, w = texel_y
    grade: [f32; 4],  // x = exposure, y = bloom_threshold, z = bloom_knee, w = unused
}

struct GpuChunk {
    aabb: Aabb,
    center: Vec3,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
}

struct InstanceCell {
    aabb: Aabb,
    start: u32,
    count: u32,
}

struct GpuInstanceBatch {
    kind: InstanceKind,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    instance_buffer: wgpu::Buffer,
    cells: Vec<InstanceCell>,
}

pub struct Renderer {
    _window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    quality: QualityPreset,
    is_srgb_surface: bool,
    msaa_samples: u32,

    msaa_texture: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    hdr_texture: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    bloom_a_texture: wgpu::Texture,
    bloom_a_view: wgpu::TextureView,
    bloom_b_texture: wgpu::Texture,
    bloom_b_view: wgpu::TextureView,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,

    frame_uniform_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,

    post_uniform_buffer: wgpu::Buffer,
    post_sampler: wgpu::Sampler,
    post_bind_group_layout: wgpu::BindGroupLayout,
    bloom_h_bind_group: wgpu::BindGroup,
    bloom_v_bind_group: wgpu::BindGroup,
    composite_bind_group: wgpu::BindGroup,

    shadow: ShadowSystem,

    assets_dir: PathBuf,
    pbr_assets: PbrAssetBundle,

    sky_pipeline: wgpu::RenderPipeline,
    static_pipeline: wgpu::RenderPipeline,
    instanced_pipeline: wgpu::RenderPipeline,
    shadow_static_c0_pipeline: wgpu::RenderPipeline,
    shadow_instanced_c0_pipeline: wgpu::RenderPipeline,
    shadow_static_c1_pipeline: wgpu::RenderPipeline,
    shadow_instanced_c1_pipeline: wgpu::RenderPipeline,
    bloom_h_pipeline: wgpu::RenderPipeline,
    bloom_v_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,

    chunks: Vec<GpuChunk>,
    instance_batches: Vec<GpuInstanceBatch>,
    dynamic: DynamicRenderer,
    characters: Option<CharacterRenderer>,
    visible_chunk_order: Vec<(f32, usize)>,
    cam_dist_smooth: f32,
}

impl Renderer {
    pub fn new(window: Arc<Window>, quality: QualityPreset) -> anyhow::Result<Self> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            ..Default::default()
        });

        let surface = instance.create_surface(window.clone())?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow::anyhow!("Failed to find a suitable GPU adapter"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("GeetanagarDevice"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))?;

        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let is_srgb_surface = surface_format.is_srgb();

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &surface_config);

        // 4x MSAA on Medium/High presets for crisp anti-aliased edges
        let msaa_samples = match quality {
            QualityPreset::High | QualityPreset::Medium => 4,
            QualityPreset::Low => 1,
        };

        let (msaa_texture, msaa_view) = if msaa_samples > 1 {
            let (t, v) = create_msaa_color_texture(&device, HDR_FORMAT, width, height, msaa_samples);
            (Some(t), Some(v))
        } else {
            (None, None)
        };
        let (hdr_texture, hdr_view) = create_hdr_texture(&device, width, height, "HdrSceneTexture");
        let bw = (width / 4).max(1);
        let bh = (height / 4).max(1);
        let (bloom_a_texture, bloom_a_view) = create_hdr_texture(&device, bw, bh, "BloomATexture");
        let (bloom_b_texture, bloom_b_view) = create_hdr_texture(&device, bw, bh, "BloomBTexture");
        let (depth_texture, depth_view) = create_depth_texture(&device, width, height, msaa_samples);

        let frame_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FrameUniformBuffer"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let frame_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("FrameBindGroupLayout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("FrameBindGroup"),
            layout: &frame_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buffer.as_entire_binding(),
            }],
        });

        let shadow = ShadowSystem::new(&device, quality);

        // Load 10-layer CC0 PBR texture arrays (Albedo, Normal, ORM) + Poly Haven HDRI IBL
        let assets_dir = find_assets_dir();
        let pbr_assets = PbrAssetBundle::load(&device, &queue, &assets_dir);

        let world_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("WorldShader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/world.wgsl").into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SkyShader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sky.wgsl").into()),
        });

        let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("SkyPipelineLayout"),
            bind_group_layouts: &[&frame_bind_group_layout],
            push_constant_ranges: &[],
        });

        // Shadow pass uses @group(0) only so shadow_tex is never bound as read+write in DX12
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ShadowPipelineLayout"),
                bind_group_layouts: &[&frame_bind_group_layout],
                push_constant_ranges: &[],
            });

        let world_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("WorldPipelineLayout"),
                bind_group_layouts: &[
                    &frame_bind_group_layout,
                    &shadow.bind_group_layout,
                    &pbr_assets.bind_group_layout,
                ],
                push_constant_ranges: &[],
            });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("SkyPipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: msaa_samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let static_pipeline = create_world_pipeline(
            &device,
            &world_pipeline_layout,
            &world_shader,
            "StaticWorldPipeline",
            "vs_static",
            &[vertex_layout.clone()],
            HDR_FORMAT,
            msaa_samples,
        );

        let instanced_pipeline = create_world_pipeline(
            &device,
            &world_pipeline_layout,
            &world_shader,
            "InstancedWorldPipeline",
            "vs_instanced",
            &[vertex_layout.clone(), instance_layout.clone()],
            HDR_FORMAT,
            msaa_samples,
        );

        let shadow_static_c0_pipeline = create_shadow_pipeline(
            &device,
            &shadow_pipeline_layout,
            &world_shader,
            "ShadowStaticC0Pipeline",
            "vs_shadow_static_c0",
            &[vertex_layout.clone()],
        );
        let shadow_instanced_c0_pipeline = create_shadow_pipeline(
            &device,
            &shadow_pipeline_layout,
            &world_shader,
            "ShadowInstancedC0Pipeline",
            "vs_shadow_instanced_c0",
            &[vertex_layout.clone(), instance_layout.clone()],
        );
        let shadow_static_c1_pipeline = create_shadow_pipeline(
            &device,
            &shadow_pipeline_layout,
            &world_shader,
            "ShadowStaticC1Pipeline",
            "vs_shadow_static_c1",
            &[vertex_layout.clone()],
        );
        let shadow_instanced_c1_pipeline = create_shadow_pipeline(
            &device,
            &shadow_pipeline_layout,
            &world_shader,
            "ShadowInstancedC1Pipeline",
            "vs_shadow_instanced_c1",
            &[vertex_layout, instance_layout],
        );

        // Post-processing (HDR Bloom + ACES Filmic Composite)
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("PostShader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let post_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("PostUniformBuffer"),
            size: std::mem::size_of::<PostUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PostLinearSampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("PostBindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("PostPipelineLayout"),
            bind_group_layouts: &[&post_bind_group_layout],
            push_constant_ranges: &[],
        });

        let bloom_h_pipeline = create_post_pipeline(
            &device,
            &post_pipeline_layout,
            &post_shader,
            "BloomHPipeline",
            "fs_bloom_h",
            HDR_FORMAT,
        );
        let bloom_v_pipeline = create_post_pipeline(
            &device,
            &post_pipeline_layout,
            &post_shader,
            "BloomVPipeline",
            "fs_bloom_v",
            HDR_FORMAT,
        );
        let composite_pipeline = create_post_pipeline(
            &device,
            &post_pipeline_layout,
            &post_shader,
            "CompositePipeline",
            "fs_composite",
            surface_format,
        );

        let bloom_h_bind_group = create_post_bind_group(
            &device,
            &post_bind_group_layout,
            &post_uniform_buffer,
            &hdr_view,
            &hdr_view,
            &post_sampler,
            "BloomHBindGroup",
        );
        let bloom_v_bind_group = create_post_bind_group(
            &device,
            &post_bind_group_layout,
            &post_uniform_buffer,
            &bloom_a_view,
            &bloom_a_view,
            &post_sampler,
            "BloomVBindGroup",
        );
        let composite_bind_group = create_post_bind_group(
            &device,
            &post_bind_group_layout,
            &post_uniform_buffer,
            &hdr_view,
            &bloom_b_view,
            &post_sampler,
            "CompositeBindGroup",
        );

        let dynamic = DynamicRenderer::new(&device, &assets_dir);
        let characters = match CharacterRenderer::try_new(
            &device,
            &queue,
            &assets_dir,
            &frame_bind_group_layout,
            &shadow,
            &pbr_assets,
            msaa_samples,
        ) {
            Ok(cr) => Some(cr),
            Err(err) => {
                log::warn!("CharacterRenderer unavailable, falling back to placeholder humanoids: {err}");
                None
            }
        };

        Ok(Self {
            _window: window,
            surface,
            device,
            queue,
            surface_config,
            quality,
            is_srgb_surface,
            msaa_samples,
            msaa_texture,
            msaa_view,
            hdr_texture,
            hdr_view,
            bloom_a_texture,
            bloom_a_view,
            bloom_b_texture,
            bloom_b_view,
            depth_texture,
            depth_view,
            frame_uniform_buffer,
            frame_bind_group,
            post_uniform_buffer,
            post_sampler,
            post_bind_group_layout,
            bloom_h_bind_group,
            bloom_v_bind_group,
            composite_bind_group,
            shadow,
            assets_dir,
            pbr_assets,
            sky_pipeline,
            static_pipeline,
            instanced_pipeline,
            shadow_static_c0_pipeline,
            shadow_instanced_c0_pipeline,
            shadow_static_c1_pipeline,
            shadow_instanced_c1_pipeline,
            bloom_h_pipeline,
            bloom_v_pipeline,
            composite_pipeline,
            chunks: Vec::new(),
            instance_batches: Vec::new(),
            dynamic,
            characters,
            visible_chunk_order: Vec::new(),
            cam_dist_smooth: -1.0,
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn surface_format(&self) -> wgpu::TextureFormat {
        self.surface_config.format
    }

    pub fn surface_size(&self) -> (u32, u32) {
        (self.surface_config.width, self.surface_config.height)
    }

    pub fn set_quality(&mut self, quality: QualityPreset) {
        if self.quality == quality {
            return;
        }
        self.quality = quality;
        self.shadow.rebuild(&self.device, quality);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width == self.surface_config.width && height == self.surface_config.height {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        if self.msaa_samples > 1 {
            let (t, v) = create_msaa_color_texture(
                &self.device,
                HDR_FORMAT,
                width,
                height,
                self.msaa_samples,
            );
            self.msaa_texture = Some(t);
            self.msaa_view = Some(v);
        }
        let (hdr_texture, hdr_view) = create_hdr_texture(&self.device, width, height, "HdrSceneTexture");
        let bw = (width / 4).max(1);
        let bh = (height / 4).max(1);
        let (bloom_a_texture, bloom_a_view) = create_hdr_texture(&self.device, bw, bh, "BloomATexture");
        let (bloom_b_texture, bloom_b_view) = create_hdr_texture(&self.device, bw, bh, "BloomBTexture");
        self.bloom_h_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.post_uniform_buffer,
            &hdr_view,
            &hdr_view,
            &self.post_sampler,
            "BloomHBindGroup",
        );
        self.bloom_v_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.post_uniform_buffer,
            &bloom_a_view,
            &bloom_a_view,
            &self.post_sampler,
            "BloomVBindGroup",
        );
        self.composite_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.post_uniform_buffer,
            &hdr_view,
            &bloom_b_view,
            &self.post_sampler,
            "CompositeBindGroup",
        );
        self.hdr_texture = hdr_texture;
        self.hdr_view = hdr_view;
        self.bloom_a_texture = bloom_a_texture;
        self.bloom_a_view = bloom_a_view;
        self.bloom_b_texture = bloom_b_texture;
        self.bloom_b_view = bloom_b_view;

        let (depth_texture, depth_view) =
            create_depth_texture(&self.device, width, height, self.msaa_samples);
        self.depth_texture = depth_texture;
        self.depth_view = depth_view;
    }

    pub fn upload_world(&mut self, world: &BuiltWorld) {
        self.chunks.clear();
        self.chunks.reserve(world.chunks.len());

        for chunk in &world.chunks {
            if chunk.vertices.is_empty() || chunk.indices.is_empty() {
                continue;
            }
            let vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ChunkVertexBuffer"),
                contents: bytemuck::cast_slice(&chunk.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ChunkIndexBuffer"),
                contents: bytemuck::cast_slice(&chunk.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let center = (chunk.aabb.min + chunk.aabb.max) * 0.5;
            self.chunks.push(GpuChunk {
                aabb: chunk.aabb,
                center,
                vertex_buffer,
                index_buffer,
                index_count: chunk.indices.len() as u32,
            });
        }
        self.visible_chunk_order.clear();
        self.visible_chunk_order.reserve(self.chunks.len());

        self.instance_batches.clear();
        self.instance_batches.reserve(world.instance_batches.len());

        for batch in &world.instance_batches {
            if batch.instances.is_empty() {
                continue;
            }
            let unit = build_instance_unit_mesh_with_assets(batch.kind, &self.assets_dir);
            let vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("InstanceUnitVertexBuffer"),
                contents: bytemuck::cast_slice(&unit.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("InstanceUnitIndexBuffer"),
                contents: bytemuck::cast_slice(&unit.indices),
                usage: wgpu::BufferUsages::INDEX,
            });

            // Spatially bucket instances into 96m x 96m cells for frustum & distance culling
            let (pad_xz, pad_y_min, pad_y_max) = instance_bounds_pad(batch.kind);
            let mut buckets: BTreeMap<(i32, i32), Vec<InstanceRaw>> = BTreeMap::new();
            for &inst in &batch.instances {
                let px = inst.model[3][0];
                let pz = inst.model[3][2];
                let cx = (px / INSTANCE_CELL_SIZE).floor() as i32;
                let cz = (pz / INSTANCE_CELL_SIZE).floor() as i32;
                buckets.entry((cx, cz)).or_default().push(inst);
            }

            let mut sorted_instances = Vec::with_capacity(batch.instances.len());
            let mut cells = Vec::with_capacity(buckets.len());
            for (_key, list) in buckets {
                let start = sorted_instances.len() as u32;
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for inst in &list {
                    let p = Vec3::new(inst.model[3][0], inst.model[3][1], inst.model[3][2]);
                    min = min.min(p - Vec3::new(pad_xz, pad_y_min, pad_xz));
                    max = max.max(p + Vec3::new(pad_xz, pad_y_max, pad_xz));
                }
                let count = list.len() as u32;
                sorted_instances.extend_from_slice(&list);
                cells.push(InstanceCell {
                    aabb: Aabb { min, max },
                    start,
                    count,
                });
            }

            let instance_buffer =
                self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("StaticInstanceBuffer"),
                    contents: bytemuck::cast_slice(&sorted_instances),
                    usage: wgpu::BufferUsages::VERTEX,
                });

            self.instance_batches.push(GpuInstanceBatch {
                kind: batch.kind,
                vertex_buffer,
                index_buffer,
                index_count: unit.indices.len() as u32,
                instance_buffer,
                cells,
            });
        }
    }

    pub fn render_frame(
        &mut self,
        sim: &Simulation,
        geo: &GeoData,
        world: &BuiltWorld,
        time_sec: f32,
        dt: f32,
        draw_ui: impl FnOnce(
            &wgpu::Device,
            &wgpu::Queue,
            &mut wgpu::CommandEncoder,
            &wgpu::TextureView,
            wgpu::TextureFormat,
        ),
    ) -> anyhow::Result<RenderStats> {
        if self.surface_config.width == 0 || self.surface_config.height == 0 {
            return Ok(RenderStats::default());
        }
        let aspect = self.surface_config.width as f32 / self.surface_config.height.max(1) as f32;
        let camera = CameraData::from_player(
            &sim.player,
            world,
            geo,
            aspect,
            sim.settings.fov,
            dt,
            &mut self.cam_dist_smooth,
        );

        let (sun_dir, sun_color, ambient_color, fog_color) = compute_atmosphere(sim.state.time);
        let fog_density = match self.quality {
            QualityPreset::High => 0.00056,
            QualityPreset::Medium => 0.00080,
            QualityPreset::Low => 0.00125,
        };

        let shadow_sun_dir = if sun_dir.y > 0.08 {
            sun_dir
        } else {
            Vec3::new(sun_dir.x, 0.25, sun_dir.z).normalize()
        };
        let shadow_active = self.shadow.enabled && sun_dir.y > 0.02;
        let player_world = map_to_world(sim.player.x, sim.player.y, sim.player.z);
        let (light_view_proj_0, light_view_proj_1) = if shadow_active {
            (
                self.shadow.compute_light_view_proj(player_world, shadow_sun_dir, 48.0),
                self.shadow.compute_light_view_proj(player_world, shadow_sun_dir, 220.0),
            )
        } else {
            (Mat4::IDENTITY, Mat4::IDENTITY)
        };

        let uniforms = FrameUniforms {
            view_proj: camera.view_proj.to_cols_array_2d(),
            light_view_proj_0: light_view_proj_0.to_cols_array_2d(),
            light_view_proj_1: light_view_proj_1.to_cols_array_2d(),
            inv_view_proj: camera.inv_view_proj.to_cols_array_2d(),
            camera_pos: [camera.pos.x, camera.pos.y, camera.pos.z, 1.0],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            sun_color,
            ambient_color,
            fog_color,
            params: [
                fog_density,
                time_sec,
                sim.state.time,
                if shadow_active { 1.0 } else { 0.0 },
            ],
            render_flags: [if self.is_srgb_surface { 0.0 } else { 1.0 }, 0.0, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.frame_uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        // Time-of-day calibrated ACES exposure & bloom so daylight plaster never blows out or halos
        let day_t = ((sun_dir.y + 0.04) / 0.34).clamp(0.0, 1.0);
        let exposure = 1.06 + (0.78 - 1.06) * day_t;
        let bloom_strength = if self.quality == QualityPreset::Low {
            0.08
        } else {
            0.26 + (0.14 - 0.26) * day_t
        };
        let bw = (self.surface_config.width / 4).max(1) as f32;
        let bh = (self.surface_config.height / 4).max(1) as f32;
        let post_uniforms = PostUniforms {
            params: [
                if self.is_srgb_surface { 0.0 } else { 1.0 },
                bloom_strength,
                1.0 / bw,
                1.0 / bh,
            ],
            grade: [exposure, 1.85, 0.55, 0.0],
        };
        self.queue
            .write_buffer(&self.post_uniform_buffer, 0, bytemuck::bytes_of(&post_uniforms));

        let char_instances = if let Some(ref mut chars) = self.characters {
            chars.prepare(&self.queue, sim, &camera, self.quality, dt)
        } else {
            0
        };
        let dyn_instances = self.dynamic.prepare(&self.queue, sim, &camera, time_sec, self.characters.is_none());

        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.surface_config);
                return Ok(RenderStats::default());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(RenderStats::default()),
            Err(e) => return Err(e.into()),
        };

        let frame_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("GeetanagarFrameEncoder"),
            });

        let mut stats = RenderStats::default();

        // 1. 2-Cascade Directional Shadow Passes with exact 6-plane orthographic light-frustum culling
        if shadow_active {
            let light_planes_0 = extract_frustum_planes(&light_view_proj_0);
            let light_planes_1 = extract_frustum_planes(&light_view_proj_1);
            let cascades = [
                (
                    &self.shadow.cascade_views[0],
                    &self.shadow_static_c0_pipeline,
                    &self.shadow_instanced_c0_pipeline,
                    &light_planes_0,
                    false,
                    "ShadowPassC0",
                ),
                (
                    &self.shadow.cascade_views[1],
                    &self.shadow_static_c1_pipeline,
                    &self.shadow_instanced_c1_pipeline,
                    &light_planes_1,
                    true,
                    "ShadowPassC1",
                ),
            ];
            for (c_view, static_pipe, inst_pipe, light_planes, is_far_cascade, label) in cascades {
                let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: c_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });

                spass.set_bind_group(0, &self.frame_bind_group, &[]);
                spass.set_pipeline(static_pipe);
                for chunk in &self.chunks {
                    if !aabb_in_frustum(light_planes, &chunk.aabb) {
                        continue;
                    }
                    spass.set_vertex_buffer(0, chunk.vertex_buffer.slice(..));
                    spass.set_index_buffer(chunk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    spass.draw_indexed(0..chunk.index_count, 0, 0..1);
                    stats.draw_calls += 1;
                }

                spass.set_pipeline(inst_pipe);
                for batch in &self.instance_batches {
                    if matches!(
                        batch.kind,
                        InstanceKind::GrassBlade
                            | InstanceKind::FlowerWhite
                            | InstanceKind::FlowerYellow
                    ) {
                        continue;
                    }
                    // Thin poles are sub-texel in the 220m far cascade; skip to save shadow vertex cost
                    if is_far_cascade
                        && matches!(
                            batch.kind,
                            InstanceKind::StreetLight | InstanceKind::UtilityPole
                        )
                    {
                        continue;
                    }
                    let mut bound = false;
                    for cell in &batch.cells {
                        if !aabb_in_frustum(light_planes, &cell.aabb) {
                            continue;
                        }
                        if !bound {
                            spass.set_vertex_buffer(0, batch.vertex_buffer.slice(..));
                            spass.set_vertex_buffer(1, batch.instance_buffer.slice(..));
                            spass.set_index_buffer(
                                batch.index_buffer.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            bound = true;
                        }
                        spass.draw_indexed(
                            0..batch.index_count,
                            0,
                            cell.start..(cell.start + cell.count),
                        );
                        stats.draw_calls += 1;
                    }
                }

                for (idx, &(start, count)) in self.dynamic.ranges.iter().enumerate() {
                    if count == 0 {
                        continue;
                    }
                    if is_far_cascade
                        && matches!(
                            idx,
                            x if x == DynamicArchetype::Dog as usize
                                || x == DynamicArchetype::Goat as usize
                                || x == DynamicArchetype::Football as usize
                                || x == DynamicArchetype::Gamosa as usize
                        )
                    {
                        continue;
                    }
                    let mesh = &self.dynamic.meshes[idx];
                    spass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    spass.set_vertex_buffer(1, self.dynamic.instance_buffer.slice(..));
                    spass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    spass.draw_indexed(0..mesh.index_count, 0, start..(start + count));
                    stats.draw_calls += 1;
                }

                if let Some(ref chars) = self.characters {
                    stats.draw_calls += chars.draw_shadow(&mut spass, &self.frame_bind_group, is_far_cascade);
                }
            }
        }

        // 2. Main World + Sky Pass (4x MSAA resolving cleanly into linear HDR Rgba16Float hdr_view)
        // Static chunks are sorted front-to-back for Early-Z, and sky is drawn LAST so occluded sky pixels are skipped.
        {
            let (color_view, resolve_target) = match self.msaa_view.as_ref() {
                Some(msaa) => (msaa, Some(&self.hdr_view)),
                None => (&self.hdr_view, None),
            };
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("MainWorldPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: fog_color[0] as f64,
                            g: fog_color[1] as f64,
                            b: fog_color[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Static world chunks: 6-plane frustum culling + front-to-back Early-Z sort
            self.visible_chunk_order.clear();
            for (idx, chunk) in self.chunks.iter().enumerate() {
                if !aabb_in_frustum(&camera.frustum_planes, &chunk.aabb) {
                    stats.culled_chunks += 1;
                    continue;
                }
                let d2 = (chunk.center - camera.pos).length_squared();
                self.visible_chunk_order.push((d2, idx));
            }
            self.visible_chunk_order
                .sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

            rpass.set_pipeline(&self.static_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.set_bind_group(1, &self.shadow.bind_group, &[]);
            rpass.set_bind_group(2, &self.pbr_assets.bind_group, &[]);

            for &(_, idx) in &self.visible_chunk_order {
                let chunk = &self.chunks[idx];
                stats.visible_chunks += 1;
                rpass.set_vertex_buffer(0, chunk.vertex_buffer.slice(..));
                rpass.set_index_buffer(chunk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..chunk.index_count, 0, 0..1);
                stats.draw_calls += 1;
            }

            // Static instanced batches (frustum + distance culled by 96m spatial cells)
            rpass.set_pipeline(&self.instanced_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.set_bind_group(1, &self.shadow.bind_group, &[]);
            rpass.set_bind_group(2, &self.pbr_assets.bind_group, &[]);

            for batch in &self.instance_batches {
                let max_dist = instance_max_draw_dist(batch.kind, self.quality);
                let max_dist_sq = max_dist * max_dist;
                let mut bound = false;
                for cell in &batch.cells {
                    if max_dist.is_finite()
                        && aabb_dist_sq(&cell.aabb, camera.pos) > max_dist_sq
                    {
                        continue;
                    }
                    if !aabb_in_frustum(&camera.frustum_planes, &cell.aabb) {
                        continue;
                    }
                    if !bound {
                        rpass.set_vertex_buffer(0, batch.vertex_buffer.slice(..));
                        rpass.set_vertex_buffer(1, batch.instance_buffer.slice(..));
                        rpass.set_index_buffer(
                            batch.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        bound = true;
                    }
                    rpass.draw_indexed(
                        0..batch.index_count,
                        0,
                        cell.start..(cell.start + cell.count),
                    );
                    stats.draw_calls += 1;
                    stats.visible_instances += cell.count as usize;
                }
            }

            // Dynamic entities (player, NPCs, vehicles, animals, football, collectibles)
            for (idx, &(start, count)) in self.dynamic.ranges.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let mesh = &self.dynamic.meshes[idx];
                rpass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                rpass.set_vertex_buffer(1, self.dynamic.instance_buffer.slice(..));
                rpass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..mesh.index_count, 0, start..(start + count));
                stats.draw_calls += 1;
            }
            if let Some(ref chars) = self.characters {
                stats.draw_calls += chars.draw_main(
                    &mut rpass,
                    &self.frame_bind_group,
                    &self.shadow.bind_group,
                    &self.pbr_assets.bind_group,
                );
            }
            stats.visible_instances += dyn_instances + char_instances;

            // Sky dome fullscreen triangle drawn LAST at depth=1.0 (LessEqual) so Early-Z skips occluded pixels
            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.draw(0..3, 0..1);
            stats.draw_calls += 1;
        }

        // 3. HDR Bloom Extract + Horizontal Blur (1/4 res)
        {
            let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BloomHPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.bloom_a_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            bpass.set_pipeline(&self.bloom_h_pipeline);
            bpass.set_bind_group(0, &self.bloom_h_bind_group, &[]);
            bpass.draw(0..3, 0..1);
            stats.draw_calls += 1;
        }

        // 4. HDR Bloom Vertical Blur (1/4 res)
        {
            let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BloomVPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.bloom_b_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            bpass.set_pipeline(&self.bloom_v_pipeline);
            bpass.set_bind_group(0, &self.bloom_v_bind_group, &[]);
            bpass.draw(0..3, 0..1);
            stats.draw_calls += 1;
        }

        // 5. Final Composite Pass (HDR + Bloom -> ACES Filmic -> swapchain frame_view)
        {
            let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("CompositePass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            cpass.set_pipeline(&self.composite_pipeline);
            cpass.set_bind_group(0, &self.composite_bind_group, &[]);
            cpass.draw(0..3, 0..1);
            stats.draw_calls += 1;
        }

        // 6. UI Overlay Pass (egui renders directly to resolved 1x swapchain view)
        draw_ui(
            &self.device,
            &self.queue,
            &mut encoder,
            &frame_view,
            self.surface_config.format,
        );

        self.queue.submit(std::iter::once(encoder.finish()));
        frame.present();

        Ok(stats)
    }
}

#[inline]
fn instance_bounds_pad(kind: InstanceKind) -> (f32, f32, f32) {
    match kind {
        InstanceKind::TreeOak | InstanceKind::TreeBirch | InstanceKind::Palm => (3.5, 0.5, 8.5),
        InstanceKind::StreetLight | InstanceKind::UtilityPole => (1.8, 0.4, 8.5),
        InstanceKind::GrassBlade | InstanceKind::FlowerWhite | InstanceKind::FlowerYellow => {
            (0.6, 0.2, 0.7)
        }
    }
}

#[inline]
fn instance_max_draw_dist(kind: InstanceKind, quality: QualityPreset) -> f32 {
    match (kind, quality) {
        (InstanceKind::GrassBlade, QualityPreset::High) => 95.0,
        (InstanceKind::GrassBlade, QualityPreset::Medium) => 72.0,
        (InstanceKind::GrassBlade, QualityPreset::Low) => 52.0,
        (InstanceKind::FlowerWhite | InstanceKind::FlowerYellow, QualityPreset::High) => 110.0,
        (InstanceKind::FlowerWhite | InstanceKind::FlowerYellow, QualityPreset::Medium) => 82.0,
        (InstanceKind::FlowerWhite | InstanceKind::FlowerYellow, QualityPreset::Low) => 58.0,
        (InstanceKind::StreetLight | InstanceKind::UtilityPole, QualityPreset::Low) => 220.0,
        _ => f32::INFINITY,
    }
}

#[inline]
fn aabb_dist_sq(aabb: &Aabb, p: Vec3) -> f32 {
    let clamped = p.clamp(aabb.min, aabb.max);
    (p - clamped).length_squared()
}

fn find_assets_dir() -> PathBuf {
    let mut candidates = vec![
        PathBuf::from("assets"),
        PathBuf::from("../assets"),
        PathBuf::from("../../assets"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join("assets"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("assets"))
}

fn downsample_rgba_2x(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let i00 = ((sy0 * w + sx0) * 4) as usize;
            let i10 = ((sy0 * w + sx1) * 4) as usize;
            let i01 = ((sy1 * w + sx0) * 4) as usize;
            let i11 = ((sy1 * w + sx1) * 4) as usize;
            let di = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                let sum = src[i00 + c] as u32
                    + src[i10 + c] as u32
                    + src[i01 + c] as u32
                    + src[i11 + c] as u32;
                dst[di + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (nw, nh, dst)
}

#[allow(dead_code)]
fn load_surface_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: &Path,
    label: &str,
    fallback_rgba: [u8; 4],
) -> (wgpu::Texture, wgpu::TextureView) {
    let (width, height, rgba) = match image::open(path) {
        Ok(img) => {
            let rgba_img = img.to_rgba8();
            let (w, h) = rgba_img.dimensions();
            (w, h, rgba_img.into_raw())
        }
        Err(_) => (1, 1, fallback_rgba.to_vec()),
    };

    let w0 = width.max(1);
    let h0 = height.max(1);
    let mip_level_count = (w0.max(h0) as f32).log2().floor() as u32 + 1;

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w0,
            height: h0,
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut cur_w = w0;
    let mut cur_h = h0;
    let mut cur_data = rgba;
    for mip in 0..mip_level_count {
        let size = wgpu::Extent3d {
            width: cur_w,
            height: cur_h,
            depth_or_array_layers: 1,
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cur_w),
                rows_per_image: Some(cur_h),
            },
            size,
        );
        if mip + 1 < mip_level_count {
            let (nw, nh, next) = downsample_rgba_2x(&cur_data, cur_w, cur_h);
            cur_w = nw;
            cur_h = nh;
            cur_data = next;
        }
    }

    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_msaa_color_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    sample_count: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("MainMsaaColorTexture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_depth_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    sample_count: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("MainDepthTexture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_world_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    vs_entry: &str,
    buffers: &[wgpu::VertexBufferLayout<'_>],
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_world"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview: None,
        cache: None,
    })
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    vs_entry: &str,
    buffers: &[wgpu::VertexBufferLayout<'_>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers,
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 1,
                slope_scale: 1.25,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

/// Computes sun direction, sun radiance, ambient color, and atmospheric fog color
/// from local hour `[0.0, 24.0)` tuned for crisp Assamese morning/daylight/golden-hour warmth.
fn compute_atmosphere(hour: f32) -> (Vec3, [f32; 4], [f32; 4], [f32; 4]) {
    let h = hour.rem_euclid(24.0);
    let sun_angle = ((h - 6.0) / 12.0) * std::f32::consts::PI;
    let sun_y = sun_angle.sin();
    let sun_x = sun_angle.cos() * 0.85;
    let sun_z = -0.35;
    let sun_dir = Vec3::new(sun_x, sun_y, sun_z).normalize();

    let day_t = ((sun_y + 0.04) / 0.34).clamp(0.0, 1.0);
    let golden_t = (1.0 - (sun_y - 0.14).abs() / 0.26).clamp(0.0, 1.0);

    let sun_col = lerp3(
        [0.14, 0.18, 0.32],
        lerp3([1.0, 0.96, 0.88], [1.0, 0.72, 0.40], golden_t * 0.65),
        day_t,
    );
    let sun_intensity = 0.06 + 2.55 * day_t;

    let ambient = lerp3(
        [0.05, 0.08, 0.16],
        lerp3([0.32, 0.46, 0.66], [0.44, 0.38, 0.34], golden_t * 0.45),
        day_t,
    );

    // Clear sky-blue daytime horizon & warm apricot golden hour
    let fog = lerp3(
        [0.025, 0.040, 0.085],
        lerp3([0.50, 0.72, 0.94], [0.94, 0.72, 0.50], golden_t * 0.50),
        day_t,
    );

    (
        sun_dir,
        [sun_col[0], sun_col[1], sun_col[2], sun_intensity],
        [ambient[0], ambient[1], ambient[2], 1.0],
        [fog[0], fog[1], fog[2], 1.0],
    )
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn create_hdr_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_post_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    fs_entry: &str,
    target_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn create_post_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    view_a: &wgpu::TextureView,
    view_b: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view_a),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(view_b),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_shaders_parse_and_validate() {
        for (name, src) in [
            ("world.wgsl", include_str!("shaders/world.wgsl")),
            ("sky.wgsl", include_str!("shaders/sky.wgsl")),
            ("post.wgsl", include_str!("shaders/post.wgsl")),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name} failed WGSL parse: {}", e.emit_to_string(src)));
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            );
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name} failed Naga validation: {e:?}"));
        }
    }

    #[test]
    fn downsample_rgba_2x_averages_quad() {
        let src = [
            0, 100, 200, 255,  100, 100, 200, 255,
            200, 100, 200, 255,  100, 100, 200, 255,
        ];
        let (nw, nh, dst) = downsample_rgba_2x(&src, 2, 2);
        assert_eq!((nw, nh), (1, 1));
        assert_eq!(dst, vec![100, 100, 200, 255]);
    }
}
