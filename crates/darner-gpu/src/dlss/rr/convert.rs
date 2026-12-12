//! Title material and reflection guides for Ray Reconstruction.
//! The conversion reads diffuse albedo through the G-buffer sRGB view, decodes world-space
//! octahedral normals and gloss, and evaluates specular albedo from F0 and the view ray.
//! Each evaluation reads the trace distance for the matching primary surface and camera.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{Map, Normals, Roughness, Specular};

/// The state the textures rest in and Streamline is told: shader resource for every stage.
pub(super) const STATE: u32 = 0xc0;

/// Diagnostic fallback for a capture with the title camera disabled.
pub(super) const NOV: f32 = 0.5;

/// The diffuse albedo a texel no G-buffer shader wrote gets (the sky), as NVIDIA's guide asks
/// for it there; its specular albedo, normal and roughness are zero. The shader takes the number
/// from here ([`Kinds::defines`]).
pub(super) const UNWRITTEN: f32 = 0.5;

/// The format of the three textures.
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

const HIT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;

/// Threads a group takes on each side.
const GROUP: u32 = 8;

/// How the inputs are read: the shader is compiled for one map ([`Kinds::defines`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kinds {
    pub oct24: bool,
    /// The channel roughness is in (0 red, 3 alpha).
    pub rough_channel: u32,
    pub gloss: bool,
    /// 0: specular albedo as it is; 1: linear F0; 2: F0 as `x²(2 - x²)`.
    pub specular: u32,
}

impl Kinds {
    pub(super) fn of(map: &Map) -> Kinds {
        Kinds {
            oct24: map.normals_kind == Normals::Oct24,
            rough_channel: if map.roughness == Roughness::Packed { 3 } else { 0 },
            gloss: matches!(map.roughness, Roughness::Gloss(_)),
            specular: match map.specular_kind {
                Specular::Albedo => 0,
                Specular::F0 => 1,
                Specular::F0Squared => 2,
            },
        }
    }

    fn defines(&self) -> String {
        format!(
            "#define OCT24 {}\n#define ROUGH_CHANNEL {}\n#define GLOSS {}\n#define SPECULAR {}\n#define UNWRITTEN {UNWRITTEN:?}\n",
            u32::from(self.oct24),
            self.rough_channel,
            u32::from(self.gloss),
            self.specular
        )
    }
}

/// The pass; the `#define`s of [`Kinds`] go in front. `EnvBRDFApprox2` is NVIDIA's (guide 4.2.1,
/// after Ray Tracing Gems, chapter 32), unchanged.
///
/// The constants are not named `Pass`: to the system's compiler that is a word of its own in
/// any case of letters (the effect files' `pass`), "error X3000: syntax error: unexpected token
/// 'Pass'", and the pass was made only where DXC was found to compile it instead
/// (`crate::hlsl`: where `DARNER_DXC` says, or beside the Windows SDK's `dxil.dll`), so not on
/// a PC without that SDK: Ray Reconstruction then never had its guides.
const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=20, b0), DescriptorTable(SRV(t0, numDescriptors=9), UAV(u0, numDescriptors=4))"
cbuffer Constants : register(b0) {
    uint width;
    uint height;
    float nov;
    uint camera;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    uint hit;
    float depth_scale;
    float depth_bias;
    float2 jitter;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> rough_in : register(t2);
Texture2D<float4> specular_in : register(t3);
Texture2D<float2> hit_in : register(t4);
Texture2D<uint> owner_in : register(t5);
Texture2D<float> depth_in : register(t6);
Buffer<uint> tile_stamp : register(t7);
Buffer<uint> present_stamp : register(t8);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);

// Title G-buffer normal: x in the upper and y in the lower 12 bits of g | b << 8 | a << 16,
// each q / 2047.5 - 1, folded as an octahedron (its lighting reads it so).
float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)((p >> 12) & 0xfff), (float)(p & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return n;
}

float3 EnvBRDFApprox2(float3 SpecularColor, float alpha, float NoV) {
    NoV = abs(NoV);
    float4 X;
    X.x = 1.f;
    X.y = NoV;
    X.z = NoV * NoV;
    X.w = NoV * X.z;
    float4 Y;
    Y.x = 1.f;
    Y.y = alpha;
    Y.z = alpha * alpha;
    Y.w = alpha * Y.z;
    float2x2 M1 = float2x2(0.99044f, -1.28514f, 1.29678f, -0.755907f);
    float3x3 M2 = float3x3(1.f, 2.92338f, 59.4188f, 20.3225f, -27.0302f, 222.592f, 121.563f, 626.13f, 316.627f);
    float2x2 M3 = float2x2(0.0365463f, 3.32707f, 9.0632f, -9.04756f);
    float3x3 M4 = float3x3(1.f, 3.59685f, -1.36772f, 9.04401f, -16.3174f, 9.22949f, 5.56589f, 19.7886f, -20.2123f);
    float bias = dot(mul(M1, X.xy), Y.xy) * rcp(dot(mul(M2, X.xyw), Y.xyw));
    float scale = dot(mul(M3, X.xy), Y.xy) * rcp(dot(mul(M4, X.xzw), Y.xyw));
    bias *= saturate(SpecularColor.g * 50);
    return mad(SpecularColor, max(0, scale), max(0, bias));
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) {
        return;
    }
    float4 normal_texel = normals_in[id.xy];
    float3 albedo = albedo_in[id.xy].rgb;
    float3 specular = specular_in[id.xy].rgb;
    // A texel no G-buffer shader wrote (the sky; the targets are cleared to zero): the values
    // NVIDIA asks for there, not what zero decodes to.
    if (!any(normal_texel.rgb) && !any(albedo) && !any(specular)) {
        albedo_out[id.xy] = float4(UNWRITTEN, UNWRITTEN, UNWRITTEN, 1.0);
        specular_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        normals_out[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        hit_out[id.xy] = 65504.0;
        return;
    }
#if OCT24
    float3 n = oct24(normal_texel.gba);
#else
    float3 n = normal_texel.rgb;
#endif
    float length_squared = dot(n, n);
    n = length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    // N·V: the pixel's view ray from the title's camera (its axes in world space, the view
    // looking down -z, and the projection's scales), which needs no depth; `nov` without it.
    float n_dot_v = nov;
    if (camera != 0) {
        float2 ndc = float2(((float)id.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)id.y + 0.5) / height * 2.0);
        float3 ray = normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
        n_dot_v = saturate(dot(n, -ray));
    }
    float depth_tol = 0.01 / max(n_dot_v, 0.1);
    float hit_distance = 0.0;
    if (hit != 0 && length_squared > 1e-12 && tile_stamp[1] == 1 && tile_stamp[0] == present_stamp[0]
            && all(abs(float2(asfloat(tile_stamp[2]), asfloat(tile_stamp[3])) - jitter) < 0.015)) {
        const int2 offsets[9] = {int2(0, 0), int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
                                 int2(-1, -1), int2(-1, 1), int2(1, -1), int2(1, 1)};
        uint2 grid;
        hit_in.GetDimensions(grid.x, grid.y);
        bool full = all(grid == uint2(width, height));
        float z = depth_scale / (depth_in[id.xy] + depth_bias);
        float best = 32.0;
        uint limit = 9u;
        [loop]
        for (uint i = 0; i < limit && isfinite(z) && z > 0.0; ++i) {
            int2 sample_pos = (full ? int2(id.xy) : int2(id.xy / 2)) + offsets[i];
            if (any(sample_pos < 0) || any(sample_pos >= int2(grid))) {
                continue;
            }
            float distance = hit_in[sample_pos].x;
            uint packed_owner = owner_in[sample_pos];
            uint2 owner = full ? uint2(sample_pos) : uint2(sample_pos * 2) + ((packed_owner >> uint2(24, 25)) & 1);
            // Full grid with the title's own owners: a traced pixel stops at i == 0, a non-reflective
            // pixel stops immediately, and a budgeted ray (bit 29) searches its 3x3 neighbours on
            // the same surface so DLSS RR gets a valid hit distance instead of 0.
            bool budgeted_full = full && (hit & 2u) != 0
                && packed_owner != 0xffffffff && (packed_owner & 0xa0000000) == 0xa0000000;
            bool traced = full && (hit & 2u) != 0
                ? (packed_owner & 0x80000000) != 0 && (packed_owner & 0x20000000) == 0 && packed_owner != 0xffffffff
                : (packed_owner & 0x20000000) == 0;
            if (full && i == 0 && !traced && !budgeted_full) {
                break;
            }
            // The title stores -1 for a ray that left the scene: the reflection is of the far environment.
            bool far_hit = traced && full && (hit & 2u) != 0 && distance < 0.0;
            if (far_hit && i == 0) {
                hit_distance = 65504.0;
                break;
            }
            if (!traced || any(owner >= uint2(width, height))
                    || (!far_hit && (!isfinite(distance) || distance <= 0.0 || distance >= 65504.0))) {
                continue;
            }
            float2 delta = float2(owner) - float2(id.xy);
            float separation = dot(delta, delta);
            float owner_z = depth_scale / (depth_in[owner] + depth_bias);
            if (separation >= best || !isfinite(owner_z) || owner_z <= 0.0
                    || abs(z - owner_z) > depth_tol * min(z, owner_z)) {
                continue;
            }
            float4 owner_texel = normals_in[owner];
#if OCT24
            float3 owner_n = oct24(owner_texel.gba);
#else
            float3 owner_n = owner_texel.rgb;
#endif
            float owner_length = dot(owner_n, owner_n);
            if (any(owner_texel.rgb) && owner_length > 1e-12 && dot(n, owner_n) > 0.95 * sqrt(owner_length)) {
                hit_distance = far_hit ? 65504.0 : distance;
                best = separation;
                if (i == 0) {
                    break;
                }
            }
        }
    }
    hit_out[id.xy] = hit_distance;
    float roughness = saturate(rough_in[id.xy][ROUGH_CHANNEL]);
#if GLOSS
    roughness = 1.0 - roughness;
#endif
#if SPECULAR == 2
    float3 x2 = specular * specular;
    specular = x2 * (2.0 - x2);
#endif
#if SPECULAR != 0
    specular = EnvBRDFApprox2(specular, roughness * roughness, n_dot_v);
#endif
    albedo_out[id.xy] = float4(albedo, 1.0);
    specular_out[id.xy] = float4(specular, 1.0);
    normals_out[id.xy] = float4(n, roughness);
}
"#;

/// The pass's root signature and pipeline for one [`Kinds`].
struct Made {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: made once, then only handed by reference to `SetComputeRootSignature` and
// `SetPipelineState` while recording; both objects are immutable once made.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

impl Made {
    fn new(device: &ID3D12Device, kinds: Kinds) -> windows::core::Result<Made> {
        let source = format!("{}{SOURCE}", kinds.defines());
        let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))?;
        let bytes = code.as_slice();
        // SAFETY: the blob's own bytes; its root signature is inside it.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let pso: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
                ..Default::default()
            })?;
            Ok(Made { root, pso })
        }
    }
}

/// The pass for the run's map (one map a run: `super::map` is read once).
fn made(device: &ID3D12Device, kinds: Kinds) -> Result<&'static Made, String> {
    static MADE: OnceLock<Result<(Kinds, Made), String>> = OnceLock::new();
    let made = MADE.get_or_init(|| {
        let made = Made::new(device, kinds).map(|m| (kinds, m)).map_err(|e| format!("not compiled or not made: {e}"));
        match &made {
            Ok(_) => tracing::info!(?kinds, "Ray Reconstruction: the pass that makes its guides of the G-buffer is ready"),
            Err(why) => tracing::warn!("Ray Reconstruction: the pass that makes its guides: {why}"),
        }
        made
    });
    match made {
        Ok((k, m)) if *k == kinds => Ok(m),
        Ok((k, _)) => Err(format!("made for {k:?}, asked for {kinds:?}")),
        Err(why) => Err(why.clone()),
    }
}

/// One of the title's textures the pass reads, and the format it was rendered with.
pub(super) struct Input {
    pub texture: ID3D12Resource,
    pub view_format: u32,
}

/// The format a shader view of `input` takes: the one it was rendered with when the texture is
/// typeless (an sRGB view of a typeless texture reads linear), else the texture's own.
pub(super) fn view_format(input: &Input) -> DXGI_FORMAT {
    // SAFETY: a live texture.
    let own = unsafe { input.texture.GetDesc() }.Format;
    if super::typeless(own.0 as u32) { DXGI_FORMAT(input.view_format as i32) } else { own }
}

/// Our four textures (albedo, specular albedo, normals with roughness, hit distance) at one
/// render size.
struct Targets {
    size: [u32; 2],
    textures: [ID3D12Resource; 4],
}

// SAFETY: the textures are only cloned (a reference count) under the mutex and recorded into
// lists; nothing changes them on the CPU.
unsafe impl Send for Targets {}

static TARGETS: Mutex<Option<Targets>> = Mutex::new(None);

pub(super) fn texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> windows::core::Result<ID3D12Resource> {
    let mut texture: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture of ours.
    unsafe {
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size[0]),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            },
            D3D12_RESOURCE_STATES(STATE as i32),
            None,
            &mut texture,
        )?;
    }
    texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

/// Our textures for `size`, made when there are none of it.
fn targets(device: &ID3D12Device, size: [u32; 2]) -> Result<[ID3D12Resource; 4], String> {
    let mut targets = TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = targets.as_ref()
        && t.size == size
    {
        return Ok(t.textures.clone());
    }
    let made = (|| {
        Ok::<_, windows::core::Error>([
            texture(device, size, FORMAT)?,
            texture(device, size, FORMAT)?,
            texture(device, size, FORMAT)?,
            texture(device, size, HIT_FORMAT)?,
        ])
    })()
        .map_err(|e| format!("its {}x{} textures were not made: {e}", size[0], size[1]))?;
    tracing::info!(?size, "Ray Reconstruction: textures for its guides made (3 x RGBA16F, R32F)");
    *targets = Some(Targets { size, textures: made.clone() });
    Ok(made)
}

/// A shader-visible heap with the material inputs, tile inputs and guide outputs.
pub(super) struct HitInputs {
    pub textures: [ID3D12Resource; 3],
    pub stamp: [ID3D12Resource; 2],
}

fn views(
    device: &ID3D12Device,
    inputs: &[Input; 4],
    hit: Option<&HitInputs>,
    outputs: &[ID3D12Resource; 4],
) -> Result<super::DescriptorSlice, String> {
    let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
    };
    const SRV_COUNT: usize = 9;
    let slice = super::alloc_descriptors(device, (SRV_COUNT + outputs.len()) as u32)?;
    // SAFETY: a disjoint slice in our shared ring, written before use; live textures; formats a view
    // of them may take (a typeless texture's own family, as the title rendered it).
    unsafe {
        for (i, input) in inputs.iter().enumerate() {
            device.CreateShaderResourceView(&input.texture, Some(&srv(view_format(input))), slice.at(i));
        }
        let depth_format = hit.map_or(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS, |h| match h.textures[2].GetDesc().Format {
            DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
            format => format,
        });
        for (i, format) in [DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT, depth_format].into_iter().enumerate() {
            device.CreateShaderResourceView(hit.map(|h| &h.textures[i]), Some(&srv(format)), slice.at(4 + i));
        }
        for i in 0..2 {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV {
                    NumElements: 4, ..Default::default()
                } },
            };
            device.CreateShaderResourceView(hit.map(|h| &h.stamp[i]), Some(&desc), slice.at(7 + i));
        }
        for (i, output) in outputs.iter().enumerate() {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: if i == 3 { HIT_FORMAT } else { FORMAT },
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV::default() },
            };
            device.CreateUnorderedAccessView(output, None, Some(&desc), slice.at(SRV_COUNT + i));
        }
        Ok(slice)
    }
}

/// The pass's constants, in the order of the shader's `Constants`: the size, [`NOV`], whether the
/// camera is known, the camera's right, up and back axes in world space (the rows of
/// `view_to_world`), the first two each followed by one of the projection's two scales, and
/// whether the reflections' hit distance is read.
fn constants(render: [u32; 2], view: Option<super::View>, hit: bool) -> [u32; 20] {
    let camera = view.filter(|v| v.scale[0] > 0.0 && v.scale[1] > 0.0);
    let mut words = [0; 20];
    words[..4].copy_from_slice(&[render[0], render[1], NOV.to_bits(), u32::from(camera.is_some())]);
    if let Some(v) = camera {
        for (row, axis) in v.view_to_world.iter().take(3).enumerate() {
            words[4 + row * 4..7 + row * 4].copy_from_slice(&[axis[0], axis[1], axis[2]].map(f32::to_bits));
        }
        (words[7], words[11]) = (v.scale[0].to_bits(), v.scale[1].to_bits());
        words[15] = u32::from(hit);
        words[16] = v.projection[3][2].to_bits();
        words[17] = v.projection[2][2].to_bits();
    }
    words
}

/// Records the pass into `list`: our textures to unordered access, the dispatch over the size
/// in `constants`, and back to [`STATE`].
///
/// # Safety
/// `list` is open; `heap` holds the views of [`views`] for `outputs`, all alive until the list
/// has run; the inputs are in a state a compute shader reads.
unsafe fn encode(list: &ID3D12GraphicsCommandList, made: &Made, slice: &super::DescriptorSlice, outputs: &[ID3D12Resource; 4], constants: &[u32; 20], hit: Option<&HitInputs>) {
    let rest = D3D12_RESOURCE_STATES(STATE as i32);
    let to = |from, to| outputs.each_ref().map(|t| crate::host::transition(t, from, to));
    // SAFETY: as the caller promises.
    unsafe {
        let common = D3D12_RESOURCE_STATE_COMMON;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let before = to(rest, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        if let Some(hit) = hit {
            let [a, b] = hit.stamp.each_ref().map(|buffer| crate::host::transition(buffer, common, read));
            let [c, d, e, f] = before;
            list.ResourceBarrier(&[a, b, c, d, e, f]);
        } else {
            list.ResourceBarrier(&before);
        }
        list.SetDescriptorHeaps(&[Some(slice.heap.clone())]);
        list.SetComputeRootSignature(&made.root);
        list.SetPipelineState(&made.pso);
        list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
        list.SetComputeRootDescriptorTable(1, slice.gpu_handle());
        list.Dispatch(constants[0].div_ceil(GROUP), constants[1].div_ceil(GROUP), 1);
        let after = to(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, rest);
        if let Some(hit) = hit {
            let [a, b, c, d] = after;
            let [e, f] = hit.stamp.each_ref().map(|buffer| crate::host::transition(buffer, read, common));
            list.ResourceBarrier(&[a, b, c, d, e, f]);
        } else {
            list.ResourceBarrier(&after);
        }
    }
}

/// The pass recorded into `host` for a `render`-sized upscaling: albedo, specular albedo,
/// normals with roughness and the reflections' hit distance in [`STATE`].
pub(super) fn record(
    host: &crate::host::HostList,
    render: [u32; 2],
    jitter: [f32; 2],
    kinds: Kinds,
    inputs: &[Input; 4],
    hit: Option<&HitInputs>,
    view: Option<super::View>,
) -> Result<[ID3D12Resource; 4], String> {
    let device = &crate::host::host().ok_or("no host device")?.device;
    let made = made(device, kinds)?;
    let outputs = targets(device, render)?;
    let slice = views(device, inputs, hit, &outputs).map_err(|e| format!("its views were not made: {e}"))?;
    let mut constants = constants(render, view, hit.is_some());
    if constants[15] != 0 && crate::draw::DIRECT_REFLECTION_OWNERS.load(std::sync::atomic::Ordering::Relaxed) {
        constants[15] |= 2;
    }
    constants[18..20].copy_from_slice(&jitter.map(f32::to_bits));
    // SAFETY: the list is open (the upscaling records into it); the shared ring lives for the
    // process and the textures are kept below; `super::gather` moved inputs to shader-resource state.
    unsafe { encode(&host.list, made, &slice, &outputs, &constants, hit) };
    if let Some(hit) = hit {
        host.keep_resources(&hit.stamp);
    }
    host.keep_resources(&outputs);
    Ok(outputs)
}

/// Whether the pass takes a texel as one no G-buffer shader wrote: the colours of its albedo,
/// normal and specular slots are all zero (the CPU's reading of the shader, for the tests).
#[cfg(test)]
pub(super) fn unwritten(albedo_texel: [u8; 4], normal_texel: [u8; 4], specular_texel: [u8; 4]) -> bool {
    [albedo_texel, normal_texel, specular_texel].iter().all(|t| t[..3] == [0, 0, 0])
}

/// What the pass makes of one texel that is not [`unwritten`]: the CPU's reading of the
/// shader, for the tests.
#[cfg(test)]
pub(super) fn reference(kinds: Kinds, normal_texel: [u8; 4], rough_texel: [u8; 4], specular_texel: [u8; 4]) -> ([f32; 3], f32, [f32; 3]) {
    let f = |b: u8| f32::from(b) / 255.0;
    let n = if kinds.oct24 {
        let p = u32::from(normal_texel[1]) | u32::from(normal_texel[2]) << 8 | u32::from(normal_texel[3]) << 16;
        let mut n = [((p >> 12) & 0xfff) as f32 / 2047.5 - 1.0, (p & 0xfff) as f32 / 2047.5 - 1.0, 0.0];
        n[2] = 1.0 - n[0].abs() - n[1].abs();
        let t = (-n[2]).clamp(0.0, 1.0);
        for c in &mut n[..2] {
            *c -= if *c >= 0.0 { t } else { -t };
        }
        n
    } else {
        [f(normal_texel[0]), f(normal_texel[1]), f(normal_texel[2])]
    };
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let n = if length > 1e-6 { n.map(|c| c / length) } else { [0.0, 0.0, 1.0] };
    let mut roughness = f(rough_texel[kinds.rough_channel as usize]);
    if kinds.gloss {
        roughness = 1.0 - roughness;
    }
    let mut specular = [0, 1, 2].map(|i| f(specular_texel[i]));
    if kinds.specular == 2 {
        specular = specular.map(|x| x * x * (2.0 - x * x));
    }
    if kinds.specular != 0 {
        specular = env_brdf_approx2(specular, roughness * roughness, NOV);
    }
    (n, roughness, specular)
}

/// NVIDIA's `EnvBRDFApprox2` on the CPU (the matrices as HLSL's `float2x2(a, b, c, d)`, rows
/// `(a, b)` and `(c, d)`; `mul(M, v)` is `M v`).
#[cfg(test)]
fn env_brdf_approx2(specular: [f32; 3], alpha: f32, nov: f32) -> [f32; 3] {
    let nov = nov.abs();
    let x = [1.0, nov, nov * nov, nov * nov * nov];
    let y = [1.0, alpha, alpha * alpha, alpha * alpha * alpha];
    let m1 = [[0.99044, -1.28514], [1.29678, -0.755907]];
    let m2 = [[1.0, 2.92338, 59.4188], [20.3225, -27.0302, 222.592], [121.563, 626.13, 316.627]];
    let m3 = [[0.0365463, 3.32707], [9.0632, -9.04756]];
    let m4 = [[1.0, 3.59685, -1.36772], [9.04401, -16.3174, 9.22949], [5.56589, 19.7886, -20.2123]];
    let mul2 = |m: [[f32; 2]; 2], v: [f32; 2]| [m[0][0] * v[0] + m[0][1] * v[1], m[1][0] * v[0] + m[1][1] * v[1]];
    let mul3 = |m: [[f32; 3]; 3], v: [f32; 3]| [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2]);
    let dot2 = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
    let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut bias = dot2(mul2(m1, [x[0], x[1]]), [y[0], y[1]]) / dot3(mul3(m2, [x[0], x[1], x[3]]), [y[0], y[1], y[3]]);
    let scale = dot2(mul2(m3, [x[0], x[1]]), [y[0], y[1]]) / dot3(mul3(m4, [x[0], x[2], x[3]]), [y[0], y[1], y[3]]);
    bias *= (specular[1] * 50.0).clamp(0.0, 1.0);
    specular.map(|s| s * scale.max(0.0) + bias.max(0.0))
}

/// Title G-buffer export of a normal, as its deferred pixel shaders do it: the
/// octahedral encoding of `n` packed as `x << 12 | y` in 24 bits, `q = trunc(v * 2047.5 + 2047.5)`,
/// into the green, blue and alpha bytes; red is `gloss`.
#[cfg(test)]
pub(super) fn encode_like_the_title(n: [f32; 3], gloss: u8) -> [u8; 4] {
    let l1 = n[0].abs() + n[1].abs() + n[2].abs();
    let folded = (-n[2] / l1).clamp(0.0, 1.0);
    let oct = |c: f32| {
        let v = c / l1;
        v + if v >= 0.0 { folded } else { -folded }
    };
    let q = |v: f32| (v * 2047.5 + 2047.5) as u32;
    let p = q(oct(n[0])) << 12 | q(oct(n[1]));
    [gloss, (p & 0xff) as u8, (p >> 8 & 0xff) as u8, (p >> 16 & 0xff) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: Kinds = Kinds { oct24: true, rough_channel: 0, gloss: true, specular: 2 };

    /// The camera's axes and scales land where the shader's `Constants` reads them; a camera
    /// without scales is no camera, and `N·V` stays [`NOV`].
    #[test]
    fn the_camera_goes_to_the_shaders_constants() {
        let axes = [[0.6479, 0.7617, 0.0, 0.0], [0.0192, -0.0164, 0.9997, 0.0], [0.7615, -0.6477, -0.0252, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let view = super::super::View {
            world_to_view: axes, view_to_world: axes, position: [0.0; 3], scale: [1.357656, 2.4136107],
            jitter: [0.0; 2], projection: super::super::IDENTITY, inverse_projection: super::super::IDENTITY,
        };
        let words = constants([1920, 1080], Some(view), true).map(f32::from_bits);
        assert_eq!(constants([1920, 1080], Some(view), true)[..4], [1920, 1080, NOV.to_bits(), 1]);
        assert_eq!(constants([1920, 1080], Some(view), true)[15], 1);
        assert_eq!(words[4..8], [0.6479, 0.7617, 0.0, 1.357656]);
        assert_eq!(words[8..12], [0.0192, -0.0164, 0.9997, 2.4136107]);
        assert_eq!(words[12..15], [0.7615, -0.6477, -0.0252]);
        let flat = super::super::View { scale: [0.0, 2.4], ..view };
        assert_eq!(constants([1920, 1080], Some(flat), false)[3], 0);
        assert_eq!(constants([1920, 1080], None, false)[..3], [1920, 1080, NOV.to_bits()]);
        assert!(constants([1920, 1080], None, false)[3..].iter().all(|&word| word == 0));
    }

    fn normalized(n: [f32; 3]) -> [f32; 3] {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|c| c / l)
    }

    /// The title's encoding read back as the pass reads it gives the normal again, in every
    /// octant (both halves of the octahedron), to the 12 bits' precision.
    #[test]
    fn the_titles_24_bit_normals_decode_to_what_was_encoded() {
        let mut worst = 0f32;
        for &x in &[-0.9f32, -0.4, -0.05, 0.0, 0.3, 0.8] {
            for &y in &[-0.7f32, -0.2, 0.0, 0.1, 0.6] {
                for &z in &[-0.9f32, -0.3, 0.0, 0.2, 0.95] {
                    if x == 0.0 && y == 0.0 && z == 0.0 {
                        continue;
                    }
                    let n = normalized([x, y, z]);
                    let texel = encode_like_the_title(n, 200);
                    let (decoded, roughness, _) = reference(TITLE, texel, texel, [36, 36, 36, 0]);
                    let error = (0..3).map(|i| (decoded[i] - n[i]).abs()).fold(0.0, f32::max);
                    worst = worst.max(error);
                    assert!((roughness - (1.0 - 200.0 / 255.0)).abs() < 1e-6);
                }
            }
        }
        assert!(worst < 2e-3, "worst component error {worst}");
    }

    /// F0 as the title stores it: a dielectric's 0.04 is the 0.14 the pictures showed, and the
    /// specular albedo NVIDIA's function makes of it is near F0 for a smooth surface.
    #[test]
    fn stored_f0_decodes_and_becomes_specular_albedo() {
        let x = ((1.0f32 - (1.0f32 - 0.04).sqrt()).sqrt() * 255.0).round() as u8;
        assert_eq!(x, 36, "0.04 is stored as {x} of 255 (0.14)");
        let only_f0 = Kinds { specular: 2, ..TITLE };
        let f0 = {
            let v = f32::from(x) / 255.0;
            v * v * (2.0 - v * v)
        };
        assert!((f0 - 0.04).abs() < 0.003, "{f0}");
        // Smooth (gloss 255): roughness 0.
        let (_, roughness, specular) = reference(only_f0, [255, 0, 0, 0], [255, 0, 0, 0], [x, x, x, 0]);
        assert_eq!(roughness, 0.0);
        assert!(specular.iter().all(|&s| s > 0.03 && s < 0.08), "{specular:?}");
        // Metal-like F0 near one stays near one.
        let (_, _, metal) = reference(only_f0, [255, 0, 0, 0], [255, 0, 0, 0], [250, 250, 250, 0]);
        assert!(metal.iter().all(|&s| s > 0.9), "{metal:?}");
        // Specular albedo as it is: passed through.
        let (_, _, plain) = reference(Kinds { specular: 0, ..TITLE }, [0; 4], [0; 4], [51, 102, 153, 0]);
        assert_eq!(plain, [0.2, 0.4, 0.6]);
    }

    #[test]
    fn the_shader_gets_the_maps_defines() {
        let map = Map::parse(super::super::BUILT_IN).unwrap();
        let kinds = Kinds::of(&map);
        assert_eq!(kinds, TITLE);
        assert_eq!(
            kinds.defines(),
            "#define OCT24 1\n#define ROUGH_CHANNEL 0\n#define GLOSS 1\n#define SPECULAR 2\n#define UNWRITTEN 0.5\n"
        );
        let packed = Kinds::of(&Map::parse("pass:29/10,albedo:0,specular:0f0,normals:1,roughness:1a").unwrap());
        assert_eq!(packed, Kinds { oct24: false, rough_channel: 3, gloss: false, specular: 1 });
    }

    #[cfg(windows)]
    #[test]
    fn the_systems_compiler_takes_the_pass_for_every_kind() {
        for oct24 in [false, true] {
            for (rough_channel, gloss) in [(0, false), (0, true), (3, false)] {
                for specular in 0..3 {
                    let kinds = Kinds { oct24, rough_channel, gloss, specular };
                    let source = format!("{}{SOURCE}", kinds.defines());
                    let code = super::super::compile_cs(&source, "main")
                        .unwrap_or_else(|e| panic!("{kinds:?}: {e}"));
                    assert!(!code.is_empty());
                }
            }
        }
    }

    /// The sky is what all three slots left at zero: black geometry has its normal and gloss
    /// (straight down is `0xfff` twice in the title's encoding, not zero), a texel written by a
    /// pass without the F0 slot has them too, and the alpha channels are not asked.
    #[test]
    fn only_a_texel_zero_in_all_three_slots_is_unwritten() {
        assert!(unwritten([0; 4], [0; 4], [0; 4]));
        assert!(unwritten([0, 0, 0, 255], [0, 0, 0, 255], [0, 0, 0, 255]), "alpha is not asked");
        let down = encode_like_the_title([0.0, 0.0, -1.0], 0);
        assert_eq!(down, [0, 0xff, 0xff, 0xff]);
        assert!(!unwritten([0; 4], down, [0; 4]), "black, rough geometry facing down");
        assert!(!unwritten([0; 4], [0, 28, 11, 0], [0; 4]), "a texel of frame 9446 without albedo and F0");
        assert!(!unwritten([1, 0, 0, 0], [0; 4], [0; 4]));
        assert!(!unwritten([0; 4], [0; 4], [0, 0, 24, 0]));
        assert!(!unwritten([0; 4], [7, 0, 0, 0], [0; 4]), "gloss alone");
    }
}
