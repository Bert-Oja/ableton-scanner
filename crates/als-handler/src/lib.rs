// COM `_Impl` trait methods are safe fns that receive raw interface pointers
// from the generated vtable thunks; the `windows` crate guarantees they are
// valid inside those methods, so the usual clippy lint does not apply.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

pub mod handler;
pub mod pkeys;
pub mod registry;

use core::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;

use handler::HandlerFactory;

/// CLSID for the Ableton Live Set Property Handler.
/// {5F156EEC-4C31-492C-BB45-4A21D14E5C0B}
pub const CLSID_ALS_HANDLER: GUID = GUID {
    data1: 0x5F156EEC,
    data2: 0x4C31,
    data3: 0x492C,
    data4: [0xBB, 0x45, 0x4A, 0x21, 0xD1, 0x4E, 0x5C, 0x0B],
};

#[no_mangle]
unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = core::ptr::null_mut();

    if rclsid.is_null() {
        return CLASS_E_CLASSNOTAVAILABLE;
    }

    if *riid != IClassFactory::IID && *riid != IUnknown::IID {
        return E_NOINTERFACE;
    }

    if *rclsid == CLSID_ALS_HANDLER {
        let factory: IClassFactory = HandlerFactory.into();
        *ppv = Interface::into_raw(factory);
        return S_OK;
    }

    CLASS_E_CLASSNOTAVAILABLE
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[no_mangle]
extern "system" fn DllRegisterServer() -> HRESULT {
    match registry::register() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}

#[no_mangle]
extern "system" fn DllUnregisterServer() -> HRESULT {
    match registry::unregister() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}
