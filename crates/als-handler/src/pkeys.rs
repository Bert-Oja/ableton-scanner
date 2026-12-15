//! PROPERTYKEY constants exposed by the handler.

use windows::core::GUID;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// System.Music.BeatsPerMinute — {56A3372E-CE9C-11D2-9F0E-006097C686F6}, 35.
/// Declared type: String (VT_LPWSTR). Built-in "Beats per minute" column.
pub const PKEY_MUSIC_BEATS_PER_MINUTE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID {
        data1: 0x56A3372E,
        data2: 0xCE9C,
        data3: 0x11D2,
        data4: [0x9F, 0x0E, 0x00, 0x60, 0x97, 0xC6, 0x86, 0xF6],
    },
    pid: 35,
};

/// Ableton.TrackNames — custom property, defined in `handlers/ableton.propdesc`.
/// Format ID: {9EEA8E2D-845F-425E-B72F-3C097B330F51}, pid 2,
/// type VT_VECTOR | VT_LPWSTR.
pub const PKEY_ABLETON_TRACK_NAMES: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID {
        data1: 0x9EEA8E2D,
        data2: 0x845F,
        data3: 0x425E,
        data4: [0xB7, 0x2F, 0x3C, 0x09, 0x7B, 0x33, 0x0F, 0x51],
    },
    pid: 2,
};

pub fn key_eq(a: &PROPERTYKEY, b: &PROPERTYKEY) -> bool {
    a.fmtid == b.fmtid && a.pid == b.pid
}
