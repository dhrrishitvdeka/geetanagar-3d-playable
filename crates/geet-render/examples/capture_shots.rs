use std::collections::HashMap;
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use geet_data::{map_to_world, GeoData};
use geet_render::camera::{aabb_in_frustum, extract_frustum_planes, CameraData};
use geet_render::character::CharacterRenderer;
use geet_render::dynamic::DynamicRenderer;
use geet_render::pbr_assets::PbrAssetBundle;
use geet_sim::{PlayerInput, Simulation};
use geet_render::mesh_gen::build_instance_unit_mesh_with_assets;
use geet_render::shadow::ShadowSystem;
use geet_world::{BuiltWorld, InstanceRaw, QualityPreset, Vertex};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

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
    params: [f32; 4],
    render_flags: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    params: [f32; 4],
    grade: [f32; 4],
}

#[allow(dead_code)]
fn load_tex(device: &wgpu::Device, queue: &wgpu::Queue, path: &Path, fallback: [u8; 4]) -> wgpu::TextureView {
    let (w, h, rgba) = match image::open(path) {
        Ok(img) => {
            let im = img.to_rgba8();
            (im.width(), im.height(), im.into_raw())
        }
        Err(_) => (1, 1, fallback.to_vec()),
    };
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("SurfaceTex"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &rgba,
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn main() -> anyhow::Result<()> {
    let data_dir = Path::new("data");
    let assets_dir = Path::new("assets");
    let out_dir_str = std::env::var("GEET_SHOT_DIR").unwrap_or_else(|_| "target/capture_shots".to_string());
    let out_dir = Path::new(&out_dir_str);
    std::fs::create_dir_all(out_dir)?;

    let geo = GeoData::load_from_dir(data_dir)?;
    let world = BuiltWorld::build(&geo, QualityPreset::Medium);
    let mut sim = Simulation::new(&geo, &world, QualityPreset::Medium);
    let idle_input = PlayerInput::default();
    for _ in 0..40 {
        sim.step(0.1, &idle_input, &geo, &world);
    }

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: true,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
    })
    .ok_or_else(|| anyhow::anyhow!("No headless Vulkan adapter found"))?;

    println!("Using adapter: {:?}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("HeadlessShotDevice"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))?;

    let hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Hdr"),
        size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let hdr_view = hdr_tex.create_view(&Default::default());

    let bw = (WIDTH / 4).max(1);
    let bh = (HEIGHT / 4).max(1);
    let bloom_a = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("BloomA"),
        size: wgpu::Extent3d { width: bw, height: bh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let bloom_a_view = bloom_a.create_view(&Default::default());
    let bloom_b = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("BloomB"),
        size: wgpu::Extent3d { width: bw, height: bh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let bloom_b_view = bloom_b.create_view(&Default::default());

    let out_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Out"),
        size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&Default::default());

    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Depth"),
        size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth_tex.create_view(&Default::default());

    let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("FrameBuf"),
        size: std::mem::size_of::<FrameUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("FrameBGL"),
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
    let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("FrameBG"),
        layout: &frame_bgl,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() }],
    });

    let shadow = ShadowSystem::new(&device, QualityPreset::Medium);

    let pbr_assets = PbrAssetBundle::load(&device, &queue, assets_dir);

    let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("PostBuf"),
        size: std::mem::size_of::<PostUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("PostBGL"),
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
    let make_post_bg = |a: &wgpu::TextureView, b: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &post_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: post_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&post_sampler) },
            ],
        })
    };
    let bloom_h_bg = make_post_bg(&hdr_view, &hdr_view);
    let bloom_v_bg = make_post_bg(&bloom_a_view, &bloom_a_view);
    let comp_bg = make_post_bg(&hdr_view, &bloom_b_view);

    let world_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("world"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../src/shaders/world.wgsl").into()),
    });
    let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sky"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../src/shaders/sky.wgsl").into()),
    });
    let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("post"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../src/shaders/post.wgsl").into()),
    });

    let world_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&frame_bgl, &shadow.bind_group_layout, &pbr_assets.bind_group_layout],
        push_constant_ranges: &[],
    });
    let sky_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&frame_bgl],
        push_constant_ranges: &[],
    });
    let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&post_bgl],
        push_constant_ranges: &[],
    });

    let vert_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 3 },
        ],
    };
    let inst_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 4 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 5 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 6 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 7 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 64, shader_location: 8 },
        ],
    };

    let sky_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sky"),
        layout: Some(&sky_pl),
        vertex: wgpu::VertexState { module: &sky_shader, entry_point: Some("vs_sky"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &sky_shader,
            entry_point: Some("fs_sky"),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let static_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("static"),
        layout: Some(&world_pl),
        vertex: wgpu::VertexState { module: &world_shader, entry_point: Some("vs_static"), buffers: &[vert_layout.clone()], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &world_shader,
            entry_point: Some("fs_world"),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let inst_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("inst"),
        layout: Some(&world_pl),
        vertex: wgpu::VertexState { module: &world_shader, entry_point: Some("vs_instanced"), buffers: &[vert_layout.clone(), inst_layout.clone()], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &world_shader,
            entry_point: Some("fs_world"),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let make_shadow_pipe = |entry: &str| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&sky_pl),
            vertex: wgpu::VertexState { module: &world_shader, entry_point: Some(entry), buffers: &[vert_layout.clone()], compilation_options: Default::default() },
            fragment: None,
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 1, slope_scale: 1.25, clamp: 0.0 },
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    };
    let sh_c0 = make_shadow_pipe("vs_shadow_static_c0");
    let sh_c1 = make_shadow_pipe("vs_shadow_static_c1");

    let make_post_pipe = |entry: &str, fmt: wgpu::TextureFormat| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState { module: &post_shader, entry_point: Some("vs_fullscreen"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState { format: fmt, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    };
    let bloom_h_pipe = make_post_pipe("fs_bloom_h", HDR_FORMAT);
    let bloom_v_pipe = make_post_pipe("fs_bloom_v", HDR_FORMAT);
    let comp_pipe = make_post_pipe("fs_composite", wgpu::TextureFormat::Rgba8Unorm);

    // Upload chunks
    let gpu_chunks: Vec<_> = world
        .chunks
        .iter()
        .filter(|c| !c.indices.is_empty())
        .map(|c| {
            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&c.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&c.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            (c.aabb, vb, ib, c.indices.len() as u32)
        })
        .collect();

    // Upload static instances
    let mut grouped: HashMap<geet_world::InstanceKind, Vec<InstanceRaw>> = HashMap::new();
    for b in &world.instance_batches {
        if !b.instances.is_empty() {
            grouped.entry(b.kind).or_default().extend_from_slice(&b.instances);
        }
    }
    let gpu_insts: Vec<_> = grouped
        .into_iter()
        .map(|(kind, raw)| {
            let unit = build_instance_unit_mesh_with_assets(kind, assets_dir);
            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&unit.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&unit.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let instb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&raw),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (vb, ib, unit.indices.len() as u32, instb, raw.len() as u32)
        })
        .collect();
    let mut dynamic = DynamicRenderer::new(&device, assets_dir);
    let mut characters = CharacterRenderer::try_new(
        &device,
        &queue,
        assets_dir,
        &frame_bgl,
        &shadow,
        &pbr_assets,
        1,
    )
    .ok();

    let px = sim.player.x;
    let py = sim.player.y;
    // 7 camera shots (5 midday + 1 golden-hour/dusk + 1 close-up character portrait): (filename, cam_map_x, cam_map_y, cam_alt, look_map_x, look_map_y, look_alt, hour)
    let shots = [
        ("shot_1_geetanagar_field_mandir.png", -142.0f32, -92.0f32, 13.5f32, 15.0f32, 82.0f32, 11.0f32, 9.5f32),
        ("shot_2_flyover_narikalbari.png", -1235.0, -310.0, 22.0, -1215.0, 120.0, 8.0, 9.5),
        ("shot_3_zoo_road_central_mall.png", -1220.0, -740.0, 26.0, -1065.0, -925.0, 9.0, 9.5),
        ("shot_4_aerial_geetanagar.png", -420.0, -340.0, 125.0, -120.0, 40.0, 8.0, 9.5),
        ("shot_5_bazaar_intersection_street.png", -155.0, -95.0, 3.8, -25.0, 45.0, 5.5, 9.5),
        ("shot_6_golden_hour_geetanagar.png", -155.0, -95.0, 3.8, -25.0, 45.0, 5.5, 17.85),
        ("shot_7_character_closeup.png", px + 1.8, py + 3.2, 1.55, px, py, 1.15, 10.0),
    ];

    let padded_bpr = ((WIDTH * 4 + 255) / 256) * 256;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Readback"),
        size: (padded_bpr * HEIGHT) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    for (fname, cx, cy, calt, tx, ty, talt, shot_hour) in shots {
        let is_dusk = shot_hour > 16.5;
        let sun_dir = if is_dusk {
            Vec3::new(-0.82, 0.16, 0.55).normalize()
        } else {
            Vec3::new(0.55, 0.70, 0.46).normalize()
        };
        let sun_color = if is_dusk { [1.0, 0.54, 0.24, 0.78] } else { [1.0, 0.94, 0.84, 1.0] };
        let ambient_color = if is_dusk { [0.22, 0.24, 0.40, 1.0] } else { [0.46, 0.56, 0.72, 1.0] };
        let fog_color = if is_dusk { [0.62, 0.40, 0.32, 1.0] } else { [0.68, 0.78, 0.88, 1.0] };
        let cg = geo.h_at(cx, cy);
        let tg = geo.h_at(tx, ty);
        let eye = map_to_world(cx, cy, cg + calt);
        let target = map_to_world(tx, ty, tg + talt);
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        let proj = Mat4::perspective_rh(58.0f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 0.5, 2200.0);
        let vp = proj * view;
        let frustum = extract_frustum_planes(&vp);
        let fwd = (target - eye).normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();
        let cam_data = CameraData {
            pos: eye,
            target,
            forward: fwd,
            right,
            up,
            view,
            proj,
            view_proj: vp,
            inv_view_proj: vp.inverse(),
            frustum_planes: frustum,
            fov_y_rad: 58.0f32.to_radians(),
        };
        let char_count = if let Some(ref mut chars) = characters {
            chars.prepare(&queue, &sim, &cam_data, QualityPreset::High, 0.016)
        } else {
            0
        };
        let dyn_count = dynamic.prepare(&queue, &sim, &cam_data, 4.0, characters.is_none());
        println!("  {} -> {} dynamic entities, {} skinned characters visible", fname, dyn_count, char_count);

        let lvp0 = shadow.compute_light_view_proj(target, sun_dir, 65.0);
        let lvp1 = shadow.compute_light_view_proj(target, sun_dir, 260.0);
        let lf0 = extract_frustum_planes(&lvp0);
        let lf1 = extract_frustum_planes(&lvp1);

        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array_2d(),
            light_view_proj_0: lvp0.to_cols_array_2d(),
            light_view_proj_1: lvp1.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            sun_color,
            ambient_color,
            fog_color,
            params: [0.00048, 1.0, shot_hour, 1.0],
            render_flags: [1.0, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&frame_buf, 0, bytemuck::bytes_of(&uniforms));

        let post_u = PostUniforms {
            params: [1.0, 0.16, 1.0 / bw as f32, 1.0 / bh as f32],
            grade: [0.84, 1.85, 0.55, 0.0],
        };
        queue.write_buffer(&post_buf, 0, bytemuck::bytes_of(&post_u));

        let mut enc = device.create_command_encoder(&Default::default());

        // Shadow cascade 0
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ShadowC0"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &shadow.cascade_views[0],
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            rp.set_pipeline(&sh_c0);
            rp.set_bind_group(0, &frame_bg, &[]);
            for (aabb, vb, ib, ic) in &gpu_chunks {
                if aabb_in_frustum(&lf0, aabb) {
                    rp.set_vertex_buffer(0, vb.slice(..));
                    rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..*ic, 0, 0..1);
                }
            }
            if let Some(ref chars) = characters {
                chars.draw_shadow(&mut rp, &frame_bg, false);
            }
        }
        // Shadow cascade 1
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ShadowC1"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &shadow.cascade_views[1],
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            rp.set_pipeline(&sh_c1);
            rp.set_bind_group(0, &frame_bg, &[]);
            for (aabb, vb, ib, ic) in &gpu_chunks {
                if aabb_in_frustum(&lf1, aabb) {
                    rp.set_vertex_buffer(0, vb.slice(..));
                    rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..*ic, 0, 0..1);
                }
            }
        }

        // Main HDR pass
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &hdr_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.5, g: 0.7, b: 0.9, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            rp.set_pipeline(&static_pipe);
            rp.set_bind_group(0, &frame_bg, &[]);
            rp.set_bind_group(1, &shadow.bind_group, &[]);
            rp.set_bind_group(2, &pbr_assets.bind_group, &[]);
            for (aabb, vb, ib, ic) in &gpu_chunks {
                if aabb_in_frustum(&frustum, aabb) {
                    rp.set_vertex_buffer(0, vb.slice(..));
                    rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..*ic, 0, 0..1);
                }
            }
            rp.set_pipeline(&inst_pipe);
            for (vb, ib, ic, instb, count) in &gpu_insts {
                rp.set_vertex_buffer(0, vb.slice(..));
                rp.set_vertex_buffer(1, instb.slice(..));
                rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(0..*ic, 0, 0..*count);
            }
            for (idx, (start, count)) in dynamic.ranges.iter().enumerate() {
                if *count > 0 {
                    let mesh = &dynamic.meshes[idx];
                    rp.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    rp.set_vertex_buffer(1, dynamic.instance_buffer.slice(..));
                    rp.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..mesh.index_count, 0, *start..(*start + *count));
                }
            }
            if let Some(ref chars) = characters {
                chars.draw_main(&mut rp, &frame_bg, &shadow.bind_group, &pbr_assets.bind_group);
            }
            rp.set_pipeline(&sky_pipe);
            rp.set_bind_group(0, &frame_bg, &[]);
            rp.draw(0..3, 0..1);
        }

        // Bloom H, Bloom V, Composite
        for (pipe, bg, view_t) in [
            (&bloom_h_pipe, &bloom_h_bg, &bloom_a_view),
            (&bloom_v_pipe, &bloom_v_bg, &bloom_b_view),
            (&comp_pipe, &comp_bg, &out_view),
        ] {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: view_t,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            rp.set_pipeline(pipe);
            rp.set_bind_group(0, bg, &[]);
            rp.draw(0..3, 0..1);
        }

        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(HEIGHT),
                },
            },
            wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        );
        queue.submit(Some(enc.finish()));

        let slice = readback.slice(..);
        let (tx_s, rx_s) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx_s.send(r); });
        device.poll(wgpu::Maintain::Wait);
        rx_s.recv()??;
        let data = slice.get_mapped_range();
        let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
        for row in 0..HEIGHT as usize {
            let start = row * padded_bpr as usize;
            pixels.extend_from_slice(&data[start..start + (WIDTH * 4) as usize]);
        }
        drop(data);
        readback.unmap();

        let img = image::RgbaImage::from_raw(WIDTH, HEIGHT, pixels).unwrap();
        let save_path = out_dir.join(fname);
        img.save(&save_path)?;
        println!("Rendered: {}", save_path.display());
    }
    Ok(())
}
