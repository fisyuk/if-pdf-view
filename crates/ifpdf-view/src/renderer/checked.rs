//! The card's drawer, and what sees and mends a frame it left empty. Vello gives a frame's
//! buffers fixed sizes; when one runs over, its last stage paints nothing, the call says `Ok`, and
//! the window's texture keeps the picture before. So a
//! transparent mark goes into the texture before the card draws: still there after, it says that
//! the frame is empty, and the processor draws it. A device lost meanwhile leaves an empty
//! frame too: that one is nobody's to draw here, [`super::WindowRenderer`] leaves it by unwinding.

use std::sync::mpsc;
use std::time::Instant;

use imaging_vello::VelloRenderer;
use imaging_wgpu::{TextureRenderer, TextureRendererError, TextureViewTarget, wgpu};
use masonry::imaging::PaintSink;
use masonry::imaging::record::ValidateError;
use masonry::imaging::render::RenderSource;

use super::{DRAWN, Processor, lost, probe, texture_error, timed};

/// The card's drawer, and what sees and mends a frame it left empty.
pub(crate) struct Checked {
    pub(super) vello: VelloRenderer,
    device: wgpu::Device,
    queue: wgpu::Queue,
    blitter: wgpu::util::TextureBlitter,
    /// 1 × 1, `Rgba8Unorm`.
    pixel: wgpu::Texture,
    /// Made at the first frame the card leaves empty, dropped at the first one it paints.
    processor: Option<Box<Processor>>,
    /// Whether the log has the first such frame of the device.
    told: bool,
}

impl Checked {
    pub(super) fn new(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<Checked, TextureRendererError> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        Ok(Checked {
            vello: VelloRenderer::create(adapter, device.clone(), queue.clone())?,
            blitter: wgpu::util::TextureBlitter::new(&device, format),
            pixel: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("the pixel asked of a frame"),
                size: wgpu::Extent3d::default(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }),
            device,
            queue,
            processor: None,
            told: false,
        })
    }

    /// Draws a window's frame by the card, and by the processor the frame the card leaves empty or
    /// refuses after the mark was written. The card is tried at every frame: nothing says
    /// beforehand which it can draw. Of a frame the card painted the time kept is the card's call
    /// alone, as if nothing were asked after it. Where the device is lost by the end, nothing more is
    /// drawn, written or logged: the caller asks [`lost`] itself, whatever this gave.
    pub(super) fn draw(
        &mut self,
        source: &mut dyn RenderSource,
        target: TextureViewTarget,
    ) -> Result<(), TextureRendererError> {
        let (view, width, height) = (target.view.clone(), target.width, target.height);
        let mut marked = Marked {
            source: &mut *source,
            queue: &self.queue,
            texture: view.texture(),
            written: false,
        };
        let began = Instant::now();
        let drawn = timed(|| self.vello.render_source_into_texture(&mut marked, target));
        let written = marked.written;
        let why = match drawn {
            _ if lost() => return Ok(()),
            Ok(()) if self.painted(&view) => {
                self.processor = None;
                return Ok(());
            }
            Ok(()) => "one of its buffers ran over".to_string(),
            Err(error) if written => error.to_string(),
            Err(error) => return Err(error),
        };
        // D3D12's wait ends well on a lost device too (wgpu-hal 30.0.2, `Device::wait`), and the pixel
        // of a frame nobody drew is empty; a submission tells the loss.
        if probe() {
            return Ok(());
        }
        self.tell(&why);
        let processor = self.processor.get_or_insert_default();
        let drawn = match processor.draw(source, width, height) {
            Ok(_) => processor.put(&self.queue, view.texture()),
            Err(error) => Err(texture_error(error)),
        };
        DRAWN.set(Some((began, Instant::now())));
        drawn
    }

    /// Whether the processor drew the last frame.
    #[cfg(feature = "testing")]
    pub(super) fn by_processor(&self) -> bool {
        self.processor.is_some()
    }

    /// Once a device: two windows in turn would make each frame the first of a run.
    fn tell(&mut self, why: &str) {
        if !std::mem::replace(&mut self.told, true) {
            tracing::warn!("the card did not draw a frame, the processor draws such ones: {why}");
        }
    }

    /// Whether the middle of the window's texture is painted after the card's call: a window has an
    /// opaque base color under all else, so a transparent pixel there is the mark. A wait or a
    /// mapping that failed says nothing of the picture: it counts as painted, and so does a device whose
    /// loss the submission told, which is not waited for.
    fn painted(&self, view: &wgpu::TextureView) -> bool {
        let answer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("the pixel asked of a frame"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = (self.device).create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("the pixel asked of a frame"),
        });
        // The window's texture may not be copied from, only read by a shader.
        let pixel = (self.pixel).create_view(&wgpu::TextureViewDescriptor::default());
        self.blitter.copy(&self.device, &mut encoder, view, &pixel);
        encoder.copy_texture_to_buffer(
            self.pixel.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &answer,
                layout: wgpu::TexelCopyBufferLayout::default(),
            },
            wgpu::Extent3d::default(),
        );
        let submission = self.queue.submit([encoder.finish()]);
        if lost() {
            return true;
        }
        let (tell, told) = mpsc::channel();
        answer.map_async(wgpu::MapMode::Read, .., move |mapped| {
            let _ = tell.send(mapped.is_ok());
        });
        // No new wait: the toolkit waits for the card at the end of every frame (masonry_winit
        // 0.5.0, `present_surface`, `poll(wait_indefinitely)`), and this one stands before its copy
        // to the screen. With a version that does not, this is a new cost. Where the driver tells the
        // loss of the device only at a wait, as Vulkan's does, both panic inside wgpu; `app::again`
        // takes either panic for the loss.
        #[cfg(test)]
        tests::WAITS.set(tests::WAITS.get() + 1);
        let waited = self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        });
        if waited.is_err() || told.try_recv() != Ok(true) {
            return true;
        }
        let Ok(bytes) = answer.get_mapped_range(..) else {
            return true;
        };
        bytes.get(3) != Some(&0)
    }
}

/// A frame's source that writes the mark into the window's texture once the scene has passed its
/// check: a refused scene leaves the last good picture whole.
struct Marked<'a> {
    source: &'a mut dyn RenderSource,
    queue: &'a wgpu::Queue,
    texture: &'a wgpu::Texture,
    written: bool,
}

impl Marked<'_> {
    /// Four transparent pixels in the texture's middle: the point [`Checked::painted`] asks for lies
    /// between two pixels where a side is even. wgpu runs the write before the card's drawing.
    fn write(&mut self) {
        self.written = true;
        let (width, height) = (self.texture.width(), self.texture.height());
        let [x, y] = [width, height].map(|side| (side / 2).saturating_sub(1));
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..self.texture.as_image_copy()
            },
            &[0; 16],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 2.min(width - x),
                height: 2.min(height - y),
                depth_or_array_layers: 1,
            },
        );
    }
}

impl RenderSource for Marked<'_> {
    fn validate(&self) -> Result<(), ValidateError> {
        self.source.validate()
    }

    fn paint_into(&mut self, sink: &mut dyn PaintSink) {
        self.source.paint_into(sink);
    }

    fn paint_after_validation(&mut self, sink: &mut dyn PaintSink) -> Result<(), ValidateError> {
        self.write();
        self.source.paint_after_validation(sink)
    }
}

/// A texture as the toolkit makes a window's (masonry_winit 0.5.0, `vello_util.rs`), with `COPY_SRC` to
/// read it.
#[cfg(any(test, feature = "testing"))]
pub(super) fn window_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The pixels of the texture, RGBA. An error where the card does not give them.
#[cfg(any(test, feature = "testing"))]
pub(super) fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, String> {
    let size = texture.size();
    let line = 4 * size.width;
    let padded = line.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded * size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    // Whether the card gave them is told by the range.
    buffer.map_async(wgpu::MapMode::Read, .., |_| ());
    let waited = device.poll(wgpu::PollType::wait_indefinitely());
    waited.map_err(|error| error.to_string())?;
    let bytes = buffer
        .get_mapped_range(..)
        .map_err(|error| error.to_string())?;
    let lines = bytes.chunks_exact(padded as usize);
    Ok(lines
        .flat_map(|of| of.iter().take(line as usize))
        .copied()
        .collect())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use imaging_wgpu::wgpu;
    use imaging_wgpu::{TextureRenderer, TextureViewTarget};
    use masonry::imaging::record::Scene;
    use masonry::imaging::{PaintSink, Painter};
    use masonry::kurbo::Rect;
    use masonry::peniko::Color;

    use super::{pixels, window_texture};

    use super::super::{
        DrawnBy, LostFrame, WindowRenderer, destroyed, forget_device, one_device, take_refused,
        watch,
    };

    const SIDE: u32 = 1024;

    thread_local! {
        /// How often this thread waited for the pixel's answer.
        pub(super) static WAITS: Cell<u32> = const { Cell::new(0) };
    }

    /// one window's frames in turn, each scene in a color of its own. An ordinary one is the
    /// card's alone; one that runs over the card's buffers
    /// is drawn all the same, by the processor,
    /// which goes at the next one the card paints; a refused scene leaves the last picture whole. If
    /// the second finds no processor after a new version of `vello`, its buffers have grown: more
    /// rectangles.
    #[test]
    fn a_frame_the_card_left_empty_is_drawn() {
        let (_one, headless) = one_device();
        let (device, queue) = (headless.device.clone(), headless.queue.clone());
        let texture = window_texture(&device, SIDE, SIDE);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = WindowRenderer::of(
            DrawnBy::Card,
            headless.adapter,
            headless.device,
            headless.queue,
        )
        .expect("the renderer");
        let whole = Rect::new(0.0, 0.0, f64::from(SIDE), f64::from(SIDE));
        let inverted = Rect::new(8.0, 8.0, 4.0, 4.0);
        let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
        // The rectangles, their number and color; the texture after them, the processor there.
        let rows = [
            ((whole, 1, red), red, false),
            ((whole, 520, green), green, true),
            ((whole, 1, blue), blue, false),
            ((inverted, 1, red), blue, false),
        ];
        for (row, ((rect, count, color), then, mended)) in (1..).zip(rows) {
            let mut scene = Scene::new();
            let [r, g, b, a] = color;
            for _ in 0..count {
                Painter::new(&mut scene).fill_rect(rect, Color::from_rgba8(r, g, b, a));
            }
            let target = TextureViewTarget::new(&view, SIDE, SIDE);
            (renderer.render_source_into_texture(&mut scene, target)).expect("to be presented");
            assert_eq!(take_refused().is_some(), rect == inverted, "row {row}");
            let WindowRenderer::Card(card) = &renderer else {
                panic!("the card's");
            };
            let processor = card.borrow().as_ref().map(|card| card.processor.is_some());
            assert_eq!(processor, Some(mended), "row {row}: the processor");
            let now = pixels(&device, &queue, &texture).expect("the pixels");
            let other = now.as_chunks::<4>().0.iter().find(|of| **of != then);
            assert_eq!(other, None, "row {row}");
        }
    }




    #[test]
    fn a_frame_of_a_device_lost_before_the_pixel_is_nobodys() {
        let (_one, first) = one_device();
        let second = pollster::block_on(imaging_wgpu::request_headless_device())
            .expect("an adapter and its device");
        for (headless, refuses) in [(first, false), (second, true)] {
            watch(&headless.device, &headless.queue, || {}, || {});
            let texture = headless.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 16,
                    height: 16,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = WindowRenderer::of(
                DrawnBy::Card,
                headless.adapter,
                headless.device,
                headless.queue,
            )
            .expect("the renderer");
            let mut painted = 0;
            let mut frame = |dies: bool| {
                let mut source = |sink: &mut dyn PaintSink| {
                    painted += 1;
                    let mut painter = Painter::new(sink);
                    painter.fill_rect(Rect::new(0.0, 0.0, 16.0, 16.0), Color::BLACK);
                    if dies {
                        destroyed();
                        if refuses {
                            painter.fill_rect(Rect::new(8.0, 8.0, 4.0, 4.0), Color::BLACK);
                        }
                    }
                };
                let target = TextureViewTarget::new(&view, 16, 16);
                catch_unwind(AssertUnwindSafe(|| {
                    renderer.render_source_into_texture(&mut source, target)
                }))
            };
            WAITS.set(0);
            assert!(frame(false).is_ok_and(|drawn| drawn.is_ok()));
            assert_eq!(WAITS.get(), 1, "a living device is waited for");
            let left = frame(true);
            assert!(left.is_err_and(|cause| cause.is::<LostFrame>()));
            assert_eq!(painted, 2, "once a frame: the processor painted none");
            let WindowRenderer::Card(card) = &renderer else {
                panic!("the card's");
            };
            let card = card.borrow();
            let card = card.as_ref().expect("not let go yet");
            assert!(card.processor.is_none() && !card.told);
            // The loss that the pixel's own submission tells.
            assert!(card.painted(&view), "nothing to mend");
            assert_eq!(WAITS.get(), 1, "a dead device is not waited for");
        }
        forget_device();
    }
}
