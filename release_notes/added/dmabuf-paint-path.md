gpui_renderer_wgpu: Paint DMA-BUF images as dedicated textures instead of
uploading CPU pixels. `PlatformAtlas::dmabuf_tile` imports a DMA-BUF
through the backend importer and binds the resulting texture directly.
