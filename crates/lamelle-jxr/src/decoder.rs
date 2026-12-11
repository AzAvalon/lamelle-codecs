//! The decoder: headers, then pixels into the caller's buffer.

use crate::error::{Error, Result};
use crate::header::{Header, Parsed, SampleType, parse};
use crate::native::{
    CpuCapabilities, CpuDecodeWorkspace, decode_cpu_into_with_workspace, prepare_output_format,
    prepare_plan,
};
use crate::options::{DecodeOptions, PixelFormat, Scale};
use crate::types::{
    AlphaHandling, ChannelLayout, DecodeLimits, DecodeRequest, DecodeScale, DecodedSamplesMut,
    PreparedPlan,
};

/// A JPEG XR decoder. It keeps its working memory from one decode to the next: decoding many
/// tiles with one `Decoder` allocates little after the first. It never starts a thread: tiles
/// are independent, so a caller decodes them in parallel with one `Decoder` per thread.
#[derive(Debug, Default)]
pub struct Decoder {
    workspace: CpuDecodeWorkspace,
    /// Rows decoded here when the caller's rows are not contiguous.
    scratch8: Vec<u8>,
    scratch16: Vec<u16>,
}

/// What a decode wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    /// Width of the decoded picture (after scale and region).
    pub width: u32,
    /// Height of the decoded picture.
    pub height: u32,
    /// Channels of each pixel.
    pub channels: usize,
}

/// The output buffer of a decode.
enum Out<'a> {
    U8(&'a mut [u8]),
    U16(&'a mut [u16]),
}

impl Decoder {
    /// A decoder with no working memory yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the headers of `data` ([`crate::read_header`]).
    pub fn read_header(&self, data: &[u8]) -> Result<Header> {
        crate::read_header(data)
    }

    /// The size of the picture that `options` gives of `data`, and channels of each pixel.
    pub fn output_size(&self, data: &[u8], options: &DecodeOptions) -> Result<Decoded> {
        let parsed = parse(data)?;
        let (_, plan) = request_and_plan(data, &parsed, options, SampleType::U8, true)?;
        output_of(&parsed.header, &plan, options)
    }

    /// Decodes `data`, an image of 8-bit unsigned samples, into `out`: rows `stride` bytes
    /// apart, each `width * channels` bytes long ([`Self::output_size`]). The bytes between
    /// rows are left as they are.
    pub fn decode_into(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u8],
        stride: usize,
    ) -> Result<Decoded> {
        self.decode(data, options, Out::U8(out), stride)
    }

    /// [`Self::decode_into`] for images of 9 to 16 bits a sample (BGR48, Gray16). `stride`
    /// counts samples.
    pub fn decode_into_u16(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u16],
        stride: usize,
    ) -> Result<Decoded> {
        self.decode(data, options, Out::U16(out), stride)
    }

    fn decode(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: Out<'_>,
        stride: usize,
    ) -> Result<Decoded> {
        let parsed = parse(data)?;
        let sample = match out {
            Out::U8(_) => SampleType::U8,
            Out::U16(_) => SampleType::U16,
        };
        let (request, plan) = request_and_plan(data, &parsed, options, sample, false)?;
        let decoded = output_of(&parsed.header, &plan, options)?;
        let row = usize::try_from(decoded.width)
            .ok()
            .and_then(|width| width.checked_mul(decoded.channels))
            .ok_or(Error::Overflow)?;
        let rows = usize::try_from(decoded.height).map_err(|_| Error::Overflow)?;
        if stride < row {
            return Err(Error::InvalidBufferSize);
        }
        let need = rows
            .checked_sub(1)
            .map_or(Some(0), |last| last.checked_mul(stride)?.checked_add(row))
            .ok_or(Error::Overflow)?;
        let total = row.checked_mul(rows).ok_or(Error::Overflow)?;
        let cpu = CpuCapabilities::detect().on_calling_thread();
        let Self {
            workspace,
            scratch8,
            scratch16,
        } = self;
        match out {
            Out::U8(out) => {
                let out = out.get_mut(..need).ok_or(Error::InvalidBufferSize)?;
                if stride == row {
                    decode_cpu_into_with_workspace(
                        data,
                        &parsed.codestream,
                        &plan,
                        &request,
                        cpu,
                        workspace,
                        DecodedSamplesMut::U8(out),
                    )?;
                } else {
                    resize(scratch8, total)?;
                    decode_cpu_into_with_workspace(
                        data,
                        &parsed.codestream,
                        &plan,
                        &request,
                        cpu,
                        workspace,
                        DecodedSamplesMut::U8(scratch8),
                    )?;
                    copy_rows(scratch8, out, row, stride);
                }
            }
            Out::U16(out) => {
                let out = out.get_mut(..need).ok_or(Error::InvalidBufferSize)?;
                if stride == row {
                    decode_cpu_into_with_workspace(
                        data,
                        &parsed.codestream,
                        &plan,
                        &request,
                        cpu,
                        workspace,
                        DecodedSamplesMut::U16(out),
                    )?;
                } else {
                    resize(scratch16, total)?;
                    decode_cpu_into_with_workspace(
                        data,
                        &parsed.codestream,
                        &plan,
                        &request,
                        cpu,
                        workspace,
                        DecodedSamplesMut::U16(scratch16),
                    )?;
                    copy_rows(scratch16, out, row, stride);
                }
            }
        }
        Ok(decoded)
    }
}

fn resize<T: Copy + Default>(buffer: &mut Vec<T>, len: usize) -> Result<()> {
    buffer.clear();
    buffer.try_reserve(len)?;
    buffer.resize(len, T::default());
    Ok(())
}

fn copy_rows<T: Copy>(from: &[T], to: &mut [T], row: usize, stride: usize) {
    for (source, target) in from.chunks_exact(row).zip(to.chunks_mut(stride)) {
        if let Some(target) = target.get_mut(..row) {
            target.copy_from_slice(source);
        }
    }
}

/// The request of `options` for buffers of `sample`, and its plan.
fn request_and_plan(
    data: &[u8],
    parsed: &Parsed,
    options: &DecodeOptions,
    sample: SampleType,
    any_sample: bool,
) -> Result<(DecodeRequest, PreparedPlan)> {
    let header = &parsed.header;
    if header.sample == SampleType::Other {
        return Err(Error::Unsupported);
    }
    if !any_sample && header.sample != sample {
        return Err(Error::InvalidRequest);
    }
    let format = match options.format {
        PixelFormat::Native => header.format,
        other => other,
    };
    let layout = match format {
        PixelFormat::Gray | PixelFormat::Native => ChannelLayout::Luma,
        PixelFormat::GrayAlpha => ChannelLayout::LumaAlpha,
        PixelFormat::Rgb => ChannelLayout::Rgb,
        PixelFormat::Bgr => ChannelLayout::Bgr,
        PixelFormat::Rgba => ChannelLayout::Rgba,
        PixelFormat::Bgra => ChannelLayout::Bgra,
    };
    let output = match header.sample {
        SampleType::U16 => crate::types::PixelFormat::U16(layout),
        _ => crate::types::PixelFormat::U8(layout),
    };
    let alpha = if matches!(
        format,
        PixelFormat::GrayAlpha | PixelFormat::Rgba | PixelFormat::Bgra
    ) {
        AlphaHandling::Preserve
    } else {
        AlphaHandling::Drop
    };
    let scale = match options.scale {
        Scale::Full => DecodeScale::Full,
        Scale::Quarter => DecodeScale::Quarter,
        Scale::Sixteenth => DecodeScale::Sixteenth,
    };
    let memory = options.limits.max_memory;
    let limits = DecodeLimits {
        max_pixels: options.limits.max_pixels,
        max_coefficient_bytes: memory,
        max_host_allocation_bytes: memory,
        ..DecodeLimits::default()
    };
    let mut request = DecodeRequest::new(output)
        .with_alpha(alpha)
        .with_scale(scale);
    request.limits = limits;
    if let Some(region) = options.region {
        request = request.with_region(region.into());
    }
    let plan = prepare_plan(data.len(), &parsed.codestream, &request)?;
    // what the decode checks of the output, for `output_size` to refuse what it refuses
    prepare_output_format(&parsed.codestream, &plan, &request)?;
    Ok((request, plan))
}

fn output_of(header: &Header, plan: &PreparedPlan, options: &DecodeOptions) -> Result<Decoded> {
    let format = match options.format {
        PixelFormat::Native => header.format,
        other => other,
    };
    let region = plan.decoded_region;
    let (width, height) = match options.scale {
        Scale::Full => (region.w, region.h),
        _ => (region.w, region.h),
    };
    Ok(Decoded {
        width,
        height,
        channels: header.channels_of(format),
    })
}
