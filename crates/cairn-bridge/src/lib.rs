pub mod engine;

use std::ffi::{c_char, c_float, c_int, c_void, CStr, CString};


extern "C" {
    fn cairn_probe(out: *mut c_char, cap: c_int) -> c_int;
    fn cairn_chat(
        instructions: *const c_char,
        context: *const c_char,
        user: *const c_char,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
    fn cairn_chat_stream(
        instructions: *const c_char,
        context: *const c_char,
        user: *const c_char,
        cb: Option<extern "C" fn(*const c_char, c_int, *mut c_void)>,
        ctx: *mut c_void,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
    fn cairn_extract(
        instructions: *const c_char,
        source: *const c_char,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
    fn cairn_persona(
        instructions: *const c_char,
        atoms_json: *const c_char,
        out: *mut c_char,
        cap: c_int,
    ) -> c_int;
    fn cairn_embed(text: *const c_char, out: *mut c_float, max_dim: c_int) -> c_int;
    fn cairn_embed_dim() -> c_int;
    fn cairn_transcribe(path: *const c_char, out: *mut c_char, cap: c_int) -> c_int;
}

/// Error raised when the Swift bridge reports a failure.
#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    #[error("bridge call failed: {0}")]
    Failed(String),
    #[error("could not construct C string: {0}")]
    CString(#[from] std::ffi::NulError),
    #[error("invalid UTF-8 from bridge")]
    Utf8,
}

/// Why Apple Intelligence is unavailable, if it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(String),
}

impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Availability::Available)
    }
}

/// Atom shape returned by schema-constrained extraction.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ExtractedAtom {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub sensitivity: String,
}

/// Result of a structured extraction call.
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct Extraction {
    #[serde(default)]
    pub atoms: Vec<ExtractedAtom>,
}

/// A synthesised persona document and the atoms it leaned on.
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct Persona {
    #[serde(default)]
    pub document: String,
    #[serde(default)]
    pub cited_atom_ids: Vec<String>,
}

/// Runs a bridge call with a generous output buffer and returns the string.
fn call_string<F>(f: F) -> Result<String, BridgeError>
where
    F: FnOnce(*mut c_char, c_int) -> c_int,
{
    // Generous: persona documents and extraction batches can be large.
    let cap: usize = 1 << 20;
    let mut buf = vec![0i8; cap];
    let n = f(buf.as_mut_ptr(), cap as c_int);
    if n < 0 {
        return Err(BridgeError::Failed("negative length".into()));
    }
    let slice = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n as usize) };
    String::from_utf8(slice.to_vec()).map_err(|_| BridgeError::Utf8)
}

/// Reports whether Apple Intelligence is available on this machine.
pub fn probe() -> Availability {
    let raw = call_string(|out, cap| unsafe { cairn_probe(out, cap) }).unwrap_or_default();
    if raw == "available" {
        Availability::Available
    } else if let Some(reason) = raw.strip_prefix("unavailable:") {
        Availability::Unavailable(reason.to_string())
    } else {
        Availability::Unavailable(raw)
    }
}

/// One-shot chat. `context` is background material about the subject, not instructions.
pub fn chat(instructions: &str, context: &str, user: &str) -> Result<String, BridgeError> {
    let i = CString::new(instructions)?;
    let c = CString::new(context)?;
    let u = CString::new(user)?;
    call_string(|out, cap| unsafe { cairn_chat(i.as_ptr(), c.as_ptr(), u.as_ptr(), out, cap) })
}

/// Chat with incremental deltas delivered to `on_delta` as they are generated.
///
/// The closure is invoked from the Swift task thread, so it must be `Send`.
pub fn chat_stream(
    instructions: &str,
    context: &str,
    user: &str,
    on_delta: impl Fn(&str) + Send + 'static,
) -> Result<String, BridgeError> {
    let i = CString::new(instructions)?;
    let c = CString::new(context)?;
    let u = CString::new(user)?;

    // The Swift side calls back into `stream_trampoline` with a raw context pointer.
    // We box the sink closure and hand the pointer down; the box lives until after
    // the bridge call returns.
    let sink: DeltaSink = Box::new(on_delta);
    let ctx_ptr = Box::into_raw(sink) as *mut c_void;

    let result = call_string(|out, cap| unsafe {
        cairn_chat_stream(
            i.as_ptr(),
            c.as_ptr(),
            u.as_ptr(),
            Some(stream_trampoline),
            ctx_ptr,
            out,
            cap,
        )
    });

    // Reclaim the box. The bridge is done with it by now.
    drop(unsafe { Box::from_raw(ctx_ptr as *mut DeltaSink) });

    result
}

/// The boxed closure the streaming trampoline calls into.
type DeltaSink = Box<dyn Fn(&str) + Send>;

extern "C" fn stream_trampoline(delta: *const c_char, _len: c_int, ctx: *mut c_void) {
    if delta.is_null() || ctx.is_null() {
        return;
    }
    let s = unsafe { CStr::from_ptr(delta) }.to_string_lossy().into_owned();
    let sink = unsafe { &*(ctx as *const DeltaSink) };
    sink(&s);
}

/// Extracts atoms from source text using schema-constrained generation.
pub fn extract(instructions: &str, source: &str) -> Result<Extraction, BridgeError> {
    let i = CString::new(instructions)?;
    let s = CString::new(source)?;
    let raw = call_string(|out, cap| unsafe { cairn_extract(i.as_ptr(), s.as_ptr(), out, cap) })?;
    serde_json::from_str(&raw).map_err(|e| BridgeError::Failed(format!("extract parse: {e}: {raw}")))
}

/// Synthesises a persona document from a JSON dump of atoms.
pub fn persona(instructions: &str, atoms_json: &str) -> Result<Persona, BridgeError> {
    let i = CString::new(instructions)?;
    let a = CString::new(atoms_json)?;
    let raw = call_string(|out, cap| unsafe { cairn_persona(i.as_ptr(), a.as_ptr(), out, cap) })?;
    serde_json::from_str(&raw).map_err(|e| BridgeError::Failed(format!("persona parse: {e}: {raw}")))
}

/// Dimension of Apple's English sentence embedding.
pub fn embed_dim() -> usize {
    let d = unsafe { cairn_embed_dim() };
    if d > 0 {
        d as usize
    } else {
        512
    }
}

/// Sentence embedding for `text`, normalised to unit length.
pub fn embed(text: &str) -> Result<Vec<f32>, BridgeError> {
    let t = CString::new(text)?;
    let dim = embed_dim();
    let mut buf = vec![0f32; dim];
    let n = unsafe { cairn_embed(t.as_ptr(), buf.as_mut_ptr(), dim as c_int) };
    if n <= 0 {
        return Err(BridgeError::Failed("embedding unavailable".into()));
    }
    buf.truncate(n as usize);
    normalise(&mut buf);
    Ok(buf)
}

/// Scales a vector to unit length so cosine similarity reduces to a dot product.
pub fn normalise(v: &mut [f32]) {
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

/// Transcribes an audio file on-device.
pub fn transcribe(path: &str) -> Result<String, BridgeError> {
    let p = CString::new(path)?;
    call_string(|out, cap| unsafe { cairn_transcribe(p.as_ptr(), out, cap) })
}

/// Cosine similarity between two already-normalised vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for i in 0..n {
        sum += a[i] * b[i];
    }
    sum
}
