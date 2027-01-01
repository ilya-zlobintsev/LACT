use crate::app::pages::graphs_page::{
    plot::{PlotColorScheme, imp::HoveredPoint, layout::PlotLayout, series_dashes},
    plots_bin::{FOURCC_FORMAT, PlotContext, VK_FORMAT},
    stat::{StatSeriesRef, StatType, ThrottlingSection},
};
use anyhow::{Context, anyhow};
use ash::{ext::image_drm_format_modifier, khr::external_memory_fd, vk};
use gtk::gdk;
use itertools::Itertools;
use jiff::Timestamp;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use vello_gpu::kurbo::{
    Affine, BezPath, Cap, Circle, PathEl, Point, Rect, Shape as _, Stroke, flatten,
};
use wgpu::{Extent3d, hal, wgc::api::Vulkan};

const LINE_WIDTH: f64 = 1.5;
const GRID_COLUMNS: u32 = 8;
const GRID_ROWS: u32 = 5;

pub struct RenderBuffer {
    texture: wgpu::Texture,
    texture_view: wgpu::TextureView,
    output_fd: OwnedFd,

    modifier: u64,
    stride: u32,
    offset: u32,
}

pub struct RenderParams<'a> {
    pub scale: f64,
    pub colors: PlotColorScheme,
    pub series: &'a [(&'a StatType, StatSeriesRef<'a>)],
    pub throttling: &'a [ThrottlingSection],
    pub hovered_point: Option<HoveredPoint>,
}

impl super::Plot {
    pub fn render(
        &self,
        ctx: &mut PlotContext,
        layout: &PlotLayout,
        params: RenderParams<'_>,
    ) -> anyhow::Result<gdk::Texture> {
        let width = (layout.width * params.scale).round() as u32;
        let height = (layout.height * params.scale).round() as u32;

        let mut scene = self.scene.borrow_mut();

        scene.reset_with(vello_gpu::ResetOptions {
            size: Some((width as u16, height as u16)),
            shrink: false,
        });

        let buffer = self
            .setup_buffer(ctx, width, height)
            .context("Texture setup failed")?;

        self.render_scene(&mut scene, width, height, layout, params)?;

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Vello Render To Buffer"),
            });

        ctx.renderer
            .render(
                &scene,
                &mut ctx.resources,
                &mut encoder,
                vello_gpu::RenderTarget {
                    view: &buffer.texture_view,
                    depth_view: None,
                },
                &vello_gpu::TextureBindings::new(),
                vello_gpu::RenderOptions::default(),
            )
            .context("Render failed")?;

        ctx.queue.submit([encoder.finish()]);

        let buffer_tx = self.buffer_tx.clone();
        let gdk_texture = unsafe {
            gdk::DmabufTextureBuilder::new()
                .set_width(width)
                .set_height(height)
                .set_stride(0, buffer.stride)
                .set_offset(0, buffer.offset)
                .set_fourcc(FOURCC_FORMAT)
                .set_modifier(buffer.modifier)
                .set_fd(0, buffer.output_fd.as_raw_fd())
                .build_with_release_func(move || {
                    let _ = buffer_tx.try_send(buffer);
                })
                .context("Could not import dmabuf")?
        };
        Ok(gdk_texture)
    }

    fn setup_buffer(
        &self,
        ctx: &mut PlotContext,
        width: u32,
        height: u32,
    ) -> anyhow::Result<RenderBuffer> {
        while let Ok(existing_buffer) = self.buffer_rx.try_recv() {
            if existing_buffer.texture.width() == width
                && existing_buffer.texture.height() == height
            {
                return Ok(existing_buffer);
            }
        }

        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("my dmabuf"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUses::COLOR_TARGET, // the "for writing" part
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![],
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("my dmabuf"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        };

        let buffer = unsafe {
            let vk = ctx.device.as_hal::<Vulkan>().context("Should be vulkan")?;

            let device = vk.raw_device();
            let instance = vk.shared_instance().raw_instance();

            let fd_device = external_memory_fd::Device::new(instance, device);
            let modifier_device = image_drm_format_modifier::Device::new(instance, device);

            let mut modifier_list_info = vk::ImageDrmFormatModifierListCreateInfoEXT::default()
                .drm_format_modifiers(&ctx.modifiers);

            let mut external_info = vk::ExternalMemoryImageCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);

            let image_info = vk::ImageCreateInfo {
                image_type: vk::ImageType::TYPE_2D,
                extent: vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                },
                mip_levels: 1,
                array_layers: 1,
                format: VK_FORMAT,
                samples: vk::SampleCountFlags::TYPE_1,
                tiling: vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
                usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                ..Default::default()
            }
            .push_next(&mut modifier_list_info)
            .push_next(&mut external_info);

            let image = device.create_image(&image_info, None)?;

            let mem_requirements = device.get_image_memory_requirements(image);

            let mut export_info = vk::ExportMemoryAllocateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let mut dedicated_info = vk::MemoryDedicatedAllocateInfo::default().image(image);

            let mem_props =
                instance.get_physical_device_memory_properties(vk.raw_physical_device());

            let memory_type_idx = mem_props
                .memory_types_as_slice()
                .iter()
                .enumerate()
                .position(|(i, mem_type)| {
                    mem_requirements.memory_type_bits & (1 << i) != 0
                        && mem_type
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .context("Could not find memory type")?;

            let device_memory = device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(mem_requirements.size)
                    .memory_type_index(memory_type_idx as u32)
                    .push_next(&mut export_info)
                    .push_next(&mut dedicated_info),
                None,
            )?;

            let texture = memory_to_wgpu_texture(
                &vk,
                device,
                &ctx.device,
                image,
                device_memory,
                &desc,
                &hal_desc,
            )
            .map_err(|err| {
                device.free_memory(device_memory, None);
                anyhow!("Could not map texture: {err}")
            })?;

            let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());

            let raw_fd = fd_device.get_memory_fd(
                &vk::MemoryGetFdInfoKHR::default()
                    .memory(device_memory)
                    .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT),
            )?;
            let output_fd = OwnedFd::from_raw_fd(raw_fd);

            let mut modifiers_output = vk::ImageDrmFormatModifierPropertiesEXT::default();
            modifier_device
                .get_image_drm_format_modifier_properties(image, &mut modifiers_output)?;

            let modifier = modifiers_output.drm_format_modifier;

            let layout = device.get_image_subresource_layout(
                image,
                vk::ImageSubresource {
                    aspect_mask: vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
                    mip_level: 0,
                    array_layer: 0,
                },
            );

            let stride = layout.row_pitch as u32;
            let offset = layout.offset as u32;

            RenderBuffer {
                texture,
                texture_view,
                modifier,
                output_fd,
                stride,
                offset,
            }
        };

        Ok(buffer)
    }

    fn render_scene(
        &self,
        ctx: &mut vello_gpu::Scene,
        width: u32,
        height: u32,
        layout: &PlotLayout,
        params: RenderParams<'_>,
    ) -> anyhow::Result<()> {
        let width = width as f64 / params.scale;
        let height = height as f64 / params.scale;

        ctx.set_transform(Affine::scale(params.scale));

        // Grid
        ctx.set_paint(params.colors.accent.with_alpha(0.22));

        let column_width = width / GRID_COLUMNS as f64;
        // Makes the grid move together with the data
        let grid_offset = absolute_x(layout, layout.x_range.0) % column_width;

        for column in 1..=GRID_COLUMNS {
            let x = (column as f64 * column_width - grid_offset).round();
            ctx.fill_rect(&Rect::new(x, 0.0, x + 1.0, height));
        }

        for row in 1..GRID_ROWS {
            let y = (height * row as f64 / GRID_ROWS as f64).round();
            ctx.fill_rect(&Rect::new(0.0, y, width, y + 1.0));
        }

        // Hover line
        if let Some(point) = params.hovered_point {
            ctx.set_paint(params.colors.accent.with_alpha(0.6));

            let x = point.plot_point.x;
            ctx.fill_rect(&Rect::new(x - 0.5, 0.0, x + 0.5, height));
        }

        // Throttling
        ctx.set_paint(params.colors.throttling.with_alpha(0.12));

        for section in params.throttling {
            let start_x = layout.x_coord(section.start);
            let end_x = section.end.map(|end| layout.x_coord(end)).unwrap_or(width);

            ctx.fill_rect(&Rect::new(start_x, 0.0, end_x, height));
        }

        // Main series
        for (i, (stat, data)) in params.series.iter().enumerate() {
            let mut path = BezPath::with_capacity(data.len());

            let points = data
                .iter()
                .map(|(x, y)| layout.plot_coord(stat, *x, *y))
                .collect_vec();

            if let Some(point) = points.first() {
                path.push(PathEl::MoveTo(*point));
            }

            let mut start_slope = match points[..] {
                [a, b, ..] => (b.y - a.y) / (b.x - a.x),
                _ => 0.0,
            };

            for [prev, current, next] in points.array_windows::<3>() {
                let prev_slope = (current.y - prev.y) / (current.x - prev.x);
                let next_slope = (next.y - current.y) / (next.x - current.x);

                let slope = if prev_slope * next_slope <= 0.0 {
                    0.0
                } else {
                    let limit = 2.0 * prev_slope.abs().min(next_slope.abs());
                    ((prev_slope + next_slope) / 2.0).clamp(-limit, limit)
                };

                let third = (current.x - prev.x) / 3.0;

                path.push(PathEl::CurveTo(
                    Point::new(prev.x + third, prev.y + start_slope * third),
                    Point::new(current.x - third, current.y - slope * third),
                    *current,
                ));
                start_slope = slope;
            }

            if let Some([prev, last]) = points.last_chunk::<2>() {
                let slope = (last.y - prev.y) / (last.x - prev.x);
                let third = (last.x - prev.x) / 3.0;

                path.push(PathEl::CurveTo(
                    Point::new(prev.x + third, prev.y + start_slope * third),
                    Point::new(last.x - third, last.y - slope * third),
                    *last,
                ));
            }

            let mut stroke = Stroke::new(LINE_WIDTH);

            if let Some(dashes) = series_dashes(i) {
                // Keeps the dashes in place when old points are removed from the start of the path
                let dash_offset = data.first().map_or(0.0, |(x, _)| absolute_x(layout, *x))
                    % dashes.iter().sum::<f64>();

                stroke = stroke.with_caps(Cap::Butt).with_dashes(dash_offset, dashes);

                // Dashing straight lines is much faster than dashing curves
                let mut lines = BezPath::new();
                flatten(&path, 0.1, |el| lines.push(el));
                path = lines;
            } else if let [first, .., last] = points[..] {
                let mut area = path.clone();
                area.line_to((last.x, height));
                area.line_to((first.x, height));
                area.close_path();

                ctx.set_paint(params.colors.accent.with_alpha(0.35));
                ctx.fill_path(&area);
            }

            ctx.set_paint(params.colors.accent);
            ctx.set_stroke(stroke);
            ctx.stroke_path(&path);
        }

        // Selected point
        if let Some(point) = params.hovered_point {
            ctx.set_paint(params.colors.accent);

            let circle = Circle::new(point.plot_point, 5.0);
            ctx.fill_path(&circle.to_path(0.1));
        }

        Ok(())
    }
}

/// Position on an endless time axis, which doesn't depend on the currently visible range
fn absolute_x(layout: &PlotLayout, time: Timestamp) -> f64 {
    time.as_duration().as_secs_f64() / layout.x_delta.as_secs_f64() * layout.width
}

unsafe fn memory_to_wgpu_texture(
    vk: &wgpu::hal::vulkan::Device,
    ash_device: &ash::Device,
    wgpu_device: &wgpu::Device,
    image: ash::vk::Image,
    device_memory: ash::vk::DeviceMemory,
    desc: &wgpu::TextureDescriptor,
    hal_desc: &wgpu::hal::TextureDescriptor,
) -> ash::prelude::VkResult<wgpu::Texture> {
    unsafe {
        ash_device.bind_image_memory(image, device_memory, 0)?;

        let hal_texture = vk.texture_from_raw(
            image,
            hal_desc,
            None,
            hal::vulkan::TextureMemory::Dedicated(device_memory),
        );

        let texture = wgpu_device.create_texture_from_hal::<Vulkan>(
            hal_texture,
            desc,
            wgpu::TextureUses::UNINITIALIZED,
        );
        Ok(texture)
    }
}
