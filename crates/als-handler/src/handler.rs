//! COM property handler object for `.als` files.
//!
//! Explorer creates one instance of this object per file it wants metadata for.
//! It hands us an `IStream` (or a path as fallback), we inflate the gzip and
//! expose two properties: `System.Music.BeatsPerMinute` (String) and
//! `Ableton.TrackNames` (multi-value String).

use std::sync::Mutex;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::StructuredStorage::InitPropVariantFromStringVector;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows_core::PROPVARIANT;

use crate::pkeys::{key_eq, PKEY_ABLETON_TRACK_NAMES, PKEY_MUSIC_BEATS_PER_MINUTE};

const STG_E_ACCESSDENIED: HRESULT = HRESULT(0x80030005_u32 as i32);

/// A property entry: the PKEY and the PROPVARIANT value to return for it.
pub struct PropEntry {
    pub key: PROPERTYKEY,
    pub value: PROPVARIANT,
}

/// Build a `VT_VECTOR | VT_LPWSTR` PROPVARIANT from a slice of strings.
fn string_vec_propvar(strings: &[String]) -> PROPVARIANT {
    let wide: Vec<Vec<u16>> = strings
        .iter()
        .map(|s| s.encode_utf16().chain(std::iter::once(0)).collect())
        .collect();
    let ptrs: Vec<PCWSTR> = wide.iter().map(|w| PCWSTR(w.as_ptr())).collect();
    unsafe { InitPropVariantFromStringVector(Some(&ptrs)).unwrap_or_default() }
}

/// Render a BPM the way a human wants to see it: up to two decimals, trailing
/// zeros trimmed ("128", "128.5", "123.46").
pub fn format_bpm(bpm: f64) -> String {
    let s = format!("{:.2}", bpm);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Build the property list from parsed metadata. Keys with no value are left out.
pub fn build_properties(meta: &als_core::AlsMeta) -> Vec<PropEntry> {
    let mut props = Vec::new();

    if let Some(bpm) = meta.bpm {
        if bpm.is_finite() && bpm > 0.0 {
            let s = format_bpm(bpm);
            props.push(PropEntry {
                key: PKEY_MUSIC_BEATS_PER_MINUTE,
                value: PROPVARIANT::from(BSTR::from(s.as_str())),
            });
        }
    }

    if !meta.track_names.is_empty() {
        props.push(PropEntry {
            key: PKEY_ABLETON_TRACK_NAMES,
            value: string_vec_propvar(&meta.track_names),
        });
    }

    props
}

/// Fixed property key order exposed by this handler.
const PROPERTY_KEYS: [PROPERTYKEY; 2] = [PKEY_MUSIC_BEATS_PER_MINUTE, PKEY_ABLETON_TRACK_NAMES];

// ---------------------------------------------------------------------------
// Property handler - the COM object Explorer creates per file
// ---------------------------------------------------------------------------

#[implement(
    IInitializeWithStream,
    IInitializeWithFile,
    IPropertyStore,
    IPropertyStoreCapabilities
)]
pub struct AlsPropertyHandler {
    state: Mutex<HandlerState>,
}

struct HandlerState {
    stream: Option<IStream>,
    path: Option<String>,
    /// Parsed properties; `None` until first needed.
    props: Option<Vec<PropEntry>>,
}

impl AlsPropertyHandler {
    fn new() -> Self {
        Self {
            state: Mutex::new(HandlerState {
                stream: None,
                path: None,
                props: None,
            }),
        }
    }
}

/// Largest `.als` input we are willing to buffer (compressed). Real sets are a
/// few hundred KB to a few MB; anything larger is not something we parse.
const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;

/// Read the whole stream into memory, bounded by `limit`.
fn read_stream_all(stream: &IStream, limit: usize) -> Option<Vec<u8>> {
    unsafe {
        // The stream should be fresh, but be defensive about position.
        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
        let mut out = Vec::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            let hr = stream.Read(
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                Some(&mut read),
            );
            hr.ok().ok()?;
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > limit {
                return None;
            }
        }
        Some(out)
    }
}

fn read_file_limited(path: &str, limit: usize) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > limit as u64 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.len() > limit {
        return None;
    }
    Some(data)
}

/// Extract the metadata from whatever source we were initialised with.
/// Any I/O or parse failure means "no properties", never an error.
fn parse_source(state: &mut HandlerState) -> als_core::AlsMeta {
    let bytes = if let Some(stream) = state.stream.as_ref() {
        read_stream_all(stream, MAX_INPUT_BYTES)
    } else if let Some(path) = state.path.as_deref() {
        read_file_limited(path, MAX_INPUT_BYTES)
    } else {
        None
    };
    match bytes {
        Some(data) => als_core::parse_als(&data),
        None => als_core::AlsMeta::default(),
    }
}

fn ensure_loaded(state: &mut HandlerState) {
    if state.props.is_none() {
        let meta = parse_source(state);
        state.props = Some(build_properties(&meta));
    }
}

impl IInitializeWithStream_Impl for AlsPropertyHandler_Impl {
    fn Initialize(&self, pstream: Option<&IStream>, grfmode: u32) -> Result<()> {
        // Read-only: refuse write modes (STGM_WRITE = 1, STGM_READWRITE = 2).
        if (grfmode & 0x3) != 0 {
            return Err(Error::from(STG_E_ACCESSDENIED));
        }
        let stream = pstream.ok_or_else(|| Error::from(E_INVALIDARG))?;

        // Best effort: learn the underlying path from STATSTG for diagnostics/cache.
        let mut path = None;
        unsafe {
            let mut st = STATSTG::default();
            if stream.Stat(&mut st, STATFLAG_DEFAULT).is_ok() && !st.pwcsName.is_null() {
                if let Ok(s) = st.pwcsName.to_string() {
                    path = Some(s);
                }
                CoTaskMemFree(Some(st.pwcsName.0 as *const core::ffi::c_void));
            }
        }

        let mut state = self.state.lock().unwrap();
        state.stream = Some(stream.clone());
        state.path = path;
        state.props = None;
        Ok(())
    }
}

impl IInitializeWithFile_Impl for AlsPropertyHandler_Impl {
    fn Initialize(&self, pszfilepath: &PCWSTR, grfmode: u32) -> Result<()> {
        if (grfmode & 0x3) != 0 {
            return Err(Error::from(STG_E_ACCESSDENIED));
        }
        let path = unsafe { pszfilepath.to_string()? };

        let mut state = self.state.lock().unwrap();
        state.stream = None;
        state.path = Some(path);
        state.props = None;
        Ok(())
    }
}

impl IPropertyStore_Impl for AlsPropertyHandler_Impl {
    fn GetCount(&self) -> Result<u32> {
        Ok(PROPERTY_KEYS.len() as u32)
    }

    fn GetAt(&self, iprop: u32, pkey: *mut PROPERTYKEY) -> Result<()> {
        if pkey.is_null() {
            return Err(E_INVALIDARG.into());
        }
        match PROPERTY_KEYS.get(iprop as usize) {
            Some(key) => {
                unsafe { *pkey = *key };
                Ok(())
            }
            None => Err(E_INVALIDARG.into()),
        }
    }

    fn GetValue(&self, key: *const PROPERTYKEY) -> Result<PROPVARIANT> {
        if key.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let key = unsafe { &*key };

        let mut state = self.state.lock().unwrap();
        ensure_loaded(&mut state);
        let props = state.props.as_deref().unwrap_or(&[]);
        for entry in props {
            if key_eq(&entry.key, key) {
                return Ok(entry.value.clone());
            }
        }
        // Property not present for this file: S_OK with VT_EMPTY.
        Ok(PROPVARIANT::default())
    }

    fn SetValue(&self, _key: *const PROPERTYKEY, _propvar: *const PROPVARIANT) -> Result<()> {
        Err(Error::from(STG_E_ACCESSDENIED))
    }

    fn Commit(&self) -> Result<()> {
        Err(Error::from(STG_E_ACCESSDENIED))
    }
}

impl IPropertyStoreCapabilities_Impl for AlsPropertyHandler_Impl {
    fn IsPropertyWritable(&self, _key: *const PROPERTYKEY) -> Result<()> {
        // S_FALSE: no property is writable (read-only handler).
        Err(Error::from(S_FALSE))
    }
}

// ---------------------------------------------------------------------------
// Class factory
// ---------------------------------------------------------------------------

#[implement(IClassFactory)]
pub struct HandlerFactory;

impl IClassFactory_Impl for HandlerFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        unsafe {
            if ppvobject.is_null() {
                return Err(E_POINTER.into());
            }
            *ppvobject = core::ptr::null_mut();

            if punkouter.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }

            let handler = AlsPropertyHandler::new();
            let unknown: IUnknown = handler.into();

            let this: *mut core::ffi::c_void = core::mem::transmute_copy(&unknown);
            let hr = (unknown.vtable().QueryInterface)(this, riid, ppvobject);
            hr.ok()
        }
    }

    fn LockServer(&self, _flock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bpm_trims_zeros() {
        assert_eq!(format_bpm(128.0), "128");
        assert_eq!(format_bpm(128.5), "128.5");
        assert_eq!(format_bpm(123.456), "123.46");
        assert_eq!(format_bpm(99.999), "100");
    }

    #[test]
    fn build_properties_full() {
        let meta = als_core::AlsMeta {
            bpm: Some(124.0),
            track_names: vec!["Drums".into(), "Bass".into()],
        };
        let props = build_properties(&meta);
        assert_eq!(props.len(), 2);
        assert!(props.iter().any(|p| key_eq(&p.key, &PKEY_MUSIC_BEATS_PER_MINUTE)));
        assert!(props.iter().any(|p| key_eq(&p.key, &PKEY_ABLETON_TRACK_NAMES)));
    }

    #[test]
    fn build_properties_empty() {
        let meta = als_core::AlsMeta::default();
        let props = build_properties(&meta);
        assert!(props.is_empty());
    }

    #[test]
    fn build_properties_rejects_bad_bpm() {
        let meta = als_core::AlsMeta {
            bpm: Some(0.0),
            track_names: vec![],
        };
        assert!(build_properties(&meta).is_empty());
    }
}
