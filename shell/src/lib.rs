#![cfg(windows)]

mod drop_target;
#[path = "../../src/format_name.rs"]
mod format_name;
#[path = "../../src/language/reader.rs"]
mod language;

use format_name::format;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::Command;
use std::ptr;

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOTIMPL, E_POINTER, HMODULE,
    S_FALSE,
};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::UI::Shell::{
    ECF_DEFAULT, ECS_ENABLED, ECS_HIDDEN, IEnumExplorerCommand, IExplorerCommand,
    IExplorerCommand_Impl, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
};
use windows::core::{
    BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement,
};

const CLSID: GUID = GUID::from_u128(0xeaf4bb9a_944d_4992_b18d_c5335ea3c271);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Extract,
    Compress,
}

impl Action {
    fn for_paths(paths: &[PathBuf]) -> Option<Self> {
        if paths.is_empty() || paths.iter().any(|path| path.file_name().is_none()) {
            return None;
        }
        Some(
            if paths.iter().all(|p| format(p).is_some() && p.is_file()) {
                Self::Extract
            } else {
                Self::Compress
            },
        )
    }
    fn title(self) -> &'static str {
        match self {
            Self::Extract => "알아서 풀기",
            Self::Compress => "ZipLit으로 ZIP으로 압축하기",
        }
    }
    fn argument(self) -> &'static str {
        match self {
            Self::Extract => "--extract-smart",
            Self::Compress => "--create-zip",
        }
    }
}

fn selection(items: Ref<IShellItemArray>) -> Result<Vec<PathBuf>> {
    let items = items.as_ref().ok_or(E_INVALIDARG)?;
    (0..unsafe { items.GetCount()? })
        .map(|i| item_path(items, i))
        .collect()
}

fn item_path(items: &IShellItemArray, index: u32) -> Result<PathBuf> {
    let raw = unsafe { items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)? };
    let path = PathBuf::from(OsString::from_wide(unsafe { raw.as_wide() }));
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Ok(path)
}

fn executable() -> Result<PathBuf> {
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let address = PCWSTR(DllGetClassObject as *const () as *const u16);
    unsafe { GetModuleHandleExW(flags, address, &mut module)? };
    let mut buffer = vec![0u16; 32768];
    let written = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    if written == 0 || written >= buffer.len() {
        return Err(Error::from_thread());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..written])).with_file_name("ziplit.exe"))
}

#[implement(IExplorerCommand)]
struct ArchiveCommand;

impl IExplorerCommand_Impl for ArchiveCommand_Impl {
    fn GetTitle(&self, items: Ref<IShellItemArray>) -> Result<PWSTR> {
        let action = selection(items)
            .ok()
            .and_then(|paths| Action::for_paths(&paths));
        const DEFAULT: &str = "ZipLit";
        let label =
            language::translate(&language::current(), action.map_or(DEFAULT, Action::title));
        let wide: Vec<_> = label.encode_utf16().chain([0]).collect();
        unsafe { SHStrDupW(PCWSTR(wide.as_ptr())) }
    }

    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        use std::os::windows::ffi::OsStrExt;
        let module = executable()?;
        let location: Vec<u16> = module
            .as_os_str()
            .encode_wide()
            .chain(",-32512".encode_utf16())
            .chain([0])
            .collect();
        unsafe { SHStrDupW(PCWSTR(location.as_ptr())) }
    }

    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(CLSID)
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        let supported = selection(items).is_ok_and(|paths| {
            !paths.is_empty() && paths.iter().all(|path| path.file_name().is_some())
        });
        Ok(if supported {
            ECS_ENABLED.0
        } else {
            ECS_HIDDEN.0
        } as u32)
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let paths = selection(items)?;
        let action = Action::for_paths(&paths).ok_or(E_INVALIDARG)?;
        Command::new(executable()?)
            .args([action.argument(), "--"])
            .args(paths)
            .spawn()
            .map_err(|error| {
                Error::new(
                    HRESULT::from_win32(error.raw_os_error().unwrap_or(31) as u32),
                    error.to_string(),
                )
            })?;
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

#[implement(IClassFactory)]
struct Factory {
    drop_handler: bool,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> Result<()> {
        if result.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { result.write(ptr::null_mut()) };
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if self.drop_handler {
            let handler: windows::Win32::System::Ole::IDropTarget =
                drop_target::ZipDrop::default().into();
            return unsafe { handler.query(iid, result).ok() };
        }
        let command: IExplorerCommand = ArchiveCommand.into();
        unsafe { command.query(iid, result).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    result: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || result.is_null() {
        return E_POINTER;
    }
    unsafe { result.write(ptr::null_mut()) };
    let drop_handler = unsafe { *clsid } == drop_target::ID;
    if !drop_handler && unsafe { *clsid } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory { drop_handler }.into();
    unsafe { factory.query(iid, result) }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    // 탐색기와 분리된 COM surrogate의 수명 동안 DLL을 유지한다.
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_factory_exposes_one_context_command() -> Result<()> {
        let mut raw = ptr::null_mut();
        unsafe { DllGetClassObject(&CLSID, &IClassFactory::IID, &mut raw).ok()? };
        let factory = unsafe { IClassFactory::from_raw(raw) };
        let command: IExplorerCommand = unsafe { factory.CreateInstance(None::<&IUnknown>)? };
        assert_eq!(unsafe { command.GetFlags()? }, ECF_DEFAULT.0 as u32);
        assert_eq!(unsafe { command.GetCanonicalName()? }, CLSID);
        let title = unsafe { command.GetTitle(None::<&IShellItemArray>)? };
        let label = unsafe { title.to_string() };
        unsafe { CoTaskMemFree(Some(title.0.cast())) };
        assert_eq!(label?, "ZipLit");
        let icon = unsafe { command.GetIcon(None::<&IShellItemArray>)? };
        let location = unsafe { icon.to_string() };
        unsafe { CoTaskMemFree(Some(icon.0.cast())) };
        assert_eq!(location?, format!("{},-32512", executable()?.display()));
        assert!(unsafe { command.EnumSubCommands() }.is_err());
        Ok(())
    }
}
