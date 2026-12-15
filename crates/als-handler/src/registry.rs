//! Registration / unregistration of the property handler (DllRegisterServer).
//!
//! Writes:
//!   HKCR\CLSID\{5F156EEC-4C31-492C-BB45-4A21D14E5C0B}                       (handler)
//!     InprocServer32\ (Default) = <dll path>, ThreadingModel = Apartment
//!   HKLM\...\PropertySystem\PropertyHandlers\.als  = {CLSID}
//!   HKCR\SystemFileAssociations\.als
//!     PreviewDetails = prop:...   (Details pane)
//!     InfoTip        = prop:...   (hover tooltip)
//!   PSRegisterPropertySchema(<ableton.propdesc next to the DLL>)

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::PropertiesSystem::{
    PSRegisterPropertySchema, PSUnregisterPropertySchema,
};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

use crate::CLSID_ALS_HANDLER;

const HANDLER_DESCRIPTION: &str = "Ableton Live Set Property Handler";
const HANDLER_BASE: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\PropertySystem\PropertyHandlers\";
const PROPERTY_SCHEMA_FILE: &str = "ableton.propdesc";

/// Windows Search's per-extension exclusion list: a value here means the
/// extension is UNCHECKED in Indexing Options -> Advanced -> File Types.
const SEARCH_EXTENSION_LIST: &str =
    r"SOFTWARE\Microsoft\Windows Search\Gather\Windows\SystemIndex\Extensions\ExtensionList";

/// File extensions covered by this handler.
const EXTENSIONS: &[&str] = &[".als"];

const PREVIEW_DETAILS: &str = "prop:System.ItemNameDisplay;System.Size;System.DateModified;System.Music.BeatsPerMinute;Ableton.TrackNames";
const INFO_TIP: &str = "prop:System.Music.BeatsPerMinute;Ableton.TrackNames";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn guid_to_string(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn get_dll_path() -> Result<String> {
    unsafe {
        let mut hmod = HMODULE::default();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(get_dll_path as *const () as usize as *const u16),
            &mut hmod,
        )?;
        let mut buf = vec![0u16; 32768];
        let len = GetModuleFileNameW(hmod, &mut buf[..]);
        if len == 0 || len as usize >= buf.len() {
            return Err(Error::from_win32());
        }
        Ok(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn get_propdesc_path() -> Result<String> {
    let dll = get_dll_path()?;
    match dll.rfind('\\') {
        Some(pos) => Ok(format!("{}\\{}", &dll[..pos], PROPERTY_SCHEMA_FILE)),
        None => Err(Error::from(E_FAIL)),
    }
}

/// Null-terminated UTF-16 string.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn create_key(parent: HKEY, subkey: &str, access: REG_SAM_FLAGS) -> Result<HKEY> {
    let w = wide(subkey);
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            parent,
            PCWSTR(w.as_ptr()),
            0,
            PCWSTR(core::ptr::null()),
            REG_OPTION_NON_VOLATILE,
            access,
            None,
            &mut key,
            None,
        )
        .ok()?;
    }
    Ok(key)
}

fn open_key(parent: HKEY, subkey: &str, access: REG_SAM_FLAGS) -> Result<HKEY> {
    let w = wide(subkey);
    let mut key = HKEY::default();
    unsafe {
        RegOpenKeyExW(parent, PCWSTR(w.as_ptr()), 0, access, &mut key).ok()?;
    }
    Ok(key)
}

fn set_string(key: HKEY, name: Option<&str>, value: &str) -> Result<()> {
    let name_w = name.map(wide);
    let name_pcwstr = match &name_w {
        Some(w) => PCWSTR(w.as_ptr()),
        None => PCWSTR(core::ptr::null()),
    };
    let val_w = wide(value);
    let bytes =
        unsafe { core::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2) };
    unsafe { RegSetValueExW(key, name_pcwstr, 0, REG_SZ, Some(bytes)).ok() }
}

fn get_string(key: HKEY, name: Option<&str>) -> Result<String> {
    let name_w = name.map(wide);
    let name_pcwstr = match &name_w {
        Some(w) => PCWSTR(w.as_ptr()),
        None => PCWSTR(core::ptr::null()),
    };
    unsafe {
        let mut size: u32 = 0;
        let _ = RegQueryValueExW(key, name_pcwstr, None, None, None, Some(&mut size as *mut u32));
        if size == 0 {
            return Ok(String::new());
        }
        let num_u16 = (size as usize).div_ceil(2);
        let mut buf = vec![0u16; num_u16];
        RegQueryValueExW(
            key,
            name_pcwstr,
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size as *mut u32),
        )
        .ok()?;
        let chars = &buf[..size as usize / 2];
        let len = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
        Ok(String::from_utf16_lossy(&chars[..len]))
    }
}

fn delete_value(key: HKEY, name: &str) {
    let w = wide(name);
    unsafe {
        let _ = RegDeleteValueW(key, PCWSTR(w.as_ptr()));
    }
}

fn notify_shell() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

// ---------------------------------------------------------------------------
// Public API called from DllRegisterServer / DllUnregisterServer
// ---------------------------------------------------------------------------

pub fn register() -> Result<()> {
    let dll_path = get_dll_path()?;
    let clsid = guid_to_string(&CLSID_ALS_HANDLER);

    // 1. HKCR\CLSID\{guid}
    let clsid_key = create_key(HKEY_CLASSES_ROOT, &format!(r"CLSID\{clsid}"), KEY_WRITE)?;
    set_string(clsid_key, None, HANDLER_DESCRIPTION)?;

    // 2. HKCR\CLSID\{guid}\InprocServer32 - Apartment, per shell extension docs.
    let inproc_key = create_key(
        HKEY_CLASSES_ROOT,
        &format!(r"CLSID\{clsid}\InprocServer32"),
        KEY_WRITE,
    )?;
    set_string(inproc_key, None, &dll_path)?;
    set_string(inproc_key, Some("ThreadingModel"), "Apartment")?;

    unsafe {
        let _ = RegCloseKey(inproc_key);
        let _ = RegCloseKey(clsid_key);
    }

    // 3. Register as the property handler for each supported extension.
    for ext in EXTENSIONS {
        let ext_path = format!("{}{}", HANDLER_BASE, ext);
        let hk = create_key(HKEY_LOCAL_MACHINE, &ext_path, KEY_READ | KEY_WRITE)?;

        // Preserve a pre-existing handler so uninstall can restore it.
        if let Ok(existing) = get_string(hk, None) {
            if !existing.is_empty() && existing != clsid {
                let _ = set_string(hk, Some("OldHandler"), &existing);
            }
        }
        set_string(hk, None, &clsid)?;

        unsafe {
            let _ = RegCloseKey(hk);
        }
    }

    // 4. Custom property schema (Ableton.TrackNames).
    if let Ok(schema_path) = get_propdesc_path() {
        let w = wide(&schema_path);
        unsafe {
            let _ = PSRegisterPropertySchema(PCWSTR(w.as_ptr()));
        }
    }

    // 5. Property lists: which properties the Details pane / tooltip show.
    for ext in EXTENSIONS {
        let sfa_path = format!(r"SystemFileAssociations\{ext}");
        let hk = create_key(HKEY_CLASSES_ROOT, &sfa_path, KEY_WRITE)?;
        set_string(hk, Some("PreviewDetails"), PREVIEW_DETAILS)?;
        set_string(hk, Some("InfoTip"), INFO_TIP)?;
        unsafe {
            let _ = RegCloseKey(hk);
        }
    }

    // 6. Windows Search: make the extension visible to the indexer's file-type
    //    list (the indexer only knows extensions that exist under HKCR) and make
    //    sure it is not sitting in the unchecked list. With the property handler
    //    registered, the indexer crawls "properties only" and stores the values.
    ensure_search_indexing();

    notify_shell();
    Ok(())
}

/// Best effort; never fails registration.
fn ensure_search_indexing() {
    for ext in EXTENSIONS {
        // Create the bare extension key only when it does not exist (Ableton
        // normally owns it and its default value / ProgID must not be touched).
        if open_key(HKEY_CLASSES_ROOT, ext, KEY_READ).is_err() {
            if let Ok(hk) = create_key(HKEY_CLASSES_ROOT, ext, KEY_WRITE) {
                unsafe {
                    let _ = RegCloseKey(hk);
                }
            }
        }
        // Drop any "unchecked" marker for the extension.
        if let Ok(hk) = open_key(HKEY_LOCAL_MACHINE, SEARCH_EXTENSION_LIST, KEY_READ | KEY_WRITE) {
            for name in [ext, ext.trim_start_matches('.')] {
                delete_value(hk, name);
            }
            unsafe {
                let _ = RegCloseKey(hk);
            }
        }
    }
}

pub fn unregister() -> Result<()> {
    let clsid = guid_to_string(&CLSID_ALS_HANDLER);

    // 0. Unregister custom property schema.
    if let Ok(schema_path) = get_propdesc_path() {
        let w = wide(&schema_path);
        unsafe {
            let _ = PSUnregisterPropertySchema(PCWSTR(w.as_ptr()));
        }
    }

    // 1. Restore any old handler / remove our registration for each extension.
    for ext in EXTENSIONS {
        let ext_path = format!("{}{}", HANDLER_BASE, ext);
        let old = open_key(HKEY_LOCAL_MACHINE, &ext_path, KEY_READ | KEY_WRITE)
            .ok()
            .map(|hk| {
                let old = get_string(hk, Some("OldHandler")).unwrap_or_default();
                if !old.is_empty() {
                    let _ = set_string(hk, None, &old);
                    delete_value(hk, "OldHandler");
                }
                unsafe {
                    let _ = RegCloseKey(hk);
                }
                old
            })
            .unwrap_or_default();
        if old.is_empty() {
            // Nothing to restore: remove the key we created.
            let w = wide(&ext_path);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(w.as_ptr()));
            }
        }
    }

    // 2. Remove the handler CLSID key tree.
    let w = wide(&format!(r"CLSID\{clsid}"));
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CLASSES_ROOT, PCWSTR(w.as_ptr()));
    }

    // 3. Remove the property lists we added, then the key itself if it is now
    //    empty (RegDeleteKeyW leaves it alone if other values/subkeys exist).
    for ext in EXTENSIONS {
        let sfa_path = format!(r"SystemFileAssociations\{ext}");
        if let Ok(hk) = open_key(HKEY_CLASSES_ROOT, &sfa_path, KEY_READ | KEY_WRITE) {
            delete_value(hk, "PreviewDetails");
            delete_value(hk, "InfoTip");
            unsafe {
                let _ = RegCloseKey(hk);
            }
            let w = wide(&sfa_path);
            unsafe {
                let _ = RegDeleteKeyW(HKEY_CLASSES_ROOT, PCWSTR(w.as_ptr()));
            }
        }
    }

    notify_shell();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_to_string_format() {
        let g = CLSID_ALS_HANDLER;
        assert_eq!(guid_to_string(&g), "{5F156EEC-4C31-492C-BB45-4A21D14E5C0B}");
    }

    #[test]
    fn extensions_list() {
        assert!(EXTENSIONS.contains(&".als"));
    }
}
