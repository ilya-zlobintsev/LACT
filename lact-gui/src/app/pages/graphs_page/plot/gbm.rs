use anyhow::{Context as _, anyhow, bail};
use gbm::{BufferObject, Device};
use gtk::gdk;
use std::{
    cell::LazyCell,
    collections::HashSet,
    fs,
    os::fd::{AsRawFd, OwnedFd},
    path::PathBuf,
    sync::mpsc,
    time::Instant,
};
use tracing::trace;

const FORMAT: gbm::Format = gbm::Format::Argb8888;

// SAFETY: this has to be thread-local, see https://github.com/Smithay/gbm.rs/issues/58
thread_local! {
    static UI_GBM_DEVICE: LazyCell<anyhow::Result<Device<OwnedFd>>> = LazyCell::new(|| {
        let gui_render_devices = fs::read_dir("/proc/self/fd")?
            .flat_map(|result| result.and_then(|entry| fs::read_link(entry.path())))
            .filter(|path| {
                path.starts_with("/dev/dri")
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("renderD"))
            })
            .collect::<HashSet<PathBuf>>();

        let render_path = match gui_render_devices.len() {
            1 => gui_render_devices.into_iter().next().unwrap(),
            0 => bail!("Could not discover which render device the UI is rendered on"),
            _ => bail!("Multiple UI render devices discovered"),
        };

        let render_fd: OwnedFd = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(render_path)?
            .into();

        Device::new(render_fd).context("Could not create GBM device")
    });
}

pub type BufferChannel = (mpsc::SyncSender<PlotBuffer>, mpsc::Receiver<PlotBuffer>);

pub fn surface_to_texture(
    surface: &cairo::ImageSurface,
    (buffer_tx, buffer_rx): &BufferChannel,
) -> anyhow::Result<gdk::Texture> {
    let width = surface.width() as u32;
    let height = surface.height() as u32;

    UI_GBM_DEVICE.with(|device| {
        let device = device
            .as_ref()
            .map_err(|err| anyhow!("GBM device is not available: {err:#}"))?;

        let reused_buffer = buffer_rx
            .try_iter()
            .find(|buffer| buffer.bo.width() == width && buffer.bo.height() == height);

        let mut buffer = match reused_buffer {
            Some(buffer) => buffer,
            None => {
                let started_at = Instant::now();
                let bo = device.create_buffer_object_with_modifiers::<()>(
                    width,
                    height,
                    FORMAT,
                    [gbm::Modifier::Linear].into_iter(),
                )?;
                let fd = bo.fd()?;
                trace!(elapsed = ?started_at.elapsed(), "New BO created");

                PlotBuffer { bo, fd }
            }
        };

        let mut result = Ok(());

        let started_at = Instant::now();
        surface.with_data(|data| {
            let row_size = width as usize * 4;

            result = buffer.bo.map_mut(0, 0, width, height, |obj| {
                let bo_stride = obj.stride() as usize;

                let rows = data
                    .chunks_exact(surface.stride() as usize)
                    .zip(obj.buffer_mut().chunks_mut(bo_stride));

                for (row, bo_row) in rows {
                    bo_row[..row_size].copy_from_slice(&row[..row_size]);
                }
            });
        })?;
        result.context("Could not map buffer")?;

        trace!(elapsed = ?started_at.elapsed(), "BO data written");

        let buffer_tx = buffer_tx.clone();
        let texture = unsafe {
            gdk::DmabufTextureBuilder::new()
                .set_width(width)
                .set_height(height)
                .set_stride(0, buffer.bo.stride())
                .set_fourcc(FORMAT as u32)
                .set_fd(0, buffer.fd.as_raw_fd())
                .build_with_release_func(move || {
                    let _ = buffer_tx.try_send(buffer);
                })?
        };

        Ok(texture)
    })
}

pub struct PlotBuffer {
    bo: BufferObject<()>,
    fd: OwnedFd,
}
