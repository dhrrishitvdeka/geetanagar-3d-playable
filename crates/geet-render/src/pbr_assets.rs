use std::path::Path;

pub const PBR_TILE_SIZE: u32 = 512;
pub const PBR_LAYERS: usize = 10;

/// Layer indices matching `world.wgsl` PBR material array.
pub const PBR_LAYER_FILES: [&str; PBR_LAYERS] = [
    "layer_00_plaster",
    "layer_01_brick",
    "layer_02_asphalt",
    "layer_03_paver",
    "layer_04_tin",
    "layer_05_concrete",
    "layer_06_laterite",
    "layer_07_grass",
    "layer_08_shutter",
    "layer_09_wood",
];

pub struct PbrAssetBundle {
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    _albedo_array: wgpu::Texture,
    _normal_array: wgpu::Texture,
    _orm_array: wgpu::Texture,
    _env_spec_tex: wgpu::Texture,
    _env_irr_tex: wgpu::Texture,
}

fn downsample_rgba_2x(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let idx = [
                ((sy0 * w + sx0) * 4) as usize,
                ((sy0 * w + sx1) * 4) as usize,
                ((sy1 * w + sx0) * 4) as usize,
                ((sy1 * w + sx1) * 4) as usize,
            ];
            let out_i = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                let sum: u32 = idx.iter().map(|&i| src[i + c] as u32).sum();
                dst[out_i + c] = (sum / 4) as u8;
            }
        }
    }
    (dst, nw, nh)
}

fn load_rgba_resized(path: &Path, w: u32, h: u32, fallback: [u8; 4]) -> Vec<u8> {
    match image::open(path) {
        Ok(img) => {
            let resized = if img.width() == w && img.height() == h {
                img.to_rgba8()
            } else {
                img.resize_exact(w, h, image::imageops::FilterType::Triangle)
                    .to_rgba8()
            };
            resized.into_raw()
        }
        Err(_) => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..(w * h) {
                out.extend_from_slice(&fallback);
            }
            out
        }
    }
}

fn create_pbr_array(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    pbr_dir: &Path,
    suffix: &str,
    format: wgpu::TextureFormat,
    fallback: [u8; 4],
) -> (wgpu::Texture, wgpu::TextureView) {
    let mip_levels = PBR_TILE_SIZE.ilog2() + 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: PBR_TILE_SIZE,
            height: PBR_TILE_SIZE,
            depth_or_array_layers: PBR_LAYERS as u32,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    for (layer_idx, prefix) in PBR_LAYER_FILES.iter().enumerate() {
        let path = pbr_dir.join(format!("{prefix}_{suffix}.jpg"));
        let mut cur = load_rgba_resized(&path, PBR_TILE_SIZE, PBR_TILE_SIZE, fallback);
        let mut cw = PBR_TILE_SIZE;
        let mut ch = PBR_TILE_SIZE;
        for mip in 0..mip_levels {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer_idx as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &cur,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(cw * 4),
                    rows_per_image: Some(ch),
                },
                wgpu::Extent3d {
                    width: cw,
                    height: ch,
                    depth_or_array_layers: 1,
                },
            );
            if mip + 1 < mip_levels {
                let (next, nw, nh) = downsample_rgba_2x(&cur, cw, ch);
                cur = next;
                cw = nw;
                ch = nh;
            }
        }
    }

    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

fn create_env_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    path: &Path,
    w: u32,
    h: u32,
    with_mips: bool,
    fallback: [u8; 4],
) -> (wgpu::Texture, wgpu::TextureView) {
    let mip_levels = if with_mips { w.min(h).ilog2() + 1 } else { 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut cur = load_rgba_resized(path, w, h, fallback);
    let mut cw = w;
    let mut ch = h;
    for mip in 0..mip_levels {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(cw * 4),
                rows_per_image: Some(ch),
            },
            wgpu::Extent3d {
                width: cw,
                height: ch,
                depth_or_array_layers: 1,
            },
        );
        if mip + 1 < mip_levels {
            let (next, nw, nh) = downsample_rgba_2x(&cur, cw, ch);
            cur = next;
            cw = nw;
            ch = nh;
        }
    }

    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

impl PbrAssetBundle {
    pub fn load(device: &wgpu::Device, queue: &wgpu::Queue, assets_dir: &Path) -> Self {
        let pbr_dir = assets_dir.join("pbr");

        let (albedo_array, albedo_view) = create_pbr_array(
            device,
            queue,
            "PbrAlbedoArray",
            &pbr_dir,
            "albedo",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [192, 192, 192, 255],
        );
        let (normal_array, normal_view) = create_pbr_array(
            device,
            queue,
            "PbrNormalArray",
            &pbr_dir,
            "normal",
            wgpu::TextureFormat::Rgba8Unorm,
            [128, 128, 255, 255],
        );
        let (orm_array, orm_view) = create_pbr_array(
            device,
            queue,
            "PbrOrmArray",
            &pbr_dir,
            "orm",
            wgpu::TextureFormat::Rgba8Unorm,
            [255, 210, 0, 255],
        );

        let (env_spec_tex, env_spec_view) = create_env_tex(
            device,
            queue,
            "EnvSpecularHdri",
            &pbr_dir.join("env_specular.jpg"),
            512,
            256,
            true,
            [140, 178, 224, 255],
        );
        let (env_irr_tex, env_irr_view) = create_env_tex(
            device,
            queue,
            "EnvIrradianceHdri",
            &pbr_dir.join("env_irradiance.jpg"),
            128,
            64,
            false,
            [132, 162, 196, 255],
        );

        let surface_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PbrAnisoRepeatSampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 1,
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("EnvEquirectSampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("PbrSurfaceBindGroupLayout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("PbrSurfaceBindGroup"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&orm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&env_spec_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&env_irr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&surface_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&env_sampler),
                },
            ],
        });

        Self {
            bind_group_layout,
            bind_group,
            _albedo_array: albedo_array,
            _normal_array: normal_array,
            _orm_array: orm_array,
            _env_spec_tex: env_spec_tex,
            _env_irr_tex: env_irr_tex,
        }
    }
}
