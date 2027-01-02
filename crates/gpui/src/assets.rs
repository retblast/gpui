use crate::{DevicePixels, ImageFormat, ParsedSvg, Pixels, Result, SharedString, Size, size};
use smallvec::SmallVec;

use std::{
    borrow::Cow,
    fmt,
    hash::Hash,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

mod image;
#[cfg(feature = "image")]
mod image_adapter;
mod image_cache;
mod image_loader;
mod image_source;

pub use image::Image;
pub use image_cache::{
    AnyImageCache, ImageCache, ImageCacheItem, ImageCacheProvider, RetainAllImageCache,
    RetainAllImageCacheProvider, retain_all,
};
pub use image_loader::{ImageAssetLoader, ImageCacheError, ImgResourceLoader};
pub use image_source::ImageSource;

/// Allocation limits a decoder must enforce before allocating pixel buffers.
#[derive(Clone, Copy, Debug)]
pub struct ImageDecodeLimits {
    /// Maximum bytes for either the decoder output or the BGRA copy of a still image.
    pub max_image_bytes: u64,
    /// Maximum bytes per animation frame, since all frames are retained.
    pub max_frame_bytes: u64,
}

impl Default for ImageDecodeLimits {
    fn default() -> Self {
        Self {
            max_image_bytes: 512 * 1024 * 1024,
            max_frame_bytes: 128 * 1024 * 1024,
        }
    }
}

/// Decodes raster images on the asset loader's background task.
pub trait ImageDecoder: Send + Sync + 'static {
    /// Use the supplied format for clipboard images and detect it for other resources.
    /// Return `Ok(None)` for unrecognized bytes so GPUI can try SVG. Return an error
    /// for recognized but invalid data. Enforce `limits` before allocating frames.
    fn decode(
        &self,
        bytes: &[u8],
        format: Option<&ImageFormat>,
        limits: ImageDecodeLimits,
    ) -> Result<Option<RenderImage>>;

    /// Declared raster formats this decoder accepts, most preferred first.
    /// This does not restrict which encoded images the clipboard can carry.
    fn formats(&self) -> &[ImageFormat] {
        &[]
    }

    /// Raster extensions without leading dots, excluding SVG.
    fn extensions(&self) -> &'static [&'static str] {
        &[]
    }
}

/// GPUI's built-in decoder. Without the `image` feature it recognizes no raster formats.
pub struct DefaultImageDecoder;

#[cfg(not(feature = "image"))]
impl ImageDecoder for DefaultImageDecoder {
    fn decode(
        &self,
        _: &[u8],
        _: Option<&ImageFormat>,
        _: ImageDecodeLimits,
    ) -> Result<Option<RenderImage>> {
        Ok(None)
    }
}

/// A source of assets for this app to use.
pub trait AssetSource: 'static + Send + Sync {
    /// Load the given asset from the source path.
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>>;

    /// List the assets at the given path.
    fn list(&self, path: &str) -> Result<Vec<SharedString>>;
}

impl AssetSource for () {
    fn load(&self, _path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

/// A unique identifier for the image cache
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ImageId(pub usize);

impl ImageId {
    pub(crate) fn next() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        Self(NEXT_ID.fetch_add(1, SeqCst))
    }
}

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
#[expect(missing_docs)]
pub struct RenderImageParams {
    pub image_id: ImageId,
    pub frame_index: usize,
}

/// Tightly packed, straight-alpha BGRA8 pixels in top-to-bottom row order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BgraImage {
    size: Size<DevicePixels>,
    pixels: Vec<u8>,
}

impl BgraImage {
    /// Dimensions in device pixels.
    pub fn size(&self) -> Size<DevicePixels> {
        self.size
    }

    /// Tightly packed BGRA8 pixels in row-major order.
    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    /// Returns the pixels as `[blue, green, red, alpha]` arrays in row-major order.
    pub fn pixels(&self) -> &[[u8; 4]] {
        self.pixels.as_chunks().0
    }

    /// Returns the backing BGRA8 buffer without copying.
    pub fn into_bytes(self) -> Vec<u8> {
        self.pixels
    }

    /// Converts the premultiplied BGRA8 output of a transparent render target in place.
    pub fn from_premultiplied_bgra(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self> {
        let mut image = Self::from_bgra(width, height, pixels)?;
        for pixel in image.pixels.chunks_exact_mut(4) {
            crate::color::unpremultiply(pixel);
        }
        Ok(image)
    }

    /// Takes ownership of exactly `width * height * 4` bytes without copying.
    pub fn from_bgra(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self> {
        anyhow::ensure!(
            width > 0
                && height > 0
                && (u64::from(width) * u64::from(height)).checked_mul(4)
                    == Some(pixels.len() as u64),
            "invalid BGRA buffer for {width}x{height} frame"
        );
        Ok(Self {
            size: size(
                DevicePixels(width.try_into()?),
                DevicePixels(height.try_into()?),
            ),
            pixels,
        })
    }
}

/// Owning DMA-BUF file descriptor.
///
/// On Unix this wraps `std::os::unix::io::OwnedFd`. On other platforms
/// DMA-BUFs do not exist and the wrapper carries no descriptor.
pub struct DmabufFd(
    #[cfg(unix)] pub std::os::unix::io::OwnedFd,
    #[cfg(not(unix))] pub (),
);

#[cfg(unix)]
impl DmabufFd {
    /// Take ownership of a DMA-BUF file descriptor.
    pub fn new(fd: std::os::unix::io::OwnedFd) -> Self {
        Self(fd)
    }

    /// Duplicate the file descriptor, like `dup(2)`.
    pub fn try_clone(&self) -> std::io::Result<Self> {
        self.0.try_clone().map(Self)
    }
}

impl fmt::Debug for DmabufFd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DmabufFd").finish_non_exhaustive()
    }
}

/// DRM pixel format of a DMA-BUF image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DmabufFormat {
    /// `DRM_FORMAT_XRGB8888`; the X channel is ignored.
    Xrgb8888,
    /// `DRM_FORMAT_XBGR8888`; the X channel is ignored.
    Xbgr8888,
    /// `DRM_FORMAT_ARGB8888`.
    Argb8888,
    /// `DRM_FORMAT_ABGR8888`.
    Abgr8888,
}

impl DmabufFormat {
    /// Bytes per pixel. All supported formats are 32-bit.
    pub const fn bytes_per_pixel(self) -> u32 {
        4
    }
}

/// One plane of a DMA-BUF image.
pub struct DmabufPlane {
    /// Owning DMA-BUF file descriptor for this plane.
    pub fd: DmabufFd,
    /// Byte offset of the plane in the buffer.
    pub offset: u64,
    /// Row stride in bytes.
    pub stride: u32,
}

impl fmt::Debug for DmabufPlane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DmabufPlane")
            .field("offset", &self.offset)
            .field("stride", &self.stride)
            .finish_non_exhaustive()
    }
}

/// An externally produced DMA-BUF texture, ready for zero-copy import.
///
/// The caller transfers ownership of every plane fd (and of `fence`, if
/// present) to GPUI. The importer duplicates each fd before handing it to
/// the GPU and closes its copy after import; the caller's originals are
/// closed when this value is dropped. A sync fence, when supplied, must
/// signal before the buffer contents are ready; the importer waits on it
/// before sampling. The producer must not rewrite the buffer until the
/// imported texture has been presented.
pub struct DmabufImage {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Pixel format of the buffer.
    pub format: DmabufFormat,
    /// Planes, in DRM plane order.
    pub planes: Vec<DmabufPlane>,
    /// DRM format modifier (`DRM_FORMAT_MOD_*`).
    pub modifier: u64,
    /// Optional sync-file fence for production of the buffer.
    pub fence: Option<DmabufFd>,
}

impl fmt::Debug for DmabufImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DmabufImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("plane_count", &self.planes.len())
            .field("modifier", &self.modifier)
            .field("has_fence", &self.fence.is_some())
            .finish()
    }
}

impl DmabufImage {
    /// Single-plane image, the common case for opaque 32-bit frames.
    pub fn single_plane(
        fd: DmabufFd,
        width: u32,
        height: u32,
        format: DmabufFormat,
        stride: u32,
        modifier: u64,
        fence: Option<DmabufFd>,
    ) -> Self {
        Self {
            width,
            height,
            format,
            planes: vec![DmabufPlane {
                fd,
                offset: 0,
                stride,
            }],
            modifier,
            fence,
        }
    }
}

/// Why a DMA-BUF image was rejected. Callers can fall back to a CPU frame
/// on any of these; none of them panics.
#[derive(Debug, thiserror::Error)]
pub enum DmabufImportError {
    /// Only Linux supports DMA-BUFs.
    #[error("DMA-BUF import is only supported on Linux")]
    UnsupportedPlatform,
    /// Width or height was zero.
    #[error("DMA-BUF image has zero width or height")]
    ZeroSize,
    /// The image declared no planes.
    #[error("DMA-BUF image has no planes")]
    NoPlanes,
    /// A plane stride was smaller than one row of pixels.
    #[error(
        "DMA-BUF plane stride {stride} is smaller than width {width} * {bytes_per_pixel} bytes"
    )]
    StrideTooSmall {
        /// The offending plane stride.
        stride: u32,
        /// The image width.
        width: u32,
        /// Bytes per pixel for the format.
        bytes_per_pixel: u32,
    },
    /// Modifier was `DRM_FORMAT_MOD_INVALID`.
    #[error("DMA-BUF format modifier is DRM_FORMAT_MOD_INVALID")]
    InvalidModifier,
    /// Format or modifier is not accepted by this backend.
    #[error("unsupported DMA-BUF format or modifier for this backend")]
    UnsupportedFormatOrModifier,
    /// Backend only imports single-plane images.
    #[error("multi-plane DMA-BUF images are not supported by this backend")]
    MultiPlaneUnsupported,
}

/// One full image and its playback duration.
#[derive(Clone, Debug)]
pub struct ImageFrame {
    /// The frame's pixels.
    pub image: BgraImage,
    /// Time to display this frame.
    pub delay: Duration,
}

impl ImageFrame {
    /// Takes ownership of a tightly packed BGRA8 frame.
    pub fn from_bgra(width: u32, height: u32, pixels: Vec<u8>, delay: Duration) -> Result<Self> {
        Ok(Self {
            image: BgraImage::from_bgra(width, height, pixels)?,
            delay,
        })
    }

    /// Dimensions in device pixels.
    pub fn size(&self) -> Size<DevicePixels> {
        self.image.size()
    }

    /// Tightly packed BGRA8 pixels in row-major order.
    pub fn as_bytes(&self) -> &[u8] {
        self.image.as_bytes()
    }
}

/// A cached and processed image, in BGRA format
pub struct RenderImage {
    /// The ID associated with this image
    pub id: ImageId,
    /// The scale factor of this image on render.
    pub(crate) scale_factor: f32,
    /// The parsed SVG this image was rasterized from, if any, so it can be
    /// rasterized again at the size it is painted at.
    pub(crate) svg: Option<Arc<ParsedSvg>>,
    data: SmallVec<[ImageFrame; 1]>,
    /// DMA-BUF source, when this image has no CPU pixels. Kept out of the
    /// atlas; backends import it as a dedicated texture.
    dmabuf: Option<Arc<DmabufImage>>,
}

impl PartialEq for RenderImage {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            id,
            scale_factor: _,
            svg: _,
            data: _,
            dmabuf: _,
        } = self;
        *id == other.id
    }
}

impl Eq for RenderImage {}

impl RenderImage {
    /// Create a still image or animation in playback order.
    pub fn from_frames(data: impl IntoIterator<Item = ImageFrame>) -> Self {
        Self::from_frame_data(data.into_iter().collect())
    }

    fn from_frame_data(data: SmallVec<[ImageFrame; 1]>) -> Self {
        Self {
            id: ImageId::next(),
            scale_factor: 1.0,
            svg: None,
            data,
            dmabuf: None,
        }
    }

    /// Create an image backed by an externally produced DMA-BUF, with no
    /// CPU pixel copy. Validates dimensions, planes, stride and modifier;
    /// format/modifier support that depends on the compositor feedback or
    /// GPU is checked again at import time by the backend.
    pub fn from_dmabuf(image: DmabufImage) -> Result<Self, DmabufImportError> {
        #[cfg(not(target_os = "linux"))]
        {
            let _ = image;
            return Err(DmabufImportError::UnsupportedPlatform);
        }
        #[cfg(target_os = "linux")]
        {
            if image.width == 0 || image.height == 0 {
                return Err(DmabufImportError::ZeroSize);
            }
            if image.planes.is_empty() {
                return Err(DmabufImportError::NoPlanes);
            }
            // DRM_FORMAT_MOD_INVALID: the producer did not report a modifier.
            if image.modifier == 0x00ff_ffff_ffff_ffff || image.modifier == u64::MAX {
                return Err(DmabufImportError::InvalidModifier);
            }
            let min_stride = image
                .width
                .checked_mul(image.format.bytes_per_pixel())
                .ok_or(DmabufImportError::StrideTooSmall {
                    stride: 0,
                    width: image.width,
                    bytes_per_pixel: image.format.bytes_per_pixel(),
                })?;
            for plane in &image.planes {
                if plane.stride < min_stride {
                    return Err(DmabufImportError::StrideTooSmall {
                        stride: plane.stride,
                        width: image.width,
                        bytes_per_pixel: image.format.bytes_per_pixel(),
                    });
                }
            }
            Ok(Self {
                id: ImageId::next(),
                scale_factor: 1.0,
                svg: None,
                data: SmallVec::new(),
                dmabuf: Some(Arc::new(image)),
            })
        }
    }

    /// The DMA-BUF backing this image, if any.
    pub fn dmabuf(&self) -> Option<&DmabufImage> {
        self.dmabuf.as_deref()
    }

    /// Whether this image is backed by a DMA-BUF rather than CPU pixels.
    pub fn is_dmabuf(&self) -> bool {
        self.dmabuf.is_some()
    }

    #[cfg(test)]
    pub(crate) fn for_test(frame_count: usize, width: u32, height: u32) -> Self {
        let pixels = vec![0; (width * height * 4) as usize];
        let frame = ImageFrame::from_bgra(width, height, pixels, Duration::ZERO).unwrap();
        Self::from_frames(std::iter::repeat_n(frame, frame_count))
    }

    /// Convert this image into a byte slice.
    pub fn as_bytes(&self, frame_index: usize) -> Option<&[u8]> {
        self.data.get(frame_index).map(ImageFrame::as_bytes)
    }

    /// Get the size of this image, in pixels.
    pub fn size(&self, frame_index: usize) -> Size<DevicePixels> {
        if let Some(dmabuf) = &self.dmabuf {
            if frame_index == 0 {
                return crate::size(
                    DevicePixels(dmabuf.width as i32),
                    DevicePixels(dmabuf.height as i32),
                );
            }
            return Size::default();
        }
        self.data
            .get(frame_index)
            .map(ImageFrame::size)
            .unwrap_or_default()
    }

    /// Get the size of this image, in pixels for display, adjusted for the scale factor.
    pub(crate) fn render_size(&self, frame_index: usize) -> Size<Pixels> {
        self.size(frame_index)
            .map(|v| (v.0 as f32 / self.scale_factor).into())
    }

    /// Get the delay of this frame from the previous
    pub fn frame_duration(&self, frame_index: usize) -> Duration {
        self.data
            .get(frame_index)
            .map(|frame| frame.delay)
            .unwrap_or(Duration::from_millis(100))
    }

    /// Get the number of frames for this image.
    pub fn frame_count(&self) -> usize {
        if self.dmabuf.is_some() {
            1
        } else {
            self.data.len()
        }
    }
}

impl fmt::Debug for RenderImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageData")
            .field("id", &self.id)
            .field("size", &self.size(0))
            .field("dmabuf", &self.dmabuf.as_ref().map(|_| "DmabufImage"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_readback_preserves_bgra_order_and_reuses_the_buffer() {
        let pixels = vec![16, 32, 85, 85, 0, 0, 0, 0, 1, 2, 3, 255];
        let ptr = pixels.as_ptr();
        let image = BgraImage::from_premultiplied_bgra(3, 1, pixels).unwrap();
        assert_eq!(image.pixels(), &[[48, 96, 255, 85], [0; 4], [1, 2, 3, 255]]);
        let pixels = image.into_bytes();
        assert_eq!(pixels.as_ptr(), ptr);
    }

    #[test]
    fn frames_require_exactly_four_bytes_per_pixel() {
        for (width, height, len) in [(0, 1, 0), (1, 1, 3), (1, 1, 5), (u32::MAX, u32::MAX, 4)] {
            assert!(ImageFrame::from_bgra(width, height, vec![0; len], Duration::ZERO).is_err());
        }
    }

    #[cfg(all(unix, target_os = "linux", test))]
    fn test_dmabuf_fd() -> DmabufFd {
        use std::os::unix::io::FromRawFd;
        // SAFETY: libc::open returns a valid fd on success, checked below.
        let raw = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY) };
        assert!(raw >= 0);
        DmabufFd::new(unsafe { std::os::unix::io::OwnedFd::from_raw_fd(raw) })
    }

    #[cfg(all(unix, target_os = "linux", test))]
    #[test]
    fn dmabuf_image_validates_and_reports_size() {
        let image = DmabufImage::single_plane(
            test_dmabuf_fd(),
            4,
            2,
            DmabufFormat::Xrgb8888,
            16,
            0, // DRM_FORMAT_MOD_LINEAR
            None,
        );
        let render = RenderImage::from_dmabuf(image).unwrap();
        assert!(render.is_dmabuf());
        assert_eq!(render.frame_count(), 1);
        assert_eq!(render.size(0), size(DevicePixels(4), DevicePixels(2)));
        assert_eq!(render.size(1), Size::default());
        assert!(render.as_bytes(0).is_none());
    }

    #[cfg(all(unix, target_os = "linux", test))]
    #[test]
    fn dmabuf_image_rejects_bad_geometry() {
        let make = |width, stride, modifier| {
            DmabufImage::single_plane(
                test_dmabuf_fd(),
                width,
                2,
                DmabufFormat::Argb8888,
                stride,
                modifier,
                None,
            )
        };
        assert!(matches!(
            RenderImage::from_dmabuf(make(0, 16, 0)),
            Err(DmabufImportError::ZeroSize)
        ));
        assert!(matches!(
            RenderImage::from_dmabuf(make(4, 15, 0)),
            Err(DmabufImportError::StrideTooSmall { .. })
        ));
        assert!(matches!(
            RenderImage::from_dmabuf(make(4, 16, u64::MAX)),
            Err(DmabufImportError::InvalidModifier)
        ));
        assert!(matches!(
            RenderImage::from_dmabuf(DmabufImage {
                width: 4,
                height: 2,
                format: DmabufFormat::Argb8888,
                planes: vec![],
                modifier: 0,
                fence: None,
            }),
            Err(DmabufImportError::NoPlanes)
        ));
    }

    #[test]
    fn empty_render_image_does_not_panic() {
        let image = RenderImage::from_frames([]);
        assert_eq!(image.frame_count(), 0);
        assert_eq!(image.size(0), Size::default());
        assert_eq!(image.as_bytes(0), None);
        assert_eq!(image.render_size(0), Size::default());
        assert_eq!(image.frame_duration(0), Duration::from_millis(100));
        let _ = format!("{image:?}");
    }
}
