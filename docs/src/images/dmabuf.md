# DMA-BUF images (Linux, wgpu)

`RenderImage::from_dmabuf` accepts an externally produced DMA-BUF
(Vulkan) texture without a CPU pixel copy:

```rust
use gpui::{DmabufFd, DmabufFormat, DmabufImage, RenderImage};

let image = DmabufImage::single_plane(fd, width, height, format, stride, modifier, fence);
let render = RenderImage::from_dmabuf(image)?;
```

The caller transfers ownership of each plane fd (and of the optional
sync fence) to GPUI. The importer duplicates each fd before handing it
to the GPU and closes its copies after import. The producer must not
rewrite the buffer until the imported texture has been presented.

DMA-BUF images are kept out of the CPU atlas. The wgpu renderer stores
one dedicated texture per `ImageId`; importing a new frame retires the
previous texture. Only single-plane 32-bit formats are imported.
Negotiate formats and modifiers with
`zwp_linux_dmabuf_feedback_v1` before constructing the image; only the
linear modifier is accepted. Unsupported formats, modifiers, or
multi-plane buffers return a typed `DmabufImportError` /
`WgpuDmabufError` so callers can fall back to a CPU frame.

Non-Linux and non-wgpu backends return a typed error. They do not
silently fall back to a CPU copy.

Note: wgpu 31.0.1 has no public DMA-BUF import entry point (the Vulkan
HAL method is internal), so `WgpuAtlas::insert_dmabuf` uses a
`DmabufImporter` seam and the default importer returns
`WgpuDmabufError::UnsupportedBackend` until a wgpu-level import API
lands.
