use adw::prelude::BinExt;
use anyhow::Context as _;
use ash::vk;
use glib::Object;
use gtk::{
    gdk::prelude::DisplayExt as _,
    glib::{self, subclass::types::ObjectSubclassIsExt as _},
    prelude::WidgetExt,
};
use relm4::{ContainerChild, RelmSetChildExt};
use std::cell::RefCell;
use wgpu::{
    Instance, InstanceDescriptor, RequestAdapterOptions, wgc::api::Vulkan, wgt::DeviceDescriptor,
};

pub const VK_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
pub const FOURCC_FORMAT: u32 = u32::from_le_bytes(*b"AR24");

glib::wrapper! {
    pub struct PlotsBin(ObjectSubclass<imp::PlotsBin>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl PlotsBin {
    pub fn new() -> anyhow::Result<Self> {
        let obj: Self = Object::builder().build();

        let supported_formats = obj.display().dmabuf_formats();

        let mut modifiers = Vec::new();
        for i in 0..supported_formats.n_formats() {
            let (fourcc, supported_modifier) = supported_formats.format(i);
            if fourcc == FOURCC_FORMAT {
                modifiers.push(supported_modifier);
            }
        }

        let ctx = relm4::tokio::runtime::Handle::current().block_on(PlotContext::new(modifiers))?;
        obj.imp().ctx.set(RefCell::new(ctx)).unwrap();

        Ok(obj)
    }

    pub fn ctx(&self) -> std::cell::RefMut<'_, PlotContext> {
        self.imp()
            .ctx
            .get()
            .expect("Must be intiailized")
            .borrow_mut()
    }
}

impl ContainerChild for PlotsBin {
    type Child = gtk::Widget;
}

impl RelmSetChildExt for PlotsBin {
    fn container_set_child(&self, widget: Option<&impl AsRef<Self::Child>>) {
        self.set_child(widget.map(|child| child.as_ref()));
    }

    fn container_get_child(&self) -> Option<Self::Child> {
        self.child()
    }
}

mod imp {
    use super::PlotContext;
    use adw::subclass::prelude::*;
    use gtk::glib;
    use std::{
        cell::{OnceCell, RefCell},
        time::Instant,
    };
    use tracing::trace;

    #[derive(Default)]
    pub struct PlotsBin {
        pub(super) ctx: OnceCell<RefCell<PlotContext>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlotsBin {
        const NAME: &'static str = "LactPlotsBin";
        type Type = super::PlotsBin;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for PlotsBin {}

    impl WidgetImpl for PlotsBin {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);

            let ctx = self.ctx.get().expect("Must be set").borrow_mut();

            let started_at = Instant::now();
            ctx.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            trace!(elapsed = ?started_at.elapsed(), "GPU plots poll finished");
        }
    }

    impl BinImpl for PlotsBin {}
}

#[derive(Debug)]
pub struct PlotContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,

    pub renderer: vello_gpu::Renderer,
    pub resources: vello_gpu::Resources,

    pub modifiers: Vec<u64>,
}

impl PlotContext {
    pub async fn new(mut gtk_modifiers: Vec<u64>) -> anyhow::Result<Self> {
        let instance = Instance::new(InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            display: None,
        });

        let adapter = instance
            .request_adapter(&RequestAdapterOptions::default())
            .await?;

        let (device, queue) = adapter
            .request_device(&DeviceDescriptor {
                required_features: wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF,
                ..Default::default()
            })
            .await?;

        let (renderer, resources) = vello_gpu::Renderer::new(
            &device,
            &queue,
            &vello_gpu::RenderTargetConfig {
                format: wgpu::TextureFormat::Bgra8Unorm,
                width: 0,
                height: 0,
            },
        );

        let vk_modifiers = unsafe {
            let vk = device.as_hal::<Vulkan>().context("Should be vulkan")?;

            let physical_device = vk.raw_physical_device();
            let instance = vk.shared_instance().raw_instance();

            vulkan_modifiers(instance, physical_device)
        };
        gtk_modifiers.retain(|modifier| vk_modifiers.contains(modifier));

        Ok(Self {
            device,
            queue,
            renderer,
            resources,
            modifiers: gtk_modifiers,
        })
    }
}

fn vulkan_modifiers(instance: &ash::Instance, physical_device: vk::PhysicalDevice) -> Vec<u64> {
    let count = {
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
        let mut props = vk::FormatProperties2::default().push_next(&mut list);

        unsafe {
            instance.get_physical_device_format_properties2(physical_device, VK_FORMAT, &mut props);
        }

        list.drm_format_modifier_count as usize
    };

    let mut entries = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut entries);
    let mut props = vk::FormatProperties2::default().push_next(&mut list);

    unsafe {
        instance.get_physical_device_format_properties2(physical_device, VK_FORMAT, &mut props);
    }

    let flags =
        vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND | vk::FormatFeatureFlags::SAMPLED_IMAGE;

    entries
        .iter()
        .filter(|m| m.drm_format_modifier_plane_count == 1)
        .filter(|m| m.drm_format_modifier_tiling_features.contains(flags))
        .map(|m| m.drm_format_modifier)
        .collect()
}
