//! Optional denoising and sharpening in egui's OpenGL context.
//! Stream resolution: upload -> YUV-to-RGB -> optional clean-up.
//! Display resolution: ordinary filtering -> optional sharpening -> egui texture.
//! Texture row zero stays at the top, matching the decoded frame and egui.

use anyhow::{anyhow, bail, Result};
use eframe::glow::{self, HasContext};

use crate::stream::VideoFrame;

/// How the picture should look (from the settings).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Look {
    /// Clean up compression, with this strength (0 = light … 1 = strong).
    pub cleanup: Option<f32>,
    /// Sharpen by this much (0–1).
    pub sharpen: Option<f32>,
    /// Plain filtering is smooth (bilinear) rather than nearest-pixel.
    pub smooth: bool,
}

const VS: &str = r#"
out vec2 vUv;
void main() {
    // One triangle that covers the target; no vertex buffers needed.
    vec2 p = vec2(float((gl_VertexID & 1) << 2) - 1.0, float((gl_VertexID & 2) << 1) - 1.0);
    vUv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

/// NV12 (BT.709, limited range) → RGB.
const FS_CONVERT: &str = r#"
uniform sampler2D uY;
uniform sampler2D uC;
in vec2 vUv;
out vec4 o;
void main() {
    float y = (texture(uY, vUv).r - 16.0 / 255.0) * (255.0 / 219.0);
    // Chroma samples sit on the left edge of each pair of luma pixels, not between them:
    // a quarter chroma texel to the right lines them up.
    vec2 cs = vec2(textureSize(uC, 0));
    vec2 c = (texture(uC, vUv + vec2(0.25 / cs.x, 0.0)).rg - 128.0 / 255.0) * (255.0 / 224.0);
    o = vec4(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x, 1.0);
}
"#;

/// Clean up compression in one pass: a small edge-preserving denoise, block-edge softening and
/// gradient smoothing ("debanding") with dither.
const FS_CLEANUP: &str = r#"
uniform sampler2D uS;
uniform float uK;      // 0 light … 1 strong
uniform int uSeed;
in vec2 vUv;
out vec4 o;
const vec3 LW = vec3(0.2126, 0.7152, 0.0722);

vec3 tap(ivec2 p) {
    return texelFetch(uS, clamp(p, ivec2(0), textureSize(uS, 0) - 1), 0).rgb;
}

float rnd(ivec2 p, int salt) {
    uint h = uint(p.x) * 0x9E3779B1u ^ uint(p.y) * 0x85EBCA77u ^ uint(uSeed + salt) * 0xC2B2AE3Du;
    h ^= h >> 15; h *= 0x2C1B3C6Du;
    h ^= h >> 12; h *= 0x297A2D39u;
    h ^= h >> 15;
    return float(h) * (1.0 / 4294967296.0);
}

// The correction for one pixel next to a block boundary that runs across `dir`.
// `m` is the pixel's position inside its 8-pixel block along `dir`.
vec3 blockEdge(ivec2 p, ivec2 dir, int m) {
    if (m > 1 && m < 6) return vec3(0.0);
    // p0 | q0 are the two pixels at the boundary, p1 and q1 the ones behind them.
    ivec2 p0 = m >= 6 ? p + (7 - m) * dir : p - (m + 1) * dir;
    vec3 P1 = tap(p0 - dir), P0 = tap(p0), Q0 = tap(p0 + dir), Q1 = tap(p0 + 2 * dir);
    float step_ = abs(dot(Q0 - P0, LW));
    float inside = max(abs(dot(P0 - P1, LW)), abs(dot(Q1 - Q0, LW)));
    // A compression edge is a small step between two flat sides. A real edge is either a big
    // step or has detail next to it; those are left alone.
    float limit = mix(5.0, 9.0, uK) / 255.0;
    float w = (1.0 - smoothstep(0.6 * limit, limit, step_))
            * smoothstep(1.0, 2.0, step_ / (inside + 0.5 / 255.0));
    // Turn the step into a ramp over the four pixels.
    float amount = (m == 7 || m == 0) ? 0.375 : 0.125;
    float side = m >= 6 ? 1.0 : -1.0;
    return (Q0 - P0) * amount * side * w;
}

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    vec3 c = tap(p);
    float lc = dot(c, LW);

    // Denoise: average with the neighbours that have nearly the same brightness. Across an
    // edge (text, outlines) the weights fall to zero, so edges stay as they are.
    float sigma = mix(2.5, 4.5, uK) / 255.0;
    float inv = 1.0 / (2.0 * sigma * sigma);
    vec3 acc = c;
    float ws = 1.0;
    for (int j = -1; j <= 1; j++) {
        for (int i = -1; i <= 1; i++) {
            if (i == 0 && j == 0) continue;
            vec3 s = tap(p + ivec2(i, j));
            float d = dot(s, LW) - lc;
            float w = exp(-d * d * inv) * ((i != 0 && j != 0) ? 0.7 : 1.0);
            acc += s * w;
            ws += w;
        }
    }
    vec3 r = acc / ws;

    // Deblock: the encoder works in 8x8 blocks counted from the top-left corner.
    r += blockEdge(p, ivec2(1, 0), p.x & 7) + blockEdge(p, ivec2(0, 1), p.y & 7);

    // Deband: in flat areas (skies, dark gradients) replace the pixel by the average of four
    // points around it, at a random angle and distance so no pattern shows. Anything that
    // isn't flat (one of the four differs) is left alone.
    float radius = mix(10.0, 16.0, uK) * (0.5 + 0.5 * rnd(p, 1));
    float ang = 6.2831853 * rnd(p, 2);
    vec2 d = vec2(cos(ang), sin(ang)) * radius;
    ivec2 d0 = ivec2(round(d)), d1 = ivec2(round(vec2(-d.y, d.x)));
    vec3 s0 = tap(p + d0), s1 = tap(p - d0), s2 = tap(p + d1), s3 = tap(p - d1);
    vec3 spread = max(max(abs(s0 - r), abs(s1 - r)), max(abs(s2 - r), abs(s3 - r)));
    float limit = mix(1.6, 2.6, uK) / 255.0;
    float flat_ = 1.0 - smoothstep(0.7 * limit, limit, max(spread.r, max(spread.g, spread.b)));
    r = mix(r, (s0 + s1 + s2 + s3) * 0.25, flat_);
    // The smoothed value falls between two 8-bit levels: half a level of noise keeps the
    // average right instead of snapping back into bands.
    r += (rnd(p, 3) - 0.5) / 255.0 * flat_;

    o = vec4(r, 1.0);
}
"#;

/// Ordinary bilinear or nearest-pixel filtering.
const FS_RESAMPLE: &str = r#"
uniform sampler2D uS;
uniform vec2 uScale;
uniform int uMode; // 0 = bilinear, 2 = nearest
in vec2 vUv;
out vec4 o;
void main() {
    vec2 uv = vUv * uScale;
    vec3 c = uMode == 2
        ? texelFetch(uS, clamp(ivec2(uv * vec2(textureSize(uS, 0))), ivec2(0), textureSize(uS, 0) - 1), 0).rgb
        : texture(uS, uv).rgb;
    o = vec4(c, 1.0);
}
"#;

/// Sharpen at the picture's size on screen.
const FS_SHARPEN: &str = r#"
uniform sampler2D uS;
uniform vec2 uScale;
uniform float uAmount;
const vec3 LW = vec3(0.2126, 0.7152, 0.0722);
in vec2 vUv;
out vec4 o;
void main() {
    vec2 px = 1.0 / vec2(textureSize(uS, 0));
    vec2 top = uScale - 0.5 * px;
    vec2 uv = vUv * uScale;
    vec3 c = texture(uS, uv).rgb;
    float lc = dot(c, LW);
    float ln = dot(texture(uS, clamp(uv - vec2(0.0, px.y), vec2(0.0), top)).rgb, LW);
    float ls = dot(texture(uS, clamp(uv + vec2(0.0, px.y), vec2(0.0), top)).rgb, LW);
    float lw = dot(texture(uS, clamp(uv - vec2(px.x, 0.0), vec2(0.0), top)).rgb, LW);
    float le = dot(texture(uS, clamp(uv + vec2(px.x, 0.0), vec2(0.0), top)).rgb, LW);
    float lo = min(lc, min(min(ln, ls), min(lw, le)));
    float hi = max(lc, max(max(ln, ls), max(lw, le)));
    float contrast = hi - lo;
    // What the pixel has that its neighbours don't: the detail to bring out.
    float detail = lc - 0.25 * (ln + ls + lw + le);
    // The strength follows the local contrast: full on soft detail, backing off on edges
    // that are strong already (pushing those gives halos), and off in nearly flat areas
    // (there is only noise to bring out).
    float gain = 2.0 * uAmount * (1.0 - smoothstep(0.15, 0.55, contrast))
               * smoothstep(0.004, 0.03, contrast);
    // A little overshoot reads as crisp; more than that as a halo.
    float sharp = clamp(lc + detail * gain, lo - 0.15 * contrast, hi + 0.15 * contrast);
    // The same shift on all three channels: brightness changes, colours don't fringe.
    o = vec4(c + (sharp - lc), 1.0);
}
"#;

struct Program(glow::Program);

impl Program {
    fn new(gl: &glow::Context, header: &str, name: &str, parts: &[&str]) -> Result<Self> {
        unsafe {
            let program = gl.create_program().map_err(|e| anyhow!("{name}: {e}"))?;
            let fs: String = parts.concat();
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, fs.as_str())] {
                let s = gl.create_shader(kind).map_err(|e| anyhow!("{name}: {e}"))?;
                gl.shader_source(s, &format!("{header}{src}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    let log = gl.get_shader_info_log(s);
                    gl.delete_shader(s);
                    gl.delete_program(program);
                    bail!("shader '{name}' did not compile: {log}");
                }
                gl.attach_shader(program, s);
                shaders.push(s);
            }
            gl.link_program(program);
            let ok = gl.get_program_link_status(program);
            let log = if ok {
                String::new()
            } else {
                gl.get_program_info_log(program)
            };
            for s in shaders {
                gl.detach_shader(program, s);
                gl.delete_shader(s);
            }
            if !ok {
                gl.delete_program(program);
                bail!("shader '{name}' did not link: {log}");
            }
            Ok(Self(program))
        }
    }

    unsafe fn bind(&self, gl: &glow::Context) {
        gl.use_program(Some(self.0));
    }

    unsafe fn int(&self, gl: &glow::Context, name: &str, v: i32) {
        gl.uniform_1_i32(gl.get_uniform_location(self.0, name).as_ref(), v);
    }

    unsafe fn float(&self, gl: &glow::Context, name: &str, v: f32) {
        gl.uniform_1_f32(gl.get_uniform_location(self.0, name).as_ref(), v);
    }

    unsafe fn vec2(&self, gl: &glow::Context, name: &str, x: f32, y: f32) {
        gl.uniform_2_f32(gl.get_uniform_location(self.0, name).as_ref(), x, y);
    }

    unsafe fn texture(&self, gl: &glow::Context, name: &str, unit: u32, tex: glow::Texture) {
        gl.active_texture(glow::TEXTURE0 + unit);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        self.int(gl, name, unit as i32);
    }
}

/// Pixel format of a texture: (internal format, format, type).
type Format = (u32, u32, u32);
const R8: Format = (glow::R8, glow::RED, glow::UNSIGNED_BYTE);
const RG8: Format = (glow::RG8, glow::RG, glow::UNSIGNED_BYTE);
const RGBA8: Format = (glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE);

/// A texture, with a framebuffer when passes render into it.
struct Target {
    tex: glow::Texture,
    fbo: Option<glow::Framebuffer>,
    w: i32,
    h: i32,
}

impl Target {
    /// Make sure `slot` holds a `w`×`h` texture of this format. True when it was (re)made
    /// and so holds nothing yet. The texture object itself is kept across resizes (egui
    /// knows the output texture by its name).
    fn ensure(
        gl: &glow::Context,
        slot: &mut Option<Target>,
        (w, h): (i32, i32),
        format: Format,
        min_filter: u32,
        render: bool,
    ) -> Result<bool> {
        if slot.as_ref().is_some_and(|t| t.w == w && t.h == h) {
            return Ok(false);
        }
        unsafe {
            if slot.is_none() {
                let tex = gl.create_texture().map_err(|e| anyhow!("GL texture: {e}"))?;
                let fbo = if render {
                    Some(gl.create_framebuffer().map_err(|e| anyhow!("GL framebuffer: {e}"))?)
                } else {
                    None
                };
                *slot = Some(Target { tex, fbo, w: 0, h: 0 });
            }
            let t = slot.as_mut().unwrap();
            gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                format.0 as i32,
                w,
                h,
                0,
                format.1,
                format.2,
                glow::PixelUnpackData::Slice(None),
            );
            let mag = if min_filter == glow::NEAREST {
                glow::NEAREST
            } else {
                glow::LINEAR
            };
            for (p, v) in [
                (glow::TEXTURE_MIN_FILTER, min_filter),
                (glow::TEXTURE_MAG_FILTER, mag),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
            }
            (t.w, t.h) = (w, h);
            if let Some(fbo) = t.fbo {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(t.tex),
                    0,
                );
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    bail!("this graphics driver can't render to texture format {:#x}", format.0);
                }
            }
        }
        Ok(true)
    }

    unsafe fn upload(&self, gl: &glow::Context, format: Format, data: &[u8]) {
        gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D,
            0,
            0,
            0,
            self.w,
            self.h,
            format.1,
            format.2,
            glow::PixelUnpackData::Slice(Some(data)),
        );
    }

    /// Run the bound program over the whole target.
    unsafe fn draw(&self, gl: &glow::Context) {
        gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
        gl.viewport(0, 0, self.w, self.h);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }

    unsafe fn delete(self, gl: &glow::Context) {
        if let Some(f) = self.fbo {
            gl.delete_framebuffer(f);
        }
        gl.delete_texture(self.tex);
    }
}

/// One real frame on the GPU.
#[derive(Default)]
struct Slot {
    /// The frame in RGB, cleaned up if that is on.
    colour: Option<Target>,
    valid: bool,
}

/// GPU time of a group of passes, measured by the driver (desktop GL only).
struct Timer {
    query: Option<glow::Query>,
    waiting: bool,
    ms: f32,
}

/// Which group of passes a GPU time belongs to.
#[derive(Clone, Copy)]
enum Stage {
    Clean = 0,
    Output = 1,
}

pub struct Pipeline {
    vao: glow::VertexArray,
    convert: Program,
    cleanup: Program,
    resample: Program,
    sharpen: Program,
    /// Stream size.
    size: (i32, i32),
    y: Option<Target>,
    uv: Option<Target>,
    /// The converted (or uploaded RGBA) frame before clean-up.
    raw: Option<Target>,
    slot: Slot,
    /// The ordinarily scaled picture before sharpening.
    scaled: Option<Target>,
    out: Option<Target>,
    out_id: Option<egui::TextureId>,
    /// What `out` currently shows: (version, size, look).
    shown: Option<(u64, [u32; 2], Look)>,
    version: u64,
    seed: i32,
    timers: [Timer; 2],
}

impl Pipeline {
    /// Needs egui's GL context to be current (true inside `App::ui`).
    pub fn new(gl: &glow::Context) -> Result<Self> {
        let v = gl.version();
        let header = if v.is_embedded {
            if v.major < 3 {
                bail!("OpenGL ES {}.{} is too old (3.0 needed)", v.major, v.minor);
            }
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
        } else {
            if (v.major, v.minor) < (3, 3) {
                bail!("OpenGL {}.{} is too old (3.3 needed)", v.major, v.minor);
            }
            "#version 330 core\n"
        };
        let prog = |name: &str, parts: &[&str]| Program::new(gl, header, name, parts);
        let pipeline = Self {
            vao: unsafe { gl.create_vertex_array() }.map_err(|e| anyhow!("GL vertex array: {e}"))?,
            convert: prog("convert", &[FS_CONVERT])?,
            cleanup: prog("clean-up", &[FS_CLEANUP])?,
            resample: prog("resample", &[FS_RESAMPLE])?,
            sharpen: prog("sharpen", &[FS_SHARPEN])?,
            size: (0, 0),
            y: None,
            uv: None,
            raw: None,
            slot: Slot::default(),
            scaled: None,
            out: None,
            out_id: None,
            shown: None,
            version: 0,
            seed: 0,
            timers: std::array::from_fn(|_| Timer {
                query: if v.is_embedded {
                    None
                } else {
                    unsafe { gl.create_query() }.ok()
                },
                waiting: false,
                ms: 0.0,
            }),
        };
        log::info!(
            "picture pipeline ready (OpenGL{} {}.{}, {})",
            if v.is_embedded { " ES" } else { "" },
            v.major,
            v.minor,
            unsafe { gl.get_parameter_string(glow::RENDERER) }
        );
        Ok(pipeline)
    }

    /// Smoothed GPU time in milliseconds of (upload/clean-up, output).
    pub fn gpu_ms(&self) -> [f32; 2] {
        [self.timers[0].ms, self.timers[1].ms]
    }

    /// True once a frame has been taken in (there is something to present).
    pub fn has_picture(&self) -> bool {
        self.slot.valid
    }

    /// Changes whenever a frame is taken in.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Clear the last frame when a session or processing route changes.
    pub fn reset_history(&mut self) {
        self.slot.valid = false;
        self.shown = None;
    }

    unsafe fn begin(&mut self, gl: &glow::Context, stage: Stage) {
        // egui leaves these on from its own painting; the passes write whole targets.
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.bind_vertex_array(Some(self.vao));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        let t = &mut self.timers[stage as usize];
        if let Some(q) = t.query {
            if t.waiting {
                // (From an earlier UI frame, so the result is there: this doesn't stall.)
                let ns = gl.get_query_parameter_u32(q, glow::QUERY_RESULT);
                let ms = ns as f32 / 1e6;
                t.ms = if t.ms == 0.0 { ms } else { t.ms * 0.9 + ms * 0.1 };
            }
            gl.begin_query(glow::TIME_ELAPSED, q);
            t.waiting = true;
        }
    }

    unsafe fn end(&mut self, gl: &glow::Context, stage: Stage) {
        if self.timers[stage as usize].query.is_some() {
            gl.end_query(glow::TIME_ELAPSED);
        }
        // Back to what egui expects to find.
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_vertex_array(None);
        gl.use_program(None);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, None);
    }

    /// Take in the newest decoded frame: upload, convert, clean up.
    pub fn submit(
        &mut self,
        gl: &glow::Context,
        frame: &VideoFrame,
        cleanup: Option<f32>,
    ) -> Result<()> {
        let (w, h) = match frame {
            VideoFrame::Rgba(img) => (img.size[0] as i32, img.size[1] as i32),
            VideoFrame::Nv12 { width, height, .. } => (*width as i32, *height as i32),
        };
        if w < 16 || h < 16 {
            bail!("unsupported frame size {w}x{h}");
        }
        if (w, h) != self.size {
            self.size = (w, h);
            self.reset_history();
            log::info!("picture pipeline: {w}x{h} stream");
        }
        unsafe {
            self.begin(gl, Stage::Clean);
            let r = self.submit_passes(gl, frame, cleanup);
            self.end(gl, Stage::Clean);
            if let Err(e) = r {
                self.slot.valid = false;
                return Err(e);
            }
        }
        self.slot.valid = true;
        self.version += 1;
        Ok(())
    }

    unsafe fn submit_passes(
        &mut self,
        gl: &glow::Context,
        frame: &VideoFrame,
        cleanup: Option<f32>,
    ) -> Result<()> {
        let size = self.size;
        Target::ensure(gl, &mut self.slot.colour, size, RGBA8, glow::LINEAR, true)?;
        if cleanup.is_some() {
            Target::ensure(gl, &mut self.raw, size, RGBA8, glow::LINEAR, true)?;
        }
        // Where the frame goes before clean-up (straight into its slot when that is off).
        let first = if cleanup.is_some() {
            self.raw.as_ref().unwrap()
        } else {
            self.slot.colour.as_ref().unwrap()
        };
        match frame {
            VideoFrame::Rgba(img) => first.upload(gl, RGBA8, img.as_raw()),
            VideoFrame::Nv12 { data, .. } => {
                let (w, h) = (size.0 as usize, size.1 as usize);
                if w % 2 != 0 || h % 2 != 0 || data.len() < w * h * 3 / 2 {
                    bail!("unsupported NV12 frame ({w}x{h}, {} bytes)", data.len());
                }
                Target::ensure(gl, &mut self.y, size, R8, glow::NEAREST, false)?;
                Target::ensure(gl, &mut self.uv, (size.0 / 2, size.1 / 2), RG8, glow::LINEAR, false)?;
                let (y, uv) = (self.y.as_ref().unwrap(), self.uv.as_ref().unwrap());
                y.upload(gl, R8, &data[..w * h]);
                uv.upload(gl, RG8, &data[w * h..w * h * 3 / 2]);
                self.convert.bind(gl);
                self.convert.texture(gl, "uY", 0, y.tex);
                self.convert.texture(gl, "uC", 1, uv.tex);
                first.draw(gl);
            }
        }
        if let Some(k) = cleanup {
            self.seed = (self.seed + 1) & 0xffff;
            self.cleanup.bind(gl);
            self.cleanup.texture(gl, "uS", 0, self.raw.as_ref().unwrap().tex);
            self.cleanup.float(gl, "uK", k.clamp(0.0, 1.0));
            self.cleanup.int(gl, "uSeed", self.seed);
            self.slot.colour.as_ref().unwrap().draw(gl);
        }
        Ok(())
    }

    /// Scale the current real picture with ordinary filtering and optional sharpening.
    /// Reuse the registered output texture when frame, size and settings are unchanged.
    pub fn present(
        &mut self,
        gl: &glow::Context,
        frame: &mut eframe::Frame,
        target: [u32; 2],
        look: Look,
    ) -> Result<(egui::TextureId, egui::Vec2)> {
        let target = [target[0].clamp(16, 8192), target[1].clamp(16, 8192)];
        let key = (self.version, target, look);
        if let (Some(id), true) = (self.out_id, self.shown == Some(key)) {
            return Ok((id, egui::vec2(1.0, 1.0)));
        }
        let (tex, src_size) = match (&self.slot.colour, self.slot.valid) {
            (Some(t), true) => (t.tex, (t.w, t.h)),
            _ => bail!("no picture yet"),
        };
        let size = (target[0] as i32, target[1] as i32);
        unsafe {
            self.begin(gl, Stage::Output);
            let r = self.present_passes(gl, tex, src_size, size, look);
            self.end(gl, Stage::Output);
            r?;
        }
        let out = self.out.as_ref().unwrap();
        let id = *self
            .out_id
            .get_or_insert_with(|| frame.register_native_glow_texture(out.tex));
        self.shown = Some(key);
        Ok((id, egui::vec2(1.0, 1.0)))
    }

    unsafe fn present_passes(
        &mut self,
        gl: &glow::Context,
        tex: glow::Texture,
        src_size: (i32, i32),
        size: (i32, i32),
        look: Look,
    ) -> Result<()> {
        Target::ensure(gl, &mut self.out, size, RGBA8, glow::LINEAR, true)?;
        let resize = src_size != size;
        let scale = [1.0, 1.0];
        let mode = if resize && !look.smooth { 2 } else { 0 };
        let Some(amount) = look.sharpen else {
            let p = &self.resample;
            p.bind(gl);
            p.texture(gl, "uS", 0, tex);
            p.vec2(gl, "uScale", scale[0], scale[1]);
            p.int(gl, "uMode", mode);
            self.out.as_ref().unwrap().draw(gl);
            return Ok(());
        };
        // Sharpening works on screen pixels, so the picture is scaled first.
        let (tex, scale) = if resize {
            Target::ensure(gl, &mut self.scaled, size, RGBA8, glow::LINEAR, true)?;
            let p = &self.resample;
            p.bind(gl);
            p.texture(gl, "uS", 0, tex);
            p.vec2(gl, "uScale", scale[0], scale[1]);
            p.int(gl, "uMode", mode);
            let scaled = self.scaled.as_ref().unwrap();
            scaled.draw(gl);
            (scaled.tex, [1.0, 1.0])
        } else {
            (tex, scale)
        };
        let p = &self.sharpen;
        p.bind(gl);
        p.texture(gl, "uS", 0, tex);
        p.vec2(gl, "uScale", scale[0], scale[1]);
        p.float(gl, "uAmount", amount.clamp(0.0, 1.0));
        self.out.as_ref().unwrap().draw(gl);
        Ok(())
    }

    /// Copy the texture `present` last filled back to the CPU as RGBA rows, top first
    /// (for checking the output by eye in a test run).
    pub fn read_output(&self, gl: &glow::Context) -> Option<(u32, u32, Vec<u8>)> {
        let out = self.out.as_ref()?;
        let mut px = vec![0u8; (out.w * out.h * 4) as usize];
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, out.fbo);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.read_pixels(
                0,
                0,
                out.w,
                out.h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut px)),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Some((out.w as u32, out.h as u32, px))
    }

    /// Free the GPU objects (the context must be current). egui keeps the output texture's
    /// id; it is not drawn again.
    pub fn destroy(mut self, gl: &glow::Context) {
        unsafe {
            let slot = std::mem::take(&mut self.slot);
            let targets = [
                self.y.take(),
                self.uv.take(),
                self.raw.take(),
                self.scaled.take(),
                self.out.take(),
            ]
            .into_iter()
            .chain([slot.colour]);
            for t in targets.flatten() {
                t.delete(gl);
            }
            for p in [
                &self.convert,
                &self.cleanup,
                &self.resample,
                &self.sharpen,
            ] {
                gl.delete_program(p.0);
            }
            for t in &self.timers {
                if let Some(q) = t.query {
                    gl.delete_query(q);
                }
            }
            gl.delete_vertex_array(self.vao);
        }
    }
}
