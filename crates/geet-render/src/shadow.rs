use geet_world::QualityPreset;
use glam::{Mat4, Vec3};

pub const CASCADE_COUNT: usize = 2;

pub struct ShadowSystem {
    pub resolution: u32,
    pub enabled: bool,
    pub texture: wgpu::Texture,
    pub view_array: wgpu::TextureView,
    pub cascade_views: [wgpu::TextureView; CASCADE_COUNT],
    pub sampler: wgpu::Sampler,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
}

impl ShadowSystem {
    pub fn new(device: &wgpu::Device, quality: QualityPreset) -> Self {
        let (resolution, enabled) = Self::resolution_for_quality(quality);
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ShadowBindGroupLayout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ShadowComparisonSampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let (texture, view_array, cascade_views, bind_group) =
            Self::create_resources(device, &bind_group_layout, &sampler, resolution);

        Self {
            resolution,
            enabled,
            texture,
            view_array,
            cascade_views,
            sampler,
            bind_group_layout,
            bind_group,
        }
    }

    pub fn resolution_for_quality(quality: QualityPreset) -> (u32, bool) {
        match quality {
            QualityPreset::High => (2048, true),
            QualityPreset::Medium => (1024, true),
            QualityPreset::Low => (1, false),
        }
    }

    pub fn rebuild(&mut self, device: &wgpu::Device, quality: QualityPreset) {
        let (resolution, enabled) = Self::resolution_for_quality(quality);
        if resolution == self.resolution && enabled == self.enabled {
            return;
        }
        let (texture, view_array, cascade_views, bind_group) =
            Self::create_resources(device, &self.bind_group_layout, &self.sampler, resolution);
        self.resolution = resolution;
        self.enabled = enabled;
        self.texture = texture;
        self.view_array = view_array;
        self.cascade_views = cascade_views;
        self.bind_group = bind_group;
    }

    fn create_resources(
        device: &wgpu::Device,
        bind_group_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        resolution: u32,
    ) -> (
        wgpu::Texture,
        wgpu::TextureView,
        [wgpu::TextureView; CASCADE_COUNT],
        wgpu::BindGroup,
    ) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ShadowMapCascadeArray"),
            size: wgpu::Extent3d {
                width: resolution,
                height: resolution,
                depth_or_array_layers: CASCADE_COUNT as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let view_array = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("ShadowMapArrayView"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(CASCADE_COUNT as u32),
            ..Default::default()
        });

        let cascade_views = [
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("ShadowCascadeView0"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: 0,
                array_layer_count: Some(1),
                ..Default::default()
            }),
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("ShadowCascadeView1"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: 1,
                array_layer_count: Some(1),
                ..Default::default()
            }),
        ];

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ShadowBindGroup"),
            layout: bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view_array),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });

        (texture, view_array, cascade_views, bind_group)
    }

    /// Computes a texel-grid-snapped orthographic light view-projection matrix
    /// centered around `focus` to eliminate shadow swimming during camera movement.
    pub fn compute_light_view_proj(&self, focus: Vec3, sun_dir: Vec3, half_extent: f32) -> Mat4 {
        let dir = sun_dir.normalize_or_zero();
        let light_dir = if dir.length_squared() < 1e-4 {
            Vec3::new(0.4, 0.8, 0.4).normalize()
        } else {
            dir
        };

        let up = if light_dir.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };

        let base_view = Mat4::look_at_rh(light_dir * 320.0, Vec3::ZERO, up);
        let texel_world = (half_extent * 2.0) / (self.resolution.max(1) as f32);

        let focus_ls = base_view.transform_point3(focus);
        let snapped_x = (focus_ls.x / texel_world).floor() * texel_world;
        let snapped_y = (focus_ls.y / texel_world).floor() * texel_world;
        let snapped_focus = base_view.inverse().transform_point3(Vec3::new(
            snapped_x,
            snapped_y,
            focus_ls.z,
        ));

        let light_pos = snapped_focus + light_dir * 320.0;
        let light_view = Mat4::look_at_rh(light_pos, snapped_focus, up);
        let light_proj = Mat4::orthographic_rh(
            -half_extent,
            half_extent,
            -half_extent,
            half_extent,
            10.0,
            720.0,
        );

        light_proj * light_view
    }
}
